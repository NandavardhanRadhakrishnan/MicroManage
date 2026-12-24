//! Rows of the `events` table, which search runs over. One row per inbound
//! message, tool call, tool result and API response, each with its line.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Transaction, params};

use super::FileRow;
use crate::detect::call_key;
use crate::discovery::split_worktree_slug;
use crate::run::{ORCHESTRATOR, read_meta};
use crate::transcript::{Event, Origin, Permission, ToolResult, ToolUse, Transcript, Usage};

/// Longest text kept per row for search, in characters.
const MAX_TEXT: usize = 2000;

fn clip(s: &str) -> Option<String> {
    if s.is_empty() {
        return None;
    }
    Some(s.chars().take(MAX_TEXT).collect())
}

fn origin_name(o: &Origin) -> String {
    match o {
        Origin::Human => "human".into(),
        Origin::Coordinator => "coordinator".into(),
        Origin::TaskNotification { .. } => "task-notification".into(),
        Origin::Peer { .. } => "peer".into(),
        Origin::Meta => "meta".into(),
        Origin::Other(k) => k.clone(),
    }
}

/// The searchable target of a call: its call key target with parts joined by spaces.
fn target(u: &ToolUse) -> Option<String> {
    call_key(u).map(|k| k.target.replace('\u{1f}', " ").trim().to_string())
}

/// Every string in a tool input cut to [`MAX_TEXT`] characters. Write and Edit
/// inputs carry whole files, which would multiply the index size.
fn clip_input(v: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value as J;
    match v {
        J::String(s) if s.chars().count() > MAX_TEXT => {
            J::String(s.chars().take(MAX_TEXT).collect())
        }
        J::Array(a) => J::Array(a.iter().map(clip_input).collect()),
        J::Object(o) => J::Object(o.iter().map(|(k, v)| (k.clone(), clip_input(v))).collect()),
        v => v.clone(),
    }
}

fn permission_name(p: Permission) -> &'static str {
    match p {
        Permission::Config => "config",
        Permission::AskedUser => "user",
    }
}

/// The columns of one row beyond those every row of a file shares.
#[derive(Default)]
struct Row<'a> {
    line: u32,
    kind: &'static str,
    tool: Option<&'a str>,
    target: Option<String>,
    model: Option<&'a str>,
    origin: Option<String>,
    ts: i64,
    text: Option<String>,
    message_id: Option<&'a str>,
    /// The tool call this row belongs to, for call and result facts.
    call_id: Option<&'a str>,
    stop_reason: Option<&'a str>,
    usage: Option<Usage>,
    input: Option<String>,
}

pub(super) fn write(tx: &Transaction, row: &FileRow, t: &Transcript) -> rusqlite::Result<()> {
    let agent_type = match (&row.agent_id, &row.meta_path) {
        (None, _) => ORCHESTRATOR.to_string(),
        (Some(_), Some(m)) => read_meta(Path::new(m))
            .map(|m| m.agent_type)
            .unwrap_or_else(|_| "unknown".into()),
        (Some(_), None) => "unknown".into(),
    };
    let project = split_worktree_slug(&row.project).0.to_string();
    // tool_use id -> (the call, the message it was in). A result carries its call's
    // message id, so a copied call's result is left out with the call.
    let calls: HashMap<&str, (&ToolUse, &str)> = t
        .responses()
        .flat_map(|r| {
            r.tool_uses
                .iter()
                .map(move |u| (u.id.as_str(), (u, r.message_id.as_str())))
        })
        .collect();
    // Call and result facts go on both the call's row and its result's row.
    let results: HashMap<&str, &ToolResult> = t
        .tool_results()
        .map(|r| (r.tool_use_id.as_str(), r))
        .collect();
    let durations: HashMap<_, _> = t
        .tool_results()
        .filter_map(|r| {
            let (call, _) = calls.get(r.tool_use_id.as_str())?;
            let elapsed = r.at.ts.checked_sub(call.at.ts)?;
            (elapsed >= 0).then_some((call.id.as_str(), elapsed))
        })
        .collect();
    let mut ins = tx.prepare(
        "INSERT INTO events (path, line, session_id, agent_id, agent_type, project, kind, tool,
                             target, model, origin, ts, text, message_id, duration_ms,
                             is_error, permission, stop_reason, branch, version, result_chars,
                             usage_input, usage_output, usage_cache_read, usage_cache_write,
                             usage_thinking, input)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                 ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27)",
    )?;
    let mut put = |r: Row| {
        let result = r.call_id.and_then(|id| results.get(id));
        let u = r.usage;
        ins.execute(params![
            row.path,
            r.line,
            row.session_id,
            row.agent_id,
            agent_type,
            project,
            r.kind,
            r.tool,
            r.target,
            r.model,
            r.origin,
            r.ts,
            r.text,
            r.message_id,
            r.call_id.and_then(|id| durations.get(id)),
            result.map(|x| if x.is_error { "true" } else { "false" }),
            result.and_then(|x| x.permission).map(permission_name),
            r.stop_reason,
            t.branch_of(r.line),
            t.version_of(r.line),
            result.map(|x| x.chars as i64),
            u.map(|u| u.input as i64),
            u.map(|u| u.output as i64),
            u.map(|u| u.cache_read as i64),
            u.map(|u| u.cache_write as i64),
            u.and_then(|u| u.thinking).map(|n| n as i64),
            r.input,
        ])
        .map(|_| ())
    };
    for e in &t.events {
        match e {
            Event::User(m) => put(Row {
                line: m.at.line.line,
                kind: "user",
                origin: Some(origin_name(&m.origin)),
                ts: m.at.ts,
                text: clip(&m.text),
                ..Row::default()
            })?,
            Event::ToolResult(r) => {
                let call = calls.get(r.tool_use_id.as_str());
                put(Row {
                    line: r.at.line.line,
                    kind: "tool_result",
                    tool: call.map(|(u, _)| u.name.as_str()),
                    target: call.and_then(|(u, _)| target(u)),
                    ts: r.at.ts,
                    message_id: call.map(|(_, m)| *m),
                    call_id: Some(&r.tool_use_id),
                    ..Row::default()
                })?
            }
            Event::Response(r) => {
                let first = &r.lines[0];
                put(Row {
                    line: first.line.line,
                    kind: "response",
                    model: Some(&r.model),
                    ts: first.ts,
                    text: clip(&r.text),
                    message_id: Some(&r.message_id),
                    stop_reason: r.stop_reason.as_deref(),
                    usage: Some(r.usage),
                    ..Row::default()
                })?;
                for u in &r.tool_uses {
                    put(Row {
                        line: u.at.line.line,
                        kind: "tool_use",
                        tool: Some(&u.name),
                        target: target(u),
                        model: Some(&r.model),
                        ts: u.at.ts,
                        message_id: Some(&r.message_id),
                        call_id: Some(&u.id),
                        input: serde_json::to_string(&clip_input(&u.input)).ok(),
                        ..Row::default()
                    })?;
                }
            }
        }
    }
    Ok(())
}
