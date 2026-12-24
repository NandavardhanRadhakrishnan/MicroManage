//! Everything the Lifetime page prints for one agent: named rows, what each
//! step added and called, and the header's facts. The app only places it.

use std::cmp::Reverse;
use std::collections::HashMap;

use crate::breakdown::{Call, call_target, last_line};
use crate::context::NotRecorded;
use crate::lifetime::{self, Item, ItemKind, Lifetime, Reach, Span, Step, preview};
use crate::references::{Outcome, Trace};
use crate::run::Session;
use crate::source::{LineRef, Source, SourceRole, Traced};
use crate::transcript::{Event, Origin, ToolResult, ToolUse, Transcript};

#[derive(Debug, PartialEq)]
pub struct LifetimePage {
    pub life: Lifetime,
    /// In order of arrival. When any step is recorded, `rows[i]` is `life.items[i]`.
    pub rows: Vec<Row>,
    pub recorded: Recorded,
    /// One per `life.steps`.
    pub steps: Vec<StepFacts>,
    /// Steps where the cache was cut short, and steps after a compaction.
    pub cuts: Vec<usize>,
    pub compactions: Vec<usize>,
    /// The largest `StepContext::chars`. `None` when nothing is recorded.
    pub peak: Option<Traced<u64>>,
    pub calls: Traced<usize>,
    pub spawned_at: Option<SpawnedAt>,
    pub handbacks: Traced<usize>,
    pub unfinished: Option<Unfinished>,
}

#[derive(Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    pub name: Name,
    pub chars: u64,
    pub other_parts: u32,
    pub empty_thinking: u32,
    pub preview: String,
    pub first: usize,
    pub spans: Vec<Span>,
    pub sources: Vec<Source>,
    /// The first step without a later visible reference. `None` when nothing
    /// can be said: nothing new to trace, not known, or no recorded context.
    pub pale_from: Option<usize>,
    /// The steps with a visible reference to it.
    pub marks: Vec<usize>,
}

impl Row {
    pub fn is_pale(&self, step: usize) -> bool {
        self.pale_from.is_some_and(|from| from <= step)
    }
}

/// Decides the colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    System,
    Tools,
    Message,
    Output,
    Result,
    /// The result of a call that started a subagent.
    Started,
    Handback,
    Note,
}

impl Kind {
    /// From the bottom of a stack to the top.
    pub const STACK: [Kind; 8] = [
        Kind::System,
        Kind::Tools,
        Kind::Note,
        Kind::Message,
        Kind::Result,
        Kind::Started,
        Kind::Handback,
        Kind::Output,
    ];
}

/// One kind's share of the context at a step.
#[derive(Debug, PartialEq)]
pub struct KindSize {
    /// `System` stands for the system prompt and the tool definitions.
    pub kind: Kind,
    /// How many items, with their lines.
    pub items: Traced<usize>,
    pub chars: Traced<u64>,
    /// The part of `chars` in items that are pale at the step.
    pub pale: Traced<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Name {
    System,
    Tools,
    Call {
        tool: String,
        target: String,
    },
    /// Indices into `Session::agents`.
    Brief {
        from: usize,
    },
    FollowUp {
        from: usize,
    },
    Handback {
        from: usize,
    },
    Started {
        agent: usize,
    },
    User,
    Output {
        step: Option<usize>,
    },
    /// Its first line that is not blank. Empty when it has no text.
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Recorded {
    Every,
    Some,
    /// `version` wrote no requests. `None` when requests are named but missing.
    Nothing {
        version: Option<String>,
    },
}

#[derive(Debug, PartialEq)]
pub struct StepFacts {
    pub calls: Vec<Call>,
    /// Indices into `rows`. `None` when the step's own request is not recorded
    /// but another step's is.
    pub new: Option<Vec<usize>>,
    /// Items whose `left` is this step, and their characters.
    pub left: Option<Left>,
    /// Characters per kind, in `Kind::STACK` order. `None` when not recorded.
    pub kinds: Option<[u64; 8]>,
    /// The part of `kinds` in items that are pale at this step.
    pub pale: Option<[u64; 8]>,
    /// Characters from the start of this step's prompt to the end of the item
    /// the cache reached. `None` when the position is not known.
    pub reach_chars: Option<u64>,
}

#[derive(Debug, PartialEq)]
pub struct Left {
    pub items: usize,
    pub chars: Traced<u64>,
}

/// The parent's step that made the spawn call.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnedAt {
    pub agent: usize,
    pub step: usize,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unfinished {
    pub last: LineRef,
    /// The last step, when one of its calls has no result.
    pub open_call: Option<usize>,
}

fn counted(at: &LineRef) -> Source {
    Source {
        at: at.clone(),
        role: SourceRole::Counted,
    }
}

/// The first line that is not blank, without a leading `<system-reminder>`.
fn first_line(text: &str) -> String {
    let text = text.trim_start();
    text.strip_prefix("<system-reminder>")
        .unwrap_or(text)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// Names one agent's items.
struct Namer<'a> {
    session: &'a Session,
    agent: usize,
    uses: HashMap<&'a str, &'a ToolUse>,
    results: HashMap<&'a str, &'a ToolResult>,
}

impl<'a> Namer<'a> {
    fn new(session: &'a Session, agent: usize) -> Self {
        let t = &session.agents[agent].transcript;
        Namer {
            session,
            agent,
            uses: t.tool_uses().map(|u| (u.id.as_str(), u)).collect(),
            results: t
                .tool_results()
                .map(|r| (r.tool_use_id.as_str(), r))
                .collect(),
        }
    }

    fn agent_with_id(&self, id: &str) -> Option<usize> {
        self.session
            .agents
            .iter()
            .position(|a| a.agent_id.as_deref() == Some(id))
    }

    /// This agent's subagent whose `SubagentHandback` call sent `report`.
    fn agent_with_report(&self, report: &str) -> Option<usize> {
        self.session.agents.iter().position(|a| {
            a.parent == Some(self.agent)
                && a.handbacks.iter().any(|u| {
                    u.input_str("message")
                        .is_some_and(|m| m == report || m.trim() == report.trim())
                })
        })
    }

    fn result(&self, id: &str, tool: &str) -> (Kind, Name) {
        // Only the result of an Agent or Task call has a launch.
        let launch = self.results.get(id).and_then(|r| r.agent.as_ref());
        if let Some((l, i)) = launch.and_then(|l| Some((l, self.agent_with_id(&l.agent_id)?))) {
            return if l.is_async {
                (Kind::Started, Name::Started { agent: i })
            } else {
                (Kind::Handback, Name::Handback { from: i })
            };
        }
        let call = self.uses.get(id);
        let name = Name::Call {
            tool: call.map_or(tool, |u| u.name.as_str()).to_string(),
            target: call.map(|u| call_target(u)).unwrap_or_default(),
        };
        (Kind::Result, name)
    }

    fn message(&self, origin: &Origin, line: Option<&LineRef>, text: &str) -> (Kind, Name) {
        let a = &self.session.agents[self.agent];
        let is_brief = line.is_some() && a.brief.as_ref().map(|b| &b.at.line) == line;
        match (origin, a.parent) {
            (_, Some(from)) if is_brief => return (Kind::Message, Name::Brief { from }),
            (Origin::Coordinator, Some(from)) => return (Kind::Message, Name::FollowUp { from }),
            (Origin::Human, _) if a.agent_id.is_none() => return (Kind::Message, Name::User),
            _ => {}
        }
        if let Origin::TaskNotification { task_id: Some(id) } = origin
            && let Some(from) = self.agent_with_id(id)
        {
            return (Kind::Handback, Name::Handback { from });
        }
        if let Origin::Peer { report: Some(r) } = origin
            && let Some(from) = self.agent_with_report(r)
        {
            return (Kind::Handback, Name::Handback { from });
        }
        let kind = match origin {
            Origin::Meta | Origin::TaskNotification { .. } => Kind::Note,
            _ => Kind::Message,
        };
        (kind, Name::Text(first_line(text)))
    }

    fn item(&self, i: &Item) -> (Kind, Name) {
        match &i.kind {
            ItemKind::System => (Kind::System, Name::System),
            ItemKind::Tools => (Kind::Tools, Name::Tools),
            ItemKind::ToolResult { tool_use_id, name } => self.result(tool_use_id, name),
            ItemKind::Message(origin) => self.message(origin, i.message.as_ref(), &i.preview),
            ItemKind::Note | ItemKind::ToolChange => {
                (Kind::Note, Name::Text(first_line(&i.preview)))
            }
            ItemKind::Output { step } => (Kind::Output, Name::Output { step: *step }),
        }
    }
}

/// The rows of a run with no recorded step: what the transcript itself shows
/// arriving. How long each stayed in the context is not known.
fn transcript_rows(namer: &Namer, life: &Lifetime) -> Vec<Row> {
    let count = life.steps.len();
    let mut rows = Vec::new();
    for e in &namer.session.agents[namer.agent].transcript.events {
        let (at, chars, text, (kind, name)) = match e {
            Event::User(u) => (
                &u.at.line,
                u.text.chars().count() as u64,
                preview(&u.text),
                namer.message(&u.origin, Some(&u.at.line), &preview(&u.text)),
            ),
            Event::ToolResult(r) => (
                &r.at.line,
                r.chars,
                String::new(),
                namer.result(&r.tool_use_id, ""),
            ),
            Event::Response(_) => continue,
        };
        // No step received a row after the last one.
        let first = life.steps.partition_point(|s| s.start.line.line <= at.line);
        if first == count {
            continue;
        }
        let mut spans = vec![Span {
            steps: first..first + 1,
            recorded: true,
        }];
        if first + 1 < count {
            spans.push(Span {
                steps: first + 1..count,
                recorded: false,
            });
        }
        rows.push(Row {
            kind,
            name,
            chars,
            other_parts: 0,
            empty_thinking: 0,
            preview: text,
            first,
            spans,
            sources: vec![counted(at)],
            pale_from: None,
            marks: Vec::new(),
        });
    }
    rows
}

fn item_rows(namer: &Namer, life: &Lifetime) -> Vec<Row> {
    life.items
        .iter()
        .enumerate()
        .map(|(ix, i)| {
            let (kind, name) = namer.item(i);
            Row {
                kind,
                name,
                chars: i.chars,
                other_parts: i.other_parts,
                empty_thinking: i.empty_thinking,
                preview: i.preview.clone(),
                first: i.first,
                spans: life.spans(ix),
                sources: i.sources.clone(),
                pale_from: match i.trace.outcome() {
                    Outcome::Referenced { last } => Some(last + 1),
                    Outcome::NoReference => Some(i.first),
                    Outcome::NothingNew | Outcome::NotKnown => None,
                },
                marks: i.trace.steps(),
            }
        })
        .collect()
}

fn recorded(session: &Session, agent: usize, life: &Lifetime) -> Recorded {
    let known = life.steps.iter().filter(|s| s.context.is_ok()).count();
    if known == life.steps.len() {
        return Recorded::Every;
    }
    if known > 0 {
        return Recorded::Some;
    }
    let no_reference = life
        .steps
        .iter()
        .all(|s| s.context == Err(NotRecorded::NoReference));
    let first = life.steps[0].start.line.line;
    Recorded::Nothing {
        version: session.agents[agent]
            .transcript
            .version_of(first)
            .filter(|_| no_reference)
            .map(str::to_string),
    }
}

/// Characters per kind at a step, of the rows that `counts` takes.
fn kinds(step: &Step, rows: &[Row], counts: impl Fn(&Row) -> bool) -> Option<[u64; 8]> {
    let items = &step.context.as_ref().ok()?.items;
    Some(Kind::STACK.map(|k| {
        let rows = items.iter().map(|&i| &rows[i]);
        rows.filter(|r| r.kind == k && counts(r))
            .map(|r| r.chars)
            .sum()
    }))
}

fn reach_chars(step: &Step, rows: &[Row]) -> Option<u64> {
    let items = &step.context.as_ref().ok()?.items;
    match step.cache.reach {
        Reach::Nothing => Some(0),
        Reach::Through { item: Some(i), .. } => {
            let end = items.iter().position(|x| *x == i)?;
            Some(items[..=end].iter().map(|&x| rows[x].chars).sum())
        }
        Reach::Through { item: None, .. } | Reach::Unknown => None,
    }
}

fn step_facts(
    session: &Session,
    agent: usize,
    life: &Lifetime,
    rows: &[Row],
    results: &HashMap<&str, &ToolResult>,
    recorded: &Recorded,
) -> Vec<StepFacts> {
    let end = session.agents[agent]
        .transcript
        .span()
        .unwrap_or_default()
        .1;
    let mut arrived: Vec<Vec<usize>> = vec![Vec::new(); life.steps.len()];
    for (i, r) in rows.iter().enumerate() {
        arrived[r.first].push(i);
    }
    let mut left: Vec<Option<Left>> = life.steps.iter().map(|_| None).collect();
    for i in &life.items {
        if let Some(step) = i.left {
            let l = left[step].get_or_insert_with(|| Left {
                items: 0,
                chars: Traced::new(0, Vec::new()),
            });
            l.items += 1;
            l.chars.value += i.chars;
            l.chars.sources.extend(i.sources.iter().cloned());
        }
    }
    let nothing = matches!(recorded, Recorded::Nothing { .. });
    life.steps
        .iter()
        .enumerate()
        .zip(arrived)
        .zip(left)
        .map(|(((step, s), arrived), left)| StepFacts {
            calls: s
                .tool_uses
                .iter()
                .map(|u| Call::from_use(u, results.get(u.id.as_str()).copied(), end))
                .collect(),
            new: match &s.context {
                Ok(c) => Some(c.new.clone()),
                Err(_) if nothing => Some(arrived),
                Err(_) => None,
            },
            left,
            kinds: kinds(s, rows, |_| true),
            pale: kinds(s, rows, |r| r.is_pale(step)),
            reach_chars: reach_chars(s, rows),
        })
        .collect()
}

fn spawned_at(session: &Session, agent: usize) -> Option<SpawnedAt> {
    let a = &session.agents[agent];
    let (parent, spawn) = (a.parent?, a.spawn.as_ref()?);
    let step = session.agents[parent]
        .transcript
        .responses()
        .filter(|r| r.model != "<synthetic>")
        .position(|r| r.tool_uses.iter().any(|u| u.id == spawn.tool_use.id))?;
    Some(SpawnedAt {
        agent: parent,
        step,
        source: counted(&spawn.tool_use.at.line),
    })
}

/// `SubagentHandback` calls. A finished subagent without one handed back once,
/// with its last line, as on the timeline.
fn handbacks(session: &Session, agent: usize) -> Traced<usize> {
    let a = &session.agents[agent];
    if a.agent_id.is_some() && a.finished && a.handbacks.is_empty() {
        let sources = last_line(session, agent).map_or(Vec::new(), |l| l.sources);
        return Traced::new(1, sources);
    }
    Traced::new(
        a.handbacks.len(),
        a.handbacks.iter().map(|u| counted(&u.at.line)).collect(),
    )
}

fn unfinished(session: &Session, agent: usize, steps: &[StepFacts]) -> Option<Unfinished> {
    let a = &session.agents[agent];
    if a.agent_id.is_none() || a.finished {
        return None;
    }
    Some(Unfinished {
        last: last_line(session, agent)?.sources.first()?.at.clone(),
        open_call: steps
            .last()
            .filter(|s| s.calls.iter().any(|c| !c.has_result))
            .map(|_| steps.len() - 1),
    })
}

/// Reads the agent's transcript file again, as [`lifetime::load`] does.
pub fn load_page(session: &Session, agent: usize) -> std::io::Result<LifetimePage> {
    Ok(page_of(session, agent, lifetime::load(session, agent)?))
}

/// The page of a lifetime already built.
pub(crate) fn page_of(session: &Session, agent: usize, life: Lifetime) -> LifetimePage {
    let namer = Namer::new(session, agent);
    let recorded = recorded(session, agent, &life);
    let rows = match recorded {
        Recorded::Nothing { .. } => transcript_rows(&namer, &life),
        _ => item_rows(&namer, &life),
    };
    let steps = step_facts(session, agent, &life, &rows, &namer.results, &recorded);
    let mut peak: Option<&Traced<u64>> = None;
    for c in life.steps.iter().filter_map(|s| s.context.as_ref().ok()) {
        if peak.is_none_or(|p| c.chars.value > p.value) {
            peak = Some(&c.chars);
        }
    }
    let calls: Vec<Source> = life
        .steps
        .iter()
        .flat_map(|s| &s.tool_uses)
        .map(|u| counted(&u.at.line))
        .collect();
    let marked = |has: fn(&Step) -> bool| {
        let steps = life.steps.iter().enumerate();
        steps.filter(|(_, s)| has(s)).map(|(i, _)| i).collect()
    };
    LifetimePage {
        cuts: marked(|s| s.cache.cut),
        compactions: marked(|s| !s.compactions.is_empty()),
        peak: peak.cloned(),
        calls: Traced::new(calls.len(), calls),
        spawned_at: spawned_at(session, agent),
        handbacks: handbacks(session, agent),
        unfinished: unfinished(session, agent, &steps),
        rows,
        recorded,
        steps,
        life,
    }
}

impl LifetimePage {
    /// The row of the result of the call `tool_use_id`, if the page has one.
    /// Rows of an older run come from the transcript, so they are found by the
    /// result's line.
    pub fn row_of_call(&self, transcript: &Transcript, tool_use_id: &str) -> Option<usize> {
        if !self.life.items.is_empty() {
            return self.life.items.iter().position(
                |i| matches!(&i.kind, ItemKind::ToolResult { tool_use_id: id, .. } if id == tool_use_id),
            );
        }
        let r = transcript
            .tool_results()
            .find(|r| r.tool_use_id == tool_use_id)?;
        (self.rows.iter()).position(|row| row.sources.iter().any(|s| s.at == r.at.line))
    }

    /// What a row's item was referenced by. `None` when no step is recorded.
    pub fn trace(&self, row: usize) -> Option<&Trace> {
        // Only then are there no items.
        self.life.items.get(row).map(|i| &i.trace)
    }

    /// Row indices, largest first. Equal sizes keep their order of arrival.
    pub fn by_size(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        order.sort_by_key(|&i| Reverse(self.rows[i].chars));
        order
    }

    /// The kinds in the context at a step, in stack order, without empty ones.
    /// Their lines are gathered here, because keeping them for every step of a
    /// long agent would repeat each item's lines hundreds of times.
    pub fn kinds_at(&self, step: usize) -> Option<Vec<KindSize>> {
        let items = &self.life.steps.get(step)?.context.as_ref().ok()?.items;
        let mut out: Vec<KindSize> = Vec::new();
        for kind in Kind::STACK {
            for r in items.iter().map(|&i| &self.rows[i]) {
                if r.kind != kind {
                    continue;
                }
                let shown = match kind {
                    Kind::Tools => Kind::System,
                    k => k,
                };
                if out.last().is_none_or(|k| k.kind != shown) {
                    out.push(KindSize {
                        kind: shown,
                        items: Traced::new(0, Vec::new()),
                        chars: Traced::new(0, Vec::new()),
                        pale: Traced::new(0, Vec::new()),
                    });
                }
                let Some(k) = out.last_mut() else { continue };
                k.items.value += 1;
                k.chars.value += r.chars;
                k.items.sources.extend(r.sources.iter().cloned());
                k.chars.sources.extend(r.sources.iter().cloned());
                if r.is_pale(step) {
                    k.pale.value += r.chars;
                    k.pale.sources.extend(r.sources.iter().cloned());
                }
            }
        }
        Some(out)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude")
    }
    pub(crate) fn indexed(projects: &Path, session: &str) -> Session {
        let mut index = crate::index::Index::open_in_memory().unwrap();
        index
            .update(
                projects,
                &std::sync::atomic::AtomicBool::new(false),
                &|_| {},
            )
            .unwrap();
        index.session(session).unwrap().unwrap()
    }
    fn session(name: &str) -> Session {
        let folder = if name.starts_with("l-") {
            "lifetime/projects"
        } else {
            "projects"
        };
        indexed(&fixtures().join(folder), name)
    }
    pub(crate) fn page(name: &str, agent: usize) -> LifetimePage {
        load_page(&session(name), agent).unwrap()
    }
    fn names(p: &LifetimePage) -> Vec<Name> {
        p.rows.iter().map(|r| r.name.clone()).collect()
    }
    fn count_of(p: &LifetimePage, name: &Name) -> usize {
        p.rows.iter().filter(|r| r.name == *name).count()
    }

    /// Agents with at least one recorded step.
    const RECORDED: [(&str, usize); 6] = [
        ("l-short", 0),
        ("l-cache", 0),
        ("l-leave", 0),
        ("l-gaps", 0),
        ("l-parent", 0),
        ("l-parent", 1),
    ];

    #[test]
    fn rows_match_items() {
        for (name, agent) in RECORDED {
            let p = page(name, agent);
            assert!(!p.rows.is_empty());
            let rows: Vec<_> = p.rows.iter().map(|r| (r.chars, r.first)).collect();
            let items: Vec<_> = p.life.items.iter().map(|i| (i.chars, i.first)).collect();
            assert_eq!(rows, items, "{name} {agent}");
        }
    }

    #[test]
    fn a_subagent_names_its_brief() {
        let p = page("l-parent", 1);
        assert_eq!(count_of(&p, &Name::Brief { from: 0 }), 1);
        let at = p.spawned_at.as_ref().unwrap();
        assert_eq!((at.agent, at.step), (0, 0));
        assert_eq!(p.handbacks.value, 1);
        assert_eq!(p.handbacks.sources.len(), 1);
        assert_eq!(p.unfinished, None);
    }

    #[test]
    fn the_main_agent_names_the_user() {
        let p = page("l-short", 0);
        assert!(count_of(&p, &Name::User) >= 1);
        assert!(names(&p).contains(&Name::Call {
            tool: "Read".into(),
            target: "demo.rs".into()
        }));
        let note = p
            .rows
            .iter()
            .find(|r| r.name == Name::Text("Reminder".into()))
            .unwrap();
        assert_eq!(note.kind, Kind::Note);
        assert_eq!(p.spawned_at, None);
        assert_eq!(p.handbacks.value, 0);
    }

    #[test]
    fn a_foreground_result_is_a_handback() {
        let p = page("s-orchestrator", 0);
        assert!(
            p.rows
                .iter()
                .any(|r| matches!(r.name, Name::Handback { .. }) && r.kind == Kind::Handback)
        );
    }

    #[test]
    fn a_background_agent_starts_then_hands_back() {
        let p = page("s-background", 0);
        let about: Vec<Name> = names(&p)
            .into_iter()
            .filter(|n| matches!(n, Name::Started { .. } | Name::Handback { .. }))
            .collect();
        assert_eq!(
            about,
            [
                Name::Started { agent: 1 },
                Name::Handback { from: 1 },
                Name::Handback { from: 1 }
            ]
        );
        // A start has its own kind, so its own colour.
        for r in &p.rows {
            assert_eq!(
                matches!(r.name, Name::Started { .. }),
                r.kind == Kind::Started
            );
        }
        let child = page("s-background", 1);
        assert_eq!(count_of(&child, &Name::Brief { from: 0 }), 1);
        assert_eq!(count_of(&child, &Name::FollowUp { from: 0 }), 1);
        assert_eq!(child.handbacks.value, 2);
    }

    #[test]
    fn an_older_run_lists_what_the_transcript_shows() {
        let p = page("s-solo", 0);
        assert!(matches!(
            &p.recorded,
            Recorded::Nothing { version: Some(_) }
        ));
        assert_eq!(p.peak, None);
        assert_eq!(p.rows.len(), 3);
        for r in &p.rows {
            assert!(!matches!(r.kind, Kind::Output | Kind::System | Kind::Tools));
            assert_eq!(
                r.spans[0],
                Span {
                    steps: r.first..r.first + 1,
                    recorded: true
                }
            );
            assert!(r.spans[1..].iter().all(|s| !s.recorded));
        }
        assert_eq!(
            p.rows.iter().map(|r| r.first).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        let new: Vec<_> = p.steps.iter().map(|s| s.new.clone()).collect();
        assert_eq!(new, [Some(vec![0]), Some(vec![1]), Some(vec![2])]);
    }

    #[test]
    fn a_gap_has_no_new_list() {
        let p = page("l-gaps", 0);
        let known: Vec<bool> = p.steps.iter().map(|s| s.new.is_some()).collect();
        assert_eq!(known, [true, false, false, false, true]);
        assert_eq!(p.recorded, Recorded::Some);
    }

    #[test]
    fn left_adds_up() {
        let p = page("l-leave", 0);
        let gone: Vec<_> = p.life.items.iter().filter(|i| i.left == Some(5)).collect();
        let left = p.steps[5].left.as_ref().unwrap();
        assert!(!gone.is_empty());
        assert_eq!(left.items, gone.len());
        assert_eq!(left.chars.value, gone.iter().map(|i| i.chars).sum::<u64>());
        assert_eq!(p.steps[0].left, None);
    }

    /// A copy of `name` and its subagents in a temp folder that tests may change.
    pub(crate) fn copy(name: &str) -> (tempfile::TempDir, PathBuf) {
        fn copy_dir(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for e in std::fs::read_dir(from).unwrap() {
                let p = e.unwrap().path();
                let dst = to.join(p.file_name().unwrap());
                if p.is_dir() {
                    copy_dir(&p, &dst);
                } else {
                    std::fs::copy(&p, &dst).unwrap();
                }
            }
        }
        let folder = if name.starts_with("l-") {
            "lifetime/projects/-work-beta"
        } else {
            "projects/-work-alpha"
        };
        let from = fixtures().join(folder);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("-work-copy");
        std::fs::create_dir_all(&to).unwrap();
        let file = format!("{name}.jsonl");
        std::fs::copy(from.join(&file), to.join(&file)).unwrap();
        if from.join(name).is_dir() {
            copy_dir(&from.join(name), &to.join(name));
        }
        (dir, to)
    }
    fn keep_lines(file: &Path, n: usize) {
        let text = std::fs::read_to_string(file).unwrap();
        let kept: String = text.split_inclusive('\n').take(n).collect();
        std::fs::write(file, kept).unwrap();
    }

    #[test]
    fn unfinished_comes_from_the_meta() {
        let s = session("s-unfinished");
        let p = load_page(&s, 1).unwrap();
        let u = p.unfinished.as_ref().unwrap();
        assert_eq!((u.last.line, u.open_call), (3, None));
        assert!(!p.rows.iter().any(|r| r.kind == Kind::Result));
        assert_eq!(load_page(&s, 0).unwrap().unfinished, None);
    }

    #[test]
    fn an_open_call_is_reported() {
        let (dir, to) = copy("s-unfinished");
        keep_lines(
            &to.join("s-unfinished/subagents/agent-a51ca2191e1edcb8a.jsonl"),
            2,
        );
        let p = load_page(&indexed(dir.path(), "s-unfinished"), 1).unwrap();
        assert_eq!(p.unfinished.unwrap().open_call, Some(0));
    }

    #[test]
    fn size_order_is_stable() {
        let p = page("l-short", 0);
        let order = p.by_size();
        assert_eq!(order.len(), p.rows.len());
        for w in order.windows(2) {
            let (a, b) = (p.rows[w[0]].chars, p.rows[w[1]].chars);
            assert!(a > b || (a == b && w[0] < w[1]));
        }
    }

    #[test]
    fn a_reminder_tag_is_not_a_name() {
        assert_eq!(
            first_line("<system-reminder>\n\nCodebase notes\nmore"),
            "Codebase notes"
        );
        assert_eq!(first_line("  \n \n"), "");
    }

    #[test]
    fn an_agent_without_steps_loads() {
        let (dir, to) = copy("l-short");
        keep_lines(&to.join("l-short.jsonl"), 1);
        let p = load_page(&indexed(dir.path(), "l-short"), 0).unwrap();
        assert_eq!((p.life.steps.len(), p.rows.len()), (0, 0));
        assert_eq!(p.recorded, Recorded::Every);
    }

    #[test]
    fn a_step_counts_its_calls() {
        let p = page("l-short", 0);
        let by_step: usize = p.steps.iter().map(|s| s.calls.len()).sum();
        assert!(by_step > 0);
        assert_eq!(p.calls.value, by_step);
        assert_eq!(p.calls.sources.len(), by_step);
        let peak = p.peak.as_ref().unwrap().value;
        let largest = p
            .life
            .steps
            .iter()
            .filter_map(|s| s.context.as_ref().ok())
            .map(|c| c.chars.value)
            .max();
        assert_eq!(Some(peak), largest);
    }

    #[test]
    fn kinds_add_up_to_the_context() {
        for (name, agent) in RECORDED {
            let p = page(name, agent);
            for (i, s) in p.life.steps.iter().enumerate() {
                let at = p.kinds_at(i);
                let Ok(c) = &s.context else {
                    assert_eq!((p.steps[i].kinds, at), (None, None), "{name} {i}");
                    continue;
                };
                let kinds = p.steps[i].kinds.unwrap();
                assert_eq!(kinds.iter().sum::<u64>(), c.chars.value, "{name} {i}");
                let at = at.unwrap();
                let chars: u64 = at.iter().map(|k| k.chars.value).sum();
                let items: usize = at.iter().map(|k| k.items.value).sum();
                assert_eq!((chars, items), (c.chars.value, c.items.len()));
                assert!(at.iter().all(|k| !k.items.sources.is_empty()));
            }
        }
    }

    #[test]
    fn system_and_tools_are_one_entry() {
        let at = page("l-short", 0).kinds_at(0).unwrap();
        assert_eq!((at[0].kind, at[0].items.value), (Kind::System, 2));
        assert!(at.iter().all(|k| k.kind != Kind::Tools));
        let order = |k: Kind| Kind::STACK.iter().position(|s| *s == k);
        assert!(at.windows(2).all(|w| order(w[0].kind) < order(w[1].kind)));
    }

    #[test]
    fn the_reach_is_a_place_in_the_prompt() {
        let p = page("l-cache", 0);
        let context = |s: usize| p.life.steps[s].context.as_ref().unwrap();
        let marker = context(0).marker.unwrap();
        let end = context(1).items.iter().position(|i| *i == marker).unwrap();
        let through: u64 = context(1).items[..=end]
            .iter()
            .map(|i| p.rows[*i].chars)
            .sum();
        assert!(through > 0);
        assert_eq!(p.steps[1].reach_chars, Some(through));
        assert_eq!(p.steps[3].reach_chars, Some(0));
        assert_eq!(p.steps[4].reach_chars, None);
        for (name, agent) in RECORDED {
            let p = page(name, agent);
            for (s, f) in p.life.steps.iter().zip(&p.steps) {
                if let (Ok(c), Some(reach)) = (&s.context, f.reach_chars) {
                    assert!(reach <= c.chars.value, "{name}");
                }
            }
        }
    }

    #[test]
    fn a_gap_has_no_kinds() {
        let (gaps, old) = (page("l-gaps", 0), page("s-solo", 0));
        let steps = (1..4)
            .map(|i| (&gaps, i))
            .chain((0..old.steps.len()).map(|i| (&old, i)));
        for (p, i) in steps {
            assert_eq!((p.steps[i].kinds, p.steps[i].reach_chars), (None, None));
            assert_eq!(p.kinds_at(i), None);
        }
    }

    #[test]
    fn cuts_and_compactions_are_listed() {
        let p = page("l-cache", 0);
        assert_eq!((p.cuts, p.compactions), (vec![3, 4], vec![]));
        assert_eq!(page("l-leave", 0).compactions, [5]);
    }

    /// The Tool outputs view opens a Lifetime at one output (T-60).
    #[test]
    fn a_result_row_is_found_by_its_call() {
        for (name, agent, tool) in [("l-handoff", 1, "Grep"), ("s-solo", 0, "Read")] {
            let s = session(name);
            let p = load_page(&s, agent).unwrap();
            let t = &s.agents[agent].transcript;
            let id = (t.responses().flat_map(|r| &r.tool_uses))
                .find(|u| u.name == tool)
                .map(|u| u.id.clone())
                .unwrap();
            let row = p.row_of_call(t, &id).unwrap();
            assert_eq!(row, call_row(&p, tool), "{name}");
            assert_eq!(p.row_of_call(t, "toolu_none"), None);
        }
    }

    pub(crate) fn call_row(p: &LifetimePage, name: &str) -> usize {
        let is = |r: &Row| matches!(&r.name, Name::Call { tool, .. } if tool == name);
        p.rows.iter().position(is).unwrap()
    }

    #[test]
    fn rows_know_where_they_turn_pale() {
        let p = page("l-refs", 0);
        let look = |row: usize| (p.rows[row].pale_from, p.rows[row].marks.clone());
        assert_eq!(look(call_row(&p, "Read")), (Some(3), vec![1, 2]));
        // It has new values, and none comes up again.
        let output = Name::Output { step: Some(2) };
        let output = p.rows.iter().position(|r| r.name == output).unwrap();
        assert_eq!(look(output), (Some(p.rows[output].first), vec![]));
        assert_eq!(look(call_row(&p, "Edit")), (None, vec![]));
        assert!(p.trace(output).is_some());
    }

    #[test]
    fn pale_sizes_are_part_of_the_kinds() {
        for (name, agent) in RECORDED.into_iter().chain([("l-refs", 0)]) {
            let p = page(name, agent);
            for (i, s) in p.life.steps.iter().enumerate() {
                let Ok(c) = &s.context else {
                    assert_eq!(p.steps[i].pale, None);
                    continue;
                };
                let (kinds, pale) = (p.steps[i].kinds.unwrap(), p.steps[i].pale.unwrap());
                for (k, kind) in Kind::STACK.into_iter().enumerate() {
                    let rows = c.items.iter().map(|&r| &p.rows[r]);
                    let sum: u64 = rows
                        .filter(|r| r.kind == kind && r.pale_from.is_some_and(|f| f <= i))
                        .map(|r| r.chars)
                        .sum();
                    assert_eq!(pale[k], sum, "{name} {i}");
                    assert!(pale[k] <= kinds[k]);
                }
                let at: u64 = p.kinds_at(i).unwrap().iter().map(|k| k.pale.value).sum();
                assert_eq!(at, pale.iter().sum::<u64>());
            }
        }
    }

    #[test]
    fn kinds_at_splits_off_the_pale_part() {
        let p = page("l-refs", 0);
        let kinds = p.kinds_at(3).unwrap();
        let k = kinds.iter().find(|k| k.kind == Kind::Result).unwrap();
        let rows = [call_row(&p, "Read"), call_row(&p, "mcp__ci__report")].map(|r| &p.rows[r]);
        assert_eq!(k.items.value, 3);
        assert_eq!(k.pale.value, rows.iter().map(|r| r.chars).sum::<u64>());
        let lines: Vec<_> = rows.iter().flat_map(|r| r.sources.clone()).collect();
        assert_eq!(k.pale.sources, lines);
    }

    #[test]
    fn older_runs_say_nothing_about_references() {
        let p = page("s-solo", 0);
        assert!(p.trace(0).is_none());
        for r in &p.rows {
            assert_eq!((r.pale_from, r.marks.len()), (None, 0));
        }
    }
}
