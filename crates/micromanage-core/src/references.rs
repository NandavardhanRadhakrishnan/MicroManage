//! Which values of a context item the agent wrote again later. A match is a
//! hint: an agent can use something without quoting it.
// Until the pass that uses it is in.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use serde_json::Value as Json;

/// Which version of the rule made a result. Raise it when the rule changes, so
/// that stored summaries are redone.
pub const RULE_VERSION: u32 = 1;

/// Fixed, not a setting. In characters.
const MIN_CHARS: usize = 4;

fn letter_or_digit(c: char) -> bool {
    c.is_alphabetic() || c.is_ascii_digit()
}

fn is_word(c: char) -> bool {
    letter_or_digit(c) || c == '_'
}

/// Trimmed runs of letters, digits and `_ . / \ : -`, as byte ranges, in order.
fn runs(text: &str) -> impl Iterator<Item = Range<usize>> {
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

/// Calls `f` with every string and number, and the field it is in.
fn walk(v: &Json, field: &mut String, f: &mut impl FnMut(&str, &str)) {
    let end = field.len();
    match v {
        Json::String(s) => f(field, s),
        Json::Number(n) => f(field, &n.to_string()),
        Json::Array(a) => {
            field.push_str("[]");
            for v in a {
                walk(v, field, f);
            }
        }
        Json::Object(o) => {
            for (k, v) in o {
                if end > 0 {
                    field.push('.');
                }
                field.push_str(k);
                walk(v, field, f);
                field.truncate(end);
            }
        }
        Json::Null | Json::Bool(_) => {}
    }
    field.truncate(end);
}

/// `text` as JSON, when all of it is one object or array.
fn json(text: &str) -> Option<Json> {
    if !text.trim_start().starts_with(['{', '[']) {
        return None;
    }
    serde_json::from_str(text).ok()
}

/// Each string or number with its field, when `text` is an object or array.
fn json_values(text: &str) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    walk(&json(text)?, &mut String::new(), &mut |field, v| {
        if is_json_value(v) {
            out.push((field.to_string(), v.to_string()));
        }
    });
    Some(out)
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
struct Vocabulary {
    values: Vec<Arc<str>>,
    ids: HashMap<Arc<str>, u32>,
    runs: HashMap<String, Filed>,
}

impl Vocabulary {
    /// The same text always gets the same number.
    fn add(&mut self, value: &str) -> u32 {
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
    fn find(&self, text: &str) -> Vec<u32> {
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
        let got = json_values(
            r#"{"files":[{"label":"Notice period","ok":true},{"label":"name","n":71.4}],"id":412,"pad":"      "}"#,
        )
        .unwrap();
        let want = [("files[].label", "Notice period"), ("files[].n", "71.4")];
        assert_eq!(got, want.map(|(f, v)| (f.to_string(), v.to_string())));
        assert_eq!(
            json_values(r#"["src/a.rs"]"#).unwrap(),
            [("[]".to_string(), "src/a.rs".to_string())]
        );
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
            assert_eq!(json_values(t), None, "{t}");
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
}
