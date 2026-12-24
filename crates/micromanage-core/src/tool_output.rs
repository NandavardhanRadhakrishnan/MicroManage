//! One summary per tool output, for the view across runs: what came back,
//! how much of it was new, and how much of that the agent wrote again later.
//! Each summary is read from the agent's Lifetime, so it follows the
//! visible-reference rule of `references` and carries its version.

use crate::lifetime::{self, ItemKind, Lifetime};
use crate::references::{KeyKinds, Outcome, Place, RULE_VERSION, Trace};
use crate::run::Session;
use crate::time::Ts;
use crate::transcript::Transcript;

#[derive(Debug, Clone, PartialEq)]
pub struct OutputSummary {
    /// The tool's full name. MCP tools keep theirs, so each is its own tool.
    pub tool: String,
    pub tool_use_id: String,
    /// The step where the output arrived in the context, from 0.
    pub step: usize,
    /// When that step started.
    pub ts: Ts,
    /// The transcript line of the result.
    pub line: u32,
    pub chars: u64,
    pub new_values: u32,
    pub referenced: u32,
    pub outcome: OutputOutcome,
    /// Counts for each JSON field that holds a new value, sorted by field.
    pub fields: Vec<FieldCount>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldCount {
    /// The path with array positions removed, such as `files[].label`.
    pub field: String,
    pub new_values: u32,
    pub referenced: u32,
    /// The kinds of keys merged into the field's `*`, if any (D-34).
    pub keys: KeyKinds,
}

/// [`Outcome`], as it is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputOutcome {
    NothingNew,
    NoReference,
    NotKnown,
    Referenced { last: usize },
}

impl OutputOutcome {
    pub fn name(self) -> &'static str {
        match self {
            OutputOutcome::NothingNew => "nothing_new",
            OutputOutcome::NoReference => "no_reference",
            OutputOutcome::NotKnown => "not_known",
            OutputOutcome::Referenced { .. } => "referenced",
        }
    }

    /// The stored name and last step back as an outcome. `None` for a name
    /// this version does not know.
    pub fn parse(name: &str, last: Option<usize>) -> Option<OutputOutcome> {
        Some(match (name, last) {
            ("nothing_new", None) => OutputOutcome::NothingNew,
            ("no_reference", None) => OutputOutcome::NoReference,
            ("not_known", None) => OutputOutcome::NotKnown,
            ("referenced", Some(last)) => OutputOutcome::Referenced { last },
            _ => return None,
        })
    }

    pub fn last(self) -> Option<usize> {
        match self {
            OutputOutcome::Referenced { last } => Some(last),
            _ => None,
        }
    }
}

impl From<Outcome> for OutputOutcome {
    fn from(o: Outcome) -> Self {
        match o {
            Outcome::NothingNew => OutputOutcome::NothingNew,
            Outcome::NoReference => OutputOutcome::NoReference,
            Outcome::NotKnown => OutputOutcome::NotKnown,
            Outcome::Referenced { last } => OutputOutcome::Referenced { last },
        }
    }
}

/// The rule version a summary was made with.
pub const SUMMARY_VERSION: u32 = RULE_VERSION;

fn fields(trace: &Trace) -> Vec<FieldCount> {
    let mut out: Vec<FieldCount> = trace
        .parts
        .iter()
        .filter_map(|p| match &p.place {
            Place::Field(field) => Some(FieldCount {
                field: field.clone(),
                new_values: p.values.len() as u32,
                referenced: (p.values.iter())
                    .filter(|&&v| !trace.values[v].matches.is_empty())
                    .count() as u32,
                keys: p.keys,
            }),
            Place::Line(_) => None,
        })
        .collect();
    out.sort_by(|a, b| a.field.cmp(&b.field));
    out
}

/// The tool outputs of a lifetime, in order of arrival, then line. A result
/// that is in no rebuilt context, as in an older run, is summarised from the
/// transcript alone: its size, and Not known. A result whose call is in no
/// step is left out.
pub fn summaries(life: &Lifetime, transcript: &Transcript) -> Vec<OutputSummary> {
    let mut out: Vec<OutputSummary> = life
        .items
        .iter()
        .filter_map(|item| {
            let ItemKind::ToolResult { tool_use_id, name } = &item.kind else {
                return None;
            };
            let step = life.steps.get(item.first)?;
            Some(OutputSummary {
                tool: name.clone(),
                tool_use_id: tool_use_id.clone(),
                step: item.first,
                ts: step.start.ts,
                line: item.sources.first()?.at.line,
                chars: item.chars,
                new_values: item.trace.values.len() as u32,
                referenced: item.trace.referenced() as u32,
                outcome: item.trace.outcome().into(),
                fields: fields(&item.trace),
            })
        })
        .collect();
    let traced: std::collections::HashSet<String> =
        out.iter().map(|o| o.tool_use_id.clone()).collect();
    for r in transcript.tool_results() {
        if traced.contains(&r.tool_use_id) {
            continue;
        }
        let call = life.steps.iter().enumerate().find_map(|(i, s)| {
            let u = s.tool_uses.iter().find(|u| u.id == r.tool_use_id)?;
            Some((i, u.name.clone()))
        });
        let Some((at, tool)) = call else { continue };
        let step = (at + 1).min(life.steps.len() - 1);
        out.push(OutputSummary {
            tool,
            tool_use_id: r.tool_use_id.clone(),
            step,
            ts: life.steps[step].start.ts,
            line: r.at.line.line,
            chars: r.chars,
            new_values: 0,
            referenced: 0,
            outcome: OutputOutcome::NotKnown,
            fields: Vec::new(),
        });
    }
    out.sort_by_key(|o| (o.step, o.line));
    out
}

/// Reads the agent's transcript and summarises its tool outputs.
pub fn summarise(session: &Session, agent: usize) -> std::io::Result<Vec<OutputSummary>> {
    let life = lifetime::load(session, agent)?;
    Ok(summaries(&life, &session.agents[agent].transcript))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;

    fn session(id: &str) -> Session {
        let mut index = Index::open_in_memory().unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/claude/lifetime/projects");
        index.update(&root, &Default::default(), &|_| {}).unwrap();
        index.session(id).unwrap().unwrap()
    }

    #[test]
    fn each_tool_output_is_summarised_from_its_lifetime() {
        let s = session("l-handoff");
        let life = lifetime::load(&s, 1).unwrap();
        let got = summarise(&s, 1).unwrap();
        let results = life
            .items
            .iter()
            .filter(|i| matches!(i.kind, ItemKind::ToolResult { .. }));
        assert_eq!(got.len(), results.count());
        let names: Vec<_> = got.iter().map(|o| o.tool.as_str()).collect();
        assert_eq!(
            names,
            [
                "Read",
                "Grep",
                "SubagentHandback",
                "Read",
                "SubagentHandback"
            ]
        );
        for (o, item) in got.iter().zip(
            life.items
                .iter()
                .filter(|i| matches!(i.kind, ItemKind::ToolResult { .. })),
        ) {
            assert_eq!(o.chars, item.chars);
            assert_eq!(o.step, item.first);
            assert_eq!(o.new_values as usize, item.trace.values.len());
            assert_eq!(o.referenced as usize, item.trace.referenced());
            assert_eq!(o.outcome, item.trace.outcome().into());
            assert_eq!(o.line, item.sources[0].at.line);
        }
    }

    #[test]
    fn json_fields_have_their_own_counts() {
        let s = session("l-refs");
        let got: Vec<_> = (0..s.agents.len())
            .flat_map(|a| summarise(&s, a).unwrap())
            .filter(|o| !o.fields.is_empty())
            .collect();
        assert!(!got.is_empty());
        for o in &got {
            assert!(o.fields.windows(2).all(|w| w[0].field < w[1].field));
            assert!(o.fields.iter().all(|f| f.referenced <= f.new_values));
            let in_fields: u32 = o.fields.iter().map(|f| f.new_values).sum();
            assert!(in_fields >= o.new_values, "{o:?}");
        }
    }

    /// `by_file` in the report is keyed by path, so the key is a value of
    /// `by_file.*`. The agent never writes `src/only.rs` afterwards.
    #[test]
    fn a_key_that_is_data_is_a_value() {
        let s = session("l-refs");
        let life = lifetime::load(&s, 0).unwrap();
        let item = life
            .items
            .iter()
            .find(|i| matches!(&i.kind, ItemKind::ToolResult { name, .. } if name == "mcp__ci__report"))
            .unwrap();
        let part = (item.trace.parts.iter())
            .find(|p| p.place == Place::Field("by_file.*".into()))
            .unwrap();
        assert!(part.keys.has(crate::references::KeyKinds::PATHS));
        let values: Vec<_> = part.values.iter().map(|&v| &item.trace.values[v]).collect();
        assert_eq!(values.len(), 1);
        assert_eq!(values[0].text, "src/only.rs");
        assert!(values[0].matches.is_empty());
    }

    /// s-solo is an older run: no request is recorded, so its Lifetime has
    /// no items.
    fn solo() -> (crate::transcript::Transcript, Lifetime) {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/claude/projects/-work-alpha/s-solo.jsonl");
        let crate::parse::ParseOutcome::Parsed(t) = crate::parse::parse_file(&p).unwrap() else {
            panic!()
        };
        let lines = crate::source::read_lines(&p).unwrap();
        let life = lifetime::build(&t, &crate::context::Requests::read(t.file.clone(), &lines));
        (t, life)
    }

    #[test]
    fn every_tool_result_has_one_summary() {
        let s = session("l-handoff");
        for a in 0..s.agents.len() {
            let got = summarise(&s, a).unwrap();
            let results: Vec<_> = s.agents[a].transcript.tool_results().collect();
            assert_eq!(got.len(), results.len(), "agent {a}");
            for r in &results {
                let n = got
                    .iter()
                    .filter(|o| o.tool_use_id == r.tool_use_id)
                    .count();
                assert_eq!(n, 1, "agent {a} {}", r.tool_use_id);
            }
            assert!(
                got.windows(2)
                    .all(|w| (w[0].step, w[0].line) <= (w[1].step, w[1].line))
            );
        }
        let (t, life) = solo();
        assert_eq!(summaries(&life, &t).len(), t.tool_results().count());
    }

    #[test]
    fn results_without_context_are_not_known() {
        let (t, life) = solo();
        assert!(life.items.is_empty());
        let got = summaries(&life, &t);
        assert_eq!(got.len(), 1);
        let (o, r) = (&got[0], t.tool_results().next().unwrap());
        assert_eq!(o.tool, "Read");
        assert_eq!(o.outcome, OutputOutcome::NotKnown);
        assert_eq!((o.new_values, o.referenced), (0, 0));
        assert!(o.fields.is_empty());
        assert_eq!((o.chars, o.line), (r.chars, r.at.line.line));
        // The call is at step 0, so the result arrives at step 1.
        assert_eq!(o.step, 1);
        assert_eq!(o.ts, life.steps[1].start.ts);
    }

    #[test]
    fn a_result_without_its_call_is_left_out() {
        let (t, mut life) = solo();
        for s in &mut life.steps {
            s.tool_uses.clear();
        }
        assert!(summaries(&life, &t).is_empty());
    }

    #[test]
    fn outcomes_keep_their_names() {
        for o in [
            OutputOutcome::NothingNew,
            OutputOutcome::NoReference,
            OutputOutcome::NotKnown,
            OutputOutcome::Referenced { last: 3 },
        ] {
            assert_eq!(OutputOutcome::parse(o.name(), o.last()), Some(o));
        }
        assert_eq!(OutputOutcome::parse("referenced", None), None);
        assert_eq!(OutputOutcome::parse("later", None), None);
    }
}
