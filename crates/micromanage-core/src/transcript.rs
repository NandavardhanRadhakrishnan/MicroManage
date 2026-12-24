//! Facts parsed from one transcript file. Each fact keeps its line.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::source::LineRef;
use crate::time::Ts;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    pub file: Arc<str>,
    pub session_id: String,
    /// `None` for a top-level session, the subagent's id otherwise.
    pub agent_id: Option<String>,
    /// Every Claude Code version seen on a message line.
    pub versions: BTreeSet<String>,
    pub cwd: Option<String>,
    pub git_branch: Option<String>,
    /// (line, version) wherever the version differs from the line before, in
    /// file order. Every message line from the first entry on has a version.
    #[serde(default)]
    pub version_at: Vec<(u32, String)>,
    /// (line, branch) wherever `gitBranch` differs from the last one seen.
    #[serde(default)]
    pub branch_at: Vec<(u32, String)>,
    /// In file order of each event's first line.
    pub events: Vec<Event>,
    /// Context compaction boundaries in file order.
    pub compactions: Vec<At>,
    /// Line types the parser did not recognise and skipped, with counts.
    pub ignored_line_types: BTreeMap<String, u32>,
}

impl Transcript {
    pub fn responses(&self) -> impl Iterator<Item = &Response> {
        self.events.iter().filter_map(|e| match e {
            Event::Response(r) => Some(r),
            _ => None,
        })
    }

    pub fn user_messages(&self) -> impl Iterator<Item = &UserMsg> {
        self.events.iter().filter_map(|e| match e {
            Event::User(u) => Some(u),
            _ => None,
        })
    }

    pub fn tool_results(&self) -> impl Iterator<Item = &ToolResult> {
        self.events.iter().filter_map(|e| match e {
            Event::ToolResult(r) => Some(r),
            _ => None,
        })
    }

    pub fn tool_uses(&self) -> impl Iterator<Item = &ToolUse> {
        self.responses().flat_map(|r| r.tool_uses.iter())
    }

    /// The version of a line: the last change at or before it.
    pub fn version_of(&self, line: u32) -> Option<&str> {
        last_at(&self.version_at, line)
    }

    /// The git branch of a line: the last change at or before it.
    pub fn branch_of(&self, line: u32) -> Option<&str> {
        last_at(&self.branch_at, line)
    }

    /// The first and last timestamps of any event line.
    pub fn span(&self) -> Option<(Ts, Ts)> {
        let mut ts = self.events.iter().flat_map(Event::timestamps);
        let first = ts.next()?;
        Some(ts.fold((first, first), |(lo, hi), t| (lo.min(t), hi.max(t))))
    }
}

fn last_at(changes: &[(u32, String)], line: u32) -> Option<&str> {
    let i = changes.partition_point(|(l, _)| *l <= line);
    i.checked_sub(1).map(|i| changes[i].1.as_str())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// An inbound message that is not a tool result.
    User(UserMsg),
    ToolResult(ToolResult),
    /// One API response, deduped by `message.id` across its lines.
    Response(Response),
}

impl Event {
    /// The timestamps of every line of this event.
    pub fn timestamps(&self) -> Vec<Ts> {
        match self {
            Event::User(u) => vec![u.at.ts],
            Event::ToolResult(r) => vec![r.at.ts],
            Event::Response(r) => r.lines.iter().map(|a| a.ts).collect(),
        }
    }
}

/// A line and its timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct At {
    pub line: LineRef,
    pub ts: Ts,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserMsg {
    pub at: At,
    pub text: String,
    pub origin: Origin,
}

/// Who sent an inbound message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    Human,
    Coordinator,
    /// A background task finished. For a subagent, `task_id` is its agent id.
    TaskNotification {
        task_id: Option<String>,
    },
    /// Another session's message. A subagent's handback reaches its parent
    /// this way, wrapped in text Claude Code adds; `report` is the handback's
    /// own text, from `origin.handbackReportText`.
    Peer {
        report: Option<String>,
    },
    /// A message Claude Code wrote itself (`isMeta`), such as a reminder.
    Meta,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub message_id: String,
    pub model: String,
    pub stop_reason: Option<String>,
    /// From the last line of the message in file order.
    pub usage: Usage,
    /// Every line of the message, in file order. The last one is counted.
    pub lines: Vec<At>,
    pub tool_uses: Vec<ToolUse>,
    pub text: String,
}

impl Response {
    /// The line whose usage is counted.
    pub fn counted_line(&self) -> &At {
        self.lines.last().expect("a response has at least one line")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub cache_read: u64,
    /// `cache_creation_input_tokens`.
    pub cache_write: u64,
    /// The part of `cache_write` with a 1-hour lifetime
    /// (`cache_creation.ephemeral_1h_input_tokens`). `None` when the line has no
    /// breakdown.
    #[serde(default)]
    pub cache_write_1h: Option<u64>,
    pub output: u64,
    /// Part of `output`, never added to it. `None` when the line has no count.
    pub thinking: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolUse {
    pub id: String,
    pub name: String,
    pub input: serde_json::Value,
    /// Unicode scalar count of a SubagentHandback's input.message, if present.
    pub handback_chars: Option<u64>,
    pub at: At,
}

impl ToolUse {
    /// A string field of the input, if present.
    pub fn input_str(&self, key: &str) -> Option<&str> {
        self.input.get(key).and_then(|v| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    pub tool_use_id: String,
    /// Unicode scalar count of result text, excluding non-text blocks.
    pub chars: u64,
    pub at: At,
    pub is_error: bool,
    pub permission: Option<Permission>,
    /// Set when this is the result of an `Agent`/`Task` call.
    pub agent: Option<AgentLaunch>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Permission {
    /// Allowed by settings or a classifier, without asking.
    Config,
    /// The user was asked (`permissionDecision.source` starts with `user`).
    AskedUser,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLaunch {
    pub agent_id: String,
    pub is_async: bool,
}
