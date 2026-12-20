//! Per agent type: one row per finished run, plain statistics, weekly trends and
//! before/after numbers by definition version. Nothing here scores a run or says
//! that an agent improved.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::attribution::{TimeSplit, Tokens, agent_tokens, segments, time_split};
use crate::run::{Session, SessionStatus};
use crate::source::Source;
use crate::time::Ts;
use crate::version::{DefVersion, UnknownReason, VersionResolver};

/// The unit of comparison: a subagent type, or the top-level agent of a project.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AgentKey {
    Orchestrator { project: String },
    Subagent { agent_type: String },
}

impl AgentKey {
    pub fn label(&self) -> &str {
        match self {
            AgentKey::Orchestrator { project } => project,
            AgentKey::Subagent { agent_type } => agent_type,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunRow {
    pub session_id: String,
    /// Index into the session's agents.
    pub agent: usize,
    pub key: AgentKey,
    pub start: Ts,
    pub wall_ms: i64,
    pub split: TimeSplit,
    pub tokens: Tokens,
    pub tool_counts: BTreeMap<String, u32>,
    /// The model used by the most responses; ties go to the smaller name.
    pub model: String,
    pub brief_chars: usize,
    pub project: String,
    /// The agent definition's version; for an orchestrator, `CLAUDE.md`'s.
    pub version: DefVersion,
    pub claude_md: DefVersion,
    pub sources: Vec<Source>,
}

impl RunRow {
    pub fn tool_calls(&self) -> u32 {
        self.tool_counts.values().sum()
    }

    pub fn metric(&self, m: Metric) -> f64 {
        match m {
            Metric::WallMs => self.wall_ms as f64,
            Metric::TotalTokens => self.tokens.total() as f64,
            Metric::OutputTokens => self.tokens.output as f64,
            Metric::ToolCalls => self.tool_calls() as f64,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Metric {
    WallMs,
    TotalTokens,
    OutputTokens,
    ToolCalls,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub n: usize,
    pub median: f64,
    pub p90: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeekPoint {
    /// Monday 00:00 UTC.
    pub week_start: Ts,
    pub stats: Stats,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub a: Option<Stats>,
    pub b: Option<Stats>,
    /// Sessions whose version is unknown, so they are in neither side.
    pub unknown_runs: Vec<String>,
}

/// One row per finished agent of every signed-off run. Unparsed sessions,
/// sessions without subagents and unfinished subagents give no rows.
pub fn rows(sessions: &[Session], versions: &mut VersionResolver) -> Vec<RunRow> {
    let mut out = Vec::new();
    for s in sessions {
        if s.status != SessionStatus::Finished || !s.is_run() {
            continue;
        }
        for (i, a) in s.agents.iter().enumerate() {
            if !a.finished {
                continue;
            }
            let split = time_split(&segments(s, i));
            let tokens = agent_tokens(s, i);
            let start = a.transcript.span().map_or(0, |sp| sp.0);
            let counted = || {
                a.transcript
                    .responses()
                    .filter(|r| !a.copies.contains(&r.message_id))
            };
            let mut tool_counts = BTreeMap::new();
            let mut models: BTreeMap<&str, usize> = BTreeMap::new();
            for r in counted() {
                *models.entry(r.model.as_str()).or_default() += 1;
                for u in &r.tool_uses {
                    *tool_counts.entry(u.name.clone()).or_default() += 1;
                }
            }
            // Most responses wins; BTreeMap order makes the smaller name win ties.
            let model = models
                .iter()
                .fold(None::<(&str, usize)>, |best, (&m, &n)| match best {
                    Some((_, bn)) if bn >= n => best,
                    _ => Some((m, n)),
                })
                .map(|(m, _)| m.to_string())
                .unwrap_or_default();
            let brief = a
                .brief
                .as_ref()
                .or_else(|| a.transcript.user_messages().next());
            let cwd = a.transcript.cwd.as_deref().map(Path::new);
            let unknown = DefVersion::Unknown(UnknownReason::NoRepo);
            let claude_md = cwd.map_or(unknown.clone(), |c| versions.claude_md_version(c, start));
            let (key, version) = if a.parent.is_none() && a.agent_id.is_none() {
                (
                    AgentKey::Orchestrator {
                        project: s.project.clone(),
                    },
                    claude_md.clone(),
                )
            } else {
                let built_in = a.meta.as_ref().and_then(|m| m.is_built_in) == Some(true);
                let v = cwd.map_or(unknown.clone(), |c| {
                    versions.agent_version(c, &a.agent_type, built_in, start)
                });
                (
                    AgentKey::Subagent {
                        agent_type: a.agent_type.clone(),
                    },
                    v,
                )
            };
            let mut sources = tokens.sources;
            sources.extend(split.sources);
            out.push(RunRow {
                session_id: s.session_id.clone(),
                agent: i,
                key,
                start,
                wall_ms: split.value.wall_ms,
                split: split.value,
                tokens: tokens.value,
                tool_counts,
                model,
                brief_chars: brief.map_or(0, |b| b.text.chars().count()),
                project: s.project.clone(),
                version,
                claude_md,
                sources,
            });
        }
    }
    out
}

/// Every key with its row count, most rows first, then by label.
pub fn keys(rows: &[RunRow]) -> Vec<(AgentKey, usize)> {
    let mut counts: BTreeMap<&AgentKey, usize> = BTreeMap::new();
    for r in rows {
        *counts.entry(&r.key).or_default() += 1;
    }
    let mut out: Vec<(AgentKey, usize)> = counts.into_iter().map(|(k, n)| (k.clone(), n)).collect();
    out.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.label().cmp(b.0.label()))
            .then_with(|| a.0.cmp(&b.0))
    });
    out
}

/// Nearest-rank percentile on sorted values; `p` in (0, 100].
pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

pub fn stats(values: &[f64]) -> Option<Stats> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let median = if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    };
    Some(Stats {
        n,
        median,
        p90: percentile(&v, 90.0),
        min: v[0],
        max: v[n - 1],
    })
}

/// Monday 00:00 UTC of the week containing `ts`.
pub fn week_start(ts: Ts) -> Ts {
    const DAY: i64 = 86_400_000;
    let day = ts.div_euclid(DAY);
    // 1970-01-01 was a Thursday: Monday-based weekday is (day + 3) mod 7.
    (day - (day + 3).rem_euclid(7)) * DAY
}

/// Weekly median and p90. Weeks with no runs are absent.
pub fn weekly_trend(rows: &[&RunRow], metric: Metric) -> Vec<WeekPoint> {
    let mut weeks: BTreeMap<Ts, Vec<f64>> = BTreeMap::new();
    for r in rows {
        weeks
            .entry(week_start(r.start))
            .or_default()
            .push(r.metric(metric));
    }
    weeks
        .into_iter()
        .filter_map(|(week_start, v)| stats(&v).map(|stats| WeekPoint { week_start, stats }))
        .collect()
}

/// The two versions' numbers side by side, by commit hash. No verdict.
pub fn compare_versions(rows: &[&RunRow], a: &str, b: &str, metric: Metric) -> Comparison {
    let side = |h: &str| {
        let v: Vec<f64> = rows
            .iter()
            .filter(|r| r.version.hash() == Some(h))
            .map(|r| r.metric(metric))
            .collect();
        stats(&v)
    };
    let unknown: BTreeSet<String> = rows
        .iter()
        .filter(|r| matches!(r.version, DefVersion::Unknown(_)))
        .map(|r| r.session_id.clone())
        .collect();
    Comparison {
        a: side(a),
        b: side(b),
        unknown_runs: unknown.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;

    fn signed_off(ids: &[&str]) -> Vec<Session> {
        let mut index: Index = crate::index::tests::indexed_fixtures();
        let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
        index.mark_finished(&ids, 0).unwrap();
        index.sessions().unwrap()
    }

    fn fixture_rows(ids: &[&str]) -> Vec<RunRow> {
        rows(&signed_off(ids), &mut VersionResolver::new())
    }

    #[test]
    fn stats_odd_even() {
        let s = stats(&[3.0, 1.0, 2.0]).unwrap();
        assert_eq!((s.n, s.median, s.min, s.max), (3, 2.0, 1.0, 3.0));
        assert_eq!(stats(&[4.0, 1.0, 3.0, 2.0]).unwrap().median, 2.5);
        assert_eq!(stats(&[]), None);
    }

    #[test]
    fn p90_nearest_rank() {
        let v: Vec<f64> = (1..=10).map(f64::from).collect();
        assert_eq!(percentile(&v, 90.0), 9.0);
        let v: Vec<f64> = (1..=20).map(f64::from).collect();
        assert_eq!(percentile(&v, 90.0), 18.0);
        assert_eq!(percentile(&[5.0], 90.0), 5.0);
        assert_eq!(stats(&[1.0, 2.0, 3.0, 4.0, 100.0]).unwrap().p90, 100.0);
    }

    #[test]
    fn rows_only_for_finished_runs() {
        let rows = fixture_rows(&[
            "s-orchestrator",
            "s-worktree",
            "s-unfinished",
            "s-solo",
            "s-unknown-format",
        ]);
        let per: BTreeMap<&str, usize> = rows.iter().fold(BTreeMap::new(), |mut m, r| {
            *m.entry(r.session_id.as_str()).or_default() += 1;
            m
        });
        let want: BTreeMap<&str, usize> = [
            ("s-orchestrator", 3),
            ("s-unfinished", 1),
            ("s-worktree", 2),
        ]
        .into();
        assert_eq!(per, want);
        let reviewer = rows
            .iter()
            .find(|r| {
                r.key
                    == AgentKey::Subagent {
                        agent_type: "code-reviewer".into(),
                    }
            })
            .unwrap();
        assert_eq!(reviewer.model, "claude-sonnet-5-5");
        assert_eq!(reviewer.tool_counts.get("Read"), Some(&2));
        assert!(reviewer.brief_chars > 0);
        assert_eq!(reviewer.wall_ms, reviewer.split.wall_ms);
        assert_eq!(
            reviewer.version,
            DefVersion::Unknown(UnknownReason::NoRepo),
            "the fixture cwd is not a repo"
        );
        // Nothing is analysed before the user signs off.
        assert!(fixture_rows(&[]).is_empty());
    }

    #[test]
    fn orchestrator_grouped_per_project() {
        let rows = fixture_rows(&["s-orchestrator", "s-worktree", "s-unfinished"]);
        let k = keys(&rows);
        assert_eq!(
            k[0],
            (
                AgentKey::Orchestrator {
                    project: "-work-alpha".into()
                },
                3
            )
        );
        assert_eq!(
            k[1],
            (
                AgentKey::Subagent {
                    agent_type: "code-reviewer".into()
                },
                2
            )
        );
    }

    #[test]
    fn week_start_is_monday_utc() {
        // 2026-11-02 is a Monday.
        let monday = crate::time::parse_ts("2026-11-02T00:00:00Z").unwrap();
        assert_eq!(week_start(monday + 3 * 86_400_000 + 5), monday);
        assert_eq!(week_start(monday - 1), monday - 7 * 86_400_000);
    }

    #[test]
    fn weekly_trend_skips_empty_weeks() {
        let rows = fixture_rows(&[
            "s-orchestrator",
            "s-background",
            "s-respawn",
            "s-nested",
            "s-worktree",
        ]);
        let orch: Vec<&RunRow> = rows
            .iter()
            .filter(|r| matches!(r.key, AgentKey::Orchestrator { .. }))
            .collect();
        let trend = weekly_trend(&orch, Metric::WallMs);
        let monday = crate::time::parse_ts("2026-11-02T00:00:00Z").unwrap();
        let weeks: Vec<i64> = trend
            .iter()
            .map(|w| (w.week_start - monday) / (7 * 86_400_000))
            .collect();
        assert_eq!(weeks, [0, 1, 3]);
        assert_eq!(trend[0].stats.n, 2);
    }

    #[test]
    fn compare_lists_unknown_runs() {
        let rows = fixture_rows(&["s-orchestrator", "s-respawn"]);
        let reviewers: Vec<&RunRow> = rows
            .iter()
            .filter(|r| {
                r.key
                    == AgentKey::Subagent {
                        agent_type: "code-reviewer".into(),
                    }
            })
            .collect();
        let c = compare_versions(&reviewers, "aaa", "bbb", Metric::WallMs);
        assert_eq!((c.a, c.b), (None, None));
        assert_eq!(c.unknown_runs, ["s-orchestrator", "s-respawn"]);
    }

    #[test]
    fn compare_splits_by_hash() {
        let rows = fixture_rows(&["s-orchestrator", "s-respawn"]);
        let mut reviewers: Vec<RunRow> = rows
            .into_iter()
            .filter(|r| {
                r.key
                    == AgentKey::Subagent {
                        agent_type: "code-reviewer".into(),
                    }
            })
            .collect();
        assert_eq!(reviewers.len(), 3);
        reviewers[0].version = DefVersion::Commit {
            hash: "aaa".into(),
            time: 0,
        };
        reviewers[1].version = DefVersion::Commit {
            hash: "bbb".into(),
            time: 1,
        };
        reviewers[2].version = DefVersion::Commit {
            hash: "bbb".into(),
            time: 1,
        };
        let refs: Vec<&RunRow> = reviewers.iter().collect();
        let c = compare_versions(&refs, "aaa", "bbb", Metric::TotalTokens);
        assert_eq!(c.a.unwrap().n, 1);
        assert_eq!(c.b.unwrap().n, 2);
        assert!(c.unknown_runs.is_empty());
    }
}
