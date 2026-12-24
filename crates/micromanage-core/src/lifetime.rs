//! Steps and context items for one agent, rebuilt on demand from its
//! recorded requests. Nothing here is stored.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::Arc;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::context::{Message, NotRecorded, Requests, Role, Shape};
use crate::references::{self, Content, Trace};
use crate::run::Session;
use crate::source::{LineRef, Source, SourceRole, Traced};
use crate::transcript::{At, Origin, Response, ToolUse, Transcript, Usage, UserMsg};

#[derive(Debug, PartialEq)]
pub struct Lifetime {
    pub steps: Vec<Step>,
    pub items: Vec<Item>,
}

#[derive(Debug, PartialEq)]
pub struct Step {
    pub message_id: String,
    pub model: String,
    /// First and last line of the response.
    pub start: At,
    pub end: At,
    pub text: String,
    pub tool_uses: Vec<ToolUse>,
    pub usage: Traced<Usage>,
    /// Compactions between the previous step and this one.
    pub compactions: Vec<At>,
    pub context: Result<StepContext, NotRecorded>,
    pub cache: CacheReach,
}

#[derive(Debug, PartialEq)]
pub struct CacheReach {
    /// Tokens read from the cache. Known for older runs too.
    pub read: u64,
    /// input + cache_read + cache_write.
    pub prompt: u64,
    pub reach: Reach,
    /// It read less than the previous step's cache ended at.
    pub cut: bool,
    /// The system prompt or tools differ from the previous recorded step's.
    pub shape_changed: bool,
    /// This step's usage line, and the matched step's.
    pub sources: Vec<Source>,
}

impl CacheReach {
    /// The part of the prompt read from the cache, from 0 to 1.
    pub fn share(&self) -> f32 {
        if self.prompt == 0 {
            return 0.;
        }
        (self.read as f32 / self.prompt as f32).min(1.)
    }
}

#[derive(Debug, PartialEq)]
pub enum Reach {
    Nothing,
    /// Ended exactly where `step`'s cache ended. `item` is that step's marker item.
    Through {
        step: usize,
        item: Option<usize>,
    },
    /// The token count matches no earlier step.
    Unknown,
}

#[derive(Debug, PartialEq)]
pub struct StepContext {
    /// Indices into `Lifetime::items`, in prompt order: system, tools, messages.
    pub items: Vec<usize>,
    /// Those not in the previous recorded step's context.
    pub new: Vec<usize>,
    pub chars: Traced<u64>,
    /// The item holding the last cache marker.
    pub marker: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    System,
    Tools,
    /// A system block that adds or removes tools partway.
    ToolChange,
    ToolResult {
        tool_use_id: String,
        name: String,
    },
    Message(Origin),
    /// Text Claude Code added that matches no inbound message.
    Note,
    /// What the agent wrote at a step. `None` when the step is not known.
    Output {
        step: Option<usize>,
    },
}

#[derive(Debug, PartialEq)]
pub struct Item {
    pub kind: ItemKind,
    pub chars: u64,
    /// Images and other parts that have no characters to count.
    pub other_parts: u32,
    /// Thinking blocks with no text, which `chars` cannot include.
    pub empty_thinking: u32,
    pub first: usize,
    /// The last recorded step that contains it.
    pub last: usize,
    /// The first recorded step after `last` without it.
    pub left: Option<usize>,
    pub sources: Vec<Source>,
    /// The first 240 characters of its first part that has text.
    pub preview: String,
    /// For `Message`: the line of the inbound message with this text.
    pub message: Option<LineRef>,
    /// Its new values, and where the agent wrote them later.
    pub trace: Trace,
}

/// Steps in a row in which an item is known, or not known, to be in the context.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub steps: Range<usize>,
    pub recorded: bool,
}

impl Lifetime {
    /// From the item's first step to the step it left at, or the last step.
    pub fn spans(&self, item: usize) -> Vec<Span> {
        let i = &self.items[item];
        let mut out: Vec<Span> = Vec::new();
        let end = i.left.unwrap_or(self.steps.len());
        for (step, s) in self.steps.iter().enumerate().take(end).skip(i.first) {
            let recorded = s.context.is_ok();
            match out.last_mut().filter(|s| s.recorded == recorded) {
                Some(s) => s.steps.end = step + 1,
                None => out.push(Span {
                    steps: step..step + 1,
                    recorded,
                }),
            }
        }
        out
    }
}

/// What decides that two blocks in consecutive requests are the same item.
type Key = [u8; 32];

fn key(tag: &str, parts: &[&str]) -> Key {
    let mut h = Sha256::new();
    h.update(tag.as_bytes());
    for p in parts {
        h.update([0]);
        h.update(p.as_bytes());
    }
    let mut k = [0; 32];
    k.copy_from_slice(&h.finalize());
    k
}

/// A would-be item, worked out once per message or shape and shared by
/// every request that holds it.
struct Unit {
    key: Key,
    kind: ItemKind,
    chars: u64,
    other_parts: u32,
    empty_thinking: u32,
    sources: Vec<Source>,
    preview: String,
    message: Option<LineRef>,
    /// The message's blocks it covers.
    blocks: Range<usize>,
}

impl Unit {
    fn new(key: Key, kind: ItemKind, blocks: Range<usize>) -> Unit {
        Unit {
            key,
            kind,
            chars: 0,
            other_parts: 0,
            empty_thinking: 0,
            sources: Vec::new(),
            preview: String::new(),
            message: None,
            blocks,
        }
    }

    /// Counts text, and keeps the start of the first one as the preview.
    fn add_text(&mut self, text: &str) {
        self.chars += count(text);
        if self.preview.is_empty() {
            self.preview = preview(text);
        }
    }

    fn add_source(&mut self, at: &LineRef) {
        if !self.sources.iter().any(|s| s.at == *at) {
            self.sources.push(counted(at));
        }
    }
}

fn counted(at: &LineRef) -> Source {
    Source {
        at: at.clone(),
        role: SourceRole::Counted,
    }
}

fn count(s: &str) -> u64 {
    s.chars().count() as u64
}

/// How much of an item's text is kept to show without opening its line.
const PREVIEW_CHARS: usize = 240;

pub(crate) fn preview(text: &str) -> String {
    text.chars().take(PREVIEW_CHARS).collect()
}

/// Adds a result's content, counted as `ToolResult.chars` counts it, and the
/// parts that have no characters.
fn add_content(u: &mut Unit, content: &Value) {
    match content {
        Value::String(s) => u.add_text(s),
        Value::Array(parts) => {
            for b in parts {
                match b["text"].as_str().filter(|_| b["type"] == "text") {
                    Some(t) => u.add_text(t),
                    None => u.other_parts += 1,
                }
            }
        }
        _ => {}
    }
}

fn shape_units(shape: &Shape) -> [Unit; 2] {
    let system = serde_json::to_string(&shape.system).unwrap_or_default();
    let mut s = Unit::new(key("system", &[&system]), ItemKind::System, 0..0);
    for b in &shape.system {
        match b["text"].as_str() {
            Some(t) => s.add_text(t),
            None => s.other_parts += 1,
        }
    }
    s.add_source(&shape.at);
    let tools = serde_json::to_string(&shape.tools).unwrap_or_default();
    let mut t = Unit::new(key("tools", &[&tools]), ItemKind::Tools, 0..0);
    t.add_text(&tools);
    t.add_source(&shape.at);
    [s, t]
}

struct Lookup<'a> {
    /// message.id -> step
    steps: HashMap<&'a str, usize>,
    /// Inbound text -> the first message with that text.
    origins: HashMap<&'a str, &'a UserMsg>,
    /// tool_use id -> tool name
    names: HashMap<String, String>,
}

impl Lookup<'_> {
    fn units(&mut self, m: &Message) -> Vec<Unit> {
        if m.role == Role::Assistant {
            return vec![self.output(m)];
        }
        let role = match m.role {
            Role::System => "system",
            _ => "user",
        };
        m.blocks
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let v = &b.value;
                let mut u = match v["type"].as_str() {
                    Some("tool_result") => {
                        let id = v["tool_use_id"].as_str().unwrap_or_default();
                        let content = v["content"].to_string();
                        let name = self.names.get(id).cloned().unwrap_or_default();
                        let kind = ItemKind::ToolResult {
                            tool_use_id: id.into(),
                            name,
                        };
                        let mut u = Unit::new(key("result", &[id, &content]), kind, i..i + 1);
                        add_content(&mut u, &v["content"]);
                        u
                    }
                    t => {
                        // A subagent's request ends its brief and follow-ups
                        // with a line break that the transcript's copy lacks.
                        let inbound =
                            v["text"]
                                .as_str()
                                .filter(|_| t == Some("text"))
                                .and_then(|text| {
                                    self.origins.get(text).or_else(|| {
                                        text.strip_suffix('\n').and_then(|t| self.origins.get(t))
                                    })
                                });
                        let kind = match (t, inbound) {
                            (_, Some(m)) => ItemKind::Message(m.origin.clone()),
                            (Some("tool_addition" | "tool_removal"), _) => ItemKind::ToolChange,
                            _ => ItemKind::Note,
                        };
                        let mut u =
                            Unit::new(key("block", &[role, &v.to_string()]), kind, i..i + 1);
                        u.message = inbound.map(|m| m.at.line.clone());
                        match (t, v["text"].as_str()) {
                            (Some("text"), Some(text)) => u.add_text(text),
                            (Some("tool_addition" | "tool_removal"), _) => {
                                u.add_text(&v["tool"].to_string())
                            }
                            _ => u.other_parts = 1,
                        }
                        u
                    }
                };
                u.add_source(&b.at);
                u
            })
            .collect()
    }

    /// All of an assistant message is one item.
    fn output(&mut self, m: &Message) -> Unit {
        let step = m
            .message_id
            .as_deref()
            .and_then(|id| self.steps.get(id))
            .copied();
        let k = match &m.message_id {
            Some(id) => key("output", &[id]),
            None => {
                let blocks: Vec<&Value> = m.blocks.iter().map(|b| &b.value).collect();
                key(
                    "assistant",
                    &[&serde_json::to_string(&blocks).unwrap_or_default()],
                )
            }
        };
        let mut u = Unit::new(k, ItemKind::Output { step }, 0..m.blocks.len());
        for b in &m.blocks {
            let v = &b.value;
            match v["type"].as_str() {
                Some("text") => u.add_text(v["text"].as_str().unwrap_or_default()),
                Some("thinking") => match v["thinking"].as_str().filter(|t| !t.is_empty()) {
                    Some(t) => u.add_text(t),
                    None => u.empty_thinking += 1,
                },
                Some("redacted_thinking") => u.empty_thinking += 1,
                Some("tool_use") => {
                    u.add_text(&v["input"].to_string());
                    if let (Some(id), Some(name)) = (v["id"].as_str(), v["name"].as_str()) {
                        self.names.entry(id.into()).or_insert_with(|| name.into());
                    }
                }
                _ => u.other_parts += 1,
            }
            u.add_source(&b.at);
        }
        u
    }
}

/// The response's lines: the last one is counted, as in token totals.
fn usage(r: &Response) -> Traced<Usage> {
    let last = r.lines.len() - 1;
    let sources = r
        .lines
        .iter()
        .enumerate()
        .map(|(i, at)| Source {
            at: at.line.clone(),
            role: if i == last {
                SourceRole::Counted
            } else {
                SourceRole::SameMessage
            },
        })
        .collect();
    Traced::new(r.usage, sources)
}

/// One agent's lifetime. Reads its transcript file again for the recorded
/// requests. Steps come from the indexed transcript, so lines written since
/// then add none, and a half-written last line is skipped.
pub fn load(session: &Session, agent: usize) -> std::io::Result<Lifetime> {
    let t = &session
        .agents
        .get(agent)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no such agent"))?
        .transcript;
    let lines = crate::source::read_lines(std::path::Path::new(&*t.file))?;
    Ok(build(t, &Requests::read(t.file.clone(), &lines)))
}

pub fn build(transcript: &Transcript, requests: &Requests) -> Lifetime {
    build_with_contents(transcript, requests).0
}

/// [`build`], with what each item was made from, one per item.
pub(crate) fn build_with_contents<'r>(
    transcript: &Transcript,
    requests: &'r Requests,
) -> (Lifetime, Vec<Content<'r>>) {
    let responses: Vec<&Response> = transcript
        .responses()
        .filter(|r| r.model != "<synthetic>")
        .collect();
    let mut origins = HashMap::new();
    for u in transcript.user_messages() {
        origins.entry(u.text.as_str()).or_insert(u);
    }
    let mut lookup = Lookup {
        steps: responses
            .iter()
            .enumerate()
            .map(|(i, r)| (r.message_id.as_str(), i))
            .collect(),
        origins,
        names: transcript
            .tool_uses()
            .map(|u| (u.id.clone(), u.name.clone()))
            .collect(),
    };
    // Requests share their messages, so each message is read once.
    let mut by_message: HashMap<*const Message, Vec<Unit>> = HashMap::new();
    let mut by_shape: HashMap<String, [Unit; 2]> = HashMap::new();
    let mut items: Vec<Item> = Vec::new();
    let mut contents: Vec<Content> = Vec::new();
    let mut previous: Vec<(Key, usize)> = Vec::new();
    let mut steps = Vec::with_capacity(responses.len());
    let mut after = 0;
    // Where each step's cache ended: cache_read + cache_write.
    let mut ends: Vec<u64> = Vec::new();
    let mut last_shape: Option<String> = None;
    for (step, r) in responses.into_iter().enumerate() {
        let start = r.lines[0].clone();
        let end = r.counted_line().clone();
        let compactions = transcript
            .compactions
            .iter()
            .filter(|c| c.line.line > after && c.line.line < start.line.line)
            .cloned()
            .collect();
        after = end.line.line;
        let request = requests.for_response(&r.message_id);
        let shape_changed = match &request {
            Ok(req) => last_shape
                .replace(req.shape.hash.clone())
                .is_some_and(|h| h != req.shape.hash),
            Err(_) => false,
        };
        let context = request.map(|req| {
            let shape = by_shape
                .entry(req.shape.hash.clone())
                .or_insert_with(|| shape_units(&req.shape));
            for m in &req.messages {
                by_message
                    .entry(Arc::as_ptr(m))
                    .or_insert_with(|| lookup.units(m));
            }
            let mut units: Vec<&Unit> = shape.iter().collect();
            let mut made_from = vec![
                Content::System(&req.shape.system),
                Content::Tools(&req.shape.tools),
            ];
            let mut marker = None;
            for (i, m) in req.messages.iter().enumerate() {
                for u in &by_message[&Arc::as_ptr(m)] {
                    if req
                        .marker
                        .as_ref()
                        .is_some_and(|k| k.message == i && u.blocks.contains(&k.block))
                    {
                        marker = Some(units.len());
                    }
                    units.push(u);
                    made_from.push(Content::Blocks(&m.blocks[u.blocks.clone()]));
                }
            }
            // Equal blocks pair up in order, so the same text twice stays two items.
            let mut open: HashMap<Key, VecDeque<usize>> = HashMap::new();
            for &(k, id) in &previous {
                open.entry(k).or_default().push_back(id);
            }
            let mut ids = Vec::with_capacity(units.len());
            let mut new = Vec::new();
            for (u, content) in units.iter().zip(made_from) {
                let id = match open.get_mut(&u.key).and_then(VecDeque::pop_front) {
                    Some(id) => id,
                    None => {
                        items.push(Item {
                            kind: u.kind.clone(),
                            chars: u.chars,
                            other_parts: u.other_parts,
                            empty_thinking: u.empty_thinking,
                            first: step,
                            last: step,
                            left: None,
                            sources: u.sources.clone(),
                            preview: u.preview.clone(),
                            message: u.message.clone(),
                            trace: Trace::default(),
                        });
                        contents.push(content);
                        new.push(items.len() - 1);
                        items.len() - 1
                    }
                };
                items[id].last = step;
                ids.push(id);
            }
            for id in open.into_values().flatten() {
                items[id].left = Some(step);
            }
            previous = units
                .iter()
                .map(|u| u.key)
                .zip(ids.iter().copied())
                .collect();
            let chars = ids.iter().map(|&i| items[i].chars).sum();
            StepContext {
                marker: marker.map(|i| ids[i]),
                items: ids,
                new,
                chars: Traced::new(chars, vec![counted(&req.at)]),
            }
        });
        let u = r.usage;
        let mut sources = vec![counted(&end.line)];
        // No tolerance: a near match is not a match.
        let reach = if u.cache_read == 0 {
            Reach::Nothing
        } else {
            match ends.iter().rposition(|&e| e == u.cache_read) {
                Some(j) => {
                    let s: &Step = &steps[j];
                    sources.push(counted(&s.end.line));
                    Reach::Through {
                        step: j,
                        item: s.context.as_ref().ok().and_then(|c| c.marker),
                    }
                }
                None => Reach::Unknown,
            }
        };
        let cache = CacheReach {
            read: u.cache_read,
            prompt: u.input + u.cache_read + u.cache_write,
            reach,
            cut: ends.last().is_some_and(|&e| u.cache_read < e),
            shape_changed,
            sources,
        };
        ends.push(u.cache_read + u.cache_write);
        steps.push(Step {
            message_id: r.message_id.clone(),
            model: r.model.clone(),
            start,
            end,
            text: r.text.clone(),
            tool_uses: r.tool_uses.clone(),
            usage: usage(r),
            compactions,
            context,
            cache,
        });
    }
    let traces = references::trace(&steps, &items, &contents, requests);
    for (i, t) in items.iter_mut().zip(traces) {
        i.trace = t;
    }
    (Lifetime { steps, items }, contents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{ParseOutcome, parse_file};
    use crate::references::{Outcome, Place, Written};
    use std::path::PathBuf;
    fn path(name: &str) -> PathBuf {
        let folder = if name == "s-solo" {
            "projects/-work-alpha"
        } else {
            "lifetime/projects/-work-beta"
        };
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/claude")
            .join(folder)
            .join(format!("{name}.jsonl"))
    }
    fn lifetime(name: &str) -> Lifetime {
        let p = path(name);
        let ParseOutcome::Parsed(t) = parse_file(&p).unwrap() else {
            panic!()
        };
        build(
            &t,
            &Requests::read(t.file.clone(), &crate::source::read_lines(&p).unwrap()),
        )
    }
    #[test]
    fn items_arrive_one_step_after_the_call() {
        let l = lifetime("l-short");
        let lines = crate::source::read_lines(&path("l-short")).unwrap();
        for tool in ["Read", "Grep"] {
            let result = l
                .items
                .iter()
                .find(|i| matches!(&i.kind,ItemKind::ToolResult{name,..} if name==tool))
                .unwrap();
            assert_eq!(result.first, 1);
            let line = &lines[result.sources[0].at.line as usize - 1];
            let v: Value = serde_json::from_str(line).unwrap();
            let call = l.steps[0]
                .tool_uses
                .iter()
                .find(|u| u.name == tool)
                .unwrap();
            assert_eq!(v["message"]["content"][0]["tool_use_id"], call.id);
        }
        assert!(
            l.items
                .iter()
                .any(|i| i.kind == ItemKind::Output { step: Some(0) } && i.first == 1)
        );
    }
    #[test]
    fn same_text_twice_is_two_items() {
        let l = lifetime("l-short");
        assert_eq!(
            l.items
                .iter()
                .filter(|i| i.kind == ItemKind::Message(Origin::Human) && i.chars == 8)
                .map(|i| i.first)
                .collect::<Vec<_>>(),
            [1, 2]
        );
    }
    #[test]
    fn reminder_is_a_note_and_prompt_is_a_message() {
        let l = lifetime("l-short");
        let ids = &l.steps[0].context.as_ref().unwrap().items;
        assert_eq!(l.items[ids[2]].kind, ItemKind::Note);
        assert_eq!(l.items[ids[3]].kind, ItemKind::Message(Origin::Human));
    }
    #[test]
    fn changed_tools_replace_only_the_tools() {
        let l = lifetime("l-cache");
        let tools: Vec<_> = l
            .items
            .iter()
            .filter(|i| i.kind == ItemKind::Tools)
            .collect();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].left, Some(3));
        assert_eq!(
            l.items
                .iter()
                .filter(|i| i.kind == ItemKind::System)
                .count(),
            1
        );
    }
    #[test]
    fn items_leave_without_a_compaction() {
        let l = lifetime("l-leave");
        let r=l.items.iter().find(|i|matches!(&i.kind,ItemKind::ToolResult{tool_use_id,..} if *tool_use_id==l.steps[0].tool_uses[0].id)).unwrap();
        assert_eq!((r.last, r.left), (2, Some(3)));
        assert!(l.steps[3].compactions.is_empty());
    }
    #[test]
    fn compaction_is_on_the_step_after_it() {
        let l = lifetime("l-leave");
        assert_eq!(
            l.steps
                .iter()
                .map(|s| s.compactions.len())
                .collect::<Vec<_>>(),
            [0, 0, 0, 0, 0, 1]
        );
        let before = &l.steps[4].context.as_ref().unwrap().items;
        assert!(before.len() > 2);
        for &i in &before[2..] {
            assert_eq!(l.items[i].left, Some(5));
        }
    }
    #[test]
    fn gaps_do_not_end_items() {
        let l = lifetime("l-gaps");
        let p = l
            .items
            .iter()
            .find(|i| i.kind == ItemKind::Message(Origin::Human))
            .unwrap();
        assert_eq!((p.first, p.last, p.left), (0, 4, None));
        assert!(l.steps[1..4].iter().all(|s| s.context.is_err()));
    }
    #[test]
    fn sizes_add_up() {
        for name in [
            "l-short",
            "l-cache",
            "l-leave",
            "l-parent",
            "l-parent/subagents/agent-ab71261d6201a23c7",
            "l-gaps",
        ] {
            let l = lifetime(name);
            for c in l.steps.iter().filter_map(|s| s.context.as_ref().ok()) {
                assert_eq!(
                    c.chars.value,
                    c.items.iter().map(|&i| l.items[i].chars).sum::<u64>()
                );
            }
        }
    }
    #[test]
    fn older_run_has_steps_without_context() {
        let l = lifetime("s-solo");
        assert_eq!(l.steps.len(), 3);
        assert!(l.items.is_empty());
        for s in l.steps {
            assert_eq!(s.context, Err(NotRecorded::NoReference));
            assert_ne!(s.usage.value, Usage::default());
        }
    }
    #[test]
    fn cache_reaches_the_previous_step() {
        let l = lifetime("l-cache");
        for (s, through) in [(1, 0), (2, 1)] {
            let c = &l.steps[s].cache;
            let marker = l.steps[through].context.as_ref().unwrap().marker;
            assert!(marker.is_some());
            assert_eq!(
                c.reach,
                Reach::Through {
                    step: through,
                    item: marker
                }
            );
            assert!(!c.cut);
        }
    }
    #[test]
    fn cache_cut_to_nothing() {
        let c = &lifetime("l-cache").steps[3].cache;
        assert_eq!(c.reach, Reach::Nothing);
        assert!(c.cut && c.shape_changed);
    }
    #[test]
    fn no_match_is_unknown() {
        let l = lifetime("l-cache");
        let c = &l.steps[4].cache;
        assert_eq!((&c.reach, c.read), (&Reach::Unknown, 99));
        assert!(!l.steps[..3].iter().any(|s| s.cache.shape_changed));
    }
    #[test]
    fn older_runs_keep_cache_counts() {
        let l = lifetime("s-solo");
        for s in &l.steps {
            let u = s.usage.value;
            assert_eq!(s.cache.read, u.cache_read);
            assert_eq!(s.cache.prompt, u.input + u.cache_read + u.cache_write);
        }
        assert_eq!(l.steps[0].cache.reach, Reach::Nothing);
        assert_eq!(
            l.steps[1].cache.reach,
            Reach::Through {
                step: 0,
                item: None
            }
        );
        assert_eq!(l.steps[1].cache.sources.len(), 2);
        assert_eq!(l.steps[2].cache.reach, Reach::Unknown);
    }
    fn indexed(projects: &std::path::Path, session: &str) -> Session {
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
    fn beta() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/lifetime/projects")
    }
    /// `l-short` alone, in a temp folder that tests may change.
    fn short_copy() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("-work-beta/l-short.jsonl");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::copy(path("l-short"), &file).unwrap();
        (dir, file)
    }
    #[test]
    fn loads_main_agent_and_subagent() {
        let s = indexed(&beta(), "l-parent");
        assert_eq!(s.agents.len(), 2);
        for (agent, count) in [(0, 1), (1, 2)] {
            let l = load(&s, agent).unwrap();
            assert_eq!(l.steps.len(), count);
            assert!(l.steps.iter().all(|s| s.context.is_ok()));
        }
        assert!(load(&s, 2).is_err());
    }
    #[test]
    fn grown_file_adds_no_steps() {
        let (dir, file) = short_copy();
        let s = indexed(dir.path(), "l-short");
        let before = load(&s, 0).unwrap();
        let lines = crate::source::read_lines(&file).unwrap();
        let last = lines
            .iter()
            .rev()
            .find(|l| l.contains(r#""type":"assistant""#))
            .unwrap();
        let mut grown = std::fs::read_to_string(&file).unwrap();
        grown.push_str(&last.replace("msg_a3", "msg_a4"));
        grown.push_str("\n{\"type\":\"assi");
        std::fs::write(&file, grown).unwrap();
        assert_eq!(load(&s, 0).unwrap(), before);
    }
    #[test]
    fn deleted_file_is_an_error() {
        let (dir, file) = short_copy();
        let s = indexed(dir.path(), "l-short");
        std::fs::remove_file(file).unwrap();
        assert!(load(&s, 0).is_err());
    }
    #[test]
    fn same_input_same_output() {
        assert_eq!(lifetime("l-short"), lifetime("l-short"));
    }
    fn of_kind(l: &Lifetime, f: impl Fn(&ItemKind) -> bool) -> usize {
        l.items.iter().position(|i| f(&i.kind)).unwrap()
    }
    fn first_prompt(l: &Lifetime) -> usize {
        of_kind(l, |k| *k == ItemKind::Message(Origin::Human))
    }
    fn span(steps: Range<usize>, recorded: bool) -> Span {
        Span { steps, recorded }
    }
    #[test]
    fn previews_are_the_first_counted_text() {
        let l = lifetime("l-short");
        let of = |f: &dyn Fn(&ItemKind) -> bool| l.items[of_kind(&l, f)].preview.as_str();
        assert_eq!(of(&|k| *k == ItemKind::System), "Review files");
        assert_eq!(of(&|k| *k == ItemKind::Note), "Reminder");
        assert_eq!(
            of(&|k| matches!(k, ItemKind::ToolResult { name, .. } if name == "Read")),
            "result a1"
        );
        assert!(of(&|k| *k == ItemKind::Tools).starts_with("[{"));
    }
    #[test]
    fn a_preview_is_at_most_240_characters() {
        assert_eq!(preview(&"é".repeat(300)), "é".repeat(240));
        assert_eq!(preview("short é"), "short é");
    }
    #[test]
    fn a_message_keeps_its_own_line() {
        let l = lifetime("l-short");
        let ParseOutcome::Parsed(t) = parse_file(&path("l-short")).unwrap() else {
            panic!()
        };
        let first = t.user_messages().next().unwrap();
        assert_eq!(
            l.items[first_prompt(&l)].message.as_ref(),
            Some(&first.at.line)
        );
        let note = of_kind(&l, |k| *k == ItemKind::Note);
        assert_eq!(l.items[note].message, None);
    }
    #[test]
    fn spans_show_gaps() {
        let l = lifetime("l-gaps");
        assert_eq!(
            l.spans(first_prompt(&l)),
            [span(0..1, true), span(1..4, false), span(4..5, true)]
        );
    }
    #[test]
    fn a_span_stops_where_the_item_left() {
        let l = lifetime("l-leave");
        let id = &l.steps[0].tool_uses[0].id;
        let item = of_kind(
            &l,
            |k| matches!(k, ItemKind::ToolResult { tool_use_id, .. } if tool_use_id == id),
        );
        assert_eq!(l.spans(item), [span(1..3, true)]);
    }
    #[test]
    fn an_open_end_is_not_recorded() {
        let mut l = lifetime("l-gaps");
        let p = first_prompt(&l);
        l.steps[4].context = Err(NotRecorded::NoReference);
        l.items[p].last = 0;
        assert_eq!(l.spans(p), [span(0..1, true), span(1..5, false)]);
    }

    fn ix(l: &Lifetime, name: &str) -> usize {
        of_kind(
            l,
            |k| matches!(k, ItemKind::ToolResult { name: n, .. } if n == name),
        )
    }
    fn texts(t: &Trace) -> Vec<&str> {
        t.values.iter().map(|v| v.text.as_str()).collect()
    }
    fn matched<'a>(t: &'a Trace, text: &str) -> Vec<(usize, &'a Written)> {
        let v = t.values.iter().find(|v| v.text == text).unwrap();
        v.matches.iter().map(|m| (m.step, &m.written)).collect()
    }
    fn places(t: &Trace) -> Vec<&Place> {
        t.parts.iter().map(|p| &p.place).collect()
    }
    /// `l-refs` with its text changed.
    fn changed(f: impl Fn(&str) -> String) -> Lifetime {
        let text = f(&std::fs::read_to_string(path("l-refs")).unwrap());
        let file: Arc<str> = "x".into();
        let ParseOutcome::Parsed(t) = crate::parse::parse_str(file.clone(), &text) else {
            panic!()
        };
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        build(&t, &Requests::read(file, &lines))
    }
    #[test]
    fn text_result_is_traced_by_line() {
        let l = lifetime("l-refs");
        let t = &l.items[ix(&l, "Read")].trace;
        assert_eq!(texts(t), ["burst_limit", "RATE_MAX", "4096", "retryAfter"]);
        assert_eq!(
            places(t),
            [&Place::Line(1), &Place::Line(2), &Place::Line(4)]
        );
        assert_eq!((t.referenced(), t.parts_referenced()), (3, 2));
        assert_eq!(t.steps(), [1, 2]);
        assert_eq!(t.outcome(), Outcome::Referenced { last: 2 });
    }
    #[test]
    fn json_result_is_traced_by_field() {
        let l = lifetime("l-refs");
        let t = &l.items[ix(&l, "mcp__ci__report")].trace;
        // `by_file` is keyed by path, so its key is a value (D-34).
        assert_eq!(
            texts(t),
            [
                "src/only.rs",
                "Notice period",
                "Grace days",
                "src/extra.rs",
                "71.4"
            ]
        );
        let field = |f: &str| Place::Field(f.into());
        assert_eq!(
            places(t),
            [
                &field("by_file.*"),
                &field("files[].label"),
                &field("files[].path"),
                &field("pct")
            ]
        );
        assert_eq!((t.referenced(), t.parts_referenced()), (1, 1));
        assert_eq!(matched(t, "Notice period"), [(2, &Written::Text)]);
    }
    #[test]
    fn a_value_from_the_call_is_not_new() {
        let l = lifetime("l-refs");
        let owners: Vec<usize> = (0..l.items.len())
            .filter(|&i| texts(&l.items[i].trace).contains(&"src/limits.rs"))
            .collect();
        assert_eq!(owners, [first_prompt(&l)]);
        let t = &l.items[owners[0]].trace;
        assert_eq!(
            matched(t, "src/limits.rs"),
            [(0, &Written::Call(0)), (2, &Written::Call(0))]
        );
    }
    #[test]
    fn an_edit_confirmation_has_nothing_new() {
        // It names one path from the prompt, and one that is a key in the report.
        let l = lifetime("l-refs");
        let t = &l.items[ix(&l, "Edit")].trace;
        assert_eq!(t.outcome(), Outcome::NothingNew);
    }
    #[test]
    fn no_credit_after_leaving() {
        let l = lifetime("l-refs");
        let t = &l.items[ix(&l, "Read")].trace;
        assert_eq!(matched(t, "4096"), [(2, &Written::Call(0))]);
    }
    #[test]
    fn a_value_that_comes_back_has_a_new_owner() {
        let l = lifetime("l-refs");
        let i = l
            .items
            .iter()
            .find(|i| i.preview.starts_with("Earlier"))
            .unwrap();
        assert_eq!(matched(&i.trace, "RATE_MAX"), [(4, &Written::Text)]);
        assert_eq!(places(&i.trace), [&Place::Line(1)]);
    }
    #[test]
    fn matches_name_their_lines() {
        let l = lifetime("l-refs");
        let lines = crate::source::read_lines(&path("l-refs")).unwrap();
        let mut count = 0;
        for v in l.items.iter().flat_map(|i| &i.trace.values) {
            for m in &v.matches {
                count += 1;
                assert!(
                    lines[m.at.line as usize - 1].contains(&v.text),
                    "{}",
                    v.text
                );
                if let Written::Call(c) = m.written {
                    assert_eq!(l.steps[m.step].tool_uses[c].at.line, m.at);
                }
            }
        }
        assert_eq!(count, 7);
    }
    #[test]
    fn output_is_an_item_too() {
        let l = lifetime("l-refs");
        let of =
            |step| &l.items[of_kind(&l, |k| *k == ItemKind::Output { step: Some(step) })].trace;
        assert_eq!(texts(of(1)), ["run_77"]);
        assert!(of(1).parts.is_empty());
        // New values that never come up again are not "nothing new".
        assert_eq!(texts(of(2)), ["71.45", "8192"]);
        assert_eq!(of(2).outcome(), Outcome::NoReference);
    }
    #[test]
    fn text_written_after_indexing_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("-work-beta/l-refs.jsonl");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::copy(path("l-refs"), &file).unwrap();
        let s = indexed(dir.path(), "l-refs");
        let before = load(&s, 0).unwrap();
        let mut grown = std::fs::read_to_string(&file).unwrap();
        let last = grown.lines().last().unwrap().to_string();
        assert!(last.contains("RATE_MAX and 4096 stay"));
        grown.push_str(&last.replace("and 4096 stay", "again"));
        grown.push('\n');
        std::fs::write(&file, grown).unwrap();
        assert_eq!(load(&s, 0).unwrap(), before);
    }
    #[test]
    fn gaps_still_count() {
        let l = changed(|t| t.replace(r#","requestRef":"f3""#, ""));
        assert!(l.steps[2].context.is_err() && l.steps[3].context.is_ok());
        let t = &l.items[ix(&l, "Read")].trace;
        assert_eq!(matched(t, "4096"), [(2, &Written::Call(0))]);
    }

    #[test]
    fn a_gap_before_arrival_is_not_called_no_reference() {
        let without = |steps: &[&str]| {
            changed(|t| {
                steps.iter().fold(t.to_string(), |t, s| {
                    t.replace(&format!(r#","requestRef":"{s}""#), "")
                })
            })
        };
        assert!(without(&[]).items.iter().all(|i| !i.trace.late));

        // The step after the Read result quotes it, but is not recorded.
        let l = without(&["f2"]);
        let late: Vec<usize> = (0..l.items.len())
            .filter(|&i| l.items[i].trace.late)
            .collect();
        // The call and its result were both there before that step.
        let call = of_kind(&l, |k| *k == ItemKind::Output { step: Some(0) });
        assert_eq!(late, [call, ix(&l, "Read")]);
        let t = &l.items[late[1]].trace;
        assert_eq!(t.outcome(), Outcome::Referenced { last: 2 });

        // Now neither step that quotes it is recorded.
        let l = without(&["f2", "f3"]);
        let t = &l.items[ix(&l, "Read")].trace;
        assert_eq!((t.referenced(), t.outcome()), (0, Outcome::NotKnown));
    }
}
