//! Matches a run to the git version of its agent definition
//! (`.claude/agents/<type>.md`) and of `CLAUDE.md`.
//!
//! Versions are matched by commit time: the newest commit that touched the file
//! at or before the run started. If the file has uncommitted changes now, runs
//! after its last commit are "unknown version" (D-2). A version is never guessed.
//! Matching and definition diffs use only local git history.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::time::Ts;

/// How versions are matched, so the UI can say so.
pub const MATCHING_NOTE: &str = "commit_time";

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DefVersion {
    Commit {
        hash: String,
        time: Ts,
    },
    Unknown(UnknownReason),
    /// A built-in agent type with no definition file.
    BuiltIn,
}

impl DefVersion {
    /// The commit hash, or `None` when the version is not known.
    pub fn hash(&self) -> Option<&str> {
        match self {
            DefVersion::Commit { hash, .. } => Some(hash),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnknownReason {
    /// The project folder is not in a git repository, or git is not installed.
    NoRepo,
    /// The file has never been committed (or does not exist).
    NotCommitted,
    /// The run started before the file's first commit.
    NoCommitBefore,
    /// The file has uncommitted changes and the run started after its last commit.
    DirtyAfterLastCommit,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileHistory {
    /// False when `dir` is not inside a git repository.
    pub in_repo: bool,
    /// Commits that touched the file, newest first.
    pub commits: Vec<(String, Ts)>,
    /// The file has uncommitted changes (or is untracked) right now.
    pub dirty: bool,
}

/// The history of `rel_path` (relative to `dir`) from the local git repository.
pub fn file_history(dir: &Path, rel_path: &str) -> FileHistory {
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    if !dir.is_dir() {
        return FileHistory::default();
    }
    let log = git(&["log", "--format=%H %ct", "--", rel_path]);
    // Only probe separately when log fails (e.g. an unborn branch).
    if log.is_none() && git(&["rev-parse", "--show-toplevel"]).is_none() {
        return FileHistory::default();
    }
    let commits = log
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (hash, secs) = l.split_once(' ')?;
            Some((hash.to_string(), secs.trim().parse::<i64>().ok()? * 1000))
        })
        .collect();
    let dirty =
        git(&["status", "--porcelain", "--", rel_path]).is_some_and(|s| !s.trim().is_empty());
    FileHistory {
        in_repo: true,
        commits,
        dirty,
    }
}

/// The version in effect when a run started.
pub fn match_version(history: &FileHistory, run_start: Ts) -> DefVersion {
    if !history.in_repo {
        return DefVersion::Unknown(UnknownReason::NoRepo);
    }
    let Some((_, newest)) = history.commits.first() else {
        return DefVersion::Unknown(UnknownReason::NotCommitted);
    };
    if history.dirty && run_start > *newest {
        return DefVersion::Unknown(UnknownReason::DirtyAfterLastCommit);
    }
    match history.commits.iter().find(|(_, t)| *t <= run_start) {
        Some((hash, time)) => DefVersion::Commit {
            hash: hash.clone(),
            time: *time,
        },
        None => DefVersion::Unknown(UnknownReason::NoCommitBefore),
    }
}

/// Caches file histories per (folder, file).
#[derive(Debug, Default)]
pub struct VersionResolver {
    cache: HashMap<(PathBuf, String), FileHistory>,
}

impl VersionResolver {
    pub fn new() -> Self {
        Self::default()
    }

    /// Limit the number of simultaneous Git processes even on large machines.
    pub(crate) fn preload(&mut self, files: std::collections::HashSet<(PathBuf, String)>) {
        use rayon::prelude::*;
        let pending: Vec<_> = files
            .into_iter()
            .filter(|key| !self.cache.contains_key(key))
            .collect();
        if pending.len() < 2 {
            return;
        }
        // If threads are unavailable, history() still loads on demand.
        if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(4).build() {
            let histories: Vec<_> = pool.install(|| {
                pending
                    .into_par_iter()
                    .map(|key| {
                        let history = file_history(&key.0, &key.1);
                        (key, history)
                    })
                    .collect()
            });
            self.cache.extend(histories);
        }
    }

    fn history(&mut self, dir: &Path, rel: &str) -> &FileHistory {
        self.cache
            .entry((dir.to_path_buf(), rel.to_string()))
            .or_insert_with(|| file_history(dir, rel))
    }

    /// The version of `.claude/agents/<agent_type>.md` in the run's folder.
    pub fn agent_version(
        &mut self,
        cwd: &Path,
        agent_type: &str,
        built_in: bool,
        run_start: Ts,
    ) -> DefVersion {
        if built_in {
            return DefVersion::BuiltIn;
        }
        let rel = format!(".claude/agents/{agent_type}.md");
        match_version(self.history(cwd, &rel), run_start)
    }

    /// The version of `CLAUDE.md` in the run's folder.
    pub fn claude_md_version(&mut self, cwd: &Path, run_start: Ts) -> DefVersion {
        match_version(self.history(cwd, "CLAUDE.md"), run_start)
    }
}

/// Read the selected file only, without invoking configured diff helpers.
pub fn definition_diff(dir: &Path, file: &str, a: &str, b: &str) -> Option<String> {
    if ![a, b]
        .iter()
        .all(|h| matches!(h.len(), 40 | 64) && h.bytes().all(|c| c.is_ascii_hexdigit()))
        || file.contains(['\\', ':'])
        || file.split('/').any(|s| matches!(s, "" | ".." | "."))
    {
        return None;
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "--literal-pathspecs",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            a,
            b,
            "--",
            file,
        ])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A git repo in a temp dir, isolated from the user's git config.
    struct Repo {
        dir: tempfile::TempDir,
        empty_config: PathBuf,
    }

    impl Repo {
        fn new() -> Repo {
            let dir = tempfile::tempdir().unwrap();
            let empty_config = dir.path().join("empty.gitconfig");
            std::fs::write(&empty_config, "").unwrap();
            let repo = Repo { dir, empty_config };
            std::fs::create_dir_all(repo.path()).unwrap();
            repo.git(&["init", "-q"], 0);
            repo
        }

        fn path(&self) -> PathBuf {
            self.dir.path().join("work")
        }

        fn git(&self, args: &[&str], unix_secs: i64) {
            let date = format!("@{unix_secs} +0000");
            let ok = Command::new("git")
                .current_dir(self.path())
                .env("GIT_CONFIG_GLOBAL", &self.empty_config)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_DATE", &date)
                .env("GIT_COMMITTER_DATE", &date)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        }

        fn commit_file(&self, rel: &str, text: &str, unix_secs: i64) {
            let p = self.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            self.git(&["add", rel], unix_secs);
            self.git(&["commit", "-q", "-m", "c"], unix_secs);
        }
    }

    const AGENT: &str = ".claude/agents/code-reviewer.md";
    const S: i64 = 1_000; // ms per second

    #[test]
    fn diff_is_limited_to_selected_definition() {
        let repo = Repo::new();
        repo.commit_file("CLAUDE.md", "old", 1_700_000_000);
        repo.commit_file("other", "unrelated", 1_700_000_001);
        repo.commit_file("CLAUDE.md", "new", 1_700_000_002);
        let dir = repo.path();
        let h = file_history(&dir, "CLAUDE.md");
        let diff = definition_diff(&dir, "CLAUDE.md", &h.commits[1].0, &h.commits[0].0).unwrap();
        assert!(diff.contains("-old") && diff.contains("+new") && !diff.contains("unrelated"));
    }

    #[test]
    fn matches_commit_before_run() {
        let r = Repo::new();
        r.commit_file(AGENT, "v1", 1_000_000);
        r.commit_file(AGENT, "v2", 2_000_000);
        r.commit_file("other.txt", "x", 2_500_000);
        let h = file_history(&r.path(), AGENT);
        assert!(h.in_repo);
        assert_eq!(h.commits.len(), 2);
        let v = match_version(&h, 1_500_000 * S);
        assert_eq!(
            v,
            DefVersion::Commit {
                hash: h.commits[1].0.clone(),
                time: 1_000_000 * S
            }
        );
        let v = match_version(&h, 3_000_000 * S);
        assert_eq!(v.hash(), Some(h.commits[0].0.as_str()));
        // Exactly at the commit time counts as that commit.
        assert_eq!(
            match_version(&h, 2_000_000 * S).hash(),
            Some(h.commits[0].0.as_str())
        );
    }

    #[test]
    fn run_before_first_commit_is_unknown() {
        let r = Repo::new();
        r.commit_file(AGENT, "v1", 1_000_000);
        let h = file_history(&r.path(), AGENT);
        assert_eq!(
            match_version(&h, 999_999 * S),
            DefVersion::Unknown(UnknownReason::NoCommitBefore)
        );
    }

    #[test]
    fn dirty_file_makes_later_runs_unknown() {
        let r = Repo::new();
        r.commit_file(AGENT, "v1", 1_000_000);
        std::fs::write(r.path().join(AGENT), "edited").unwrap();
        let h = file_history(&r.path(), AGENT);
        assert!(h.dirty);
        assert_eq!(
            match_version(&h, 1_000_001 * S),
            DefVersion::Unknown(UnknownReason::DirtyAfterLastCommit)
        );
    }

    #[test]
    fn dirty_file_keeps_earlier_runs_known() {
        let r = Repo::new();
        r.commit_file(AGENT, "v1", 1_000_000);
        r.commit_file(AGENT, "v2", 2_000_000);
        std::fs::write(r.path().join(AGENT), "edited").unwrap();
        let h = file_history(&r.path(), AGENT);
        assert_eq!(
            match_version(&h, 1_500_000 * S).hash(),
            Some(h.commits[1].0.as_str())
        );
    }

    #[test]
    fn untracked_definition_is_not_committed() {
        let r = Repo::new();
        r.commit_file("README.md", "x", 1_000_000);
        std::fs::create_dir_all(r.path().join(".claude/agents")).unwrap();
        std::fs::write(r.path().join(AGENT), "new").unwrap();
        let h = file_history(&r.path(), AGENT);
        assert!(h.dirty && h.commits.is_empty());
        assert_eq!(
            match_version(&h, 2_000_000 * S),
            DefVersion::Unknown(UnknownReason::NotCommitted)
        );
        let missing = file_history(&r.path(), ".claude/agents/nope.md");
        assert_eq!(
            match_version(&missing, 2_000_000 * S),
            DefVersion::Unknown(UnknownReason::NotCommitted)
        );
    }

    #[test]
    fn no_repo() {
        let dir = tempfile::tempdir().unwrap();
        let h = file_history(dir.path(), AGENT);
        assert!(!h.in_repo);
        assert_eq!(
            match_version(&h, 0),
            DefVersion::Unknown(UnknownReason::NoRepo)
        );
    }

    #[test]
    fn resolver_uses_agent_and_claude_md_paths() {
        let r = Repo::new();
        r.commit_file(AGENT, "v1", 1_000_000);
        r.commit_file("CLAUDE.md", "rules", 1_100_000);
        let mut v = VersionResolver::new();
        assert!(
            v.agent_version(&r.path(), "code-reviewer", false, 1_200_000 * S)
                .hash()
                .is_some()
        );
        assert_eq!(
            v.claude_md_version(&r.path(), 1_050_000 * S),
            DefVersion::Unknown(UnknownReason::NoCommitBefore)
        );
        assert!(
            v.claude_md_version(&r.path(), 1_200_000 * S)
                .hash()
                .is_some()
        );
        assert_eq!(
            v.agent_version(&r.path(), "Explore", true, 1_200_000 * S),
            DefVersion::BuiltIn
        );
    }
}
