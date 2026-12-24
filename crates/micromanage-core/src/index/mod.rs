//! The SQLite index in the OS cache dir.
//!
//! Each transcript file's parse outcome is stored once and reused while the
//! file's size and modification time stay the same. Each file is written in its
//! own transaction, so Stop or a crash keeps the files already done (D-8).
//! Sign-off state lives here too and survives a schema rebuild.

mod events;
mod outputs;
mod schema;

pub use outputs::{
    OutputFile, OutputProgress, OutputStatus, PassReport, StoredOutput, summarise_outputs,
};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;
use rusqlite::{Connection, params};

use crate::discovery::{Project, SessionFiles, SubagentFiles, discover, split_worktree_slug};
use crate::parse::{ParseOutcome, parse_many};
use crate::run::{Session, assemble};
use crate::time::Ts;

/// How many changed files are parsed in parallel before they are written.
const CHUNK: usize = 32;

#[derive(Debug)]
pub enum IndexError {
    Sql(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
}

impl std::fmt::Display for IndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IndexError::Sql(e) => write!(f, "index database: {e}"),
            IndexError::Io(e) => write!(f, "reading transcripts: {e}"),
            IndexError::Json(e) => write!(f, "stored transcript: {e}"),
        }
    }
}

impl std::error::Error for IndexError {}

impl From<rusqlite::Error> for IndexError {
    fn from(e: rusqlite::Error) -> Self {
        IndexError::Sql(e)
    }
}
impl From<std::io::Error> for IndexError {
    fn from(e: std::io::Error) -> Self {
        IndexError::Io(e)
    }
}
impl From<serde_json::Error> for IndexError {
    fn from(e: serde_json::Error) -> Self {
        IndexError::Json(e)
    }
}

pub type Result<T> = std::result::Result<T, IndexError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UpdateReport {
    pub parsed: usize,
    pub reused: usize,
    pub removed: usize,
    pub stopped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub files: usize,
    pub sessions: usize,
    pub unparsed_sessions: usize,
}

/// `<cache_dir>/micromanage/index.sqlite3`. The app passes the OS cache dir.
pub fn default_index_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("micromanage").join("index.sqlite3")
}

pub struct Index {
    pub(crate) conn: Connection,
}

impl Index {
    /// Opens or creates the index file, creating its directory.
    pub fn open(path: &Path) -> Result<Index> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Index> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Index> {
        schema::migrate(&conn)?;
        Ok(Index { conn })
    }

    /// Brings the index up to date with `projects_dir`. Changed and new files
    /// are parsed; others are reused; files that are gone are removed. Setting
    /// `stop` ends the update after the file being written.
    pub fn update(
        &mut self,
        projects_dir: &Path,
        stop: &AtomicBool,
        progress: &dyn Fn(Progress),
    ) -> Result<UpdateReport> {
        let found = list_files(&discover(projects_dir)?);
        let stored: HashMap<String, (u64, i64)> = {
            let mut q = self
                .conn
                .prepare("SELECT path, size, mtime_ms FROM files")?;
            q.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (r.get::<_, i64>(1)? as u64, r.get(2)?),
                ))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        let mut report = UpdateReport::default();

        let found_paths: HashSet<&str> = found.iter().map(|f| f.path.as_str()).collect();
        let gone: Vec<&String> = stored
            .keys()
            .filter(|p| !found_paths.contains(p.as_str()))
            .collect();
        if !gone.is_empty() {
            let tx = self.conn.transaction()?;
            for p in &gone {
                tx.execute("DELETE FROM files WHERE path = ?1", [p])?;
                tx.execute("DELETE FROM messages WHERE path = ?1", [p])?;
                tx.execute("DELETE FROM events WHERE path = ?1", [p])?;
            }
            tx.commit()?;
            report.removed = gone.len();
        }

        let mut changed: Vec<&FileRow> = found
            .iter()
            .filter(|f| stored.get(&f.path) != Some(&(f.size, f.mtime_ms)))
            .collect();
        changed.sort_by(|a, b| a.path.cmp(&b.path));
        report.reused = found.len() - changed.len();
        let total = found.len();
        let mut done = report.reused;

        'chunks: for chunk in changed.chunks(CHUNK) {
            let paths: Vec<PathBuf> = chunk.iter().map(|f| PathBuf::from(&f.path)).collect();
            let outcomes = parse_many(&paths);
            for (row, (_, outcome)) in chunk.iter().zip(outcomes) {
                if stop.load(Ordering::SeqCst) {
                    report.stopped = true;
                    break 'chunks;
                }
                let outcome = outcome.unwrap_or_else(|e| {
                    ParseOutcome::Unparsed(crate::parse::Unparsed {
                        file: row.path.as_str().into(),
                        line: 0,
                        version: None,
                        reason: format!("could not read file: {e}"),
                    })
                });
                self.write_file(row, &outcome)?;
                report.parsed += 1;
                done += 1;
                progress(Progress { done, total });
            }
        }
        if !report.stopped && changed.is_empty() {
            progress(Progress { done: total, total });
        }
        if report.parsed > 0 || report.removed > 0 {
            self.rebuild_copies()?;
        }
        Ok(report)
    }

    /// Writes one file and its message ids in one transaction.
    fn write_file(&mut self, row: &FileRow, outcome: &ParseOutcome) -> Result<()> {
        let json = serde_json::to_string(outcome)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO files
               (path, project, session_id, agent_id, meta_path, size, mtime_ms, unparsed, outcome)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                row.path,
                row.project,
                row.session_id,
                row.agent_id,
                row.meta_path,
                row.size as i64,
                row.mtime_ms,
                matches!(outcome, ParseOutcome::Unparsed(_)),
                json
            ],
        )?;
        tx.execute("DELETE FROM messages WHERE path = ?1", [&row.path])?;
        tx.execute("DELETE FROM events WHERE path = ?1", [&row.path])?;
        if let ParseOutcome::Parsed(t) = outcome {
            events::write(&tx, row, t)?;
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO messages (message_id, path, first_ts, file_end)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            let file_end = t.span().map_or(0, |s| s.1);
            for r in t.responses() {
                ins.execute(params![r.message_id, row.path, r.lines[0].ts, file_end])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Every indexed session, assembled, sorted by session id.
    pub fn sessions(&self) -> Result<Vec<Session>> {
        self.load(None)
    }

    /// One session, assembled, or `None` when it is not indexed. A session id
    /// found in two projects gives the first by project slug.
    pub fn session(&self, session_id: &str) -> Result<Option<Session>> {
        Ok(self.load(Some(session_id))?.into_iter().next())
    }

    fn load(&self, only: Option<&str>) -> Result<Vec<Session>> {
        let mut rows: Vec<(FileRow, String)> = {
            let mut q = self.conn.prepare(
                "SELECT path, project, session_id, agent_id, meta_path, size, mtime_ms, outcome
                 FROM files WHERE ?1 IS NULL OR session_id = ?1",
            )?;
            q.query_map([only], |r| {
                Ok((
                    FileRow {
                        path: r.get(0)?,
                        project: r.get(1)?,
                        session_id: r.get(2)?,
                        agent_id: r.get(3)?,
                        meta_path: r.get(4)?,
                        size: r.get::<_, i64>(5)? as u64,
                        mtime_ms: r.get(6)?,
                    },
                    r.get(7)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        // Groups are ordered by project and session below. Sort only the
        // handles here so SQLite never spills large outcome JSON to a sorter.
        rows.sort_unstable_by(|a, b| a.0.path.cmp(&b.0.path));
        let finished: HashSet<String> = {
            let mut q = self.conn.prepare("SELECT session_id FROM signoff")?;
            q.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        let owners = self.message_owners()?;

        let outcomes: Vec<ParseOutcome> = rows
            .par_iter()
            .map(|(_, json)| serde_json::from_str::<ParseOutcome>(json))
            .collect::<std::result::Result<_, _>>()?;
        let mut parsed = HashMap::new();
        // (project, session) -> (top-level row, subagent rows)
        type Group = (Option<FileRow>, Vec<FileRow>);
        let mut groups: BTreeMap<(String, String), Group> = BTreeMap::new();
        for ((row, _), outcome) in rows.into_iter().zip(outcomes) {
            parsed.insert(PathBuf::from(&row.path), outcome);
            let g = groups
                .entry((row.project.clone(), row.session_id.clone()))
                .or_default();
            if row.agent_id.is_some() {
                g.1.push(row);
            } else {
                g.0 = Some(row);
            }
        }

        let mut sessions = Vec::new();
        for ((slug, session_id), (top, subs)) in groups {
            let Some(top) = top else { continue };
            let (parent, branch) = split_worktree_slug(&slug);
            let files = SessionFiles {
                session_id,
                transcript: PathBuf::from(&top.path),
                size: top.size,
                mtime_ms: top.mtime_ms,
                subagents: subs
                    .into_iter()
                    .map(|r| SubagentFiles {
                        agent_id: r.agent_id.clone().unwrap_or_default(),
                        transcript: PathBuf::from(&r.path),
                        meta: r.meta_path.map(PathBuf::from),
                        size: r.size,
                        mtime_ms: r.mtime_ms,
                    })
                    .collect(),
            };
            let project = Project {
                slug: slug.clone(),
                parent_slug: parent.to_string(),
                worktree_branch: branch.map(str::to_string),
                sessions: Vec::new(),
            };
            let mut s = assemble(&files, &project, &mut parsed, &finished);
            for a in &mut s.agents {
                let file = a.transcript.file.clone();
                let foreign: Vec<String> = a
                    .transcript
                    .responses()
                    .filter(|r| owners.get(&r.message_id).is_some_and(|o| *o != file))
                    .map(|r| r.message_id.clone())
                    .collect();
                a.copies.extend(foreign);
            }
            sessions.push(s);
        }
        sessions.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        Ok(sessions)
    }

    /// Lists every (message, file) pair that another file owns. Search leaves
    /// these copies out.
    fn rebuild_copies(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM copies", [])?;
        tx.execute(
            "INSERT INTO copies (message_id, path)
             SELECT message_id, path FROM messages m
             WHERE EXISTS (
               SELECT 1 FROM messages o WHERE o.message_id = m.message_id
                 AND (o.first_ts, o.file_end, o.path) < (m.first_ts, m.file_end, m.path))",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// message id -> the file that owns it: the earliest line, then the file that
    /// ends first, then the smaller path. Same rule as within a session.
    fn message_owners(&self) -> Result<HashMap<String, Arc<str>>> {
        let mut q = self.conn.prepare(
            "SELECT message_id, path FROM messages m
             WHERE NOT EXISTS (
               SELECT 1 FROM messages o WHERE o.message_id = m.message_id
                 AND (o.first_ts, o.file_end, o.path) < (m.first_ts, m.file_end, m.path))",
        )?;
        let out = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Arc::<str>::from(r.get::<_, String>(1)?),
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(out)
    }

    /// Top-level sessions the user has not signed off, sorted by id.
    pub fn awaiting_signoff(&self) -> Result<Vec<String>> {
        let mut q = self.conn.prepare(
            "SELECT DISTINCT session_id FROM files WHERE agent_id IS NULL
               AND session_id NOT IN (SELECT session_id FROM signoff) ORDER BY session_id",
        )?;
        let out = q
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(out)
    }

    /// Records the user's sign-off. Only the user decides a session is finished.
    pub fn mark_finished(&mut self, ids: &[String], at: Ts) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(
                "INSERT OR REPLACE INTO signoff (session_id, finished_at) VALUES (?1, ?2)",
                params![id, at],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn unmark_finished(&mut self, ids: &[String]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute("DELETE FROM signoff WHERE session_id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn counts(&self) -> Result<Counts> {
        let n = |sql: &str| -> Result<usize> {
            Ok(self.conn.query_row(sql, [], |r| r.get::<_, i64>(0))? as usize)
        };
        Ok(Counts {
            files: n("SELECT COUNT(*) FROM files")?,
            sessions: n("SELECT COUNT(DISTINCT session_id) FROM files WHERE agent_id IS NULL")?,
            unparsed_sessions: n(
                "SELECT COUNT(DISTINCT session_id) FROM files WHERE unparsed = 1",
            )?,
        })
    }
}

/// One transcript file as discovered.
#[derive(Debug, Clone)]
pub(crate) struct FileRow {
    pub(crate) path: String,
    pub(crate) project: String,
    pub(crate) session_id: String,
    pub(crate) agent_id: Option<String>,
    pub(crate) meta_path: Option<String>,
    pub(crate) size: u64,
    pub(crate) mtime_ms: i64,
}

fn list_files(projects: &[Project]) -> Vec<FileRow> {
    let mut out = Vec::new();
    for p in projects {
        for s in &p.sessions {
            out.push(FileRow {
                path: s.transcript.to_string_lossy().into_owned(),
                project: p.slug.clone(),
                session_id: s.session_id.clone(),
                agent_id: None,
                meta_path: None,
                size: s.size,
                mtime_ms: s.mtime_ms,
            });
            for a in &s.subagents {
                out.push(FileRow {
                    path: a.transcript.to_string_lossy().into_owned(),
                    project: p.slug.clone(),
                    session_id: s.session_id.clone(),
                    agent_id: Some(a.agent_id.clone()),
                    meta_path: a.meta.as_ref().map(|m| m.to_string_lossy().into_owned()),
                    size: a.size,
                    mtime_ms: a.mtime_ms,
                });
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/projects")
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let p = e.unwrap().path();
            let dst = to.join(p.file_name().unwrap());
            if p.is_dir() {
                copy_dir(&p, &dst);
            } else {
                std::fs::copy(&p, &dst).unwrap();
            }
        }
    }

    /// A copy of the fixture projects in a temp dir, so tests can change files.
    pub(crate) fn temp_projects() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        copy_dir(&fixtures(), &dir.path().join("projects"));
        dir
    }

    fn update(index: &mut Index, projects: &Path) -> UpdateReport {
        index
            .update(projects, &AtomicBool::new(false), &|_| {})
            .unwrap()
    }

    pub(crate) fn indexed_fixtures() -> Index {
        let mut index = Index::open_in_memory().unwrap();
        update(&mut index, &fixtures());
        index
    }

    #[test]
    fn first_update_parses_all() {
        let mut index = Index::open_in_memory().unwrap();
        let r = update(&mut index, &fixtures());
        assert_eq!(
            r,
            UpdateReport {
                parsed: 22,
                reused: 0,
                removed: 0,
                stopped: false
            }
        );
        let c = index.counts().unwrap();
        assert_eq!(
            c,
            Counts {
                files: 22,
                sessions: 11,
                unparsed_sessions: 2
            }
        );
    }

    #[test]
    fn second_update_reuses_all() {
        let mut index = indexed_fixtures();
        let r = update(&mut index, &fixtures());
        assert_eq!(
            r,
            UpdateReport {
                parsed: 0,
                reused: 22,
                removed: 0,
                stopped: false
            }
        );
    }

    #[test]
    fn warm_reload_keeps_handbacks_and_v3_reparses_every_file() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("index.sqlite3");
        let mut index = Index::open(&db).unwrap();
        let files = update(&mut index, &fixtures()).parsed;
        drop(index);

        let mut index = Index::open(&db).unwrap();
        assert_eq!(update(&mut index, &fixtures()).reused, files);
        let session = index.session("s-background").unwrap().unwrap();
        let handback = session
            .agents
            .iter()
            .flat_map(|a| &a.handbacks)
            .next()
            .unwrap();
        assert_eq!(handback.handback_chars, Some(15));
        index
            .conn
            .execute("UPDATE meta SET value = 3 WHERE key = 'schema_version'", [])
            .unwrap();
        drop(index);

        let mut index = Index::open(&db).unwrap();
        assert_eq!(index.counts().unwrap().files, 0);
        assert_eq!(update(&mut index, &fixtures()).parsed, files);
    }

    #[test]
    fn touching_a_file_reparses_only_it() {
        let dir = temp_projects();
        let projects = dir.path().join("projects");
        let mut index = Index::open_in_memory().unwrap();
        update(&mut index, &projects);
        let solo = projects.join("-work-alpha/s-solo.jsonl");
        let mut text = std::fs::read_to_string(&solo).unwrap();
        text.push_str("{\"type\":\"last-prompt\",\"sessionId\":\"s-solo\"}\n");
        std::fs::write(&solo, text).unwrap();
        let r = update(&mut index, &projects);
        assert_eq!((r.parsed, r.reused), (1, 21));
    }

    #[test]
    fn stop_keeps_finished_files() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("i.sqlite3");
        let stop = AtomicBool::new(false);
        {
            let mut index = Index::open(&db).unwrap();
            let r = index
                .update(&fixtures(), &stop, &|p| {
                    if p.done == 3 {
                        stop.store(true, Ordering::SeqCst);
                    }
                })
                .unwrap();
            assert!(r.stopped);
            assert_eq!(r.parsed, 3);
        }
        let mut index = Index::open(&db).unwrap();
        let r = update(&mut index, &fixtures());
        assert_eq!((r.parsed, r.reused, r.stopped), (19, 3, false));
    }

    #[test]
    fn progress_reaches_total() {
        let mut index = Index::open_in_memory().unwrap();
        let last = std::cell::Cell::new(Progress { done: 0, total: 0 });
        index
            .update(&fixtures(), &AtomicBool::new(false), &|p| last.set(p))
            .unwrap();
        assert_eq!(
            last.get(),
            Progress {
                done: 22,
                total: 22
            }
        );
    }

    #[test]
    fn signoff_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let db = default_index_path(dir.path());
        {
            let mut index = Index::open(&db).unwrap();
            update(&mut index, &fixtures());
            assert_eq!(index.awaiting_signoff().unwrap().len(), 11);
            index
                .mark_finished(&["s-orchestrator".to_string()], 1_000)
                .unwrap();
        }
        let mut index = Index::open(&db).unwrap();
        let waiting = index.awaiting_signoff().unwrap();
        assert_eq!(waiting.len(), 10);
        assert!(!waiting.contains(&"s-orchestrator".to_string()));
        let s = index.sessions().unwrap();
        let orch = s.iter().find(|s| s.session_id == "s-orchestrator").unwrap();
        assert_eq!(orch.status, crate::run::SessionStatus::Finished);
        index
            .unmark_finished(&["s-orchestrator".to_string()])
            .unwrap();
        assert_eq!(index.awaiting_signoff().unwrap().len(), 11);
    }

    #[test]
    fn deleted_file_is_removed() {
        let dir = temp_projects();
        let projects = dir.path().join("projects");
        let mut index = Index::open_in_memory().unwrap();
        update(&mut index, &projects);
        std::fs::remove_file(projects.join("-work-alpha/s-solo.jsonl")).unwrap();
        let r = update(&mut index, &projects);
        assert_eq!(r.removed, 1);
        assert_eq!(index.sessions().unwrap().len(), 10);
    }

    #[test]
    fn sessions_are_assembled_and_sorted() {
        let index = indexed_fixtures();
        let s = index.sessions().unwrap();
        let ids: Vec<_> = s.iter().map(|s| s.session_id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
        let orch = s.iter().find(|s| s.session_id == "s-orchestrator").unwrap();
        assert_eq!(orch.agents.len(), 3);
        let wt = s.iter().find(|s| s.session_id == "s-worktree").unwrap();
        assert_eq!(wt.project, "-work-alpha");
    }

    #[test]
    fn message_copied_across_sessions_counts_once() {
        let index = indexed_fixtures();
        let s = index.sessions().unwrap();
        let resumed = s.iter().find(|s| s.session_id == "s-resumed").unwrap();
        let solo = s.iter().find(|s| s.session_id == "s-solo").unwrap();
        assert_eq!(resumed.agents[0].copies.len(), 2);
        assert!(solo.agents[0].copies.is_empty());
    }

    #[test]
    fn unparsed_count() {
        let index = indexed_fixtures();
        let unparsed: Vec<_> = index
            .sessions()
            .unwrap()
            .into_iter()
            .filter(|s| s.is_unparsed())
            .map(|s| s.session_id)
            .collect();
        assert_eq!(unparsed, ["s-truncated", "s-unknown-format"]);
    }
}
