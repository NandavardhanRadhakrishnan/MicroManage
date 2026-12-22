//! Where an agent's wall time and tokens went.
//!
//! **Time.** The agent's timeline points are every line of every event, ordered
//! by timestamp then line. Each gap between two points gets one category:
//! 1. A tool call is open: the category of the earliest-started open call. A
//!    foreground `Agent`/`Task` call is waiting on subagent (D-4); a call the user
//!    was asked to permit is waiting on a permission prompt; else tool time.
//! 2. Else, if the next point is an assistant line: model.
//! 3. Else, if this point ends a turn (an `end_turn` response, or a handback's
//!    result) and the next is an inbound message: waiting, by who sent it
//!    (coordinator, a child's completion notice (D-3), or the user).
//! 4. Else: other.
//!
//! The categories always add up to the wall time.
//!
//! **Tokens.** Deduped by `message.id`, usage from the last line. Thinking is a
//! part of output and never added to the total (D-5).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::run::Session;
use crate::source::{Source, SourceRole, Traced};
use crate::time::Ts;
use crate::transcript::{Event, Origin, Permission};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum WaitKind {
    User,
    Coordinator,
    Permission,
    Subagent,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    Model,
    Tool(String),
    Waiting(WaitKind),
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: Ts,
    pub end: Ts,
    pub category: Category,
    /// Index into [`Session::agents`].
    pub agent: usize,
    pub sources: Vec<Source>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TimeSplit {
    pub wall_ms: i64,
    pub model_ms: i64,
    pub tools_ms: BTreeMap<String, i64>,
    pub waiting_ms: BTreeMap<WaitKind, i64>,
    pub other_ms: i64,
}

impl TimeSplit {
    pub fn tools_total(&self) -> i64 {
        self.tools_ms.values().sum()
    }

    pub fn waiting_total(&self) -> i64 {
        self.waiting_ms.values().sum()
    }

    pub fn waiting(&self, kind: WaitKind) -> i64 {
        self.waiting_ms.get(&kind).copied().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    /// Part of `output`. The sum over responses that report a count; `None` when
    /// none does.
    pub thinking: Option<u64>,
    /// Responses with no thinking count. They are missing, not zero.
    pub thinking_missing: u32,
}

impl Tokens {
    /// Input + cache read + cache write + output. Thinking is inside output.
    pub fn total(&self) -> u64 {
        self.input + self.cache_read + self.cache_write + self.output
    }
}

impl std::ops::Add for Tokens {
    type Output = Tokens;
    fn add(self, o: Tokens) -> Tokens {
        Tokens {
            input: self.input + o.input,
            cache_read: self.cache_read + o.cache_read,
            cache_write: self.cache_write + o.cache_write,
            output: self.output + o.output,
            thinking: match (self.thinking, o.thinking) {
                (None, None) => None,
                (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
            },
            thinking_missing: self.thinking_missing + o.thinking_missing,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub index: usize,
    pub start: Ts,
    /// The message that opened the turn; `None` for a turn that starts the file
    /// without one.
    pub opened_by: Option<Origin>,
    pub tokens: Traced<Tokens>,
    /// The tools called in the turn, in call order. Copies add none.
    pub tools: Vec<String>,
    /// Positions in the transcript's `events` of the turn's responses that
    /// count, so a caller can price them.
    pub responses: Vec<usize>,
}

const SPAWN_TOOLS: &[&str] = &["Agent", "Task"];
const HANDBACK_TOOL: &str = "SubagentHandback";

enum Kind<'a> {
    Inbound(&'a Origin),
    Result {
        tool_use_id: &'a str,
        ends_turn: bool,
    },
    Assistant {
        ends_turn: bool,
        opens: Vec<&'a str>,
    },
}

struct Point<'a> {
    ts: Ts,
    line: &'a crate::source::LineRef,
    kind: Kind<'a>,
}

/// The time segments of one agent, in order.
pub fn segments(session: &Session, agent: usize) -> Vec<Segment> {
    segments_with_waits(session, agent, |_, _, _, _| {})
}

// Report the winning call before adjacent segments are coalesced by category.
pub(crate) fn segments_with_waits(
    session: &Session,
    agent: usize,
    mut wait: impl FnMut(&str, i64, &crate::source::LineRef, &crate::source::LineRef),
) -> Vec<Segment> {
    let a = &session.agents[agent];
    let t = &a.transcript;
    let results: HashMap<&str, &crate::transcript::ToolResult> = t
        .tool_results()
        .map(|r| (r.tool_use_id.as_str(), r))
        .collect();
    let children: Vec<&str> = a
        .children
        .iter()
        .filter_map(|&c| session.agents[c].agent_id.as_deref())
        .collect();

    // Category and start of every call, by id.
    let mut calls: HashMap<&str, ((Ts, u32), Category)> = HashMap::new();
    let mut handbacks: Vec<&str> = Vec::new();
    for u in t.tool_uses() {
        let result = results.get(u.id.as_str());
        let category =
            if SPAWN_TOOLS.contains(&u.name.as_str()) && !is_background(u, result.copied()) {
                Category::Waiting(WaitKind::Subagent)
            } else if result.and_then(|r| r.permission) == Some(Permission::AskedUser) {
                Category::Waiting(WaitKind::Permission)
            } else {
                Category::Tool(u.name.clone())
            };
        if u.name == HANDBACK_TOOL {
            handbacks.push(&u.id);
        }
        calls.insert(&u.id, ((u.at.ts, u.at.line.line), category));
    }

    let mut points: Vec<Point> = Vec::new();
    for e in &t.events {
        match e {
            Event::User(m) => points.push(Point {
                ts: m.at.ts,
                line: &m.at.line,
                kind: Kind::Inbound(&m.origin),
            }),
            Event::ToolResult(r) => points.push(Point {
                ts: r.at.ts,
                line: &r.at.line,
                kind: Kind::Result {
                    tool_use_id: &r.tool_use_id,
                    ends_turn: handbacks.contains(&r.tool_use_id.as_str()),
                },
            }),
            Event::Response(r) => {
                let last = r.lines.len() - 1;
                for (i, at) in r.lines.iter().enumerate() {
                    let opens = r
                        .tool_uses
                        .iter()
                        .filter(|u| u.at.line == at.line)
                        .map(|u| u.id.as_str())
                        .collect();
                    let ends_turn = i == last && r.stop_reason.as_deref() == Some("end_turn");
                    points.push(Point {
                        ts: at.ts,
                        line: &at.line,
                        kind: Kind::Assistant { ends_turn, opens },
                    });
                }
            }
        }
    }
    points.sort_by_key(|p| (p.ts, p.line.line));

    let mut out: Vec<Segment> = Vec::new();
    let mut open: Vec<(&str, (Ts, u32))> = Vec::new();
    for w in points.windows(2) {
        let (cur, next) = (&w[0], &w[1]);
        match &cur.kind {
            Kind::Assistant { opens, .. } => {
                for id in opens {
                    open.push((id, calls[id].0));
                }
            }
            Kind::Result { tool_use_id, .. } => open.retain(|(id, _)| id != tool_use_id),
            Kind::Inbound(_) => {}
        }
        if next.ts == cur.ts {
            continue;
        }
        let ends_turn = matches!(
            cur.kind,
            Kind::Assistant {
                ends_turn: true,
                ..
            } | Kind::Result {
                ends_turn: true,
                ..
            }
        );
        let category = if let Some((id, _)) = open.iter().min_by_key(|(_, start)| *start) {
            if calls[id].1 == Category::Waiting(WaitKind::Permission) {
                wait(id, next.ts - cur.ts, cur.line, next.line);
            }
            calls[id].1.clone()
        } else if matches!(next.kind, Kind::Assistant { .. }) {
            Category::Model
        } else if let (true, Kind::Inbound(origin)) = (ends_turn, &next.kind) {
            match origin {
                Origin::Coordinator => Category::Waiting(WaitKind::Coordinator),
                Origin::Human => Category::Waiting(WaitKind::User),
                Origin::TaskNotification { task_id: Some(id) }
                    if children.contains(&id.as_str()) =>
                {
                    Category::Waiting(WaitKind::Subagent)
                }
                _ => Category::Other,
            }
        } else {
            Category::Other
        };
        let src = |line: &crate::source::LineRef| Source {
            at: line.clone(),
            role: SourceRole::Counted,
        };
        match out.last_mut() {
            Some(last) if last.category == category && last.end == cur.ts => {
                last.end = next.ts;
                last.sources.push(src(next.line));
            }
            _ => out.push(Segment {
                start: cur.ts,
                end: next.ts,
                category,
                agent,
                sources: vec![src(cur.line), src(next.line)],
            }),
        }
    }
    out
}

/// A spawn runs in the background if its result says so, else if its input asked for it.
fn is_background(
    u: &crate::transcript::ToolUse,
    result: Option<&crate::transcript::ToolResult>,
) -> bool {
    match result.and_then(|r| r.agent.as_ref()) {
        Some(launch) => launch.is_async,
        None => u.input.get("run_in_background").and_then(|b| b.as_bool()) == Some(true),
    }
}

/// Adds the segments up.
pub fn time_split(segments: &[Segment]) -> Traced<TimeSplit> {
    let mut t = TimeSplit::default();
    let mut sources = Vec::new();
    for s in segments {
        let d = s.end - s.start;
        match &s.category {
            Category::Model => t.model_ms += d,
            Category::Tool(name) => *t.tools_ms.entry(name.clone()).or_default() += d,
            Category::Waiting(k) => *t.waiting_ms.entry(*k).or_default() += d,
            Category::Other => t.other_ms += d,
        }
        sources.extend(s.sources.iter().cloned());
    }
    if let (Some(first), Some(last)) = (segments.first(), segments.last()) {
        t.wall_ms = last.end - first.start;
    }
    Traced::new(t, sources)
}

/// Tokens of one response, with its lines as sources. A copy owned by another
/// file adds nothing; its lines are "same message".
fn response_tokens(r: &crate::transcript::Response, is_copy: bool) -> Traced<Tokens> {
    let last = r.lines.len() - 1;
    let sources = r
        .lines
        .iter()
        .enumerate()
        .map(|(i, at)| Source {
            at: at.line.clone(),
            role: if i == last && !is_copy {
                SourceRole::Counted
            } else {
                SourceRole::SameMessage
            },
        })
        .collect();
    if is_copy {
        return Traced::new(Tokens::default(), sources);
    }
    let u = r.usage;
    let tokens = Tokens {
        input: u.input,
        cache_read: u.cache_read,
        cache_write: u.cache_write,
        output: u.output,
        thinking: u.thinking,
        thinking_missing: u32::from(u.thinking.is_none()),
    };
    Traced::new(tokens, sources)
}

pub fn agent_tokens(session: &Session, agent: usize) -> Traced<Tokens> {
    let a = &session.agents[agent];
    Traced::sum(
        a.transcript
            .responses()
            .map(|r| response_tokens(r, a.copies.contains(&r.message_id))),
    )
}

pub fn run_tokens(session: &Session) -> Traced<Tokens> {
    Traced::sum((0..session.agents.len()).map(|i| agent_tokens(session, i)))
}

/// Tokens per turn. A turn starts at the first event and at each inbound
/// message that is not a tool result.
pub fn turn_tokens(session: &Session, agent: usize) -> Vec<Turn> {
    let a = &session.agents[agent];
    let mut turns: Vec<Turn> = Vec::new();
    for (ix, e) in a.transcript.events.iter().enumerate() {
        let start = e.timestamps().into_iter().min().unwrap_or_default();
        let opens = match e {
            Event::User(m) => Some(Some(m.origin.clone())),
            _ if turns.is_empty() => Some(None),
            _ => None,
        };
        if let Some(opened_by) = opens {
            turns.push(Turn {
                index: turns.len(),
                start,
                opened_by,
                tokens: Traced::new(Tokens::default(), Vec::new()),
                tools: Vec::new(),
                responses: Vec::new(),
            });
        }
        if let Event::Response(r) = e {
            let turn = turns.last_mut().expect("a turn was opened above");
            let is_copy = a.copies.contains(&r.message_id);
            if !is_copy {
                turn.tools
                    .extend(r.tool_uses.iter().map(|u| u.name.clone()));
                turn.responses.push(ix);
            }
            let add = response_tokens(r, is_copy);
            turn.tokens = Traced::sum([
                std::mem::replace(&mut turn.tokens, Traced::new(Tokens::default(), vec![])),
                add,
            ]);
        }
    }
    turns
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{ParseOutcome, parse_str};
    use crate::run::{Agent, SessionStatus};

    // ---- inline transcripts -------------------------------------------------

    fn ts(sec: f64) -> String {
        let ms = (sec * 1000.0) as i64;
        format!(
            "2026-11-02T09:{:02}:{:02}.{:03}Z",
            ms / 60_000,
            (ms / 1000) % 60,
            ms % 1000
        )
    }

    fn base(typ: &str, n: usize, sec: f64) -> String {
        format!(
            r#""type":"{typ}","uuid":"u{n}","timestamp":"{}","version":"2.1.317","sessionId":"s""#,
            ts(sec)
        )
    }

    fn user(n: usize, sec: f64, text: &str) -> String {
        format!(
            r#"{{{},"origin":{{"kind":"human"}},"message":{{"role":"user","content":"{text}"}}}}"#,
            base("user", n, sec)
        )
    }

    fn tool_use(n: usize, sec: f64, msg: &str, id: &str, name: &str) -> String {
        format!(
            r#"{{{},"message":{{"id":"{msg}","model":"m","content":[{{"type":"tool_use","id":"{id}","name":"{name}","input":{{}}}}],"stop_reason":"tool_use","usage":{{"input_tokens":1,"output_tokens":10,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#,
            base("assistant", n, sec)
        )
    }

    fn text(n: usize, sec: f64, msg: &str, stop: &str) -> String {
        format!(
            r#"{{{},"message":{{"id":"{msg}","model":"m","content":[{{"type":"text","text":"ok"}}],"stop_reason":"{stop}","usage":{{"input_tokens":1,"output_tokens":10,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#,
            base("assistant", n, sec)
        )
    }

    fn result(n: usize, sec: f64, id: &str, perm: &str) -> String {
        format!(
            r#"{{{},"permissionDecision":{{"decision":"accept","source":"{perm}"}},"message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{id}","content":"x"}}]}}}}"#,
            base("user", n, sec)
        )
    }

    fn session_of(lines: &[String]) -> Session {
        let ParseOutcome::Parsed(t) = parse_str("inline".into(), &lines.join("\n")) else {
            panic!()
        };
        Session {
            session_id: "s".into(),
            project: "p".into(),
            worktree_branch: None,
            agents: vec![Agent {
                agent_id: None,
                agent_type: "orchestrator".into(),
                transcript: t,
                meta: None,
                spawn: None,
                brief: None,
                handbacks: vec![],
                coordinator_messages: vec![],
                children: vec![],
                parent: None,
                finished: true,
                copies: Default::default(),
            }],
            status: SessionStatus::Finished,
            orphans: vec![],
        }
    }

    fn split_of(s: &Session, agent: usize) -> TimeSplit {
        time_split(&segments(s, agent)).value
    }

    fn sums_to_wall(t: &TimeSplit) -> bool {
        t.model_ms + t.tools_total() + t.waiting_total() + t.other_ms == t.wall_ms
    }

    // ---- fixtures -----------------------------------------------------------

    fn fixture(session: &str) -> Session {
        crate::index::tests::indexed_fixtures()
            .sessions()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == session)
            .unwrap()
    }

    fn agent_of(s: &Session, agent_type: &str) -> usize {
        s.agents
            .iter()
            .position(|a| a.agent_type == agent_type)
            .unwrap()
    }

    // ---- time ---------------------------------------------------------------

    #[test]
    fn model_then_tool_then_model() {
        let s = session_of(&[
            user(1, 0.0, "go"),
            tool_use(2, 2.0, "m1", "t1", "Read"),
            result(3, 3.0, "t1", "config"),
            text(4, 5.0, "m2", "end_turn"),
        ]);
        let t = split_of(&s, 0);
        assert_eq!(t.wall_ms, 5000);
        assert_eq!(t.model_ms, 4000);
        assert_eq!(t.tools_ms.get("Read"), Some(&1000));
        assert_eq!(t.other_ms, 0);
        let segs = segments(&s, 0);
        let cats: Vec<_> = segs.iter().map(|g| g.category.clone()).collect();
        assert_eq!(
            cats,
            [
                Category::Model,
                Category::Tool("Read".into()),
                Category::Model
            ]
        );
        assert_eq!(
            segs[1]
                .sources
                .iter()
                .map(|s| s.at.line)
                .collect::<Vec<_>>(),
            [2, 3]
        );
    }

    #[test]
    fn parallel_tools_sum_to_wall_time() {
        let s = session_of(&[
            user(1, 0.0, "go"),
            tool_use(2, 1.0, "m1", "t1", "Read"),
            tool_use(3, 1.5, "m1", "t2", "Grep"),
            result(4, 2.0, "t2", "config"),
            result(5, 4.0, "t1", "config"),
            text(6, 5.0, "m2", "end_turn"),
        ]);
        let t = split_of(&s, 0);
        assert!(sums_to_wall(&t));
        assert_eq!(t.wall_ms, 5000);
        assert_eq!(t.tools_ms.get("Read"), Some(&3000));
        assert_eq!(t.tools_ms.get("Grep"), None);
        assert_eq!(t.model_ms, 2000);
    }

    #[test]
    fn foreground_agent_is_waiting_on_subagent() {
        let s = fixture("s-orchestrator");
        let t = split_of(&s, 0);
        assert!(t.waiting(WaitKind::Subagent) > 0);
        assert!(!t.tools_ms.contains_key("Agent") && !t.tools_ms.contains_key("Task"));
    }

    #[test]
    fn background_wait_is_subagent() {
        let s = fixture("s-background");
        let t = split_of(&s, 0);
        assert!(t.waiting(WaitKind::Subagent) > 0);
        assert_eq!(
            t.tools_ms.get("Agent"),
            Some(&300),
            "the launch itself is tool time"
        );
    }

    #[test]
    fn handback_then_coordinator_wait() {
        let s = fixture("s-background");
        let t = split_of(&s, agent_of(&s, "doc-writer"));
        assert!(t.waiting(WaitKind::Coordinator) > 0);
    }

    #[test]
    fn permission_wait() {
        let s = fixture("s-orchestrator");
        let t = split_of(&s, agent_of(&s, "code-reviewer"));
        assert_eq!(t.waiting(WaitKind::Permission), 20_000);
        assert!(!t.tools_ms.contains_key("Bash"));
    }

    #[test]
    fn end_turn_then_human_is_user_wait() {
        let s = fixture("s-solo");
        assert_eq!(split_of(&s, 0).waiting(WaitKind::User), 60_000);
    }

    #[test]
    fn split_sums_to_wall() {
        for s in crate::index::tests::indexed_fixtures().sessions().unwrap() {
            if s.is_unparsed() {
                continue;
            }
            for i in 0..s.agents.len() {
                let t = split_of(&s, i);
                assert!(sums_to_wall(&t), "{} agent {i}: {t:?}", s.session_id);
                assert!(t.wall_ms > 0, "{} agent {i}", s.session_id);
            }
        }
    }

    // ---- tokens -------------------------------------------------------------

    #[test]
    fn tokens_dedupe_by_message_id() {
        let t = run_tokens(&fixture("s-orchestrator"));
        let v = t.value;
        assert_eq!(
            (v.input, v.cache_read, v.cache_write, v.output),
            (54, 17_100, 4_900, 1_590)
        );
        assert_eq!(v.total(), 23_644);
        let counted = t
            .sources
            .iter()
            .filter(|s| s.role == SourceRole::Counted)
            .count();
        assert_eq!(counted, 12);
        assert!(t.sources.iter().any(|s| s.role == SourceRole::SameMessage));
    }

    #[test]
    fn thinking_is_part_of_output() {
        let v = run_tokens(&fixture("s-orchestrator")).value;
        assert_eq!(v.thinking, Some(330));
        assert_eq!(v.thinking_missing, 1);
        assert_eq!(v.total(), v.input + v.cache_read + v.cache_write + v.output);
    }

    #[test]
    fn thinking_missing_everywhere_is_none() {
        let s = session_of(&[user(1, 0.0, "go"), text(2, 1.0, "m1", "end_turn")]);
        let v = agent_tokens(&s, 0).value;
        assert_eq!(v.thinking, None);
        assert_eq!(v.thinking_missing, 1);
    }

    #[test]
    fn copies_add_no_tokens() {
        assert_eq!(run_tokens(&fixture("s-resumed")).value.total(), 1_339);
    }

    #[test]
    fn turns_split_on_user_messages() {
        let s = fixture("s-solo");
        let turns = turn_tokens(&s, 0);
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].opened_by, Some(Origin::Human));
        let sum: u64 = turns.iter().map(|t| t.tokens.value.total()).sum();
        assert_eq!(sum, agent_tokens(&s, 0).value.total());
        assert!(turns[0].start < turns[1].start);
    }
}
