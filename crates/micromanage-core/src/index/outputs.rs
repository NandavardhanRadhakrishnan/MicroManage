//! Stored tool output summaries and the background pass that writes them.
//! `Index::sessions` and the startup snapshot never read these tables.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rusqlite::{OptionalExtension, params};

use super::{Index, IndexError, Result};
use crate::references::KeyKinds;
use crate::tool_output::{FieldCount, OutputOutcome, OutputSummary, SUMMARY_VERSION, summarise};

/// A parsed transcript file whose summaries are missing or out of date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFile {
    pub path: String,
    pub session_id: String,
    pub size: u64,
    pub mtime_ms: i64,
}

/// One stored summary, with the run and agent it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredOutput {
    pub path: String,
    pub project: String,
    pub session_id: String,
    pub agent_id: Option<String>,
    pub agent_type: String,
    pub summary: OutputSummary,
}

/// How many parsed files have current summaries, so a partial result never
/// looks complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OutputProgress {
    /// Files with current summaries, `failed` included.
    pub done: usize,
    pub total: usize,
    /// Files that could not be summarised. Their outputs are not counted.
    pub failed: usize,
}

/// One parsed transcript file and whether its summaries are current, for the
/// view's progress, per project, and the files it names as failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputStatus {
    pub path: String,
    pub project: String,
    /// Summarised with this rule from the file's present size and time.
    pub current: bool,
    /// Why a current file could not be summarised.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PassReport {
    pub files: usize,
    pub outputs: usize,
    /// Files that could not be read. Each is stored with its error, so it is
    /// not retried until it changes.
    pub failed: usize,
    pub stopped: bool,
}

impl Index {
    /// Parsed files whose stored summaries are missing, were made from another
    /// size or modification time, or by another rule version.
    pub fn stale_outputs(&self) -> Result<Vec<OutputFile>> {
        let mut q = self.conn.prepare(
            "SELECT f.path, f.session_id, f.size, f.mtime_ms
             FROM files f LEFT JOIN output_files o ON o.path = f.path
             WHERE f.unparsed = 0 AND (o.path IS NULL OR o.size != f.size
                OR o.mtime_ms != f.mtime_ms OR o.rule_version != ?1)
             ORDER BY f.session_id, f.path",
        )?;
        let rows = q.query_map([SUMMARY_VERSION], |r| {
            Ok(OutputFile {
                path: r.get(0)?,
                session_id: r.get(1)?,
                size: r.get::<_, i64>(2)? as u64,
                mtime_ms: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Removes the summaries of files that are no longer indexed.
    pub fn prune_outputs(&mut self) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM output_files WHERE path NOT IN (SELECT path FROM files)",
            [],
        )?)
    }

    /// Replaces one file's summaries, in one transaction. `Err` stores why the
    /// file could not be summarised instead.
    pub fn write_outputs(
        &mut self,
        file: &OutputFile,
        agent: (&Option<String>, &str),
        outputs: std::result::Result<&[OutputSummary], String>,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM output_files WHERE path = ?1", [&file.path])?;
        let error = outputs.as_ref().err();
        tx.execute(
            "INSERT INTO output_files
               (path, session_id, agent_id, agent_type, size, mtime_ms, rule_version, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                file.path,
                file.session_id,
                agent.0,
                agent.1,
                file.size as i64,
                file.mtime_ms,
                SUMMARY_VERSION,
                error
            ],
        )?;
        for o in outputs.as_deref().unwrap_or_default() {
            tx.execute(
                "INSERT INTO tool_outputs
                   (path, tool, tool_use_id, step, ts, line, chars, new_values, referenced,
                    outcome, last_step)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    file.path,
                    o.tool,
                    o.tool_use_id,
                    o.step as i64,
                    o.ts,
                    o.line,
                    o.chars as i64,
                    o.new_values,
                    o.referenced,
                    o.outcome.name(),
                    o.outcome.last().map(|s| s as i64)
                ],
            )?;
            let id = tx.last_insert_rowid();
            for f in &o.fields {
                tx.execute(
                    "INSERT INTO output_fields (output_id, field, new_values, referenced, keys)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, f.field, f.new_values, f.referenced, f.keys.0],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn output_progress(&self) -> Result<OutputProgress> {
        let count = |sql: &str| -> Result<usize> {
            let n: i64 = self.conn.query_row(sql, [SUMMARY_VERSION], |r| r.get(0))?;
            Ok(n as usize)
        };
        let current = "FROM files f JOIN output_files o ON o.path = f.path
             WHERE f.unparsed = 0 AND o.size = f.size AND o.mtime_ms = f.mtime_ms
               AND o.rule_version = ?1";
        Ok(OutputProgress {
            total: count("SELECT COUNT(*) FROM files WHERE unparsed = 0 AND ?1 IS NOT NULL")?,
            done: count(&format!("SELECT COUNT(*) {current}"))?,
            failed: count(&format!(
                "SELECT COUNT(*) {current} AND o.error IS NOT NULL"
            ))?,
        })
    }

    /// Every parsed file, by path.
    pub fn output_status(&self) -> Result<Vec<OutputStatus>> {
        let mut q = self.conn.prepare(
            "SELECT f.path, f.project,
                    o.path IS NOT NULL AND o.size = f.size AND o.mtime_ms = f.mtime_ms
                      AND o.rule_version = ?1,
                    o.error
             FROM files f LEFT JOIN output_files o ON o.path = f.path
             WHERE f.unparsed = 0
             ORDER BY f.path",
        )?;
        let rows = q.query_map([SUMMARY_VERSION], |r| {
            let current: bool = r.get(2)?;
            let error: Option<String> = r.get(3)?;
            Ok(OutputStatus {
                path: r.get(0)?,
                project: r.get(1)?,
                current,
                error: error.filter(|_| current),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every current summary, by file and then by arrival. A stored outcome
    /// this version does not know is an error, not a guess.
    pub fn tool_outputs(&self) -> Result<Vec<StoredOutput>> {
        let mut fields: BTreeMap<i64, Vec<FieldCount>> = BTreeMap::new();
        {
            let mut q = self.conn.prepare(
                "SELECT output_id, field, new_values, referenced, keys FROM output_fields
                 ORDER BY output_id, field",
            )?;
            let rows = q.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    FieldCount {
                        field: r.get(1)?,
                        new_values: r.get(2)?,
                        referenced: r.get(3)?,
                        keys: KeyKinds(r.get(4)?),
                    },
                ))
            })?;
            for row in rows {
                let (id, f) = row?;
                fields.entry(id).or_default().push(f);
            }
        }
        let mut q = self.conn.prepare(
            "SELECT t.id, o.path, f.project, o.session_id, o.agent_id, o.agent_type,
                    t.tool, t.tool_use_id, t.step, t.ts, t.line, t.chars, t.new_values,
                    t.referenced, t.outcome, t.last_step
             FROM tool_outputs t
             JOIN output_files o ON o.path = t.path
             JOIN files f ON f.path = o.path
             WHERE o.size = f.size AND o.mtime_ms = f.mtime_ms AND o.rule_version = ?1
             ORDER BY o.path, t.step, t.id",
        )?;
        let rows = q.query_map([SUMMARY_VERSION], |r| {
            let outcome: String = r.get(14)?;
            let last: Option<i64> = r.get(15)?;
            Ok((
                r.get::<_, i64>(0)?,
                outcome,
                last,
                StoredOutput {
                    path: r.get(1)?,
                    project: r.get(2)?,
                    session_id: r.get(3)?,
                    agent_id: r.get(4)?,
                    agent_type: r.get(5)?,
                    summary: OutputSummary {
                        tool: r.get(6)?,
                        tool_use_id: r.get(7)?,
                        step: r.get::<_, i64>(8)? as usize,
                        ts: r.get(9)?,
                        line: r.get(10)?,
                        chars: r.get::<_, i64>(11)? as u64,
                        new_values: r.get(12)?,
                        referenced: r.get(13)?,
                        outcome: OutputOutcome::NothingNew,
                        fields: Vec::new(),
                    },
                },
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, last, mut stored) = row?;
            stored.summary.outcome = OutputOutcome::parse(&name, last.map(|s| s as usize))
                .ok_or_else(|| {
                    IndexError::Sql(rusqlite::Error::InvalidColumnType(
                        14,
                        format!("outcome {name}"),
                        rusqlite::types::Type::Text,
                    ))
                })?;
            stored.summary.fields = fields.remove(&id).unwrap_or_default();
            out.push(stored);
        }
        Ok(out)
    }

    /// The error stored for a file that could not be summarised.
    pub fn output_error(&self, path: &str) -> Result<Option<String>> {
        let e: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT error FROM output_files WHERE path = ?1",
                [path],
                |r| r.get(0),
            )
            .optional()?;
        Ok(e.flatten())
    }
}

/// Summarises every stale file, one session at a time. The lock is held only
/// to read a session and to write one file, so the app stays usable. After
/// each file the pass rests `rest` times as long as the file took, so with 1.0
/// it uses at most half of one core. Setting `stop` ends it after the file
/// being written.
pub fn summarise_outputs(index: &Mutex<Index>, stop: &AtomicBool, rest: f32) -> Result<PassReport> {
    let lock = || {
        index
            .lock()
            .map_err(|e| IndexError::Io(std::io::Error::other(e.to_string())))
    };
    let stale = {
        let mut idx = lock()?;
        idx.prune_outputs()?;
        idx.stale_outputs()?
    };
    let mut by_session: BTreeMap<&str, Vec<&OutputFile>> = BTreeMap::new();
    for f in &stale {
        by_session.entry(&f.session_id).or_default().push(f);
    }
    let mut report = PassReport::default();
    for (id, files) in by_session {
        if stop.load(Ordering::Relaxed) {
            report.stopped = true;
            break;
        }
        let mut start = Instant::now();
        // One session id can be in several projects, so look in each.
        let sessions = lock()?.load(Some(id))?;
        for file in files {
            if stop.load(Ordering::Relaxed) {
                report.stopped = true;
                return Ok(report);
            }
            let agent = sessions.iter().find_map(|s| {
                let at = s
                    .agents
                    .iter()
                    .position(|a| *a.transcript.file == *file.path)?;
                Some((s, at))
            });
            let (owner, result) = match agent {
                Some((s, at)) => {
                    let a = &s.agents[at];
                    let r = summarise(s, at).map_err(|e| e.to_string());
                    ((a.agent_id.clone(), a.agent_type.clone()), r)
                }
                None => ((None, String::new()), Err("not in its session".to_string())),
            };
            report.files += 1;
            match &result {
                Ok(o) => report.outputs += o.len(),
                Err(_) => report.failed += 1,
            }
            let outputs = result.as_deref().map_err(|e| e.clone());
            lock()?.write_outputs(file, (&owner.0, &owner.1), outputs)?;
            std::thread::sleep(start.elapsed().mul_f32(rest));
            start = Instant::now();
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let target = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy_dir(&e.path(), &target);
            } else {
                std::fs::copy(e.path(), target).unwrap();
            }
        }
    }

    /// A copy of the lifetime fixtures, so a test can change a file.
    fn fixtures(name: &str) -> PathBuf {
        let from =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/lifetime/projects");
        let to = std::env::temp_dir().join(format!("mm-outputs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to);
        copy_dir(&from, &to);
        to
    }

    fn indexed(root: &Path) -> Mutex<Index> {
        let mut index = Index::open_in_memory().unwrap();
        index.update(root, &Default::default(), &|_| {}).unwrap();
        Mutex::new(index)
    }

    fn pass(index: &Mutex<Index>) -> PassReport {
        summarise_outputs(index, &AtomicBool::new(false), 0.0).unwrap()
    }

    #[test]
    fn the_pass_stores_what_the_lifetime_says() {
        let root = fixtures("stores");
        let index = indexed(&root);
        let first = pass(&index);
        let idx = index.lock().unwrap();
        let progress = idx.output_progress().unwrap();
        assert_eq!(progress.done, progress.total);
        assert_eq!(first.files, progress.total);
        assert_eq!(first.failed, 0);
        let stored = idx.tool_outputs().unwrap();
        assert_eq!(stored.len(), first.outputs);
        let s = idx.session("l-handoff").unwrap().unwrap();
        let child = s.agents[1].transcript.file.to_string();
        let mine: Vec<_> = stored.iter().filter(|o| o.path == child).collect();
        let fresh = summarise(&s, 1).unwrap();
        assert_eq!(
            mine.iter().map(|o| &o.summary).collect::<Vec<_>>(),
            fresh.iter().collect::<Vec<_>>()
        );
        assert_eq!(mine[0].agent_type, s.agents[1].agent_type);
        assert_eq!(mine[0].agent_id, s.agents[1].agent_id);
        drop(idx);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_changed_files_are_redone() {
        let root = fixtures("changed");
        let index = indexed(&root);
        pass(&index);
        assert_eq!(pass(&index).files, 0);
        let file = root.join("-work-beta").join("l-refs.jsonl");
        let mut text = std::fs::read_to_string(&file).unwrap();
        text.push('\n');
        std::fs::write(&file, text).unwrap();
        index
            .lock()
            .unwrap()
            .update(&root, &Default::default(), &|_| {})
            .unwrap();
        let rows = |index: &Mutex<Index>| -> (i64, i64) {
            let idx = index.lock().unwrap();
            let n = |t: &str| {
                idx.conn
                    .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                    .unwrap()
            };
            (n("tool_outputs"), n("output_fields"))
        };
        let before = rows(&index);
        let progress = index.lock().unwrap().output_progress().unwrap();
        assert_eq!(progress.done + 1, progress.total);
        assert_eq!(pass(&index).files, 1);
        assert_eq!(rows(&index), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_rule_version_redoes_every_file() {
        let root = fixtures("rule");
        let index = indexed(&root);
        pass(&index);
        let idx = index.lock().unwrap();
        idx.conn
            .execute(
                "UPDATE output_files SET rule_version = rule_version - 1",
                [],
            )
            .unwrap();
        let progress = idx.output_progress().unwrap();
        assert_eq!(progress.done, 0);
        assert!(idx.tool_outputs().unwrap().is_empty());
        drop(idx);
        assert_eq!(pass(&index).files, progress.total);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_removed_file_loses_its_summaries() {
        let root = fixtures("removed");
        let index = indexed(&root);
        pass(&index);
        std::fs::remove_file(root.join("-work-beta").join("l-refs.jsonl")).unwrap();
        index
            .lock()
            .unwrap()
            .update(&root, &Default::default(), &|_| {})
            .unwrap();
        pass(&index);
        let idx = index.lock().unwrap();
        for table in ["output_files", "tool_outputs"] {
            let sql = format!("SELECT COUNT(*) FROM {table} WHERE path LIKE '%l-refs.jsonl'");
            let left: i64 = idx.conn.query_row(&sql, [], |r| r.get(0)).unwrap();
            assert_eq!(left, 0, "{table}");
        }
        let orphans: i64 = idx
            .conn
            .query_row(
                "SELECT COUNT(*) FROM output_fields WHERE output_id NOT IN (SELECT id FROM tool_outputs)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(orphans, 0);
        drop(idx);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_stored_with_its_error() {
        let root = fixtures("unreadable");
        let index = indexed(&root);
        std::fs::remove_file(root.join("-work-beta").join("l-refs.jsonl")).unwrap();
        let report = pass(&index);
        assert_eq!(report.failed, 1);
        let idx = index.lock().unwrap();
        let path = root.join("-work-beta").join("l-refs.jsonl");
        let stored = idx.output_error(&path.to_string_lossy()).unwrap();
        assert!(stored.is_some());
        let progress = idx.output_progress().unwrap();
        assert_eq!((progress.done, progress.failed), (progress.total, 1));
        // It is not retried while the index still has the same file.
        drop(idx);
        assert_eq!(pass(&index).files, 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn field_kinds_are_stored() {
        let root = fixtures("kinds");
        let index = indexed(&root);
        pass(&index);
        let stored = index.lock().unwrap().tool_outputs().unwrap();
        let report = stored
            .iter()
            .find(|o| o.summary.tool == "mcp__ci__report")
            .unwrap();
        let f = (report.summary.fields.iter())
            .find(|f| f.field == "by_file.*")
            .unwrap();
        assert!(f.keys.has(crate::references::KeyKinds::PATHS));
        let plain = (report.summary.fields.iter())
            .find(|f| f.field == "files[].label")
            .unwrap();
        assert_eq!(plain.keys, Default::default());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A database from before the `keys` column: the output tables are made
    /// again, empty, and nothing fails on the missing column.
    #[test]
    fn an_old_output_table_is_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("index.sqlite3");
        {
            let idx = Index::open(&db).unwrap();
            idx.conn
                .execute_batch(
                    "DROP TABLE output_fields;
                     CREATE TABLE output_fields (
                        output_id INTEGER NOT NULL REFERENCES tool_outputs(id) ON DELETE CASCADE,
                        field TEXT NOT NULL, new_values INTEGER NOT NULL,
                        referenced INTEGER NOT NULL, PRIMARY KEY (output_id, field));
                     INSERT INTO output_files VALUES ('x', 's', NULL, 't', 1, 1, 1, NULL);",
                )
                .unwrap();
        }
        let idx = Index::open(&db).unwrap();
        let has_keys: i64 = idx
            .conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('output_fields') WHERE name = 'keys'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(has_keys, 1);
        let left: i64 = (idx.conn)
            .query_row("SELECT COUNT(*) FROM output_files", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
        assert_eq!(idx.output_progress().unwrap().done, 0);
        assert!(idx.tool_outputs().unwrap().is_empty());
    }

    #[test]
    fn status_names_each_file() {
        let root = fixtures("status");
        let index = indexed(&root);
        let refs = root.join("-work-beta").join("l-refs.jsonl");
        let saved = std::fs::read(&refs).unwrap();
        std::fs::remove_file(&refs).unwrap();
        pass(&index);
        let idx = index.lock().unwrap();
        let status = idx.output_status().unwrap();
        assert_eq!(status.len(), idx.output_progress().unwrap().total);
        assert!(status.windows(2).all(|w| w[0].path < w[1].path));
        assert!(
            status
                .iter()
                .all(|s| s.current && s.project == "-work-beta")
        );
        let bad: Vec<_> = status.iter().filter(|s| s.error.is_some()).collect();
        assert_eq!(bad.len(), 1);
        assert_eq!(bad[0].path, refs.to_string_lossy());
        drop(idx);
        // Back with another size: no longer current.
        let mut text = saved;
        text.push(b'\n');
        std::fs::write(&refs, text).unwrap();
        let mut idx = index.lock().unwrap();
        idx.update(&root, &Default::default(), &|_| {}).unwrap();
        let status = idx.output_status().unwrap();
        let now = status
            .iter()
            .find(|s| s.path == refs.to_string_lossy())
            .unwrap();
        assert!(!now.current);
        drop(idx);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stop_ends_the_pass() {
        let root = fixtures("stop");
        let index = indexed(&root);
        let report = summarise_outputs(&index, &AtomicBool::new(true), 0.0).unwrap();
        assert!(report.stopped);
        assert_eq!(report.files, 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sessions_do_not_read_the_summaries() {
        let root = fixtures("sessions");
        let index = indexed(&root);
        let before = index.lock().unwrap().sessions().unwrap();
        pass(&index);
        let idx = index.lock().unwrap();
        idx.conn
            .execute_batch(
                "DROP TABLE output_fields; DROP TABLE tool_outputs; DROP TABLE output_files;",
            )
            .unwrap();
        assert_eq!(idx.sessions().unwrap(), before);
        drop(idx);
        std::fs::remove_dir_all(root).unwrap();
    }
}
