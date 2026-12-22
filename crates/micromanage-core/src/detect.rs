//! Delegation flags. Every flag is an exact match on tool and target, and links
//! to both calls. Nothing here judges whether instructions were too broad or a
//! task was misunderstood; that is left to the user.
//!
//! - **Rediscovery:** a child repeats a read, search or fetch that its parent had
//!   finished before spawning it.
//! - **Sibling overlap:** children of the same parent make the same call or touch
//!   the same file. The later call is flagged against the earliest matching call
//!   of another sibling.
//! - **Repeated work:** after a child's handback (or its result, if it never
//!   handed back), the parent makes a call the child made; or the parent spawns
//!   the same agent type again with an identical description or prompt.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::run::Session;
use crate::time::Ts;
use crate::transcript::ToolUse;

/// Separates the parts of a multi-field target. It cannot occur in a path or pattern.
const SEP: char = '\u{1f}';
/// Tools whose repeats count as rediscovery.
const LOOKUP_TOOLS: &[&str] = &["Read", "Grep", "Glob", "WebFetch", "WebSearch"];
const FILE_TOOLS: &[&str] = &["Read", "Edit", "Write", "NotebookEdit"];

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CallKey {
    pub tool: String,
    pub target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FlagKind {
    Rediscovery,
    SiblingOverlap,
    RepeatedWork,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    pub kind: FlagKind,
    /// The agent whose call is flagged (index into `Session::agents`).
    pub agent: usize,
    pub call: ToolUse,
    pub other_agent: usize,
    pub other_call: ToolUse,
    /// What matched: the call key's target, a file path, or `spawn:<type>`.
    pub key: String,
}

/// Only `\` is turned into `/`. Nothing else is normalised.
fn path(p: &str) -> String {
    p.replace('\\', "/")
}

/// The tool and target of a call that can be compared exactly, if any.
pub fn call_key(u: &ToolUse) -> Option<CallKey> {
    let s = |k: &str| u.input_str(k);
    let opt = |k: &str| s(k).unwrap_or_default();
    let target = match u.name.as_str() {
        "Read" | "Edit" | "Write" | "NotebookEdit" => {
            path(s("file_path").or_else(|| s("notebook_path"))?)
        }
        "Grep" => format!(
            "{}{SEP}{}{SEP}{}",
            s("pattern")?,
            path(opt("path")),
            opt("glob")
        ),
        "Glob" => format!("{}{SEP}{}", s("pattern")?, path(opt("path"))),
        "WebFetch" => s("url")?.to_string(),
        "WebSearch" => s("query")?.to_string(),
        "Bash" | "PowerShell" => s("command")?.to_string(),
        _ => return None,
    };
    Some(CallKey {
        tool: u.name.clone(),
        target,
    })
}

/// The file a file tool reads or writes.
pub fn touched_file(u: &ToolUse) -> Option<String> {
    if !FILE_TOOLS.contains(&u.name.as_str()) {
        return None;
    }
    u.input_str("file_path")
        .or_else(|| u.input_str("notebook_path"))
        .map(path)
}

/// Every flag in the session, sorted by agent, call time and kind.
pub fn detect(session: &Session) -> Vec<Flag> {
    let mut flags = Vec::new();
    rediscovery(session, &mut flags);
    sibling_overlap(session, &mut flags);
    repeated_work(session, &mut flags);
    flags.sort_by(|a, b| {
        (a.agent, a.call.at.ts, a.call.at.line.line, a.kind, &a.key).cmp(&(
            b.agent,
            b.call.at.ts,
            b.call.at.line.line,
            b.kind,
            &b.key,
        ))
    });
    flags
}

fn order(u: &ToolUse) -> (Ts, u32) {
    (u.at.ts, u.at.line.line)
}

/// When each call of an agent got its result.
fn result_times(session: &Session, agent: usize) -> HashMap<&str, Ts> {
    session.agents[agent]
        .transcript
        .tool_results()
        .map(|r| (r.tool_use_id.as_str(), r.at.ts))
        .collect()
}

fn rediscovery(session: &Session, flags: &mut Vec<Flag>) {
    for (c, child) in session.agents.iter().enumerate() {
        let (Some(p), Some(spawn)) = (child.parent, child.spawn.as_ref()) else {
            continue;
        };
        let done = result_times(session, p);
        // Parent lookups finished before the spawn, earliest call per key.
        let mut before: BTreeMap<CallKey, &ToolUse> = BTreeMap::new();
        for u in session.agents[p].transcript.tool_uses() {
            if !LOOKUP_TOOLS.contains(&u.name.as_str()) {
                continue;
            }
            let finished_before = done
                .get(u.id.as_str())
                .is_some_and(|&t| t < spawn.tool_use.at.ts);
            if let (true, Some(k)) = (finished_before, call_key(u)) {
                before.entry(k).or_insert(u);
            }
        }
        for u in child
            .transcript
            .tool_uses()
            .filter(|u| LOOKUP_TOOLS.contains(&u.name.as_str()))
        {
            let Some(k) = call_key(u) else { continue };
            if let Some(parent_call) = before.get(&k) {
                flags.push(Flag {
                    kind: FlagKind::Rediscovery,
                    agent: c,
                    call: u.clone(),
                    other_agent: p,
                    other_call: (*parent_call).clone(),
                    key: k.target,
                });
            }
        }
    }
}

fn sibling_overlap(session: &Session, flags: &mut Vec<Flag>) {
    for parent in &session.agents {
        if parent.children.len() < 2 {
            continue;
        }
        // match string -> calls (child, call) from every sibling
        let mut groups: BTreeMap<(u8, String), Vec<(usize, &ToolUse)>> = BTreeMap::new();
        for &c in &parent.children {
            for u in session.agents[c].transcript.tool_uses() {
                if let Some(k) = call_key(u) {
                    groups
                        .entry((0, format!("{}{SEP}{}", k.tool, k.target)))
                        .or_default()
                        .push((c, u));
                }
                if let Some(f) = touched_file(u) {
                    groups.entry((1, f)).or_default().push((c, u));
                }
            }
        }
        let mut flagged: std::collections::HashSet<&str> = Default::default();
        for ((kind, key), mut calls) in groups {
            calls.sort_by_key(|(_, u)| order(u));
            for (i, &(c, u)) in calls.iter().enumerate() {
                let Some(&(oc, ou)) = calls[..i].iter().find(|(oc, _)| *oc != c) else {
                    continue;
                };
                if !flagged.insert(&u.id) {
                    continue;
                }
                let key = if kind == 0 {
                    key.split_once(SEP)
                        .map_or(key.clone(), |(_, t)| t.to_string())
                } else {
                    key.clone()
                };
                flags.push(Flag {
                    kind: FlagKind::SiblingOverlap,
                    agent: c,
                    call: u.clone(),
                    other_agent: oc,
                    other_call: ou.clone(),
                    key,
                });
            }
        }
    }
}

fn repeated_work(session: &Session, flags: &mut Vec<Flag>) {
    for (p, parent) in session.agents.iter().enumerate() {
        let done = result_times(session, p);
        for &c in &parent.children {
            let child = &session.agents[c];
            let Some(spawn) = child.spawn.as_ref() else {
                continue;
            };
            let after = child
                .handbacks
                .iter()
                .map(|h| h.at.ts)
                .min()
                .or_else(|| done.get(spawn.tool_use.id.as_str()).copied());
            let Some(after) = after else { continue };
            let mut child_calls: BTreeMap<CallKey, &ToolUse> = BTreeMap::new();
            for u in child.transcript.tool_uses() {
                if let Some(k) = call_key(u) {
                    child_calls.entry(k).or_insert(u);
                }
            }
            for u in parent.transcript.tool_uses().filter(|u| u.at.ts > after) {
                let Some(k) = call_key(u) else { continue };
                if let Some(cu) = child_calls.get(&k) {
                    flags.push(Flag {
                        kind: FlagKind::RepeatedWork,
                        agent: p,
                        call: u.clone(),
                        other_agent: c,
                        other_call: (*cu).clone(),
                        key: k.target,
                    });
                }
            }
        }
        // The same agent type spawned again for the same work.
        let spawned_by: HashMap<&str, usize> = parent
            .children
            .iter()
            .filter_map(|&c| {
                session.agents[c]
                    .spawn
                    .as_ref()
                    .map(|s| (s.tool_use.id.as_str(), c))
            })
            .collect();
        let mut spawns: Vec<&ToolUse> = parent
            .transcript
            .tool_uses()
            .filter(|u| u.name == "Agent" || u.name == "Task")
            .collect();
        spawns.sort_by_key(|u| order(u));
        for (i, later) in spawns.iter().enumerate() {
            let same = |a: &ToolUse, k: &str| {
                a.input_str(k).is_some() && a.input_str(k) == later.input_str(k)
            };
            let Some(earlier) = spawns[..i].iter().find(|e| {
                same(e, "subagent_type") && (same(e, "description") || same(e, "prompt"))
            }) else {
                continue;
            };
            flags.push(Flag {
                kind: FlagKind::RepeatedWork,
                agent: p,
                call: (*later).clone(),
                other_agent: spawned_by.get(earlier.id.as_str()).copied().unwrap_or(p),
                other_call: (*earlier).clone(),
                key: format!(
                    "spawn:{}",
                    later.input_str("subagent_type").unwrap_or_default()
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::LineRef;
    use crate::transcript::At;

    fn call(name: &str, input: serde_json::Value) -> ToolUse {
        ToolUse {
            id: "t".into(),
            name: name.into(),
            input,
            handback_chars: None,
            at: At {
                line: LineRef {
                    file: "f".into(),
                    line: 1,
                },
                ts: 0,
            },
        }
    }

    fn fixture(session: &str) -> Session {
        crate::index::tests::indexed_fixtures()
            .sessions()
            .unwrap()
            .into_iter()
            .find(|s| s.session_id == session)
            .unwrap()
    }

    fn of_kind(flags: &[Flag], kind: FlagKind) -> Vec<&Flag> {
        flags.iter().filter(|f| f.kind == kind).collect()
    }

    #[test]
    fn path_separators_match() {
        let a = call("Read", serde_json::json!({"file_path": "C:\\x\\a.rs"}));
        let b = call("Read", serde_json::json!({"file_path": "C:/x/a.rs"}));
        assert_eq!(call_key(&a), call_key(&b));
        assert_eq!(touched_file(&a).as_deref(), Some("C:/x/a.rs"));
        let c = call("Read", serde_json::json!({"file_path": "c:/x/a.rs"}));
        assert_ne!(call_key(&a), call_key(&c), "case is not normalised");
    }

    #[test]
    fn different_grep_path_is_not_equal() {
        let a = call(
            "Grep",
            serde_json::json!({"pattern": "fn", "path": "/w/src"}),
        );
        let b = call("Grep", serde_json::json!({"pattern": "fn", "path": "/w"}));
        assert_ne!(call_key(&a), call_key(&b));
        assert_eq!(call_key(&a).unwrap().tool, "Grep");
        assert_eq!(call_key(&call("TodoWrite", serde_json::json!({}))), None);
        assert_eq!(touched_file(&a), None);
    }

    #[test]
    fn rediscovery_found() {
        let s = fixture("s-orchestrator");
        let flags = detect(&s);
        let r = of_kind(&flags, FlagKind::Rediscovery);
        assert_eq!(r.len(), 1);
        assert_eq!(s.agents[r[0].agent].agent_type, "code-reviewer");
        assert_eq!(r[0].other_agent, 0);
        assert_eq!(r[0].key, "/work/alpha/src/parser.rs");
        assert!(r[0].other_call.at.ts < r[0].call.at.ts);
    }

    #[test]
    fn sibling_overlap_found() {
        let s = fixture("s-orchestrator");
        let flags = detect(&s);
        let o = of_kind(&flags, FlagKind::SiblingOverlap);
        assert_eq!(o.len(), 1);
        assert_eq!(s.agents[o[0].agent].agent_type, "code-reviewer");
        assert_eq!(s.agents[o[0].other_agent].agent_type, "test-writer");
        assert_eq!(o[0].key, "/work/alpha/src/lexer.rs");
    }

    #[test]
    fn repeated_work_after_handback() {
        let s = fixture("s-orchestrator");
        let flags = detect(&s);
        let r = of_kind(&flags, FlagKind::RepeatedWork);
        assert_eq!(r.len(), 2, "the parent's re-read matches both children");
        assert!(
            r.iter()
                .all(|f| f.agent == 0 && f.key == "/work/alpha/src/lexer.rs")
        );
        let mut others: Vec<_> = r.iter().map(|f| f.other_agent).collect();
        others.sort();
        assert_eq!(others, [1, 2]);
    }

    #[test]
    fn call_after_spawn_is_not_rediscovery() {
        let s = fixture("s-orchestrator");
        let flags = detect(&s);
        assert!(
            !flags
                .iter()
                .any(|f| f.kind == FlagKind::Rediscovery && f.key.ends_with("lexer.rs"))
        );
    }

    #[test]
    fn respawn_same_work() {
        let s = fixture("s-respawn");
        let flags = detect(&s);
        assert_eq!(flags.len(), 1);
        let f = &flags[0];
        assert_eq!(f.kind, FlagKind::RepeatedWork);
        assert_eq!(f.key, "spawn:code-reviewer");
        assert_eq!(f.agent, 0);
        assert!(f.other_call.at.ts < f.call.at.ts);
    }

    #[test]
    fn no_flags_for_solo_nested_or_background() {
        for id in ["s-solo", "s-nested", "s-background", "s-worktree"] {
            assert!(detect(&fixture(id)).is_empty(), "{id}");
        }
    }

    #[test]
    fn flags_are_sorted() {
        let flags = detect(&fixture("s-orchestrator"));
        let keys: Vec<_> = flags
            .iter()
            .map(|f| (f.agent, f.call.at.ts, f.kind))
            .collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
    }
}
