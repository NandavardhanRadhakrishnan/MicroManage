//! The run breakdown (screen 02): the run's time split, every agent's bars and
//! calls on one timeline, and tokens per agent and per turn.
//!
//! Everything the screen shows is built here, with its lines. The app only
//! places it on the screen.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::attribution::{
    Category, Segment, TimeSplit, Tokens, agent_tokens, segments, time_split, turn_tokens,
};
use crate::overview::{SessionSummary, summarise};
use crate::prices::{Estimate, PriceTable};
use crate::run::Session;
use crate::source::{LineRef, Source, SourceRole, Traced};
use crate::time::Ts;
use crate::transcript::{Event, Origin, Permission, ToolUse};

/// The overview above a long timeline counts calls started per 30 s
/// (widgets.md). A run too short for 60 of those uses the largest of these
/// steps that still gives 60 buckets.
pub const OVERVIEW_BUCKET_MS: i64 = 30_000;
const SHORT_RUN_BUCKETS_MS: [i64; 5] = [15_000, 10_000, 5_000, 2_000, 1_000];
const MIN_BUCKETS: i64 = 60;

/// The overview's bucket for a run of `len` ms.
pub fn overview_bucket(len: i64) -> i64 {
    if len >= OVERVIEW_BUCKET_MS * MIN_BUCKETS {
        return OVERVIEW_BUCKET_MS;
    }
    SHORT_RUN_BUCKETS_MS
        .iter()
        .copied()
        .find(|b| len / b >= MIN_BUCKETS)
        .unwrap_or(1_000)
}

/// The four parts of the time split, in the order they are drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub ms: Traced<i64>,
    /// Of the wall time, rounded to a whole percent.
    pub percent: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunBreakdown {
    pub session: SessionSummary,
    /// The git branch the top-level transcript names.
    pub branch: Option<String>,
    /// The earliest and latest line of any file in the run.
    pub start: Ts,
    pub end: Ts,
    /// The top-level agent's split. Its wall time is the run's.
    pub split: Traced<TimeSplit>,
    /// Model, tools, waiting and other, from `split`.
    pub parts: [Part; 4],
    /// One lane per agent, in [`Session::agents`] order: the top level, then
    /// spawn order, depth first, then orphans.
    pub lanes: Vec<Lane>,
    /// Tool calls in every agent.
    pub calls: usize,
    /// The deepest spawn level. The top level is 0.
    pub depth: u32,
    /// The lanes from the top level down to the deepest agent, when the run is
    /// deeper than 2 levels.
    pub spawn_path: Vec<usize>,
    /// Calls started per `overview_bucket_ms`, from `start`.
    pub overview: Vec<u32>,
    pub overview_bucket_ms: i64,
    pub tokens: Traced<Tokens>,
    pub estimate: Estimate,
}

/// One agent on the timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    /// Index into [`Session::agents`].
    pub agent: usize,
    pub agent_type: String,
    /// 1 for the first subagent of its type in spawn order. `None` at the top.
    pub ordinal: Option<u32>,
    pub depth: u32,
    pub parent: Option<usize>,
    /// Models in order of first use, from each assistant message.
    pub models: Vec<String>,
    /// The agent's first and last line.
    pub span: (Ts, Ts),
    pub wall: Traced<i64>,
    /// Model, tool, waiting and other time, in order. They cover the span.
    pub bars: Vec<Segment>,
    /// Every tool call, by start.
    pub calls: Vec<Call>,
    /// The tools called, in order of first use, with their call counts.
    pub tools: Vec<ToolCount>,
    /// The handback: the last `SubagentHandback` call, or the last line of a
    /// finished subagent.
    pub handback: Option<Traced<Ts>>,
    /// Messages from the parent after the brief.
    pub from_parent: Vec<Traced<Ts>>,
    /// The last line of a subagent whose meta does not say it finished.
    pub unfinished: Option<Traced<Ts>>,
    pub tokens: Traced<Tokens>,
    pub estimate: Estimate,
    pub turns: Vec<TurnRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCount {
    pub name: String,
    pub count: u32,
}

/// One tool call, from its `tool_use` line to its result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub id: String,
    pub name: String,
    /// What the call worked on: the command, path, pattern or description.
    pub target: String,
    pub start: Ts,
    /// The result's time, or the agent's last line when there is no result.
    pub end: Ts,
    pub has_result: bool,
    pub is_error: bool,
    /// The user was asked to permit the call.
    pub asked_user: bool,
    /// The `tool_use` line and the result line.
    pub sources: Vec<Source>,
}

impl Call {
    pub fn from_use(u: &ToolUse, res: Option<&crate::transcript::ToolResult>, end: Ts) -> Self {
        let mut sources = vec![counted(&u.at.line)];
        if let Some(r) = res {
            sources.push(counted(&r.at.line));
        }
        Call {
            id: u.id.clone(),
            name: u.name.clone(),
            target: call_target(u),
            start: u.at.ts,
            end: res.map_or(end, |r| r.at.ts).max(u.at.ts),
            has_result: res.is_some(),
            is_error: res.is_some_and(|r| r.is_error),
            asked_user: res.and_then(|r| r.permission) == Some(Permission::AskedUser),
            sources,
        }
    }

    pub fn ms(&self) -> i64 {
        self.end - self.start
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnRow {
    /// 1-based.
    pub number: usize,
    pub start: Ts,
    pub opened_by: Option<Origin>,
    /// The tools called in the turn, in call order.
    pub tools: Vec<String>,
    pub tokens: Traced<Tokens>,
    pub estimate: Estimate,
}

fn counted(at: &LineRef) -> Source {
    Source {
        at: at.clone(),
        role: SourceRole::Counted,
    }
}

fn percent(part: i64, whole: i64) -> u32 {
    if whole <= 0 {
        return 0;
    }
    ((part * 200 + whole) / (whole * 2)) as u32
}

/// The four parts, each with the lines of its own segments.
fn parts(segs: &[Segment], split: &TimeSplit) -> [Part; 4] {
    let pick = |want: fn(&Category) -> bool, ms: i64| {
        let sources = segs
            .iter()
            .filter(|s| want(&s.category))
            .flat_map(|s| s.sources.iter().cloned())
            .collect();
        Part {
            ms: Traced::new(ms, sources),
            percent: percent(ms, split.wall_ms),
        }
    };
    [
        pick(|c| matches!(c, Category::Model), split.model_ms),
        pick(|c| matches!(c, Category::Tool(_)), split.tools_total()),
        pick(|c| matches!(c, Category::Waiting(_)), split.waiting_total()),
        pick(|c| matches!(c, Category::Other), split.other_ms),
    ]
}

/// What a call worked on, for its popover.
pub fn call_target(u: &ToolUse) -> String {
    const KEYS: &[&str] = &[
        "command",
        "file_path",
        "notebook_path",
        "pattern",
        "url",
        "query",
        "description",
        "prompt",
    ];
    KEYS.iter()
        .find_map(|k| u.input_str(k))
        .or_else(|| {
            u.input
                .as_object()
                .and_then(|o| o.values().find_map(|v| v.as_str()))
        })
        .unwrap_or_default()
        .to_string()
}

fn lane(session: &Session, agent: usize, ordinal: Option<u32>, prices: &PriceTable) -> Lane {
    let a = &session.agents[agent];
    let t = &a.transcript;
    let bars = segments(session, agent);
    let split = time_split(&bars);
    let span = t.span().unwrap_or_default();

    let mut depth = 0;
    let mut up = a.parent;
    while let Some(p) = up {
        depth += 1;
        up = session.agents[p].parent;
    }
    if a.parent.is_none() && a.agent_id.is_some() {
        depth = 1;
    }

    let mut models: Vec<String> = Vec::new();
    for r in t.responses().filter(|r| !a.copies.contains(&r.message_id)) {
        if !models.contains(&r.model) {
            models.push(r.model.clone());
        }
    }

    let results: HashMap<&str, &crate::transcript::ToolResult> = t
        .tool_results()
        .map(|r| (r.tool_use_id.as_str(), r))
        .collect();
    let last = last_line(session, agent);
    let mut calls: Vec<Call> = t
        .responses()
        .filter(|r| !a.copies.contains(&r.message_id))
        .flat_map(|r| r.tool_uses.iter())
        .map(|u| {
            let res = results.get(u.id.as_str()).copied();
            Call::from_use(u, res, span.1)
        })
        .collect();
    calls.sort_by(|x, y| (x.start, &x.sources[0].at).cmp(&(y.start, &y.sources[0].at)));

    let mut tools: Vec<ToolCount> = Vec::new();
    for c in &calls {
        match tools.iter_mut().find(|x| x.name == c.name) {
            Some(x) => x.count += 1,
            None => tools.push(ToolCount {
                name: c.name.clone(),
                count: 1,
            }),
        }
    }

    let handback = match a.handbacks.last() {
        Some(u) => Some(Traced::new(u.at.ts, vec![counted(&u.at.line)])),
        None if a.agent_id.is_some() && a.finished => last.clone(),
        None => None,
    };
    let from_parent = a
        .coordinator_messages
        .iter()
        .map(|m| Traced::new(m.at.ts, vec![counted(&m.at.line)]))
        .collect();
    // No top-level liveness inference. Mark only a recorded subagent endpoint.
    let unfinished = if a.agent_id.is_some() && !a.finished {
        last.clone()
    } else {
        None
    };

    let turns = turn_tokens(session, agent)
        .into_iter()
        .map(|turn| {
            let mut e = Estimate::default();
            for &ix in &turn.responses {
                if let Event::Response(r) = &t.events[ix] {
                    match prices.estimate_usage(&r.model, &r.usage) {
                        Some(d) => e.dollars += d,
                        None => e.unpriced += 1,
                    }
                }
            }
            TurnRow {
                number: turn.index + 1,
                start: turn.start,
                opened_by: turn.opened_by,
                tools: turn.tools,
                tokens: turn.tokens,
                estimate: e,
            }
        })
        .collect();

    Lane {
        agent,
        agent_type: a.agent_type.clone(),
        ordinal,
        depth,
        parent: a.parent,
        models,
        span,
        wall: Traced::new(split.value.wall_ms, split.sources),
        bars,
        calls,
        tools,
        handback,
        from_parent,
        unfinished,
        tokens: agent_tokens(session, agent),
        estimate: prices.estimate_agent(session, agent),
        turns,
    }
}

/// The agent's last line, with ties going to the later line of the file.
pub(crate) fn last_line(session: &Session, agent: usize) -> Option<Traced<Ts>> {
    let t = &session.agents[agent].transcript;
    t.events
        .iter()
        .flat_map(|e| match e {
            Event::User(u) => vec![(u.at.ts, &u.at.line)],
            Event::ToolResult(r) => vec![(r.at.ts, &r.at.line)],
            Event::Response(r) => r.lines.iter().map(|l| (l.ts, &l.line)).collect(),
        })
        .max()
        .map(|(ts, line)| Traced::new(ts, vec![counted(line)]))
}

/// The breakdown of one run, or `None` for an unparsed session or one with
/// no lines.
pub fn breakdown(session: &Session, prices: &PriceTable) -> Option<RunBreakdown> {
    if session.is_unparsed() || session.agents.is_empty() {
        return None;
    }
    let (start, end) = (session.start()?, session.end()?);
    let mut per_type: BTreeMap<&str, u32> = BTreeMap::new();
    let lanes: Vec<Lane> = (0..session.agents.len())
        .map(|i| {
            let a = &session.agents[i];
            let ordinal = a.agent_id.as_ref().map(|_| {
                let n = per_type.entry(a.agent_type.as_str()).or_default();
                *n += 1;
                *n
            });
            lane(session, i, ordinal, prices)
        })
        .collect();

    let top = &lanes[0];
    let split = time_split(&top.bars);
    let parts = parts(&top.bars, &split.value);

    let bucket = overview_bucket(end - start);
    let buckets = ((end - start) / bucket + 1) as usize;
    let mut overview = vec![0u32; buckets];
    for c in lanes.iter().flat_map(|l| &l.calls) {
        let b = ((c.start - start).max(0) / bucket) as usize;
        overview[b.min(buckets - 1)] += 1;
    }

    let depth = lanes.iter().map(|l| l.depth).max().unwrap_or(0);
    let spawn_path = if depth > 2 {
        let deepest = lanes
            .iter()
            .position(|l| l.depth == depth)
            .expect("the depth came from a lane");
        let mut path = vec![deepest];
        while let Some(p) = lanes[*path.last().expect("not empty")].parent {
            path.push(p);
        }
        path.reverse();
        path
    } else {
        Vec::new()
    };

    let tokens = Traced::sum(lanes.iter().map(|l| l.tokens.clone()));
    let estimate = lanes.iter().fold(Estimate::default(), |acc, l| Estimate {
        dollars: acc.dollars + l.estimate.dollars,
        unpriced: acc.unpriced + l.estimate.unpriced,
    });
    Some(RunBreakdown {
        session: summarise(session),
        branch: session.agents[0].transcript.git_branch.clone(),
        start,
        end,
        calls: lanes.iter().map(|l| l.calls.len()).sum(),
        split,
        parts,
        lanes,
        depth,
        spawn_path,
        overview,
        overview_bucket_ms: bucket,
        tokens,
        estimate,
    })
}

/// The lane that starts open: the subagent with the longest wall time. Ties
/// go to the first in spawn order.
pub fn first_open(b: &RunBreakdown) -> Option<usize> {
    b.lanes
        .iter()
        .enumerate()
        .skip(1)
        .max_by(|(i, x), (j, y)| x.wall.value.cmp(&y.wall.value).then(j.cmp(i)))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attribution::run_tokens;
    use crate::prices::default_table;

    fn fixture(id: &str) -> Session {
        crate::index::tests::indexed_fixtures()
            .session(id)
            .unwrap()
            .unwrap()
    }

    fn of(id: &str) -> RunBreakdown {
        breakdown(&fixture(id), &default_table()).unwrap()
    }

    #[test]
    fn one_session_loads_like_all() {
        let index = crate::index::tests::indexed_fixtures();
        let all = index.sessions().unwrap();
        let one = index.session("s-orchestrator").unwrap().unwrap();
        assert_eq!(
            &one,
            all.iter()
                .find(|s| s.session_id == "s-orchestrator")
                .unwrap()
        );
        assert!(index.session("no-such-session").unwrap().is_none());
    }

    #[test]
    fn unparsed_has_no_breakdown() {
        assert!(breakdown(&fixture("s-unknown-format"), &default_table()).is_none());
    }

    #[test]
    fn parts_add_up_to_wall_time() {
        let b = of("s-orchestrator");
        let sum: i64 = b.parts.iter().map(|p| p.ms.value).sum();
        assert_eq!(sum, b.split.value.wall_ms);
        assert_eq!(b.split.value.wall_ms, b.lanes[0].wall.value);
        assert!(b.parts.iter().all(|p| p.percent <= 100));
        assert!(b.parts[2].ms.value > 0 && !b.parts[2].ms.sources.is_empty());
    }

    #[test]
    fn tokens_match_the_fixture_table() {
        let b = of("s-orchestrator");
        assert_eq!(b.tokens.value.total(), 23_644);
        assert_eq!(b.tokens.value, run_tokens(&fixture("s-orchestrator")).value);
        let per_turn: u64 = b
            .lanes
            .iter()
            .flat_map(|l| &l.turns)
            .map(|t| t.tokens.value.total())
            .sum();
        assert_eq!(per_turn, 23_644);
    }

    #[test]
    fn calls_and_tools_in_order_of_first_use() {
        let b = of("s-orchestrator");
        // Read 5, Grep 1, Agent 1, Task 1, Bash 1, Write 1.
        assert_eq!(b.calls, 10);
        let top = &b.lanes[0];
        assert_eq!(top.tools[0].name, "Read");
        assert!(top.calls.windows(2).all(|w| w[0].start <= w[1].start));
        let reviewer = b
            .lanes
            .iter()
            .find(|l| l.agent_type == "code-reviewer")
            .unwrap();
        let bash = reviewer.calls.iter().find(|c| c.name == "Bash").unwrap();
        assert!(bash.asked_user);
        assert_eq!(bash.sources.len(), 2);
        assert!(!bash.target.is_empty());
        let turn_tools: usize = b
            .lanes
            .iter()
            .flat_map(|l| &l.turns)
            .map(|t| t.tools.len())
            .sum();
        assert_eq!(turn_tools, 10);
    }

    #[test]
    fn ordinals_depth_and_handbacks() {
        let b = of("s-nested");
        assert_eq!(b.lanes[0].ordinal, None);
        assert_eq!(b.lanes[0].depth, 0);
        assert_eq!(b.depth, 2);
        let researcher = b
            .lanes
            .iter()
            .find(|l| l.agent_type == "researcher")
            .unwrap();
        assert_eq!(researcher.depth, 2);
        assert_eq!(researcher.ordinal, Some(1));
        assert!(researcher.handback.is_some());
        assert!(b.spawn_path.is_empty());
    }

    #[test]
    fn background_child_gets_parent_messages() {
        let b = of("s-background");
        let child = &b.lanes[1];
        assert!(!child.from_parent.is_empty());
        assert!(child.handback.is_some());
    }

    #[test]
    fn unfinished_subagent_is_marked() {
        let b = of("s-unfinished");
        let child = &b.lanes[1];
        assert!(child.unfinished.is_some());
        assert!(child.handback.is_none());
        assert!(
            b.lanes[0].unfinished.is_none(),
            "sign-off is the user's call"
        );
    }

    #[test]
    fn overview_counts_every_call() {
        let b = of("s-orchestrator");
        let n: u32 = b.overview.iter().sum();
        assert_eq!(n as usize, b.calls);
        assert_eq!(
            b.overview.len() as i64,
            (b.end - b.start) / b.overview_bucket_ms + 1
        );
    }

    #[test]
    fn overview_buckets_are_30_s_for_long_runs() {
        assert_eq!(overview_bucket(2 * 3_600_000), OVERVIEW_BUCKET_MS);
        assert_eq!(overview_bucket(30 * 60_000), OVERVIEW_BUCKET_MS);
        assert_eq!(overview_bucket(10 * 60_000), 10_000);
        assert_eq!(overview_bucket(45_000), 1_000);
    }

    #[test]
    fn longest_subagent_starts_open() {
        let b = of("s-orchestrator");
        let open = first_open(&b).unwrap();
        assert!(open > 0);
        assert!(
            b.lanes
                .iter()
                .skip(1)
                .all(|l| l.wall.value <= b.lanes[open].wall.value)
        );
        assert_eq!(first_open(&of("s-solo")), None);
    }

    #[test]
    fn percent_rounds_half_up() {
        assert_eq!(percent(1, 3), 33);
        assert_eq!(percent(2, 3), 67);
        assert_eq!(percent(1, 200), 1);
        assert_eq!(percent(0, 0), 0);
    }

    #[test]
    fn same_input_same_output() {
        assert_eq!(of("s-orchestrator"), of("s-orchestrator"));
    }
}
