//! Rows of the `events` table, which search runs over. One row per inbound
//! message, tool call, tool result and API response, each with its line.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Transaction, params};

use super::FileRow;
use crate::detect::call_key;
use crate::discovery::split_worktree_slug;
use crate::run::{ORCHESTRATOR, read_meta};
use crate::transcript::{Event, Origin, ToolUse, Transcript};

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
        Origin::Peer => "peer".into(),
        Origin::Meta => "meta".into(),
        Origin::Other(k) => k.clone(),
    }
}

/// The searchable target of a call: its call key target with parts joined by spaces.
fn target(u: &ToolUse) -> Option<String> {
    call_key(u).map(|k| k.target.replace('\u{1f}', " ").trim().to_string())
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
    let durations: HashMap<_, _> = t
        .events
        .iter()
        .filter_map(|e| {
            let Event::ToolResult(r) = e else { return None };
            let (call, _) = calls.get(r.tool_use_id.as_str())?;
            let elapsed = r.at.ts.checked_sub(call.at.ts)?;
            (elapsed >= 0).then_some((call.id.as_str(), elapsed))
        })
        .collect();
    let mut ins = tx.prepare(
        "INSERT INTO events (path, line, session_id, agent_id, agent_type, project, kind, tool,
                             target, model, origin, ts, text, message_id, duration_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
    )?;
    let mut put = |line: u32,
                   kind: &str,
                   tool: Option<&str>,
                   target: Option<String>,
                   model: Option<&str>,
                   origin: Option<String>,
                   ts: i64,
                   text: Option<String>,
                   message_id: Option<&str>,
                   call_id: Option<&str>| {
        ins.execute(params![
            row.path,
            line,
            row.session_id,
            row.agent_id,
            agent_type,
            project,
            kind,
            tool,
            target,
            model,
            origin,
            ts,
            text,
            message_id,
            call_id.and_then(|id| durations.get(id))
        ])
        .map(|_| ())
    };
    for e in &t.events {
        match e {
            Event::User(m) => put(
                m.at.line.line,
                "user",
                None,
                None,
                None,
                Some(origin_name(&m.origin)),
                m.at.ts,
                clip(&m.text),
                None,
                None,
            )?,
            Event::ToolResult(r) => {
                let call = calls.get(r.tool_use_id.as_str());
                put(
                    r.at.line.line,
                    "tool_result",
                    call.map(|(u, _)| u.name.as_str()),
                    call.and_then(|(u, _)| target(u)),
                    None,
                    None,
                    r.at.ts,
                    None,
                    call.map(|(_, m)| *m),
                    Some(&r.tool_use_id),
                )?
            }
            Event::Response(r) => {
                let first = &r.lines[0];
                put(
                    first.line.line,
                    "response",
                    None,
                    None,
                    Some(&r.model),
                    None,
                    first.ts,
                    clip(&r.text),
                    Some(&r.message_id),
                    None,
                )?;
                for u in &r.tool_uses {
                    put(
                        u.at.line.line,
                        "tool_use",
                        Some(&u.name),
                        target(u),
                        Some(&r.model),
                        None,
                        u.at.ts,
                        None,
                        Some(&r.message_id),
                        Some(&u.id),
                    )?;
                }
            }
        }
    }
    Ok(())
}
