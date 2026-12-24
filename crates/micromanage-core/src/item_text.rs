//! One context item's text, with the values the agent wrote again later marked
//! in it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

use serde_json::Value as Json;

use crate::lifetime::{Item, ItemKind};
use crate::lifetime_page::LifetimePage;
use crate::line_detail::pretty_json;
use crate::references::{Part, Place, Trace, is_data_key, json, result_text, runs};
use crate::source::read_line;

#[derive(Debug, PartialEq)]
pub struct ItemText {
    pub lines: Vec<TextLine>,
    /// Shown indented, with parts that are fields.
    pub json: bool,
}

#[derive(Debug, PartialEq)]
pub struct TextLine {
    pub text: String,
    /// Sorted, without overlaps.
    pub marks: Vec<TextMark>,
}

#[derive(Debug, PartialEq)]
pub struct TextMark {
    /// Bytes of `text`, on character boundaries.
    pub range: Range<usize>,
    /// An index into `Trace::values`. That value has at least one match.
    pub value: usize,
}

/// The item's line no longer holds the text the page was built from.
#[derive(Debug)]
pub struct Changed;

impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the line no longer holds this item")
    }
}

impl std::error::Error for Changed {}

/// Whether `item_text` failed because the transcript changed after the page
/// was built.
pub fn is_changed(e: &std::io::Error) -> bool {
    e.get_ref().is_some_and(|e| e.is::<Changed>())
}

/// Reads the item's transcript line again. `Ok(None)` when the item is not one
/// text, such as a result that is only an image, or a message whose line no
/// longer holds it. A tool's result, which is always found by its call's id,
/// is an error that `is_changed` names when its line no longer holds it.
pub fn item_text(page: &LifetimePage, row: usize) -> std::io::Result<Option<ItemText>> {
    let Some(item) = page.life.items.get(row) else {
        return Ok(None);
    };
    let result = matches!(item.kind, ItemKind::ToolResult { .. });
    if !result && !matches!(item.kind, ItemKind::Message(_) | ItemKind::Note) {
        return Ok(None);
    }
    if result && item.chars == 0 {
        return Ok(None);
    }
    for s in &item.sources {
        let Some(line) = read_line(Path::new(&*s.at.file), s.at.line)? else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Json>(&line) else {
            continue;
        };
        if let Some(text) = text_in(&v, item) {
            return Ok(Some(marked(&text, result, &item.trace)));
        }
    }
    if result {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            Changed,
        ));
    }
    Ok(None)
}

/// Characters as `lifetime` counts a result's: its text blocks, not the line
/// breaks that join them.
fn result_chars(content: &Json) -> u64 {
    let count = |s: &str| s.chars().count() as u64;
    match content {
        Json::String(s) => count(s),
        Json::Array(parts) => parts
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .map(count)
            .sum(),
        _ => 0,
    }
}

/// The item's text, wherever it is in a transcript line.
fn text_in<'a>(v: &'a Json, item: &Item) -> Option<Cow<'a, str>> {
    if let ItemKind::ToolResult { tool_use_id, .. } = &item.kind
        && v["type"] == "tool_result"
        && v["tool_use_id"] == tool_use_id.as_str()
    {
        let text = result_text(&v["content"]);
        let same = result_chars(&v["content"]) == item.chars && text.starts_with(&item.preview);
        return same.then_some(text);
    }
    match v {
        Json::String(s)
            if matches!(item.kind, ItemKind::Message(_) | ItemKind::Note)
                && s.starts_with(&item.preview)
                && s.chars().count() as u64 == item.chars =>
        {
            Some(s.into())
        }
        Json::Array(a) => a.iter().find_map(|v| text_in(v, item)),
        Json::Object(o) => o.values().find_map(|v| text_in(v, item)),
        _ => None,
    }
}

/// Only a tool's result can be JSON.
fn marked(text: &str, result: bool, trace: &Trace) -> ItemText {
    let matched = |p: &Part| -> Vec<(&str, usize)> {
        let values = p.values.iter().map(|&v| (v, &trace.values[v]));
        values
            .filter(|(_, v)| !v.matches.is_empty())
            .map(|(i, v)| (v.text.as_str(), i))
            .collect()
    };
    if result && json(text).is_some() {
        let mut fields: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
        for p in &trace.parts {
            if let Place::Field(f) = &p.place {
                fields.entry(f).or_default().extend(matched(p));
            }
        }
        return ItemText {
            lines: json_lines(&pretty_json(text), &fields),
            json: true,
        };
    }
    let mut numbered: HashMap<u32, HashMap<&str, usize>> = HashMap::new();
    for p in &trace.parts {
        if let Place::Line(n) = p.place {
            numbered.entry(n).or_default().extend(matched(p));
        }
    }
    let line = |(i, line): (usize, &str)| {
        let values = numbered.get(&(i as u32 + 1)).filter(|v| !v.is_empty());
        let marks = values.map_or(Vec::new(), |values| {
            let found = runs(line).filter_map(|range| {
                let value = *values.get(&line[range.clone()])?;
                Some(TextMark { range, value })
            });
            found.collect()
        });
        TextLine {
            text: line.trim_end_matches('\r').to_string(),
            marks,
        }
    };
    ItemText {
        lines: text.split('\n').enumerate().map(line).collect(),
        json: false,
    }
}

/// Where the JSON string that `text` starts with ends, after its quote.
fn string_end(text: &str) -> usize {
    let mut escaped = false;
    for (i, b) in text.bytes().enumerate().skip(1) {
        match b {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return i + 1,
            _ => {}
        }
    }
    text.len()
}

/// `pretty` has one key, scalar or bracket per line. Follows the brackets to
/// know each scalar's field, named as `references` names it.
fn json_lines(pretty: &str, fields: &HashMap<&str, HashMap<&str, usize>>) -> Vec<TextLine> {
    let mut field = String::new();
    // The length of `field` outside each open bracket.
    let mut outside: Vec<usize> = Vec::new();
    let line = |line: &str| {
        let mut rest = line.trim_start();
        let end = field.len();
        let mut marks = Vec::new();
        if rest.starts_with('"')
            && let (key, after) = rest.split_at(string_end(rest))
            && let Some(value) = after.strip_prefix(": ")
        {
            if end > 0 {
                field.push('.');
            }
            let name = serde_json::from_str::<String>(key).unwrap_or_default();
            if is_data_key(&name) {
                // A key that is data is a value of the field it makes (D-34).
                field.push('*');
                if let Some(&value) = fields
                    .get(field.as_str())
                    .and_then(|v| v.get(name.as_str()))
                {
                    let at = line.len() - rest.len();
                    marks.push(TextMark {
                        range: at + 1..at + key.len() - 1,
                        value,
                    });
                }
            } else {
                field.push_str(&name);
            }
            rest = value;
        }
        match rest.trim_end_matches(',') {
            "{" => outside.push(end),
            "[" => {
                outside.push(end);
                field.push_str("[]");
            }
            "}" | "]" => field.truncate(outside.pop().unwrap_or_default()),
            _ => {
                let at = line.len() - rest.len();
                let quoted = rest.starts_with('"');
                let len = if quoted {
                    string_end(rest)
                } else {
                    rest.trim_end_matches(',').len()
                };
                let value =
                    fields.get(field.as_str()).and_then(|values| {
                        match serde_json::from_str(&rest[..len]).ok()? {
                            Json::String(s) => values.get(s.as_str()),
                            Json::Number(n) => values.get(n.to_string().as_str()),
                            _ => None,
                        }
                    });
                if let Some(&value) = value {
                    let quote = usize::from(quoted);
                    marks.push(TextMark {
                        range: at + quote..at + len - quote,
                        value,
                    });
                }
                field.truncate(end);
            }
        }
        TextLine {
            text: line.to_string(),
            marks,
        }
    };
    pretty.split('\n').map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::message_hash;
    use crate::lifetime_page::load_page;
    use crate::lifetime_page::tests::{call_row, copy, indexed, page};
    use crate::references::{Match, NewValue, Part, Place, Written};
    use crate::source::LineRef;
    use serde_json::{Value, json};
    use std::path::PathBuf;

    /// The marked texts of each line.
    fn marks(t: &ItemText) -> Vec<Vec<&str>> {
        let of = |l: &'_ TextLine| -> Vec<Range<usize>> {
            l.marks.iter().map(|m| m.range.clone()).collect()
        };
        t.lines
            .iter()
            .map(|l| of(l).into_iter().map(|r| &l.text[r]).collect())
            .collect()
    }

    fn open(p: &LifetimePage, row: usize) -> ItemText {
        item_text(p, row).unwrap().unwrap()
    }

    /// One part with one value that has a match.
    fn trace(place: Place, value: &str) -> Trace {
        let at = LineRef {
            file: "x".into(),
            line: 1,
        };
        Trace {
            values: vec![NewValue {
                text: value.into(),
                matches: vec![Match {
                    step: 1,
                    written: Written::Text,
                    at,
                }],
            }],
            parts: vec![Part {
                place,
                values: vec![0],
                keys: Default::default(),
            }],
            late: false,
        }
    }

    fn field(path: &str, value: &str) -> Trace {
        trace(Place::Field(path.into()), value)
    }

    /// A copy of `l-refs` with another Read result.
    fn with_result(content: Value) -> (tempfile::TempDir, PathBuf, LifetimePage) {
        let (dir, to) = copy("l-refs");
        let file = to.join("l-refs.jsonl");
        let text = std::fs::read_to_string(&file).unwrap();
        let line = text.lines().nth(4).unwrap();
        let mut v: Value = serde_json::from_str(line).unwrap();
        let old = message_hash(&v["message"]);
        v["message"]["content"][0]["content"] = content;
        let new = message_hash(&v["message"]);
        assert!(text.contains(&old));
        let text = text.replace(line, &v.to_string()).replace(&old, &new);
        std::fs::write(&file, text).unwrap();
        let p = load_page(&indexed(dir.path(), "l-refs"), 0).unwrap();
        (dir, file, p)
    }

    #[test]
    fn text_lines_are_marked() {
        let p = page("l-refs", 0);
        let t = open(&p, call_row(&p, "Read"));
        assert!(!t.json);
        assert_eq!(t.lines[2].text, "plain words here");
        assert_eq!(
            marks(&t),
            [
                vec!["burst_limit"],
                vec!["RATE_MAX", "4096"],
                vec![],
                vec![]
            ]
        );
    }

    #[test]
    fn json_fields_are_marked() {
        let p = page("l-refs", 0);
        let t = open(&p, call_row(&p, "mcp__ci__report"));
        assert!(t.json);
        let found: Vec<_> = marks(&t).into_iter().filter(|m| !m.is_empty()).collect();
        assert_eq!(found, [["Notice period"]]);
    }

    #[test]
    fn keys_and_other_fields_are_not_marked() {
        let text = r#"{"e":{},"a":{"x":"src/a.rs"},"b":["src/a.rs"],"src/a.rs":1,"x":"src/a.rs"}"#;
        let t = marked(text, true, &field("a.x", "src/a.rs"));
        let at = t.lines.iter().position(|l| !l.marks.is_empty()).unwrap();
        assert_eq!(t.lines[at].text, r#"    "x": "src/a.rs""#);
        assert_eq!(marks(&t).concat(), ["src/a.rs"]);
        let t = marked(text, true, &field("b[]", "src/a.rs"));
        assert_eq!(marks(&t).concat(), ["src/a.rs"]);
        assert!(
            t.lines
                .iter()
                .any(|l| !l.marks.is_empty() && l.text == r#"    "src/a.rs""#)
        );
    }

    /// A key that is data is a value of the merged field it makes (D-34).
    #[test]
    fn keys_that_are_data_are_marked_with_their_field() {
        let text = r#"{"by_file":{"src/only.rs":3,"src/two.rs":{"n":"x_11"}}}"#;
        let t = marked(text, true, &field("by_file.*", "src/two.rs"));
        let at = t.lines.iter().position(|l| !l.marks.is_empty()).unwrap();
        assert_eq!(t.lines[at].text, r#"    "src/two.rs": {"#);
        assert_eq!(marks(&t).concat(), ["src/two.rs"]);
        let t = marked(text, true, &field("by_file.*.n", "x_11"));
        assert_eq!(marks(&t).concat(), ["x_11"]);
    }

    #[test]
    fn elements_of_nested_arrays_share_a_field() {
        let text = r#"[[{"k":"a_11"}],[{"k":"a_11"},{"k":"b_11"}]]"#;
        let t = marked(text, true, &field("[][].k", "a_11"));
        assert_eq!(marks(&t).concat(), ["a_11", "a_11"]);
    }

    #[test]
    fn escaped_and_wide_text_keeps_its_ranges() {
        let text = r#"{"ké\"y":"é \"src/b_1\" 🙂, ","z":1}"#;
        let t = marked(text, true, &field("ké\"y", "é \"src/b_1\" 🙂, "));
        assert_eq!(marks(&t).concat(), [r#"é \"src/b_1\" 🙂, "#]);
    }

    #[test]
    fn a_number_is_marked_as_written() {
        let t = marked(r#"{"pct":71.40,"z":1}"#, true, &field("pct", "71.4"));
        assert_eq!(marks(&t).concat(), ["71.40"]);
    }

    #[test]
    fn a_message_that_looks_like_json_is_text() {
        let t = marked(r#"{"a":"b_11"}"#, false, &trace(Place::Line(1), "b_11"));
        assert_eq!((t.json, marks(&t)), (false, vec![vec!["b_11"]]));
    }

    #[test]
    fn text_blocks_are_joined_by_lines() {
        let (_dir, _, p) = with_result(json!([
            {"type": "text", "text": "b_11 and b_11"},
            {"type": "image", "source": {"data": "RATE_MAX"}},
            {"type": "text", "text": "RATE_MAX here"},
        ]));
        let row = call_row(&p, "Read");
        let t = open(&p, row);
        assert_eq!(marks(&t), [vec![], vec!["RATE_MAX"]]);
        // `b_11` is on its line twice.
        let part = |line, value| Part {
            place: Place::Line(line),
            values: vec![value],
            keys: Default::default(),
        };
        assert_eq!(p.trace(row).unwrap().parts, [part(1, 0), part(2, 1)]);
    }

    #[test]
    fn a_value_twice_on_a_line_is_marked_twice() {
        let t = marked("b_11 and b_11\r\n", true, &trace(Place::Line(1), "b_11"));
        let ranges: Vec<_> = t.lines[0].marks.iter().map(|m| m.range.clone()).collect();
        assert_eq!(ranges, [0..4, 9..13]);
        assert_eq!(t.lines[0].text, "b_11 and b_11");
        assert_eq!(t.lines.len(), 2);
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let (_dir, file, p) = with_result(json!("RATE_MAX"));
        std::fs::remove_file(file).unwrap();
        assert!(item_text(&p, call_row(&p, "Read")).is_err());
    }

    fn changed(r: std::io::Result<Option<ItemText>>) -> bool {
        r.is_err_and(|e| is_changed(&e))
    }

    #[test]
    fn a_changed_line_cannot_be_read() {
        let (_dir, file, p) = with_result(json!("RATE_MAX"));
        let row = call_row(&p, "Read");
        std::fs::write(&file, "{}\n".repeat(30)).unwrap();
        assert!(changed(item_text(&p, row)));
        std::fs::write(&file, "{}\n").unwrap();
        assert!(changed(item_text(&p, row)));
    }

    #[test]
    fn a_rewritten_result_cannot_be_read() {
        let (_dir, file, p) = with_result(json!("RATE_MAX here"));
        let row = call_row(&p, "Read");
        let text = std::fs::read_to_string(&file).unwrap();
        // The same size, so only the text tells them apart.
        std::fs::write(&file, text.replace("RATE_MAX here", "RATE_MAX gone")).unwrap();
        assert!(changed(item_text(&p, row)));
        std::fs::write(
            &file,
            text.replace("RATE_MAX here", "RATE_MAX here, longer"),
        )
        .unwrap();
        assert!(changed(item_text(&p, row)));
    }

    #[test]
    fn a_result_that_is_only_an_image_is_not_one_text() {
        let image = json!([{"type": "image", "source": {"data": "RATE_MAX"}}]);
        let (_dir, _, p) = with_result(image);
        assert_eq!(item_text(&p, call_row(&p, "Read")).unwrap(), None);
    }

    #[test]
    fn other_errors_are_not_a_change() {
        let e = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert!(!is_changed(&e));
    }

    #[test]
    fn the_system_prompt_is_not_one_text() {
        assert_eq!(item_text(&page("l-refs", 0), 0).unwrap(), None);
        assert_eq!(item_text(&page("s-solo", 0), 0).unwrap(), None);
    }

    #[test]
    fn a_message_is_found_by_its_text() {
        let p = page("l-refs", 0);
        let row = p
            .life
            .items
            .iter()
            .position(|i| i.preview == "Check src/limits.rs")
            .unwrap();
        assert_eq!(marks(&open(&p, row)), [["src/limits.rs"]]);
    }
}
