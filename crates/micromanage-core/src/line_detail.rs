//! One transcript line taken apart for the line detail pane (T-27): what the
//! line is, its content blocks one by one, its usage, and the other lines of
//! the same API response.
//!
//! A line is parsed only when the parser knows its type and the line passes
//! the same format rules as a whole file (see `parse`). Anything else is
//! [`LineParse::Unparsed`] and is shown as its raw JSON only.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

use crate::parse::{KNOWN_METADATA, ParseOutcome, parse_str};
use crate::source::LineRef;

/// Line types that carry a conversation message.
const MESSAGE_TYPES: &[&str] = &["user", "assistant", "system", "attachment"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineDetail {
    pub at: LineRef,
    /// The whole line as indented JSON, keys in the order the line has them.
    /// The line as it is when it is not JSON.
    pub raw: String,
    pub parse: LineParse,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LineParse {
    Parsed(Box<LineFacts>),
    /// The parser does not know this line. Nothing but the raw JSON is shown.
    Unparsed {
        /// The line's Claude Code version, else the last one before it.
        version: Option<String>,
        reason: String,
    },
}

/// What a parsed line holds. A field the line does not have is `None`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LineFacts {
    pub line_type: String,
    pub timestamp: Option<String>,
    /// `agentId`: set on the lines of a subagent's transcript.
    pub agent_id: Option<String>,
    pub uuid: Option<String>,
    pub parent_uuid: Option<String>,
    pub message_id: Option<String>,
    pub model: Option<String>,
    pub blocks: Vec<Block>,
    pub usage: Option<LineUsage>,
    /// Every line of this file with this line's `message.id`, this one
    /// included, in file order. Empty when the line has no `message.id`.
    pub message_lines: Vec<u32>,
}

impl LineFacts {
    /// The line whose usage is counted for the message: the last one.
    pub fn counted_line(&self) -> Option<u32> {
        self.message_lines.last().copied()
    }
}

/// One content block of `message.content`, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Text(String),
    Thinking(String),
    ToolUse {
        id: String,
        name: String,
        /// The input as indented JSON, keys in their order in the line.
        input: String,
    },
    ToolResult {
        tool_use_id: String,
        /// Text parts joined by new lines. Other parts as indented JSON.
        content: String,
        is_error: bool,
    },
    /// A block of another type, such as `image`, as indented JSON.
    Other {
        kind: String,
        json: String,
    },
}

/// The usage fields of an assistant line, as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    /// `cache_creation_input_tokens`: all cache writes.
    pub cache_write: u64,
    /// `cache_creation.ephemeral_5m_input_tokens`, when the line splits them.
    pub cache_write_5m: Option<u64>,
    /// `cache_creation.ephemeral_1h_input_tokens`, when the line splits them.
    pub cache_write_1h: Option<u64>,
}

/// Takes apart line `line` (1-based) of `lines`, the lines of `file`.
/// `None` when the file has no such line.
pub fn line_detail(file: Arc<str>, lines: &[String], line: u32) -> Option<LineDetail> {
    let ix = (line as usize).checked_sub(1)?;
    let text = lines.get(ix)?;
    let at = LineRef { file, line };
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return Some(LineDetail {
            at,
            raw: text.clone(),
            parse: LineParse::Unparsed {
                version: version_before(lines, ix),
                reason: format!("line {line} is not valid JSON"),
            },
        });
    };
    let raw = pretty_json(text);
    let unparsed = |reason: String| LineParse::Unparsed {
        version: str_at(&v, "version").or_else(|| version_before(lines, ix)),
        reason,
    };
    let typ = v.get("type").and_then(Value::as_str).unwrap_or("");
    let parse = if MESSAGE_TYPES.contains(&typ) {
        // The same rules as a whole file, on this one line.
        match parse_str(at.file.clone(), text) {
            ParseOutcome::Unparsed(u) => unparsed(u.reason),
            ParseOutcome::Parsed(_) => LineParse::Parsed(Box::new(facts(&v, text, lines))),
        }
    } else if KNOWN_METADATA.contains(&typ) {
        LineParse::Parsed(Box::new(facts(&v, text, lines)))
    } else {
        unparsed(format!("unknown line type \"{typ}\""))
    };
    Some(LineDetail { at, raw, parse })
}

fn facts(v: &Value, text: &str, lines: &[String]) -> LineFacts {
    let m = v.get("message");
    let message_id = m.and_then(|m| str_at(m, "id"));
    let message_lines = match &message_id {
        Some(id) => lines_of_message(lines, id),
        None => Vec::new(),
    };
    LineFacts {
        line_type: str_at(v, "type").unwrap_or_default(),
        timestamp: str_at(v, "timestamp"),
        agent_id: str_at(v, "agentId"),
        uuid: str_at(v, "uuid"),
        parent_uuid: str_at(v, "parentUuid"),
        model: m.and_then(|m| str_at(m, "model")),
        blocks: blocks(m, text),
        usage: m.and_then(|m| m.get("usage")).and_then(usage),
        message_id,
        message_lines,
    }
}

/// The lines whose `message.id` is `id`. The text check skips most lines
/// without parsing them; long lines are common.
fn lines_of_message(lines: &[String], id: &str) -> Vec<u32> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains(id))
        .filter(|(_, l)| {
            serde_json::from_str::<Value>(l)
                .ok()
                .and_then(|v| {
                    v.pointer("/message/id")
                        .and_then(Value::as_str)
                        .map(|x| x == id)
                })
                .unwrap_or(false)
        })
        .map(|(i, _)| i as u32 + 1)
        .collect()
}

#[derive(Deserialize)]
struct RawLine<'a> {
    #[serde(borrow)]
    message: Option<RawMessage<'a>>,
}

#[derive(Deserialize)]
struct RawMessage<'a> {
    #[serde(borrow)]
    content: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct RawToolUse<'a> {
    #[serde(borrow)]
    input: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct RawToolResult<'a> {
    #[serde(borrow)]
    content: Option<&'a RawValue>,
}

/// The content blocks, from the line's text so that keys keep their order.
fn blocks(m: Option<&Value>, text: &str) -> Vec<Block> {
    let Some(content) = m.and_then(|m| m.get("content")) else {
        return Vec::new();
    };
    if let Value::String(s) = content {
        return vec![Block::Text(s.clone())];
    }
    let raw: Vec<&RawValue> = serde_json::from_str::<RawLine>(text)
        .ok()
        .and_then(|l| l.message?.content)
        .and_then(|c| serde_json::from_str(c.get()).ok())
        .unwrap_or_default();
    let Some(values) = content.as_array() else {
        return Vec::new();
    };
    values
        .iter()
        .zip(raw.iter().map(|r| r.get()).chain(std::iter::repeat("")))
        .map(|(b, raw)| block(b, raw))
        .collect()
}

fn block(b: &Value, raw: &str) -> Block {
    let kind = b.get("type").and_then(Value::as_str).unwrap_or("");
    let text = |k: &str| str_at(b, k).unwrap_or_default();
    match kind {
        "text" => Block::Text(text("text")),
        "thinking" => Block::Thinking(text("thinking")),
        "tool_use" => {
            let input = serde_json::from_str::<RawToolUse>(raw)
                .ok()
                .and_then(|r| r.input)
                .map(|i| pretty_json(i.get()))
                .unwrap_or_default();
            Block::ToolUse {
                id: text("id"),
                name: text("name"),
                input,
            }
        }
        "tool_result" => Block::ToolResult {
            tool_use_id: text("tool_use_id"),
            content: result_content(b.get("content"), raw),
            is_error: b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
        },
        other => Block::Other {
            kind: other.to_string(),
            json: pretty_json(raw),
        },
    }
}

/// A tool result's content: text parts as they are, other parts as indented
/// JSON taken from `raw`, the block's text.
fn result_content(c: Option<&Value>, raw: &str) -> String {
    let raw_content = serde_json::from_str::<RawToolResult>(raw)
        .ok()
        .and_then(|r| r.content);
    match c {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => {
            let raw_parts: Vec<&RawValue> = raw_content
                .and_then(|c| serde_json::from_str(c.get()).ok())
                .unwrap_or_default();
            parts
                .iter()
                .enumerate()
                .map(
                    |(i, p)| match (p.get("type").and_then(Value::as_str), p.get("text")) {
                        (Some("text"), Some(Value::String(s))) => s.clone(),
                        _ => pretty_json(raw_parts.get(i).map_or("", |r| r.get())),
                    },
                )
                .collect::<Vec<_>>()
                .join(
                    "
",
                )
        }
        Some(_) => pretty_json(raw_content.map_or("", |r| r.get())),
    }
}

fn usage(u: &Value) -> Option<LineUsage> {
    let n = |k: &str| u.get(k).and_then(Value::as_u64);
    let split = |k: &str| {
        u.get("cache_creation")
            .and_then(|c| c.get(k))
            .and_then(Value::as_u64)
    };
    Some(LineUsage {
        input: n("input_tokens")?,
        output: n("output_tokens")?,
        cache_read: n("cache_read_input_tokens")?,
        cache_write: n("cache_creation_input_tokens")?,
        cache_write_5m: split("ephemeral_5m_input_tokens"),
        cache_write_1h: split("ephemeral_1h_input_tokens"),
    })
}

fn str_at(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

/// The Claude Code version of the nearest line before `ix` that has one.
fn version_before(lines: &[String], ix: usize) -> Option<String> {
    lines[..ix]
        .iter()
        .rev()
        .filter(|l| l.contains("\"version\""))
        .find_map(|l| str_at(&serde_json::from_str::<Value>(l).ok()?, "version"))
}

/// Indents JSON text two spaces per level, one value per line. Works on the
/// text, so keys keep their order and numbers keep their spelling.
pub fn pretty_json(text: &str) -> String {
    fn newline(out: &mut String, depth: usize) {
        out.push('\n');
        for _ in 0..depth {
            out.push_str("  ");
        }
    }
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    let mut depth = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                let mut escaped = false;
                for c in chars.by_ref() {
                    out.push(c);
                    if escaped {
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == '"' {
                        break;
                    }
                }
            }
            '{' | '[' => {
                while chars.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                    chars.next();
                }
                let close = if c == '{' { '}' } else { ']' };
                out.push(c);
                if chars.peek() == Some(&close) {
                    chars.next();
                    out.push(close);
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_ascii_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::read_lines;
    use std::path::Path;

    fn fixture(name: &str) -> (Arc<str>, Vec<String>) {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/claude/projects/-work-alpha")
            .join(name);
        let lines = read_lines(&p).unwrap();
        (p.to_string_lossy().into(), lines)
    }

    fn facts_of(name: &str, line: u32) -> LineFacts {
        let (f, lines) = fixture(name);
        match line_detail(f, &lines, line).unwrap().parse {
            LineParse::Parsed(f) => *f,
            LineParse::Unparsed { reason, .. } => panic!("unparsed: {reason}"),
        }
    }

    #[test]
    fn assistant_line_has_its_model_blocks_and_usage() {
        // Line 5 is the third line of a message split over lines 3 to 5.
        let f = facts_of("s-orchestrator.jsonl", 5);
        assert_eq!(f.line_type, "assistant");
        assert_eq!(f.timestamp.as_deref(), Some("2026-11-02T09:00:03.800Z"));
        assert_eq!(f.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(
            f.message_id.as_deref(),
            Some("msg_7c53604291c2d9a6e2d5168b")
        );
        assert_eq!(
            f.uuid.as_deref(),
            Some("c34c5354-dc6a-05b2-e400-01ac4f03f254")
        );
        assert_eq!(
            f.parent_uuid.as_deref(),
            Some("a119d34f-cb65-1f05-01fc-ef08b29f0ba5")
        );
        assert_eq!(f.agent_id, None);
        assert_eq!(
            f.blocks,
            vec![Block::ToolUse {
                id: "toolu_b3df1bcba30e6dfd7f0d83af".into(),
                name: "Read".into(),
                input: "{\n  \"file_path\": \"/work/alpha/src/parser.rs\"\n}".into(),
            }]
        );
        assert_eq!(
            f.usage,
            Some(LineUsage {
                input: 10,
                output: 120,
                cache_read: 0,
                cache_write: 2000,
                cache_write_5m: Some(2000),
                cache_write_1h: Some(0),
            })
        );
        assert_eq!(f.message_lines, vec![3, 4, 5]);
        assert_eq!(f.counted_line(), Some(5));
        let first = facts_of("s-orchestrator.jsonl", 3);
        assert_eq!(first.blocks, vec![Block::Thinking(String::new())]);
        assert_eq!(first.message_lines, vec![3, 4, 5]);
        assert_eq!(
            facts_of("s-orchestrator.jsonl", 4).blocks,
            vec![Block::Text("Reading the parser first.".into())]
        );
    }

    #[test]
    fn user_lines_have_text_or_tool_results() {
        let prompt = facts_of("s-orchestrator.jsonl", 2);
        assert_eq!(prompt.line_type, "user");
        assert!(matches!(prompt.blocks.as_slice(), [Block::Text(_)]));
        assert!(prompt.message_lines.is_empty());
        assert_eq!(prompt.usage, None);
        let result = facts_of("s-orchestrator.jsonl", 6);
        assert_eq!(
            result.blocks,
            vec![Block::ToolResult {
                tool_use_id: "toolu_b3df1bcba30e6dfd7f0d83af".into(),
                content: "fn parse() {}".into(),
                is_error: false,
            }]
        );
    }

    #[test]
    fn subagent_lines_name_their_agent() {
        let f = facts_of("s-orchestrator/subagents/agent-a7fe5f50bb9800f6d.jsonl", 1);
        assert_eq!(f.agent_id.as_deref(), Some("a7fe5f50bb9800f6d"));
        assert_eq!(f.parent_uuid, None);
    }

    #[test]
    fn known_metadata_is_parsed_without_blocks() {
        let f = facts_of("s-orchestrator.jsonl", 1);
        assert_eq!(f.line_type, "custom-title");
        assert!(f.blocks.is_empty());
        assert_eq!(f.usage, None);
    }

    #[test]
    fn tool_result_parts_and_errors() {
        let lines = vec![
            r#"{"type":"user","uuid":"u","timestamp":"2026-11-02T09:00:00Z","version":"2","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":[{"type":"text","text":"a"},{"type":"image","source":{"z":1,"a":2}},{"type":"text","text":"b"}]}]}}"#.to_string(),
        ];
        let LineParse::Parsed(f) = line_detail("x".into(), &lines, 1).unwrap().parse else {
            panic!()
        };
        assert_eq!(
            f.blocks,
            vec![Block::ToolResult {
                tool_use_id: "t1".into(),
                content: "a\n{\n  \"type\": \"image\",\n  \"source\": {\n    \"z\": 1,\n    \"a\": 2\n  }\n}\nb".into(),
                is_error: true,
            }]
        );
    }

    #[test]
    fn other_blocks_keep_their_key_order() {
        let lines = vec![
            r#"{"type":"user","uuid":"u","timestamp":"2026-11-02T09:00:00Z","version":"2","message":{"role":"user","content":[{"type":"image","z":1,"a":[]}]}}"#.to_string(),
        ];
        let LineParse::Parsed(f) = line_detail("x".into(), &lines, 1).unwrap().parse else {
            panic!()
        };
        assert_eq!(
            f.blocks,
            vec![Block::Other {
                kind: "image".into(),
                json: "{\n  \"type\": \"image\",\n  \"z\": 1,\n  \"a\": []\n}".into(),
            }]
        );
    }

    #[test]
    fn unknown_lines_are_unparsed_with_a_version() {
        let lines: Vec<String> = [
            r#"{"type":"user","uuid":"u","timestamp":"2026-11-02T09:00:00Z","version":"2.1.317","message":{"role":"user","content":"hi"}}"#,
            r#"{"type":"brand-new-meta","sessionId":"s"}"#,
            r#"{"type":"assistant-v2","uuid":"u2","version":"3.0.0","message":{"content":[]}}"#,
            r#"{"type":"assistant","uuid":"u3","timestamp":"2026-11-02T09:00:01Z","version":"9.0.0","message":{"id":"m","model":"x","content":[]}}"#,
            "{not json",
        ]
        .map(String::from)
        .to_vec();
        let un = |line| match line_detail("x".into(), &lines, line).unwrap().parse {
            LineParse::Unparsed { version, reason } => (version, reason),
            LineParse::Parsed(_) => panic!("line {line} parsed"),
        };
        assert_eq!(
            un(2),
            (
                Some("2.1.317".into()),
                "unknown line type \"brand-new-meta\"".into()
            )
        );
        assert_eq!(
            un(3),
            (
                Some("3.0.0".into()),
                "unknown line type \"assistant-v2\"".into()
            )
        );
        let (v, reason) = un(4);
        assert_eq!(v.as_deref(), Some("9.0.0"));
        assert!(reason.contains("usage"), "{reason}");
        assert_eq!(
            un(5),
            (Some("9.0.0".into()), "line 5 is not valid JSON".into())
        );
        // Not JSON: the raw text is the line itself.
        assert_eq!(line_detail("x".into(), &lines, 5).unwrap().raw, "{not json");
        assert!(line_detail("x".into(), &lines, 6).is_none());
        assert!(line_detail("x".into(), &lines, 0).is_none());
    }

    #[test]
    fn raw_json_is_indented_in_line_order() {
        assert_eq!(
            pretty_json(r#"{"b":1,"a":{"s":"x,{\"y\":[]}","e":{},"l":[1, 2.50]}}"#),
            "{\n  \"b\": 1,\n  \"a\": {\n    \"s\": \"x,{\\\"y\\\":[]}\",\n    \"e\": {},\n    \"l\": [\n      1,\n      2.50\n    ]\n  }\n}"
        );
        let (f, lines) = fixture("s-orchestrator.jsonl");
        let d = line_detail(f, &lines, 5).unwrap();
        assert!(d.raw.starts_with("{\n  \"parentUuid\": "), "{}", d.raw);
        // Indenting changes only whitespace outside strings.
        let squeeze = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        assert_eq!(squeeze(&d.raw), squeeze(&lines[4]));
    }
}
