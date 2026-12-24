//! Developer check: for every subagent in a real folder, say whether its brief
//! is found in its own requests and whether its handbacks reach the parent.
//! It prints counts, sizes, ids and the kind of character that differs, never
//! transcript text, so its output can be shared. Never used by tests.
//!
//! cargo run -p micromanage-core --release --example handoff_check -- <projects_dir> [session_id]

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use micromanage_core::handoff::{Which, handoffs};
use micromanage_core::index::Index;
use micromanage_core::item_text::item_text;
use micromanage_core::lifetime::ItemKind;
use micromanage_core::lifetime_page::load_page;
use micromanage_core::source::read_lines;
use micromanage_core::transcript::Origin;

/// A character, named without giving away the text around it.
fn kind(c: Option<char>) -> String {
    match c {
        None => "end".into(),
        Some(c) if c.is_whitespace() || c.is_control() => format!("{:?}", c),
        Some(c) if c.is_alphabetic() => "letter".into(),
        Some(c) if c.is_ascii_digit() => "digit".into(),
        Some(c) => format!("{:?}", c),
    }
}

/// Where two texts first differ, from the start and from the end.
fn differ(a: &str, b: &str) -> String {
    let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let start = x.iter().zip(&y).take_while(|(p, q)| p == q).count();
    let end = x
        .iter()
        .rev()
        .zip(y.iter().rev())
        .take_while(|(p, q)| p == q)
        .count();
    format!(
        "same for {start} chars from the start (then item {} / brief {}), {end} from the end (then item {} / brief {})",
        kind(x.get(start).copied()),
        kind(y.get(start).copied()),
        kind(x.len().checked_sub(end + 1).map(|i| x[i])),
        kind(y.len().checked_sub(end + 1).map(|i| y[i])),
    )
}

/// Every string in `v` that holds `needle`: its JSON path and the text before
/// the needle, with digits masked. That text is the wrapper the tool adds.
fn holders(v: &serde_json::Value, needle: &str, path: String, out: &mut Vec<(String, String)>) {
    match v {
        serde_json::Value::String(t) => {
            if let Some(at) = t.find(needle) {
                let before: String = t[..at]
                    .chars()
                    .rev()
                    .take(80)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .map(|c| if c.is_ascii_digit() { '#' } else { c })
                    .collect();
                out.push((path, before));
            }
        }
        serde_json::Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                holders(x, needle, format!("{path}[{i}]"), out);
            }
        }
        serde_json::Value::Object(o) => {
            for (k, x) in o {
                holders(x, needle, format!("{path}.{k}"), out);
            }
        }
        _ => {}
    }
}

/// Where each handback call's message is in the parent's file.
fn trace_handbacks(s: &micromanage_core::run::Session, i: usize) {
    let a = &s.agents[i];
    let Some(p) = a.parent.map(|p| &s.agents[p]) else {
        return;
    };
    let Ok(lines) = read_lines(std::path::Path::new(&*p.transcript.file)) else {
        println!("    parent file not read");
        return;
    };
    let launch = p.transcript.tool_results().find(|r| {
        a.spawn
            .as_ref()
            .is_some_and(|sp| sp.tool_use.id == r.tool_use_id)
    });
    println!(
        "    Agent result: {}",
        match launch {
            None => "none".to_string(),
            Some(r) => format!(
                "line {}, async {:?}",
                r.at.line.line,
                r.agent.as_ref().map(|l| l.is_async)
            ),
        }
    );
    for (n, u) in a.handbacks.iter().enumerate() {
        let message = u.input_str("message").unwrap_or_default();
        let head: String = message.trim().chars().take(30).collect();
        print!(
            "    handback call {} ({} chars, child line {}):",
            n + 1,
            message.chars().count(),
            u.at.line.line
        );
        if head.chars().count() < 10 {
            println!(" message too short to trace");
            continue;
        }
        let mut any = false;
        for (k, line) in lines.iter().enumerate() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let mut out = Vec::new();
            holders(&v, &head, String::new(), &mut out);
            for (path, before) in out {
                any = true;
                println!(
                    "\n      parent line {} type {:?} isMeta {:?} origin {:?} later than the call {:?}; at {path}, after {before:?}",
                    k + 1,
                    v["type"].as_str().unwrap_or("?"),
                    v["isMeta"].as_bool(),
                    v["origin"]["kind"].as_str(),
                    v["timestamp"]
                        .as_str()
                        .and_then(micromanage_core::time::parse_ts)
                        .map(|t| t >= u.at.ts),
                );
            }
        }
        if !any {
            println!(" not in the parent's file");
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(
        args.next()
            .expect("usage: handoff_check <projects_dir> [session_id]"),
    );
    let only = args.next();
    let mut index = Index::open_in_memory().unwrap();
    index
        .update(&root, &AtomicBool::new(false), &|_| {})
        .unwrap();
    for s in index.sessions().unwrap() {
        if only.as_ref().is_some_and(|id| *id != s.session_id) || s.agents.len() < 2 {
            continue;
        }
        println!("session {}", s.session_id);
        for (i, a) in s.agents.iter().enumerate().skip(1) {
            let id = a.agent_id.clone().unwrap_or_default();
            let background = a.spawn.as_ref().map(|sp| sp.background);
            println!(
                "  agent {i} {} id {id} background {background:?} handback calls {}",
                a.agent_type,
                a.handbacks.len()
            );
            // Brief: is the receiver's request item for it found?
            match (&a.brief, load_page(&s, i)) {
                (None, _) => println!("    brief: none in the transcript"),
                (_, Err(e)) => println!("    brief: page not read: {e}"),
                (Some(b), Ok(page)) => {
                    let brief = b.text.as_str();
                    let as_message = page.life.items.iter().any(|it| {
                        matches!(it.kind, ItemKind::Message(_))
                            && it.message.as_ref() == Some(&b.at.line)
                    });
                    println!(
                        "    brief: {} chars, origin {:?}, found as its message item: {as_message}",
                        brief.chars().count(),
                        b.origin
                    );
                    let head: String = brief.trim().chars().take(40).collect();
                    for (row, it) in page.life.items.iter().enumerate() {
                        if !matches!(it.kind, ItemKind::Note | ItemKind::Message(_)) {
                            continue;
                        }
                        let Ok(Some(text)) = item_text(&page, row) else {
                            continue;
                        };
                        let text: Vec<&str> = text.lines.iter().map(|l| l.text.as_str()).collect();
                        let text = text.join("\n");
                        if head.is_empty() || !text.contains(&head) {
                            continue;
                        }
                        let kind = match it.kind {
                            ItemKind::Note => "note",
                            _ => "message",
                        };
                        println!(
                            "    a {kind} at step {} holds its start: {} chars, equal {}, equal when trimmed {}; {}",
                            it.first + 1,
                            it.chars,
                            text == brief,
                            text.trim() == brief.trim(),
                            differ(&text, brief)
                        );
                    }
                }
            }
            // Handbacks: what the parent got.
            if let Some(p) = a.parent.map(|p| &s.agents[p]) {
                let mut notices = 0;
                let mut ids = Vec::new();
                let mut mentions = 0;
                for u in p.transcript.user_messages() {
                    if let Origin::TaskNotification { task_id } = &u.origin {
                        notices += 1;
                        ids.push(match task_id {
                            Some(t) if *t == id => "this agent".to_string(),
                            Some(t) => format!("other id ({} chars)", t.chars().count()),
                            None => "no id".to_string(),
                        });
                    }
                    if !id.is_empty() && u.text.contains(&id) {
                        mentions += 1;
                    }
                }
                let results = p
                    .transcript
                    .tool_results()
                    .filter(|r| r.agent.as_ref().is_some_and(|x| x.agent_id == id))
                    .count();
                println!(
                    "    parent: {notices} task notifications {ids:?}; user lines naming this id {mentions}; tool results from this agent {results}"
                );
            }
            trace_handbacks(&s, i);
            let found: Vec<String> = handoffs(&s, i)
                .iter()
                .map(|h| {
                    let w = match h.which {
                        Which::Brief => "brief".to_string(),
                        Which::FollowUp(n) => format!("follow-up {}", n + 1),
                        Which::Handback(n) => format!("handback {}", n + 1),
                    };
                    format!(
                        "{w} sent {:?} arrived {:?}",
                        h.sent.map(|x| x + 1),
                        h.arrived.map(|x| x + 1)
                    )
                })
                .collect();
            println!("    handoffs found: {found:?}");
        }
    }
}
