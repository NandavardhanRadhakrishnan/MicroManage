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
