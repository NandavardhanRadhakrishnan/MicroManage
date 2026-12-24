//! Typed extraction from JSON lines, with the format rules.
//!
//! Rules, applied to each line in order:
//! 1. A line that is not valid JSON makes the file unparsed.
//! 2. `user`, `assistant`, `system` and `attachment` are message lines. They need
//!    `timestamp` (RFC 3339), `uuid` and `version`.
//! 3. `assistant` needs `message.id`, `message.model`, `message.content` (array) and
//!    `message.usage` with the four token counts as integers.
//! 4. `user` needs `message.content` as a string or array; each `tool_result`
//!    block needs `tool_use_id`.
//! 5. Summary line references are retained. Other known metadata is skipped.
//! 6. An unknown type with both `uuid` and `message` looks like a conversation
//!    line, so the file is unparsed. Other unknown types are skipped and counted.
//! 7. The version reported is the offending line's, else the last one seen.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use serde_json::Value;

use super::{ParseOutcome, Unparsed};
use crate::source::LineRef;
use crate::time::parse_ts;
use crate::transcript::{
    AgentLaunch, At, Event, Origin, Permission, Response, ToolResult, ToolUse, Transcript, Usage,
    UserMsg,
};

/// Non-conversation line types seen in Claude Code 2.1.x.
pub(crate) const KNOWN_METADATA: &[&str] = &[
    "agent-name",
    "ai-title",
    "api-request",
    "api-request-blob",
    "api-request-shape",
    "artifact-autoreact-ledger",
    "artifact-comment-monitor",
    "atis-latch",
    "bridge-session",
    "continued-in",
    "cost-state",
    "custom-title",
    "data-flow-incomplete",
    "data-flow-records",
    "derived-from",
    "file-history-delta",
    "file-history-snapshot",
    "frame-link",
    "last-prompt",
    "mode",
    "permission-mode",
    "pr-link",
    "queue-operation",
    "relocated",
    "session-owner",
    "summary",
    "tools-used",
    "worktree-state",
];

const COORDINATOR_PREFIX: &str = "The coordinator sent a message while you were working:";
const TASK_NOTIFICATION_PREFIX: &str = "<task-notification>";

struct Fail {
    reason: String,
    version: Option<String>,
}

fn fail(reason: impl Into<String>) -> Fail {
    Fail {
        reason: reason.into(),
        version: None,
    }
}

#[derive(Default)]
struct Builder {
    session_id: Option<String>,
    agent_id: Option<String>,
    versions: BTreeSet<String>,
    last_version: Option<String>,
    cwd: Option<String>,
    git_branch: Option<String>,
    version_at: Vec<(u32, String)>,
    branch_at: Vec<(u32, String)>,
    events: Vec<Event>,
    compactions: Vec<At>,
    ignored: BTreeMap<String, u32>,
    /// message.id -> index into `events`
    responses: HashMap<String, usize>,
}

pub(super) fn parse(file: Arc<str>, text: &str) -> ParseOutcome {
    let mut b = Builder::default();
    for (i, raw) in text.split('\n').enumerate() {
        let line_no = (i + 1) as u32;
        let raw = raw.trim_end_matches('\r');
        if raw.trim().is_empty() {
            continue;
        }
        let at = LineRef {
            file: file.clone(),
            line: line_no,
        };
        if let Err(f) = b.line(raw, at) {
            return ParseOutcome::Unparsed(Unparsed {
                file,
                line: line_no,
                version: f.version.or(b.last_version),
                reason: f.reason,
            });
        }
    }
    ParseOutcome::Parsed(Transcript {
        file,
        session_id: b.session_id.unwrap_or_default(),
        agent_id: b.agent_id,
        versions: b.versions,
        cwd: b.cwd,
        git_branch: b.git_branch,
        version_at: b.version_at,
        branch_at: b.branch_at,
        events: b.events,
        compactions: b.compactions,
        ignored_line_types: b.ignored,
    })
}

impl Builder {
    fn line(&mut self, raw: &str, at: LineRef) -> Result<(), Fail> {
        let line_no = at.line;
        let v: Value = serde_json::from_str(raw)
            .map_err(|_| fail(format!("line {line_no} is not valid JSON")))?;
        let typ = v.get("type").and_then(Value::as_str).unwrap_or("");
        match typ {
            "user" | "assistant" | "system" | "attachment" => {
                let version = v.get("version").and_then(Value::as_str).map(str::to_string);
                self.message_line(typ, &v, at).map_err(|mut f| {
                    f.version = f.version.or(version);
                    f
                })
            }
            t if KNOWN_METADATA.contains(&t) => Ok(()),
            t => {
                if v.get("uuid").is_some() && v.get("message").is_some() {
                    let version = v.get("version").and_then(Value::as_str).map(str::to_string);
                    return Err(Fail {
                        reason: format!("unknown line type \"{t}\""),
                        version,
                    });
                }
                if self.session_id.is_none() {
                    self.session_id = str_at(&v, "sessionId");
                }
                *self.ignored.entry(t.to_string()).or_default() += 1;
                Ok(())
            }
        }
    }

    fn message_line(&mut self, typ: &str, v: &Value, line: LineRef) -> Result<(), Fail> {
        let ts_text = v
            .get("timestamp")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("missing timestamp"))?;
        let ts = parse_ts(ts_text)
            .ok_or_else(|| fail(format!("timestamp {ts_text:?} is not RFC 3339")))?;
        v.get("uuid")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("missing uuid"))?;
        let version = v
            .get("version")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("missing version"))?;
        self.versions.insert(version.to_string());
        if self.last_version.as_deref() != Some(version) {
            self.version_at.push((line.line, version.to_string()));
        }
        self.last_version = Some(version.to_string());
        if let Some(branch) = str_at(v, "gitBranch")
            && self.branch_at.last().map(|b| b.1.as_str()) != Some(branch.as_str())
        {
            self.branch_at.push((line.line, branch));
        }
        if self.session_id.is_none() {
            self.session_id = str_at(v, "sessionId");
        }
        if self.agent_id.is_none() {
            self.agent_id = str_at(v, "agentId");
        }
        if self.cwd.is_none() {
            self.cwd = str_at(v, "cwd");
        }
        if self.git_branch.is_none() {
            self.git_branch = str_at(v, "gitBranch");
        }
        let at = At { line, ts };
        match typ {
            "system" if v["subtype"] == "compact_boundary" => {
                self.compactions.push(at);
                Ok(())
            }
            "assistant" => self.assistant(v, at),
            "user" => self.user(v, at),
            _ => Ok(()),
        }
    }

    fn assistant(&mut self, v: &Value, at: At) -> Result<(), Fail> {
        let m = v
            .get("message")
            .ok_or_else(|| fail("assistant line has no message"))?;
        let id = m
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("missing message.id"))?;
        let model = m
            .get("model")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("missing message.model"))?;
        let content = m
            .get("content")
            .and_then(Value::as_array)
            .ok_or_else(|| fail("message.content is not an array"))?;
        let usage = usage(
            m.get("usage")
                .ok_or_else(|| fail("missing message.usage"))?,
        )?;
        let stop = m
            .get("stop_reason")
            .and_then(Value::as_str)
            .map(str::to_string);

        let idx = match self.responses.get(id) {
            Some(&i) => i,
            None => {
                self.events.push(Event::Response(Response {
                    message_id: id.to_string(),
                    model: model.to_string(),
                    stop_reason: None,
                    usage,
                    lines: Vec::new(),
                    tool_uses: Vec::new(),
                    text: String::new(),
                }));
                self.responses.insert(id.to_string(), self.events.len() - 1);
                self.events.len() - 1
            }
        };
        let Event::Response(r) = &mut self.events[idx] else {
            unreachable!("index points at a response")
        };
        // The last line of a message carries the final usage.
        r.usage = usage;
        r.model = model.to_string();
        if stop.is_some() {
            r.stop_reason = stop;
        }
        for block in content {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = block.get("text").and_then(Value::as_str) {
                        r.text.push_str(t);
                    }
                }
                Some("tool_use") => {
                    let tid = block
                        .get("id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| fail("tool_use has no id"))?;
                    let name = block
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(|| fail("tool_use has no name"))?;
                    let input = block.get("input").cloned().unwrap_or(Value::Null);
                    let handback_chars = if name == "SubagentHandback" {
                        input["message"].as_str().map(|s| s.chars().count() as u64)
                    } else {
                        None
                    };
                    r.tool_uses.push(ToolUse {
                        id: tid.to_string(),
                        name: name.to_string(),
                        input,
                        handback_chars,
                        at: at.clone(),
                    });
                }
                _ => {}
            }
        }
        r.lines.push(at);
        Ok(())
    }

    fn user(&mut self, v: &Value, at: At) -> Result<(), Fail> {
        let m = v
            .get("message")
            .ok_or_else(|| fail("user line has no message"))?;
        let content = m
            .get("content")
            .ok_or_else(|| fail("missing message.content"))?;
        let mut text = String::new();
        match content {
            Value::String(s) => text.push_str(s),
            Value::Array(blocks) => {
                for block in blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("tool_result") => {
                            let id = block
                                .get("tool_use_id")
                                .and_then(Value::as_str)
                                .ok_or_else(|| fail("tool_result has no tool_use_id"))?;
                            self.events.push(Event::ToolResult(tool_result(
                                v,
                                block,
                                id,
                                at.clone(),
                            )));
                        }
                        Some("text") => {
                            if let Some(t) = block.get("text").and_then(Value::as_str) {
                                text.push_str(t);
                            }
                        }
                        _ => {}
                    }
                }
                if text.is_empty() {
                    return Ok(());
                }
            }
            _ => return Err(fail("message.content is neither a string nor an array")),
        }
        let origin = origin(v, &text);
        self.events.push(Event::User(UserMsg { at, text, origin }));
        Ok(())
    }
}

fn str_at(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn usage(u: &Value) -> Result<Usage, Fail> {
    let n = |k: &str| {
        u.get(k)
            .and_then(Value::as_u64)
            .ok_or_else(|| fail(format!("message.usage.{k} is missing or not an integer")))
    };
    Ok(Usage {
        input: n("input_tokens")?,
        cache_read: n("cache_read_input_tokens")?,
        cache_write: n("cache_creation_input_tokens")?,
        output: n("output_tokens")?,
        thinking: u
            .get("output_tokens_details")
            .and_then(|d| d.get("thinking_tokens"))
            .and_then(Value::as_u64),
        cache_write_1h: u
            .get("cache_creation")
            .and_then(|c| c.get("ephemeral_1h_input_tokens"))
            .and_then(Value::as_u64),
    })
}

fn tool_result(line: &Value, block: &Value, id: &str, at: At) -> ToolResult {
    let permission = line
        .get("permissionDecision")
        .and_then(|p| p.get("source"))
        .and_then(Value::as_str)
        .map(|s| {
            if s.starts_with("user") {
                Permission::AskedUser
            } else {
                Permission::Config
            }
        });
    let agent = line.get("toolUseResult").and_then(|r| {
        let agent_id = r.get("agentId")?.as_str()?;
        let is_async = r.get("isAsync").and_then(Value::as_bool).unwrap_or(false);
        Some(AgentLaunch {
            agent_id: agent_id.to_string(),
            is_async,
        })
    });
    ToolResult {
        tool_use_id: id.to_string(),
        chars: match &block["content"] {
            Value::String(text) => text.chars().count() as u64,
            Value::Array(blocks) => blocks
                .iter()
                .filter(|b| b["type"] == "text")
                .filter_map(|b| b["text"].as_str())
                .map(|s| s.chars().count() as u64)
                .sum(),
            _ => 0,
        },
        at,
        is_error: block
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        permission,
        agent,
    }
}

fn origin(line: &Value, text: &str) -> Origin {
    let task_id = || {
        let start = text.find("<task-id>")? + "<task-id>".len();
        let end = text[start..].find("</task-id>")? + start;
        Some(text[start..end].trim().to_string())
    };
    if let Some(kind) = line
        .get("origin")
        .and_then(|o| o.get("kind"))
        .and_then(Value::as_str)
    {
        return match kind {
            "human" => Origin::Human,
            "coordinator" => Origin::Coordinator,
            "task-notification" => Origin::TaskNotification { task_id: task_id() },
            "peer" => Origin::Peer {
                report: line["origin"]
                    .get("handbackReportText")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            },
            other => Origin::Other(other.to_string()),
        };
    }
    if text.starts_with(COORDINATOR_PREFIX) {
        Origin::Coordinator
    } else if text.starts_with(TASK_NOTIFICATION_PREFIX) {
        Origin::TaskNotification { task_id: task_id() }
    } else if line.get("isMeta").and_then(Value::as_bool) == Some(true) {
        Origin::Meta
    } else {
        Origin::Human
    }
}
