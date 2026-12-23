//! Which values of a context item the agent wrote again later. A match is a
//! hint: an agent can use something without quoting it.
// Until the pass that uses it is in.
#![allow(dead_code)]

use std::ops::Range;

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
    let phrase = || text.contains(' ') && text.contains(letter_or_digit);
    long_enough(text) && (has_mark(text) || phrase())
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
}
