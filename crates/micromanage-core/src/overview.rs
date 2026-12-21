//! What the sign-off list, the Runs list and the bottom bar show. Every value
//! keeps the lines it came from, so the app only formats and never computes.
//!
//! The user decides when a session is finished. `awaiting` is the set of
//! top-level sessions not signed off yet, from [`crate::index::Index::awaiting_signoff`].

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::attribution::{TimeSplit, Tokens, run_tokens, segments, time_split};
use crate::history::RunRow;
use crate::parse::Unparsed;
use crate::prices::{Estimate, PriceTable};
use crate::run::Session;
use crate::source::{LineRef, Source, SourceRole, Traced};
use crate::time::Ts;
use crate::transcript::{Event, Origin};
use crate::version::DefVersion;

/// One subagent of a session, as listed beside the sign-off table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubagentSummary {
    /// Index into [`Session::agents`].
    pub agent: usize,
    pub agent_type: String,
    /// 1 for the first subagent of this type in spawn order, then 2, and so on.
    pub ordinal: u32,
    pub wall_ms: Traced<i64>,
    /// The meta file says `finished: true`.
    pub finished: bool,
}

/// One top-level session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub session_id: String,
    pub project: String,
    /// The project folder's name, read from the session's working directory.
    /// A worktree session gets its main project's name. Falls back to the slug.
    pub project_name: String,
    pub worktree_branch: Option<String>,
    /// The top-level transcript, when it could be read.
    pub file: Option<Arc<str>>,
    /// The first message a person typed.
    pub first_prompt: Option<Traced<String>>,
    /// The earliest line of any file in the session.
    pub started: Option<Traced<Ts>>,
    /// The latest line of any file in the session.
    pub last_line: Option<Traced<Ts>>,
    pub subagents: Vec<SubagentSummary>,
    /// Empty unless the session is "unparsed (version X)".
    pub unparsed: Vec<Unparsed>,
}

impl SessionSummary {
    pub fn is_unparsed(&self) -> bool {
        !self.unparsed.is_empty()
    }

    /// The version shown in "unparsed (version X)": the first one known.
    pub fn unparsed_version(&self) -> Option<&str> {
        self.unparsed.iter().find_map(|u| u.version.as_deref())
    }
}

/// One row of the Runs list. The numbers are `None` for an unparsed run,
/// which counts nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunSummary {
    pub session: SessionSummary,
    /// The top-level agent's time split. Its wall time is the run's.
    pub split: Option<Traced<TimeSplit>>,
    pub tokens: Option<Traced<Tokens>>,
    pub estimate: Option<Estimate>,
}

/// The counts in the bottom bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StatusCounts {
    pub awaiting: usize,
    pub unparsed: usize,
    pub unknown_version: usize,
}

fn counted(at: &LineRef) -> Source {
    Source {
        at: at.clone(),
        role: SourceRole::Counted,
    }
}

/// The earliest and latest line of the session, each with its line.
fn span(s: &Session) -> (Option<Traced<Ts>>, Option<Traced<Ts>>) {
    let mut first: Option<(Ts, &LineRef)> = None;
    let mut last: Option<(Ts, &LineRef)> = None;
    for a in &s.agents {
        for e in &a.transcript.events {
            let lines: Vec<(Ts, &LineRef)> = match e {
                Event::User(u) => vec![(u.at.ts, &u.at.line)],
                Event::ToolResult(r) => vec![(r.at.ts, &r.at.line)],
                Event::Response(r) => r.lines.iter().map(|l| (l.ts, &l.line)).collect(),
            };
            for (ts, line) in lines {
                // Ties keep the earlier file and line, so the result is fixed.
                if first.is_none_or(|(t, l)| (ts, line) < (t, l)) {
                    first = Some((ts, line));
                }
                if last.is_none_or(|(t, l)| ts > t || (ts == t && line < l)) {
                    last = Some((ts, line));
                }
            }
        }
    }
    let traced = |p: Option<(Ts, &LineRef)>| p.map(|(ts, l)| Traced::new(ts, vec![counted(l)]));
    (traced(first), traced(last))
}

/// The last folder of the first working directory a transcript of the session
/// names, with a `.claude/worktrees/<branch>` tail removed.
pub fn project_name(s: &Session) -> String {
    let cwd = s.agents.iter().find_map(|a| a.transcript.cwd.as_deref());
    let name = cwd.and_then(|c| {
        let c = c.replace('\\', "/");
        let c = match c.find("/.claude/worktrees/") {
            Some(i) => c[..i].to_string(),
            None => c,
        };
        c.trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|n| !n.is_empty())
            .map(str::to_string)
    });
    name.unwrap_or_else(|| s.project.clone())
}

/// Summarises one session.
pub fn summarise(s: &Session) -> SessionSummary {
    let top = s.agents.first().filter(|a| a.agent_id.is_none());
    let first_prompt = top.and_then(|a| {
        a.transcript
            .user_messages()
            .find(|u| u.origin == Origin::Human)
            .map(|u| Traced::new(u.text.clone(), vec![counted(&u.at.line)]))
    });
    let mut per_type: BTreeMap<&str, u32> = BTreeMap::new();
    let subagents = s
        .agents
        .iter()
        .enumerate()
        .filter(|(_, a)| a.agent_id.is_some())
        .map(|(i, a)| {
            let n = per_type.entry(a.agent_type.as_str()).or_default();
            *n += 1;
            let split = time_split(&segments(s, i));
            SubagentSummary {
                agent: i,
                agent_type: a.agent_type.clone(),
                ordinal: *n,
                wall_ms: Traced::new(split.value.wall_ms, split.sources),
                finished: a.finished,
            }
        })
        .collect();
    let (started, last_line) = span(s);
    SessionSummary {
        session_id: s.session_id.clone(),
        project: s.project.clone(),
        project_name: project_name(s),
        worktree_branch: s.worktree_branch.clone(),
        file: top.map(|a| a.transcript.file.clone()),
        first_prompt,
        started,
        last_line,
        subagents,
        unparsed: match &s.status {
            crate::run::SessionStatus::Unparsed(u) => u.clone(),
            _ => Vec::new(),
        },
    }
}

fn last_line_desc(a: &SessionSummary, b: &SessionSummary) -> std::cmp::Ordering {
    let ts = |s: &SessionSummary| s.last_line.as_ref().map(|t| t.value);
    ts(b)
        .cmp(&ts(a))
        .then_with(|| a.session_id.cmp(&b.session_id))
}

/// Sessions waiting for the user's sign-off, newest last line first. Sessions
/// without subagents are included; the app hides them unless asked.
pub fn signoff_list(sessions: &[Session], awaiting: &HashSet<String>) -> Vec<SessionSummary> {
    let mut out: Vec<SessionSummary> = sessions
        .iter()
        .filter(|s| awaiting.contains(&s.session_id))
        .map(summarise)
        .collect();
    out.sort_by(last_line_desc);
    out
}

/// Signed-off runs, newest start first. An unparsed session that was signed
/// off is listed too, because whether it is a run cannot be read; it counts
/// nothing.
pub fn runs_list(
    sessions: &[Session],
    awaiting: &HashSet<String>,
    prices: &PriceTable,
) -> Vec<RunSummary> {
    let mut out: Vec<RunSummary> = sessions
        .iter()
        .filter(|s| !awaiting.contains(&s.session_id) && (s.is_run() || s.is_unparsed()))
        .map(|s| {
            let session = summarise(s);
            if s.is_unparsed() {
                return RunSummary {
                    session,
                    split: None,
                    tokens: None,
                    estimate: None,
                };
            }
            RunSummary {
                session,
                split: Some(time_split(&segments(s, 0))),
                tokens: Some(run_tokens(s)),
                estimate: Some(prices.estimate_session(s)),
            }
        })
        .collect();
    let start = |r: &RunSummary| r.session.started.as_ref().map(|t| t.value);
    out.sort_by(|a, b| {
        start(b)
            .cmp(&start(a))
            .then_with(|| a.session.session_id.cmp(&b.session.session_id))
    });
    out
}

/// The bottom bar: sessions awaiting sign-off, unparsed sessions, and agent
/// runs whose definition version is unknown. `rows` comes from
/// [`crate::history::rows`].
pub fn status_counts(
    sessions: &[Session],
    awaiting: &HashSet<String>,
    rows: &[RunRow],
) -> StatusCounts {
    StatusCounts {
        awaiting: sessions
            .iter()
            .filter(|s| awaiting.contains(&s.session_id))
            .count(),
        unparsed: sessions.iter().filter(|s| s.is_unparsed()).count(),
        unknown_version: rows
            .iter()
            .filter(|r| matches!(r.version, DefVersion::Unknown(_)))
            .count(),
    }
}

/// How many lines were added into a number: the count its tooltip gives.
pub fn counted_lines(sources: &[Source]) -> usize {
    sources
        .iter()
        .filter(|s| s.role == SourceRole::Counted)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::rows;
    use crate::index::Index;
    use crate::prices::default_table;
    use crate::version::VersionResolver;

    fn setup(signed: &[&str]) -> (Vec<Session>, HashSet<String>) {
        let mut index: Index = crate::index::tests::indexed_fixtures();
        let ids: Vec<String> = signed.iter().map(|s| s.to_string()).collect();
        index.mark_finished(&ids, 0).unwrap();
        let awaiting = index.awaiting_signoff().unwrap().into_iter().collect();
        (index.sessions().unwrap(), awaiting)
    }

    fn ids(v: &[SessionSummary]) -> Vec<&str> {
        v.iter().map(|s| s.session_id.as_str()).collect()
    }

    #[test]
    fn signoff_lists_only_awaiting_newest_first() {
        let (sessions, awaiting) = setup(&["s-orchestrator", "s-background"]);
        let list = signoff_list(&sessions, &awaiting);
        let got = ids(&list);
        assert!(!got.contains(&"s-orchestrator"));
        assert!(!got.contains(&"s-background"));
        assert!(got.contains(&"s-solo"));
        assert_eq!(got.len(), 9);
        let ts: Vec<Option<Ts>> = list
            .iter()
            .map(|s| s.last_line.as_ref().map(|t| t.value))
            .collect();
        let mut sorted = ts.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(ts, sorted);
    }

    #[test]
    fn summary_has_prompt_span_and_subagents() {
        let (sessions, _) = setup(&[]);
        let s = sessions
            .iter()
            .find(|s| s.session_id == "s-orchestrator")
            .unwrap();
        let sum = summarise(s);
        let prompt = sum.first_prompt.as_ref().unwrap();
        assert_eq!(prompt.value, "Review the parser changes and add tests.");
        assert_eq!(prompt.sources.len(), 1);
        assert!(prompt.sources[0].at.file.ends_with("s-orchestrator.jsonl"));
        assert_eq!(prompt.sources[0].at.line, 2);
        assert_eq!(
            sum.started.as_ref().unwrap().value,
            crate::time::parse_ts("2026-11-02T09:00:00.000Z").unwrap()
        );
        assert!(sum.last_line.as_ref().unwrap().value > sum.started.as_ref().unwrap().value);
        let types: Vec<(&str, u32)> = sum
            .subagents
            .iter()
            .map(|a| (a.agent_type.as_str(), a.ordinal))
            .collect();
        assert_eq!(types.len(), 2);
        assert!(sum.subagents.iter().all(|a| a.wall_ms.value > 0));
        assert!(sum.subagents.iter().all(|a| !a.wall_ms.sources.is_empty()));
        assert!(!sum.is_unparsed());
    }

    #[test]
    fn project_names_come_from_the_working_directory() {
        let (sessions, _) = setup(&[]);
        let name = |id: &str| project_name(sessions.iter().find(|s| s.session_id == id).unwrap());
        assert_eq!(name("s-orchestrator"), "alpha");
        // The worktree groups under its main project.
        assert_eq!(name("s-worktree"), "alpha");
    }

    #[test]
    fn same_type_subagents_are_numbered_in_spawn_order() {
        let (sessions, _) = setup(&[]);
        let s = sessions
            .iter()
            .find(|s| s.session_id == "s-respawn")
            .unwrap();
        let got: Vec<(String, u32)> = summarise(s)
            .subagents
            .into_iter()
            .map(|a| (a.agent_type, a.ordinal))
            .collect();
        assert_eq!(
            got,
            vec![("code-reviewer".into(), 1), ("code-reviewer".into(), 2)]
        );
    }

    #[test]
    fn unfinished_subagent_is_not_finished() {
        let (sessions, _) = setup(&[]);
        let s = sessions
            .iter()
            .find(|s| s.session_id == "s-unfinished")
            .unwrap();
        let sum = summarise(s);
        assert_eq!(sum.subagents.len(), 1);
        assert!(!sum.subagents[0].finished);
    }

    #[test]
    fn unparsed_session_keeps_its_reason_and_version() {
        let (sessions, _) = setup(&[]);
        let s = sessions
            .iter()
            .find(|s| s.session_id == "s-unknown-format")
            .unwrap();
        let sum = summarise(s);
        assert!(sum.is_unparsed());
        assert_eq!(sum.unparsed_version(), Some("9.0.0"));
    }

    #[test]
    fn runs_list_holds_signed_off_runs_and_unparsed() {
        let (sessions, awaiting) = setup(&[
            "s-orchestrator",
            "s-solo",
            "s-unknown-format",
            "s-background",
        ]);
        let runs = runs_list(&sessions, &awaiting, &default_table());
        let got: Vec<&str> = runs.iter().map(|r| r.session.session_id.as_str()).collect();
        // s-solo has no subagents, so it is not a run.
        assert_eq!(got.len(), 3);
        assert!(!got.contains(&"s-solo"));
        let orch = runs
            .iter()
            .find(|r| r.session.session_id == "s-orchestrator")
            .unwrap();
        assert_eq!(orch.tokens.as_ref().unwrap().value.total(), 23_644);
        let split = &orch.split.as_ref().unwrap().value;
        assert!(split.wall_ms > 0);
        assert_eq!(
            split.wall_ms,
            split.model_ms + split.tools_total() + split.waiting_total() + split.other_ms
        );
        let bad = runs
            .iter()
            .find(|r| r.session.session_id == "s-unknown-format")
            .unwrap();
        assert!(bad.split.is_none() && bad.tokens.is_none() && bad.estimate.is_none());
        let starts: Vec<Option<Ts>> = runs
            .iter()
            .map(|r| r.session.started.as_ref().map(|t| t.value))
            .collect();
        let mut sorted = starts.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(starts, sorted);
    }

    #[test]
    fn status_counts_come_from_sessions_and_rows() {
        let (sessions, awaiting) = setup(&["s-orchestrator"]);
        let r = rows(
            &sessions,
            &mut VersionResolver::new(),
            &crate::prices::default_table(),
        );
        let c = status_counts(&sessions, &awaiting, &r);
        assert_eq!(c.awaiting, 10);
        assert_eq!(c.unparsed, 2);
        // Fixture cwds are not git repositories, so every version is unknown.
        assert_eq!(c.unknown_version, r.len());
        assert!(c.unknown_version > 0);
    }
}
