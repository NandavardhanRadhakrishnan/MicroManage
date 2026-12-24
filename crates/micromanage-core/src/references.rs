//! Which values of a context item the agent wrote again later. A match is a
//! hint: an agent can use something without quoting it.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use serde_json::Value as Json;

use crate::context::{Block, Requests};
use crate::lifetime::{Item, ItemKind, Step};
use crate::source::LineRef;

/// Which version of the rule made a result. Raise it when the rule changes, so
/// that stored summaries are redone. 2: keys that are data are values (D-34).
pub const RULE_VERSION: u32 = 2;

/// Fixed, not a setting. In characters.
const MIN_CHARS: usize = 4;

fn letter_or_digit(c: char) -> bool {
    c.is_alphabetic() || c.is_ascii_digit()
}

fn is_word(c: char) -> bool {
    letter_or_digit(c) || c == '_'
}

/// Trimmed runs of letters, digits and `_ . / \ : -`, as byte ranges, in order.
pub(crate) fn runs(text: &str) -> impl Iterator<Item = Range<usize>> {
    text.split(|c| !is_word(c) && !matches!(c, '.' | '/' | '\\' | ':' | '-'))
        .filter_map(|part| {
            let run = part.trim_matches(|c| !is_word(c));
            let start = run.as_ptr() as usize - text.as_ptr() as usize;
            (!run.is_empty()).then(|| start..start + run.len())
        })
}

/// What sets a path, an identifier or a number apart from an ordinary word.
fn has_mark(text: &str) -> bool {
    let (mut before, mut last) = (' ', ' ');
    for c in text.chars() {
        if c.is_ascii_digit()
            || matches!(c, '_' | '/' | '\\')
            || last.is_lowercase() && c.is_uppercase()
            || letter_or_digit(before) && last == '.' && letter_or_digit(c)
        {
            return true;
        }
        (before, last) = (last, c);
    }
    false
}

fn long_enough(text: &str) -> bool {
    text.chars().nth(MIN_CHARS - 1).is_some()
}

/// Whether a trimmed run is a value.
fn is_value(run: &str) -> bool {
    long_enough(run) && has_mark(run)
}

/// Whether a whole JSON string or number is a value.
fn is_json_value(text: &str) -> bool {
    long_enough(text) && text.contains(is_word) && (text.contains(' ') || has_mark(text))
}

/// Whether an object key is data rather than a name (D-34). Such keys are
/// written `*` in a field path. Data is only digits, or has a slash or
/// backslash, a dot between two letters or digits, or a digit with a `-` or
/// `:`, as file paths, dates and ids do. An underscore or a lower-case letter
/// before an upper-case one marks a name, such as `duration_ms`.
pub(crate) fn is_data_key(key: &str) -> bool {
    if key.is_empty() {
        return false;
    }
    if key.bytes().all(|b| b.is_ascii_digit()) || key.contains(['/', '\\']) {
        return true;
    }
    let chars: Vec<char> = key.chars().collect();
    let dotted = chars
        .windows(3)
        .any(|w| w[1] == '.' && letter_or_digit(w[0]) && letter_or_digit(w[2]));
    let digit = chars.iter().any(|c| c.is_ascii_digit());
    dotted || digit && key.contains(['-', ':'])
}

/// The kinds of the keys merged into `*` in one field path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct KeyKinds(pub u8);

impl KeyKinds {
    /// Keys made only of digits, such as row numbers.
    pub const NUMBERS: u8 = 1;
    /// Other keys that are data, such as file paths.
    pub const PATHS: u8 = 2;

    pub fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    fn of(key: &str) -> KeyKinds {
        if key.bytes().all(|b| b.is_ascii_digit()) {
            KeyKinds(Self::NUMBERS)
        } else {
            KeyKinds(Self::PATHS)
        }
    }
}

impl std::ops::BitOrAssign for KeyKinds {
    fn bitor_assign(&mut self, o: KeyKinds) {
        self.0 |= o.0;
    }
}

/// One string, number or key met by [`visit`].
enum Visit<'a> {
    Value(&'a str),
    /// A key that is data. Its field is the path it makes, ending in `*`.
    Key(&'a str),
}

/// Calls `f` with every string and number and every key that is data, the
/// field it is in and the kinds of keys merged into that field. Keys go in
/// sorted order, because `serde_json` keeps them sorted in some builds and as
/// written in others. A key that is data is written `*`.
fn visit(v: &Json, field: &mut String, kinds: KeyKinds, f: &mut impl FnMut(&str, KeyKinds, Visit)) {
    let end = field.len();
    match v {
        Json::String(s) => f(field, kinds, Visit::Value(s)),
        Json::Number(n) => f(field, kinds, Visit::Value(&n.to_string())),
        Json::Array(a) => {
            field.push_str("[]");
            for v in a {
                visit(v, field, kinds, f);
            }
        }
        Json::Object(o) => {
            let mut entries: Vec<_> = o.iter().collect();
            entries.sort_unstable_by_key(|(k, _)| *k);
            for (k, v) in entries {
                if end > 0 {
                    field.push('.');
                }
                let mut inner = kinds;
                if is_data_key(k) {
                    field.push('*');
                    inner |= KeyKinds::of(k);
                    f(field, inner, Visit::Key(k));
                } else {
                    field.push_str(k);
                }
                visit(v, field, inner, f);
                field.truncate(end);
            }
        }
        Json::Null | Json::Bool(_) => {}
    }
    field.truncate(end);
}

/// Calls `f` with every string and number, and the field it is in.
fn walk(v: &Json, field: &mut String, f: &mut impl FnMut(&str, &str)) {
    visit(v, field, KeyKinds::default(), &mut |field, _, x| {
        if let Visit::Value(s) = x {
            f(field, s)
        }
    });
}

/// The kinds of merged keys of each field that has any.
pub(crate) fn field_kinds(v: &Json) -> HashMap<String, KeyKinds> {
    let mut out: HashMap<String, KeyKinds> = HashMap::new();
    visit(
        v,
        &mut String::new(),
        KeyKinds::default(),
        &mut |field, kinds, _| {
            if kinds != KeyKinds::default() {
                *out.entry(field.to_string()).or_default() |= kinds;
            }
        },
    );
    out
}

/// `text` as JSON, when all of it is one object or array.
pub(crate) fn json(text: &str) -> Option<Json> {
    if !text.trim_start().starts_with(['{', '[']) {
        return None;
    }
    serde_json::from_str(text).ok()
}

/// Each value with its field, sorted by field. Values of the same field in
/// different elements of an array stay in the order of the array.
fn json_values(v: &Json) -> Vec<(String, String)> {
    let mut out = Vec::new();
    visit(
        v,
        &mut String::new(),
        KeyKinds::default(),
        &mut |field, _, x| {
            let (Visit::Value(v) | Visit::Key(v)) = x;
            if is_json_value(v) {
                out.push((field.to_string(), v.to_string()));
            }
        },
    );
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Every string and number in `v`.
pub(crate) fn strings(v: &Json) -> Vec<String> {
    let mut out = Vec::new();
    walk(v, &mut String::new(), &mut |_, s| out.push(s.to_string()));
    out
}

/// Every key in `v`.
fn keys(v: &Json, out: &mut Vec<String>) {
    match v {
        Json::Array(a) => a.iter().for_each(|v| keys(v, out)),
        Json::Object(o) => {
            for (k, v) in o {
                out.push(k.clone());
                keys(v, out);
            }
        }
        _ => {}
    }
}

/// The values in which a run stands.
#[derive(Clone, Default)]
struct Filed {
    /// The value that is this run and nothing else.
    whole: Option<u32>,
    /// Longer values, and where this run starts in each.
    phrases: Vec<(u32, usize)>,
}

/// Every value of one agent, each with a number.
#[derive(Clone, Default)]
pub(crate) struct Vocabulary {
    values: Vec<Arc<str>>,
    ids: HashMap<Arc<str>, u32>,
    runs: HashMap<String, Filed>,
}

impl Vocabulary {
    /// The same text always gets the same number.
    pub(crate) fn add(&mut self, value: &str) -> u32 {
        if let Some(&id) = self.ids.get(value) {
            return id;
        }
        let id = self.values.len() as u32;
        let text: Arc<str> = value.into();
        self.values.push(text.clone());
        self.ids.insert(text, id);
        // One run is enough to find a value by. The one with the fewest values
        // so far keeps thousands of similar values from being tried in turn.
        let filed = |r: &Range<usize>| {
            let f = self.runs.get(&value[r.clone()]);
            (f.map_or(0, |f| f.phrases.len()), usize::MAX - r.len())
        };
        if let Some(r) = runs(value).min_by_key(filed) {
            let f = self.runs.entry(value[r.clone()].to_string()).or_default();
            if r.len() == value.len() {
                f.whole = Some(id);
            } else {
                f.phrases.push((id, r.start));
            }
        }
        id
    }

    /// The values that appear whole in `text`, each once, in order of first
    /// appearance. Whole: no run of `text` crosses the value's start or end.
    pub(crate) fn find(&self, text: &str) -> Vec<u32> {
        let all: Vec<Range<usize>> = runs(text).collect();
        let crossed = |at: usize| {
            let i = all.partition_point(|r| r.end <= at);
            all.get(i).is_some_and(|r| r.start < at)
        };
        let mut found: Vec<(usize, u32)> = Vec::new();
        for r in &all {
            let Some(f) = self.runs.get(&text[r.clone()]) else {
                continue;
            };
            found.extend(f.whole.map(|id| (r.start, id)));
            for &(id, offset) in &f.phrases {
                let value = self.values[id as usize].as_bytes();
                if let Some(start) = r.start.checked_sub(offset)
                    && text.as_bytes()[start..].starts_with(value)
                    && !crossed(start)
                    && !crossed(start + value.len())
                {
                    found.push((start, id));
                }
            }
        }
        found.sort_unstable();
        let mut seen = HashSet::new();
        found.retain(|(_, id)| seen.insert(*id));
        found.into_iter().map(|(_, id)| id).collect()
    }

    /// The values that appear whole in any of `texts`, each once.
    pub(crate) fn find_all(&self, texts: &[impl AsRef<str>]) -> Vec<u32> {
        let mut seen = HashSet::new();
        let found = texts.iter().flat_map(|t| self.find(t.as_ref()));
        found.filter(|id| seen.insert(*id)).collect()
    }
}

/// One item's new values and where the agent wrote them later.
#[derive(Debug, Default, PartialEq)]
pub struct Trace {
    /// Distinct values that were not in the context before, in order of
    /// appearance. In JSON, keys count as sorted.
    pub values: Vec<NewValue>,
    /// The lines or fields that hold at least one of `values`. Lines are in
    /// order, fields are sorted by name. Empty for the system prompt, the tool
    /// definitions, tool changes and the agent's own output, which are not one
    /// text.
    pub parts: Vec<Part>,
    /// It was in the transcript before a step that was not recorded, and it
    /// arrived after that step. What the agent wrote there was not searched, so
    /// there may be more references than `matches` has.
    pub late: bool,
}

#[derive(Debug, PartialEq)]
pub struct NewValue {
    pub text: String,
    /// In order of step. One per text block or call that contains it.
    pub matches: Vec<Match>,
}

#[derive(Debug, PartialEq)]
pub struct Match {
    pub step: usize,
    pub written: Written,
    pub at: LineRef,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Written {
    Text,
    /// An index into the step's `tool_uses`.
    Call(usize),
}

#[derive(Debug, PartialEq)]
pub struct Part {
    pub place: Place,
    /// Indices into `Trace::values`.
    pub values: Vec<usize>,
    /// For a field, the kinds of keys merged into its `*`. Empty for lines.
    pub keys: KeyKinds,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// Counted from 1 inside the item's text.
    Line(u32),
    Field(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    /// It had no value that was not already in the context.
    NothingNew,
    /// None of its new values appears later.
    NoReference,
    /// None was found, but not every step was searched (`Trace::late`).
    NotKnown,
    Referenced {
        last: usize,
    },
}

impl Trace {
    pub fn outcome(&self) -> Outcome {
        let last = self
            .values
            .iter()
            .filter_map(|v| v.matches.last())
            .max_by_key(|m| m.step);
        match last {
            Some(m) => Outcome::Referenced { last: m.step },
            None if self.values.is_empty() => Outcome::NothingNew,
            None if self.late => Outcome::NotKnown,
            None => Outcome::NoReference,
        }
    }

    /// How many of `values` the agent wrote later.
    pub fn referenced(&self) -> usize {
        self.values.iter().filter(|v| !v.matches.is_empty()).count()
    }

    /// How many of `parts` hold a value the agent wrote later.
    pub fn parts_referenced(&self) -> usize {
        let hit = |p: &&Part| p.values.iter().any(|&v| !self.values[v].matches.is_empty());
        self.parts.iter().filter(hit).count()
    }

    /// Every step with a match, once each, in order.
    pub fn steps(&self) -> Vec<usize> {
        let all = self.values.iter().flat_map(|v| &v.matches);
        all.map(|m| m.step)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

/// What an item was made from.
#[derive(Clone, Copy)]
pub(crate) enum Content<'a> {
    System(&'a [Json]),
    Tools(&'a [Json]),
    Blocks(&'a [Block]),
}

/// A result's text blocks, joined by line breaks.
pub(crate) fn result_text(content: &Json) -> Cow<'_, str> {
    match content {
        Json::String(s) => s.into(),
        Json::Array(parts) => {
            let texts = parts.iter().filter(|b| b["type"] == "text");
            let texts: Vec<&str> = texts.filter_map(|b| b["text"].as_str()).collect();
            match texts[..] {
                [one] => one.into(),
                _ => texts.join("\n").into(),
            }
        }
        _ => "".into(),
    }
}

/// What the rule reads from one item.
#[derive(Default)]
struct Reading<'a> {
    /// Every value, with its place when the item is one text.
    values: Vec<(Option<Place>, String)>,
    /// Everything that can contain a value.
    texts: Vec<Cow<'a, str>>,
    /// The kinds of merged keys of each field of a JSON result.
    kinds: HashMap<String, KeyKinds>,
}

impl<'a> Reading<'a> {
    fn of(kind: &ItemKind, content: Content<'a>) -> Self {
        let mut out = Self::default();
        let one_text = matches!(
            kind,
            ItemKind::ToolResult { .. } | ItemKind::Message(_) | ItemKind::Note
        );
        match content {
            Content::System(blocks) => {
                for t in blocks.iter().filter_map(|b| b["text"].as_str()) {
                    out.text(t.into(), one_text);
                }
            }
            Content::Tools(tools) => tools.iter().for_each(|t| out.json(t)),
            Content::Blocks(blocks) => {
                for b in blocks.iter().map(|b| &b.value) {
                    match b["type"].as_str() {
                        Some(t @ ("text" | "thinking")) => {
                            out.text(b[t].as_str().unwrap_or_default().into(), one_text)
                        }
                        Some("tool_use") => out.json(&b["input"]),
                        Some("tool_addition" | "tool_removal") => out.json(&b["tool"]),
                        Some("tool_result") => out.result(result_text(&b["content"])),
                        _ => {}
                    }
                }
            }
        }
        out
    }

    fn text(&mut self, text: Cow<'a, str>, numbered: bool) {
        for (i, line) in text.split('\n').enumerate() {
            let place = numbered.then_some(Place::Line(i as u32 + 1));
            let found = runs(line).map(|r| &line[r]).filter(|r| is_value(r));
            self.values
                .extend(found.map(|v| (place.clone(), v.to_string())));
        }
        self.texts.push(text);
    }

    /// Strings and numbers that are not a tool's result: the text rule.
    fn json(&mut self, v: &Json) {
        for s in strings(v) {
            self.text(s.into(), false);
        }
        self.keys(v);
    }

    fn result(&mut self, text: Cow<'a, str>) {
        let Some(v) = json(&text) else {
            return self.text(text, true);
        };
        let values = json_values(&v).into_iter();
        self.values
            .extend(values.map(|(f, v)| (Some(Place::Field(f)), v)));
        self.kinds = field_kinds(&v);
        self.texts.extend(strings(&v).into_iter().map(Cow::from));
        self.keys(&v);
    }

    fn keys(&mut self, v: &Json) {
        let mut out = Vec::new();
        keys(v, &mut out);
        self.texts.extend(out.into_iter().map(Cow::from));
    }
}

/// Every value of a message's text by the text rule, with its line, counted
/// from 1, and its bytes in `text`, in order.
pub(crate) fn text_values(text: &str) -> Vec<(String, u32, Range<usize>)> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, line) in text.split('\n').enumerate() {
        for r in runs(line).filter(|r| is_value(&line[r.clone()])) {
            out.push((
                line[r.clone()].to_string(),
                i as u32 + 1,
                start + r.start..start + r.end,
            ));
        }
        start += line.len() + 1;
    }
    out
}

/// The texts of an item that can hold a value, each with its line or field
/// when the item is one text. An agent's calls are left out of its output,
/// because the handoff view counts a call's input as part of its result.
pub(crate) fn placed_texts(kind: &ItemKind, content: Content) -> Vec<(Option<Place>, String)> {
    let mut out = Vec::new();
    let one_text = matches!(
        kind,
        ItemKind::ToolResult { .. } | ItemKind::Message(_) | ItemKind::Note
    );
    let text = |text: &str, out: &mut Vec<_>| {
        for (i, line) in text.split('\n').enumerate() {
            let place = one_text.then_some(Place::Line(i as u32 + 1));
            out.push((place, line.to_string()));
        }
    };
    let json = |v: &Json, fields: bool, out: &mut Vec<_>| {
        let mut data = HashSet::new();
        visit(
            v,
            &mut String::new(),
            KeyKinds::default(),
            &mut |field, _, x| {
                let place = fields.then(|| Place::Field(field.to_string()));
                match x {
                    Visit::Value(s) => out.push((place, s.to_string())),
                    Visit::Key(k) => {
                        data.insert(k.to_string());
                        out.push((place, k.to_string()));
                    }
                }
            },
        );
        let mut k = Vec::new();
        keys(v, &mut k);
        out.extend(
            k.into_iter()
                .filter(|k| !data.contains(k))
                .map(|k| (None, k)),
        );
    };
    match content {
        Content::System(blocks) => {
            for t in blocks.iter().filter_map(|b| b["text"].as_str()) {
                text(t, &mut out);
            }
        }
        Content::Tools(tools) => tools.iter().for_each(|t| json(t, false, &mut out)),
        Content::Blocks(blocks) => {
            for b in blocks.iter().map(|b| &b.value) {
                match b["type"].as_str() {
                    Some(t @ ("text" | "thinking")) => {
                        text(b[t].as_str().unwrap_or_default(), &mut out)
                    }
                    Some("tool_addition" | "tool_removal") => json(&b["tool"], false, &mut out),
                    Some("tool_result") => {
                        let t = result_text(&b["content"]);
                        match self::json(&t) {
                            Some(v) => json(&v, one_text, &mut out),
                            None => text(&t, &mut out),
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// Whether the item was in the transcript before `step` began.
fn written_before(item: &Item, step: &Step) -> bool {
    let lines = item.sources.iter().map(|s| &s.at).chain(&item.message);
    lines
        .map(|at| at.line)
        .min()
        .is_some_and(|l| l < step.start.line.line)
}

/// Credits each value to the first item in the context that contained it, and
/// lists where the agent wrote it while that item was in the context. One trace
/// per item. `contents` has one entry per item.
pub(crate) fn trace(
    steps: &[Step],
    items: &[Item],
    contents: &[Content],
    requests: &Requests,
) -> Vec<Trace> {
    let mut vocabulary = Vocabulary::default();
    let mut texts = Vec::with_capacity(items.len());
    let mut values = Vec::with_capacity(items.len());
    let mut kinds = Vec::with_capacity(items.len());
    for (i, c) in items.iter().zip(contents) {
        let r = Reading::of(&i.kind, *c);
        kinds.push(r.kinds);
        let numbered = r
            .values
            .into_iter()
            .map(|(place, v)| (place, vocabulary.add(&v)));
        values.push(numbered.collect::<Vec<_>>());
        texts.push(r.texts);
    }
    let mut arriving: Vec<Vec<usize>> = vec![Vec::new(); steps.len()];
    let mut leaving = arriving.clone();
    for (i, item) in items.iter().enumerate() {
        arriving[item.first].push(i);
        if let Some(s) = item.left {
            leaving[s].push(i);
        }
    }
    let count = vocabulary.values.len();
    // How many items in the context contain each value, and which item and
    // which of its new values it is credited to.
    let mut held = vec![0u32; count];
    let mut owner: Vec<Option<(usize, usize)>> = vec![None; count];
    let mut contained: Vec<Vec<u32>> = vec![Vec::new(); items.len()];
    let mut out: Vec<Trace> = items.iter().map(|_| Trace::default()).collect();
    for (s, step) in steps.iter().enumerate() {
        for &i in &leaving[s] {
            for id in std::mem::take(&mut contained[i]) {
                held[id as usize] -= 1;
                owner[id as usize].take_if(|(item, _)| *item == i);
            }
        }
        // The last step that may have had the arriving items without saying so.
        let gap = s
            .checked_sub(1)
            .map(|b| &steps[b])
            .filter(|b| b.context.is_err());
        for &i in &arriving[s] {
            out[i].late = gap.is_some_and(|b| written_before(&items[i], b));
            let mut in_part = HashSet::new();
            for (place, id) in std::mem::take(&mut values[i]) {
                if held[id as usize] > 0 {
                    continue;
                }
                let t = &mut out[i];
                let (_, value) = *owner[id as usize].get_or_insert_with(|| {
                    t.values.push(NewValue {
                        text: vocabulary.values[id as usize].to_string(),
                        matches: Vec::new(),
                    });
                    (i, t.values.len() - 1)
                });
                let Some(place) = place else { continue };
                if t.parts.last().is_none_or(|p| p.place != place) {
                    let keys = match &place {
                        Place::Field(f) => kinds[i].get(f).copied().unwrap_or_default(),
                        Place::Line(_) => KeyKinds::default(),
                    };
                    t.parts.push(Part {
                        place,
                        values: Vec::new(),
                        keys,
                    });
                }
                let part = t.parts.len() - 1;
                if in_part.insert((part, value)) {
                    t.parts[part].values.push(value);
                }
            }
            contained[i] = vocabulary.find_all(&std::mem::take(&mut texts[i]));
            for &id in &contained[i] {
                held[id as usize] += 1;
            }
        }
        let mut credit = |ids: Vec<u32>, written: Written, at: &LineRef| {
            for (item, value) in ids.into_iter().filter_map(|id| owner[id as usize]) {
                out[item].values[value].matches.push(Match {
                    step: s,
                    written,
                    at: at.clone(),
                });
            }
        };
        // The file may have grown since it was indexed.
        let known = |b: &&Block| b.at.line <= step.end.line.line;
        for b in requests.text_of(&step.message_id).iter().filter(known) {
            let text = b.value["text"].as_str().unwrap_or_default();
            credit(vocabulary.find(text), Written::Text, &b.at);
        }
        for (c, u) in step.tool_uses.iter().enumerate() {
            let ids = vocabulary.find_all(&strings(&u.input));
            credit(ids, Written::Call(c), &u.at.line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_kept_from_text() {
        for v in [
            "src/a.rs",
            "burst_limit",
            "retryAfter",
            "4096",
            "a.rs1",
            "v2.1",
            "C:\\work",
            "12:30",
            "é_été",
            "sha256",
            "node.js",
        ] {
            assert!(is_value(v), "{v}");
        }
        for v in [
            "abc",
            "a_b",
            "412",
            "words",
            "timing-safe",
            "x-forwarded-for",
            "Notice",
            "HTTP",
            "note:this",
        ] {
            assert!(!is_value(v), "{v}");
        }
    }

    #[test]
    fn runs_are_trimmed() {
        let of = |t: &str| runs(t).map(|r| t[r].to_string()).collect::<Vec<_>>();
        assert_eq!(of("See src/a.rs."), ["See", "src/a.rs"]);
        assert_eq!(
            of("--flag=x_1, (é.txt) 🙂b_2…"),
            ["flag", "x_1", "é.txt", "b_2"]
        );
        assert_eq!(of("... -- /"), Vec::<String>::new());
    }

    #[test]
    fn values_kept_from_json() {
        let values = |t: &str| json_values(&json(t).unwrap());
        let got = values(
            r#"{"files":[{"label":"Notice period","ok":true},{"label":"name","n":71.4}],"id":412,"pad":"      "}"#,
        );
        let want = [("files[].label", "Notice period"), ("files[].n", "71.4")];
        assert_eq!(got, want.map(|(f, v)| (f.to_string(), v.to_string())));
        assert_eq!(
            values(r#"["src/a.rs"]"#),
            [("[]".to_string(), "src/a.rs".to_string())]
        );
    }

    #[test]
    fn keys_that_are_data() {
        for k in [
            "100",
            "7",
            "src/a.ts",
            "C:\\work",
            "keys.ts",
            "v2.1",
            "2026-12-01",
            "12:30",
            "a1b2-c3d4",
        ] {
            assert!(is_data_key(k), "{k}");
        }
        for k in [
            "files",
            "lines",
            "Notice period",
            "by_file",
            "duration_ms",
            "retryAfter",
            "run_77",
            "sha256",
            "x-forwarded-for",
            "",
        ] {
            assert!(!is_data_key(k), "{k}");
        }
    }

    #[test]
    fn data_keys_are_merged_and_counted() {
        let v = json(
            r#"{"files":{"src/a.ts":{"pct":71.4},"src/b.ts":{"pct":12.5}},"rows":{"100":["x_11"],"7":["y_22"]}}"#,
        )
        .unwrap();
        let want = [
            ("files.*", "src/a.ts"),
            ("files.*", "src/b.ts"),
            ("files.*.pct", "71.4"),
            ("files.*.pct", "12.5"),
            ("rows.*[]", "x_11"),
            ("rows.*[]", "y_22"),
        ];
        assert_eq!(
            json_values(&v),
            want.map(|(f, v)| (f.to_string(), v.to_string()))
        );
    }

    #[test]
    fn merged_fields_know_their_key_kinds() {
        let v = json(r#"{"files":{"src/a.ts":{"rows":{"100":"x_11"}}},"id":"y_22"}"#).unwrap();
        let kinds = field_kinds(&v);
        assert!(kinds["files.*"].has(KeyKinds::PATHS));
        assert!(!kinds["files.*"].has(KeyKinds::NUMBERS));
        let both = kinds["files.*.rows.*"];
        assert!(both.has(KeyKinds::PATHS) && both.has(KeyKinds::NUMBERS));
        assert!(!kinds.contains_key("id"));
    }

    #[test]
    fn only_a_whole_object_or_array_is_json() {
        for t in [
            r#"{"a":"src/a.rs"#,
            "{\"a\":1}\n{\"a\":2}",
            "4096",
            "\"src/a.rs\"",
            "plain",
        ] {
            assert_eq!(json(t), None, "{t}");
        }
    }

    /// The values found in `text`, out of `values`.
    fn found(values: &[&str], text: &str) -> Vec<String> {
        let mut v = Vocabulary::default();
        for value in values {
            v.add(value);
        }
        let name = |id: u32| values.iter().find(|x| v.clone().add(x) == id).unwrap();
        v.find(text)
            .into_iter()
            .map(|id| name(id).to_string())
            .collect()
    }

    fn check(value: &str, inside: &[&str], outside: &[&str]) {
        for t in inside {
            assert_eq!(found(&[value], t), [value], "{t}");
        }
        for t in outside {
            assert!(found(&[value], t).is_empty(), "{t}");
        }
    }

    #[test]
    fn a_run_matches_only_itself() {
        check(
            "src/a.rs",
            &[
                "cat src/a.rs, then",
                "(src/a.rs)",
                "src/a.rs",
                "Read src/a.rs.",
            ],
            &["src/a.rs:12", "lib/src/a.rs", "src/a.rs.bak"],
        );
    }

    #[test]
    fn a_phrase_matches_whole() {
        check(
            "Notice period",
            &[
                "The Notice period.",
                "\"Notice period\"",
                "Notice period",
                "Notice Notice period",
            ],
            &[
                "Notice period_2",
                "xNotice period",
                "Notice  period",
                "Notice perio",
            ],
        );
    }

    #[test]
    fn a_phrase_can_have_marks_at_its_ends() {
        check("(see b_1)", &["x (see b_1) y"], &["see b_1"]);
        check(
            "--dry run",
            &["cmd --dry run"],
            &["--dry-run", "x--dry run"],
        );
    }

    #[test]
    fn other_alphabets_are_safe() {
        check(
            "été chaud",
            &["🙂été chaud🙂"],
            &["é🙂", "🙂 chaud", "chaud"],
        );
    }

    #[test]
    fn each_value_is_found_once() {
        assert_eq!(found(&["a_11", "b_11"], "b_11 a_11 b_11"), ["b_11", "a_11"]);
        assert_eq!(found(&["a_11", "a_11"], "a_11"), ["a_11"]);
    }

    #[test]
    fn many_phrases_are_filed_by_run() {
        let mut v = Vocabulary::default();
        let ids: Vec<u32> = (0..20_000)
            .map(|n| v.add(&format!("item {n} done")))
            .collect();
        let text: Vec<String> = (0..200).map(|n| format!("item {} done", n * 97)).collect();
        let want: Vec<u32> = (0..200).map(|n| ids[n * 97]).collect();
        assert_eq!(v.find(&text.join("\n")), want);
        let most = v.runs.values().map(|f| f.phrases.len()).max().unwrap();
        assert!(most < 10, "{most} phrases under one run");
    }

    #[test]
    fn a_json_value_needs_a_letter_or_digit() {
        assert!(!is_json_value("////"));
        assert!(!is_json_value("-- --"));
    }

    /// The app's build keeps keys in the order of the text, core's sorts them.
    #[test]
    fn the_order_of_keys_does_not_matter() {
        let v = json(r#"{"zeta":"z_11","b.c":"y_22","b":{"c":"x_11"}}"#).unwrap();
        assert_eq!(strings(&v), ["x_11", "y_22", "z_11"]);
        let values: Vec<String> = json_values(&v).into_iter().map(|(_, v)| v).collect();
        // `b.c` is a key that is data, so its value sorts under `*`.
        assert_eq!(values, ["y_22", "x_11", "z_11"]);
    }
}
