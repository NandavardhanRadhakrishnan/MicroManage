//! Finds transcript files: `<config>/projects/<slug>/<session>.jsonl` and
//! `<session>/subagents/agent-<id>.jsonl` with its `.meta.json`.
//!
//! Core never reads the environment. The app passes `CLAUDE_CONFIG_DIR` and the
//! home directory in, so tests never touch a real `~/.claude`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The marker Claude Code puts in a worktree project's slug.
const WORKTREE_MARK: &str = "--claude-worktrees-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub slug: String,
    /// The slug of the project a worktree belongs to, or `slug` itself.
    pub parent_slug: String,
    pub worktree_branch: Option<String>,
    pub sessions: Vec<SessionFiles>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFiles {
    pub session_id: String,
    pub transcript: PathBuf,
    pub size: u64,
    pub mtime_ms: i64,
    pub subagents: Vec<SubagentFiles>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentFiles {
    pub agent_id: String,
    pub transcript: PathBuf,
    pub meta: Option<PathBuf>,
    pub size: u64,
    pub mtime_ms: i64,
}

/// `CLAUDE_CONFIG_DIR` if set and not empty, else `<home>/.claude`.
pub fn config_dir(env_value: Option<&OsStr>, home: Option<&Path>) -> Option<PathBuf> {
    match env_value {
        Some(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => home.map(|h| h.join(".claude")),
    }
}

/// Splits `<project>--claude-worktrees-<branch>` on the last marker.
pub fn split_worktree_slug(slug: &str) -> (&str, Option<&str>) {
    match slug.rfind(WORKTREE_MARK) {
        Some(i) => (&slug[..i], Some(&slug[i + WORKTREE_MARK.len()..])),
        None => (slug, None),
    }
}

/// Lists every project under `projects_dir`, sorted by slug, with sessions
/// sorted by id and subagents sorted by agent id.
pub fn discover(projects_dir: &Path) -> std::io::Result<Vec<Project>> {
    let mut projects = Vec::new();
    for dir in sorted_entries(projects_dir)? {
        if !dir.is_dir() {
            continue;
        }
        let Some(slug) = file_name(&dir) else {
            continue;
        };
        let mut sessions = Vec::new();
        for path in sorted_entries(&dir)? {
            let Some(session_id) = jsonl_stem(&path) else {
                continue;
            };
            let (size, mtime_ms) = stat(&path)?;
            let subagents = subagents(&dir.join(session_id).join("subagents"))?;
            sessions.push(SessionFiles {
                session_id: session_id.to_string(),
                transcript: path.clone(),
                size,
                mtime_ms,
                subagents,
            });
        }
        let (parent, branch) = split_worktree_slug(slug);
        projects.push(Project {
            slug: slug.to_string(),
            parent_slug: parent.to_string(),
            worktree_branch: branch.map(str::to_string),
            sessions,
        });
    }
    Ok(projects)
}

fn subagents(dir: &Path) -> std::io::Result<Vec<SubagentFiles>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for path in sorted_entries(dir)? {
        let Some(agent_id) = jsonl_stem(&path).and_then(|s| s.strip_prefix("agent-")) else {
            continue;
        };
        let meta = dir.join(format!("agent-{agent_id}.meta.json"));
        let (size, mtime_ms) = stat(&path)?;
        out.push(SubagentFiles {
            agent_id: agent_id.to_string(),
            transcript: path.clone(),
            meta: meta.is_file().then_some(meta),
            size,
            mtime_ms,
        });
    }
    Ok(out)
}

/// Directory entries sorted by path, so the result never depends on the OS order.
fn sorted_entries(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut v = std::fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    v.sort();
    Ok(v)
}

fn file_name(p: &Path) -> Option<&str> {
    p.file_name().and_then(OsStr::to_str)
}

/// The stem of a `*.jsonl` file, or `None` for anything else.
fn jsonl_stem(p: &Path) -> Option<&str> {
    if !p.is_file() {
        return None;
    }
    file_name(p)?.strip_suffix(".jsonl")
}

/// File size and modification time in ms since the Unix epoch.
pub fn stat(p: &Path) -> std::io::Result<(u64, i64)> {
    let m = std::fs::metadata(p)?;
    let mtime = m
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Ok((m.len(), mtime))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_projects() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/projects")
    }

    #[test]
    fn worktree_slug_splits_on_marker() {
        assert_eq!(
            split_worktree_slug("-work-alpha--claude-worktrees-feature-x"),
            ("-work-alpha", Some("feature-x"))
        );
        assert_eq!(split_worktree_slug("-work-alpha"), ("-work-alpha", None));
    }

    #[test]
    fn worktree_slug_uses_last_marker() {
        assert_eq!(
            split_worktree_slug("-a--claude-worktrees-b--claude-worktrees-c"),
            ("-a--claude-worktrees-b", Some("c"))
        );
    }

    #[test]
    fn config_dir_prefers_env() {
        let home = Path::new("/home/u");
        assert_eq!(
            config_dir(Some(OsStr::new("/cfg")), Some(home)),
            Some(PathBuf::from("/cfg"))
        );
        assert_eq!(
            config_dir(Some(OsStr::new("")), Some(home)),
            Some(home.join(".claude"))
        );
        assert_eq!(config_dir(None, Some(home)), Some(home.join(".claude")));
        assert_eq!(config_dir(None, None), None);
    }

    #[test]
    fn discovers_fixture_projects() {
        let projects = discover(&fixture_projects()).unwrap();
        let slugs: Vec<_> = projects.iter().map(|p| p.slug.as_str()).collect();
        assert_eq!(
            slugs,
            ["-work-alpha", "-work-alpha--claude-worktrees-feature-x"]
        );
        let sessions: usize = projects.iter().map(|p| p.sessions.len()).sum();
        assert_eq!(sessions, 11);

        let wt = &projects[1];
        assert_eq!(wt.parent_slug, "-work-alpha");
        assert_eq!(wt.worktree_branch.as_deref(), Some("feature-x"));
        assert_eq!(projects[0].parent_slug, "-work-alpha");
        assert_eq!(projects[0].worktree_branch, None);

        let orch = projects[0]
            .sessions
            .iter()
            .find(|s| s.session_id == "s-orchestrator")
            .unwrap();
        assert_eq!(orch.subagents.len(), 2);
        assert!(orch.subagents.iter().all(|a| a.meta.is_some()));
        assert!(orch.subagents.iter().all(|a| a.agent_id.starts_with('a')));
        assert!(orch.size > 0 && orch.mtime_ms > 0);
        let ids: Vec<_> = projects[0]
            .sessions
            .iter()
            .map(|s| s.session_id.clone())
            .collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
    }

    #[test]
    fn subagent_without_meta_and_stray_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("-x");
        std::fs::create_dir_all(p.join("s1/subagents")).unwrap();
        std::fs::write(p.join("s1.jsonl"), "{}\n").unwrap();
        std::fs::write(p.join("notes.txt"), "x").unwrap();
        std::fs::write(p.join("s1/subagents/agent-a1.jsonl"), "{}\n").unwrap();
        std::fs::write(p.join("s1/subagents/readme.md"), "x").unwrap();
        let projects = discover(dir.path()).unwrap();
        assert_eq!(projects.len(), 1);
        let s = &projects[0].sessions;
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].subagents.len(), 1);
        assert_eq!(s[0].subagents[0].agent_id, "a1");
        assert_eq!(s[0].subagents[0].meta, None);
    }
}
