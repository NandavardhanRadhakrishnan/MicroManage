//! JSONL parser with format gating.
//!
//! A file either parses completely into a [`Transcript`] or is [`Unparsed`] with
//! the line and the reason. It is never partially counted.

mod gate;

pub(crate) use gate::KNOWN_METADATA;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::transcript::Transcript;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ParseOutcome {
    Parsed(Transcript),
    Unparsed(Unparsed),
}

/// A file whose format the parser does not recognise. Shown as
/// "unparsed (version X)" with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unparsed {
    pub file: Arc<str>,
    pub line: u32,
    pub version: Option<String>,
    pub reason: String,
}

/// Parses the text of one transcript file. `file` is how lines refer to it.
pub fn parse_str(file: Arc<str>, text: &str) -> ParseOutcome {
    gate::parse(file, text)
}

/// Reads and parses one file. The path, as given, is the file's name in line refs.
pub fn parse_file(path: &Path) -> std::io::Result<ParseOutcome> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(parse_str(path.to_string_lossy().into(), &text))
}

/// Parses many files in parallel. The output is in input order.
pub fn parse_many(paths: &[PathBuf]) -> Vec<(PathBuf, std::io::Result<ParseOutcome>)> {
    paths
        .par_iter()
        .map(|p| (p.clone(), parse_file(p)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::discover;
    use crate::transcript::{Event, Origin, Permission, Response};

    fn projects() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/projects")
    }

    fn session_file(session: &str) -> PathBuf {
        projects()
            .join("-work-alpha")
            .join(format!("{session}.jsonl"))
    }

    /// The subagent file of `session` whose meta has this agentType.
    fn subagent_file(session: &str, agent_type: &str) -> PathBuf {
        let all = discover(&projects()).unwrap();
        let s = all
            .iter()
            .flat_map(|p| &p.sessions)
            .find(|s| s.session_id == session)
            .unwrap();
        s.subagents
            .iter()
            .find(|a| {
                let meta = std::fs::read_to_string(a.meta.as_ref().unwrap()).unwrap();
                let v: serde_json::Value = serde_json::from_str(&meta).unwrap();
                v["agentType"] == agent_type
            })
            .unwrap()
            .transcript
            .clone()
    }

    fn parsed(path: &Path) -> Transcript {
        match parse_file(path).unwrap() {
            ParseOutcome::Parsed(t) => t,
            ParseOutcome::Unparsed(u) => panic!("unparsed: {u:?}"),
        }
    }

    fn unparsed(path: &Path) -> Unparsed {
        match parse_file(path).unwrap() {
            ParseOutcome::Unparsed(u) => u,
            ParseOutcome::Parsed(_) => panic!("parsed {}", path.display()),
        }
    }

    fn response_with_tool<'a>(t: &'a Transcript, tool: &str) -> &'a Response {
        t.responses()
            .find(|r| r.tool_uses.iter().any(|u| u.name == tool))
            .unwrap()
    }

    #[test]
    fn result_text_counts_characters() {
        let lines = r#"{"type":"summary","summary":"earlier work"}
{"type":"user","uuid":"u","timestamp":"2026-11-02T09:00:00Z","version":"2","message":{"content":[{"type":"tool_result","tool_use_id":"x","content":[{"type":"text","text":"🙂"},{"type":"image","source":{}},{"type":"text","text":"a"}]},{"type":"tool_result","tool_use_id":"y","content":"🙂a"}]}}
{"type":"summary"}"#;
        let ParseOutcome::Parsed(t) = parse_str("x".into(), lines) else {
            panic!()
        };
        assert_eq!("🙂a".chars().count(), 2);
        assert_eq!(
            t.tool_results().map(|r| r.chars).collect::<Vec<_>>(),
            [2, 2]
        );
        assert_eq!(t.events.len(), 2);
    }

    #[test]
    fn compactions_come_from_boundary_lines_only() {
        let lines = r#"{"type":"summary","summary":"earlier work"}
{"type":"system","subtype":"compact_boundary","uuid":"a","timestamp":"2026-11-02T09:00:00Z","version":"2"}
{"type":"system","subtype":"turn_duration","uuid":"b","timestamp":"2026-11-02T09:00:01Z","version":"2"}"#;
        let ParseOutcome::Parsed(t) = parse_str("x".into(), lines) else {
            panic!()
        };
        assert_eq!(
            t.compactions
                .iter()
                .map(|c| c.line.line)
                .collect::<Vec<_>>(),
            [2]
        );
        assert!(t.events.is_empty());
    }
    #[test]
    fn handback_counts_only_message_text() {
        let t = parsed(&subagent_file("s-background", "doc-writer"));
        let handback = t
            .tool_uses()
            .find(|u| u.name == "SubagentHandback")
            .unwrap();
        assert_eq!(handback.handback_chars, Some(15));
        assert!(
            t.tool_uses()
                .filter(|u| u.name != "SubagentHandback")
                .all(|u| u.handback_chars.is_none())
        );
    }

    #[test]
    fn split_response_is_one_message() {
        let t = parsed(&session_file("s-orchestrator"));
        assert_eq!(t.responses().count(), 5);
        let r = response_with_tool(&t, "Read");
        assert_eq!(r.lines.len(), 3);
        assert_eq!(r.tool_uses.len(), 1);
        assert_eq!(r.text, "Reading the parser first.");
        assert_eq!(r.model, "claude-opus-5-5");
        // lines are numbered from 1; line 1 is a custom-title metadata line
        assert_eq!(r.lines[0].line.line, 3);
        assert_eq!(r.counted_line().line.line, 5);
    }

    #[test]
    fn growing_usage_takes_last_line() {
        let t = parsed(&session_file("s-orchestrator"));
        let r = response_with_tool(&t, "Task");
        assert_eq!(r.lines.len(), 2);
        assert_eq!(r.usage.output, 300);
        assert_eq!(r.usage.thinking, Some(90));
        let names: Vec<_> = r.tool_uses.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["Agent", "Task"]);
    }

    #[test]
    fn one_hour_cache_writes_are_kept() {
        let t = parsed(&session_file("s-orchestrator"));
        let r = response_with_tool(&t, "Read");
        assert_eq!(
            (r.usage.cache_write, r.usage.cache_write_1h),
            (2000, Some(0))
        );
        let line = r#"{"type":"assistant","uuid":"u","timestamp":"2026-11-02T09:00:00Z","version":"2","message":{"id":"m","model":"x","content":[],"usage":{"input_tokens":1,"output_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":5}}}"#;
        let ParseOutcome::Parsed(t) = parse_str("x".into(), line) else {
            panic!()
        };
        assert_eq!(t.responses().next().unwrap().usage.cache_write_1h, None);
    }

    #[test]
    fn thinking_missing_is_none() {
        let t = parsed(&session_file("s-orchestrator"));
        assert_eq!(response_with_tool(&t, "Grep").usage.thinking, None);
        assert_eq!(response_with_tool(&t, "Read").usage.thinking, Some(40));
        let last = t.responses().last().unwrap();
        assert_eq!(last.usage.thinking, Some(0));
    }

    #[test]
    fn model_from_message_not_meta() {
        // The meta file says haiku; the messages say sonnet.
        let t = parsed(&subagent_file("s-orchestrator", "code-reviewer"));
        assert!(t.responses().all(|r| r.model == "claude-sonnet-5-5"));
        assert!(t.agent_id.as_deref().is_some_and(|a| a.starts_with('a')));
    }

    #[test]
    fn permission_asked_user() {
        let t = parsed(&subagent_file("s-orchestrator", "code-reviewer"));
        let bash = t.tool_uses().find(|u| u.name == "Bash").unwrap().id.clone();
        for r in t.tool_results() {
            let want = if r.tool_use_id == bash {
                Permission::AskedUser
            } else {
                Permission::Config
            };
            assert_eq!(r.permission, Some(want));
        }
    }

    #[test]
    fn async_agent_launch() {
        let t = parsed(&session_file("s-background"));
        let launches: Vec<_> = t.tool_results().filter_map(|r| r.agent.clone()).collect();
        assert_eq!(launches.len(), 1);
        assert!(launches[0].is_async);
        assert!(launches[0].agent_id.starts_with('a'));

        let o = parsed(&session_file("s-orchestrator"));
        let sync: Vec<_> = o.tool_results().filter_map(|r| r.agent.clone()).collect();
        assert_eq!(sync.len(), 2);
        assert!(sync.iter().all(|a| !a.is_async));
    }

    #[test]
    fn task_notification_id() {
        let t = parsed(&session_file("s-background"));
        let aid = t
            .tool_results()
            .find_map(|r| r.agent.clone())
            .unwrap()
            .agent_id;
        let notes: Vec<_> = t
            .user_messages()
            .filter(|u| matches!(u.origin, Origin::TaskNotification { .. }))
            .map(|u| u.origin.clone())
            .collect();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0], Origin::TaskNotification { task_id: Some(aid) });
        let first = t.user_messages().next().unwrap();
        assert_eq!(first.origin, Origin::Human);
    }

    #[test]
    fn coordinator_origin_from_field_and_text() {
        let t = parsed(&subagent_file("s-background", "doc-writer"));
        assert_eq!(
            t.user_messages()
                .filter(|u| u.origin == Origin::Coordinator)
                .count(),
            1
        );

        // Without an origin field, the text decides.
        let line = r#"{"type":"user","uuid":"u1","timestamp":"2026-11-02T09:00:00.000Z","version":"2.1.317","sessionId":"s","message":{"role":"user","content":"The coordinator sent a message while you were working:\nhi"}}"#;
        let ParseOutcome::Parsed(t) = parse_str("x".into(), line) else {
            panic!()
        };
        assert_eq!(
            t.user_messages().next().unwrap().origin,
            Origin::Coordinator
        );
    }

    #[test]
    fn unknown_format_is_unparsed() {
        let path = subagent_file("s-unknown-format", "builder");
        let u = unparsed(&path);
        assert_eq!(u.version.as_deref(), Some("9.0.0"));
        assert!(u.reason.contains("usage"), "{}", u.reason);
        let lines = std::fs::read_to_string(&path).unwrap().lines().count() as u32;
        assert_eq!(u.line, lines);
        // The parent file itself is fine.
        parsed(&session_file("s-unknown-format"));
    }

    #[test]
    fn truncated_last_line_is_unparsed() {
        let u = unparsed(&session_file("s-truncated"));
        assert_eq!(u.line, 3);
        assert_eq!(u.reason, "line 3 is not valid JSON");
        assert_eq!(u.version.as_deref(), Some("2.1.317"));
    }

    #[test]
    fn unknown_metadata_type_is_ignored() {
        let text = concat!(
            r#"{"type":"brand-new-meta","sessionId":"s"}"#,
            "\n",
            r#"{"type":"user","uuid":"u1","timestamp":"2026-11-02T09:00:00.000Z","version":"2.1.317","sessionId":"s","message":{"role":"user","content":"hi"}}"#,
            "\n"
        );
        let ParseOutcome::Parsed(t) = parse_str("x".into(), text) else {
            panic!()
        };
        assert_eq!(t.ignored_line_types.get("brand-new-meta"), Some(&1));
        assert_eq!(t.user_messages().count(), 1);
        assert_eq!(t.session_id, "s");
        // Known metadata types are skipped without being counted.
        assert!(
            parsed(&session_file("s-orchestrator"))
                .ignored_line_types
                .is_empty()
        );
    }

    #[test]
    fn unknown_conversation_type_is_unparsed() {
        let text =
            r#"{"type":"assistant-v2","uuid":"u1","version":"3.0.0","message":{"content":[]}}"#;
        let ParseOutcome::Unparsed(u) = parse_str("x".into(), text) else {
            panic!()
        };
        assert!(
            u.reason.contains("unknown line type \"assistant-v2\""),
            "{}",
            u.reason
        );
        assert_eq!(u.version.as_deref(), Some("3.0.0"));
    }

    #[test]
    fn missing_timestamp_is_unparsed() {
        let text = r#"{"type":"user","uuid":"u1","version":"2.1.317","sessionId":"s","message":{"role":"user","content":"hi"}}"#;
        let ParseOutcome::Unparsed(u) = parse_str("x".into(), text) else {
            panic!()
        };
        assert!(u.reason.contains("timestamp"), "{}", u.reason);
    }

    #[test]
    fn events_are_in_file_order() {
        let t = parsed(&session_file("s-solo"));
        let kinds: Vec<_> = t
            .events
            .iter()
            .map(|e| match e {
                Event::User(_) => "user",
                Event::ToolResult(_) => "result",
                Event::Response(_) => "response",
            })
            .collect();
        assert_eq!(
            kinds,
            ["user", "response", "result", "response", "user", "response"]
        );
        assert_eq!(t.cwd.as_deref(), Some("/work/alpha"));
        assert_eq!(t.git_branch.as_deref(), Some("main"));
        assert_eq!(t.versions.iter().collect::<Vec<_>>(), ["2.1.317"]);
    }

    #[test]
    fn parse_many_keeps_order() {
        let paths = vec![
            session_file("s-solo"),
            session_file("s-truncated"),
            session_file("s-nested"),
        ];
        let out = parse_many(&paths);
        let got: Vec<_> = out.iter().map(|(p, _)| p.clone()).collect();
        assert_eq!(got, paths);
        assert!(matches!(
            out[1].1.as_ref().unwrap(),
            ParseOutcome::Unparsed(_)
        ));
    }
}
