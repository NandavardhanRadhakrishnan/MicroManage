//! The query language.
//!
//! ```text
//! query  := [group ("OR" group)*]
//! group  := clause (["AND"] clause)*
//! clause := ["NOT"] (key ":" term | value)
//! key    := field | "input" path
//! path   := ("." name | "[" digits "]")*
//! term   := ["=" | ">" | ">=" | "<" | "<="] value
//! value  := word | "quoted words"
//! ```
//!
//! Text fields: `agent_type`, `tool`, `kind`, `model`, `project`, `session`,
//! `origin`, `target`, `text`, `is_error`, `permission`, `stop_reason`, `branch`,
//! `version` and `input.<path>`. `target` and `text` match a substring ignoring
//! ASCII case; the others match the whole value exactly. A bare value matches
//! `text` or `target` as a substring.
//!
//! A `*` in a value matches any run of characters and makes the match cover the
//! whole value: `target:*parse*.rs` ends in `.rs`. `%` and `_` are literal. On
//! `target` and `text` a pattern still ignores ASCII case. `=` matches the whole
//! value literally, with no wildcards and with case.
//!
//! Number fields: `duration` (call to result; `ms`, `s`, `m` or `h`, default
//! `ms`), `result_chars`, `usage.input`, `usage.output`, `usage.cache_read`,
//! `usage.cache_write` and `usage.thinking` (counts; `k` or `M`). They take a
//! comparison (`duration:>30s`) or an exact number (`result_chars:0`). An
//! `input.<path>` field also takes a comparison against a JSON number.
//!
//! Comparison operators only apply to unquoted values. Field names are part of
//! the language and are not translated.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Field {
    AgentType,
    Tool,
    Kind,
    Model,
    Project,
    Session,
    Origin,
    Target,
    Text,
    IsError,
    Permission,
    StopReason,
    Branch,
    Version,
    Duration,
    ResultChars,
    UsageInput,
    UsageOutput,
    UsageCacheRead,
    UsageCacheWrite,
    UsageThinking,
    /// A value inside a tool call's input. The clause carries the JSON path.
    Input,
}

impl Field {
    /// Every field, in the order suggestions list them.
    pub const ALL: [Field; 22] = [
        Field::AgentType,
        Field::Tool,
        Field::Model,
        Field::Kind,
        Field::Project,
        Field::Origin,
        Field::Session,
        Field::Target,
        Field::Text,
        Field::IsError,
        Field::Permission,
        Field::StopReason,
        Field::Branch,
        Field::Version,
        Field::Duration,
        Field::ResultChars,
        Field::UsageInput,
        Field::UsageOutput,
        Field::UsageCacheRead,
        Field::UsageCacheWrite,
        Field::UsageThinking,
        Field::Input,
    ];

    /// A field by its query name. `input` fields go through [`parse_key`].
    pub fn parse(name: &str) -> Option<Field> {
        Field::ALL
            .into_iter()
            .find(|f| *f != Field::Input && f.name() == name)
    }

    /// The name used in queries.
    pub fn name(self) -> &'static str {
        match self {
            Field::AgentType => "agent_type",
            Field::Tool => "tool",
            Field::Kind => "kind",
            Field::Model => "model",
            Field::Project => "project",
            Field::Session => "session",
            Field::Origin => "origin",
            Field::Target => "target",
            Field::Text => "text",
            Field::IsError => "is_error",
            Field::Permission => "permission",
            Field::StopReason => "stop_reason",
            Field::Branch => "branch",
            Field::Version => "version",
            Field::Duration => "duration",
            Field::ResultChars => "result_chars",
            Field::UsageInput => "usage.input",
            Field::UsageOutput => "usage.output",
            Field::UsageCacheRead => "usage.cache_read",
            Field::UsageCacheWrite => "usage.cache_write",
            Field::UsageThinking => "usage.thinking",
            Field::Input => "input",
        }
    }

    /// The `events` column behind the field.
    pub fn column(self) -> &'static str {
        match self {
            Field::Session => "session_id",
            Field::Duration => "duration_ms",
            Field::UsageInput => "usage_input",
            Field::UsageOutput => "usage_output",
            Field::UsageCacheRead => "usage_cache_read",
            Field::UsageCacheWrite => "usage_cache_write",
            Field::UsageThinking => "usage_thinking",
            f => f.name(),
        }
    }

    pub fn is_substring(self) -> bool {
        matches!(self, Field::Target | Field::Text)
    }

    /// Takes numbers and comparisons rather than text.
    pub fn is_numeric(self) -> bool {
        matches!(
            self,
            Field::Duration
                | Field::ResultChars
                | Field::UsageInput
                | Field::UsageOutput
                | Field::UsageCacheRead
                | Field::UsageCacheWrite
                | Field::UsageThinking
        )
    }
}

/// A field and, for `input`, the SQLite JSON path such as `$."command"`.
pub fn parse_key(name: &str) -> Result<(Field, Option<String>), QueryError> {
    if let Some(rest) = name.strip_prefix("input")
        && (rest.is_empty() || rest.starts_with(['.', '[']))
    {
        let path = json_path(rest).ok_or_else(|| QueryError::BadPath(name.to_string()))?;
        return Ok((Field::Input, Some(path)));
    }
    Field::parse(name)
        .map(|f| (f, None))
        .ok_or_else(|| QueryError::UnknownField(name.to_string()))
}

/// `.a.b[0]` to `$."a"."b"[0]`. Names hold ASCII letters, digits, `_` and `-`.
fn json_path(rest: &str) -> Option<String> {
    let mut out = String::from("$");
    let mut s = rest;
    while !s.is_empty() {
        if let Some(r) = s.strip_prefix('.') {
            let end = r
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .unwrap_or(r.len());
            if end == 0 {
                return None;
            }
            out.push_str(&format!(".\"{}\"", &r[..end]));
            s = &r[end..];
        } else {
            let r = s.strip_prefix('[')?;
            let end = r.find(']')?;
            let digits = &r[..end];
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            out.push_str(&format!("[{digits}]"));
            s = &r[end + 1..];
        }
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    Eq,
    Gt,
    Ge,
    Lt,
    Le,
}

impl Op {
    pub fn sql(self) -> &'static str {
        match self {
            Op::Eq => "=",
            Op::Gt => ">",
            Op::Ge => ">=",
            Op::Lt => "<",
            Op::Le => "<=",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Term {
    /// Exact, or a substring on `target`, `text` and bare values.
    Text(String),
    /// Holds at least one `*`, matched against the whole value.
    Pattern(String),
    /// `=`: the whole value, literally and with case.
    Exact(String),
    Compare(Op, i64),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clause {
    /// Starts a new alternative. Otherwise this clause is ANDed with the previous one.
    #[serde(default)]
    pub or_before: bool,
    pub negate: bool,
    /// `None` for a bare value.
    pub field: Option<Field>,
    /// The JSON path for an `input` field.
    #[serde(default)]
    pub path: Option<String>,
    pub term: Term,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Query {
    pub clauses: Vec<Clause>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryError {
    UnknownField(String),
    UnclosedQuote,
    MissingValue(String),
    /// `NOT` at the end of the query.
    DanglingNot,
    MisplacedOperator(String),
    /// A number field's value is not a number with a known unit.
    BadNumber(String),
    /// A comparison on a text field.
    NotNumeric(String),
    BadPath(String),
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QueryError::UnknownField(n) => write!(f, "unknown field \"{n}\""),
            QueryError::UnclosedQuote => write!(f, "a quote is not closed"),
            QueryError::MissingValue(n) => write!(f, "\"{n}:\" has no value"),
            QueryError::DanglingNot => write!(f, "NOT has nothing after it"),
            QueryError::MisplacedOperator(op) => write!(f, "{op} needs a clause on each side"),
            QueryError::BadNumber(v) => write!(f, "\"{v}\" is not a number"),
            QueryError::NotNumeric(n) => write!(f, "\"{n}\" does not take comparisons"),
            QueryError::BadPath(n) => write!(f, "\"{n}\" is not a valid input path"),
        }
    }
}

pub fn parse_query(q: &str) -> Result<Query, QueryError> {
    let mut clauses = Vec::new();
    let mut negate = false;
    let mut pending = None;
    for token in tokens(q)? {
        if matches!(token.as_str(), "AND" | "OR") {
            if clauses.is_empty() || pending.is_some() || negate {
                return Err(QueryError::MisplacedOperator(token));
            }
            pending = Some(token);
            continue;
        }
        if token == "NOT" {
            negate = true;
            continue;
        }
        let (field, path, term) = match token.split_once(':') {
            Some((name, rest)) if !token.starts_with('"') => {
                let (field, path) = parse_key(name)?;
                if rest.is_empty() {
                    return Err(QueryError::MissingValue(name.to_string()));
                }
                (Some(field), path, term(field, name, rest)?)
            }
            _ => (None, None, text_term(unquote(&token), false)),
        };
        clauses.push(Clause {
            or_before: pending.take().as_deref() == Some("OR"),
            negate,
            field,
            path,
            term,
        });
        negate = false;
    }
    if negate {
        return Err(QueryError::DanglingNot);
    }
    if let Some(op) = pending {
        return Err(QueryError::MisplacedOperator(op));
    }
    Ok(Query { clauses })
}

fn unquote(raw: &str) -> &str {
    raw.strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(raw)
}

fn text_term(value: &str, exact: bool) -> Term {
    if exact {
        Term::Exact(value.to_string())
    } else if value.contains('*') {
        Term::Pattern(value.to_string())
    } else {
        Term::Text(value.to_string())
    }
}

/// Splits a leading comparison operator off an unquoted value.
fn split_op(raw: &str) -> (Option<Op>, &str) {
    for (s, op) in [
        (">=", Op::Ge),
        ("<=", Op::Le),
        (">", Op::Gt),
        ("<", Op::Lt),
        ("=", Op::Eq),
    ] {
        if let Some(rest) = raw.strip_prefix(s) {
            return (Some(op), rest);
        }
    }
    (None, raw)
}

fn term(field: Field, name: &str, raw: &str) -> Result<Term, QueryError> {
    let (op, rest) = split_op(raw);
    if op.is_some() && rest.is_empty() {
        return Err(QueryError::MissingValue(name.to_string()));
    }
    if field.is_numeric() {
        let n = number(unquote(rest), field == Field::Duration)
            .ok_or_else(|| QueryError::BadNumber(rest.to_string()))?;
        return Ok(Term::Compare(op.unwrap_or(Op::Eq), n));
    }
    match op {
        None => Ok(text_term(unquote(raw), false)),
        Some(Op::Eq) => Ok(text_term(unquote(rest), true)),
        Some(op) if field == Field::Input => {
            let n = number(rest, false).ok_or_else(|| QueryError::BadNumber(rest.to_string()))?;
            Ok(Term::Compare(op, n))
        }
        Some(_) => Err(QueryError::NotNumeric(name.to_string())),
    }
}

/// A whole number with an optional decimal part and unit: `30s`, `1.5k`, `250`.
/// Durations are in milliseconds. The result must be whole.
pub fn number(s: &str, duration: bool) -> Option<i64> {
    let digits = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(digits);
    let scale: i64 = match (duration, unit) {
        (_, "") => 1,
        (true, "ms") => 1,
        (true, "s") => 1_000,
        (true, "m") => 60_000,
        (true, "h") => 3_600_000,
        (false, "k" | "K") => 1_000,
        (false, "M") => 1_000_000,
        _ => return None,
    };
    let (whole, frac) = num.split_once('.').unwrap_or((num, ""));
    if whole.is_empty() && frac.is_empty() || frac.contains('.') {
        return None;
    }
    let mut n: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    n = n.checked_mul(scale)?;
    // Exact decimal arithmetic: each fractional digit is a tenth of the last.
    let mut part = scale;
    for d in frac.bytes() {
        if part % 10 != 0 {
            return None;
        }
        part /= 10;
        n = n.checked_add(i64::from(d - b'0') * part)?;
    }
    Some(n)
}

/// Splits on whitespace outside double quotes. Quotes stay in the tokens.
fn tokens(q: &str) -> Result<Vec<String>, QueryError> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in q.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                cur.push(ch);
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if quoted {
        return Err(QueryError::UnclosedQuote);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(negate: bool, field: Option<Field>, term: Term) -> Clause {
        Clause {
            or_before: false,
            negate,
            field,
            path: None,
            term,
        }
    }

    fn text(s: &str) -> Term {
        Term::Text(s.into())
    }

    fn first(s: &str) -> Clause {
        parse_query(s).unwrap().clauses.remove(0)
    }

    #[test]
    fn parse_field_and_bare() {
        let q = parse_query("tool:Read parser").unwrap();
        assert_eq!(
            q.clauses,
            [
                c(false, Some(Field::Tool), text("Read")),
                c(false, None, text("parser"))
            ]
        );
        assert_eq!(parse_query("   ").unwrap(), Query::default());
    }

    #[test]
    fn parse_not_and_quotes() {
        let q = parse_query(r#"NOT model:"claude opus" "a b" session:s-1"#).unwrap();
        assert_eq!(
            q.clauses,
            [
                c(true, Some(Field::Model), text("claude opus")),
                c(false, None, text("a b")),
                c(false, Some(Field::Session), text("s-1")),
            ]
        );
    }

    #[test]
    fn wildcards_and_paths() {
        let q = parse_query(r"tool:Re* target:C:\work\a.rs").unwrap();
        assert_eq!(q.clauses[0].term, Term::Pattern("Re*".into()));
        assert_eq!(q.clauses[1].term, text(r"C:\work\a.rs"));
        assert_eq!(
            first("target:*parse*.rs").term,
            Term::Pattern("*parse*.rs".into())
        );
        assert_eq!(first("100%").term, text("100%"));
        assert_eq!(
            first(r#""my proj*""#).term,
            Term::Pattern("my proj*".into())
        );
    }

    #[test]
    fn equals_is_literal_and_quoted_operators_are_text() {
        assert_eq!(first("target:=**/*.rs").term, Term::Exact("**/*.rs".into()));
        assert_eq!(first(r#"target:="a b""#).term, Term::Exact("a b".into()));
        assert_eq!(first(r#"text:">x""#).term, text(">x"));
        assert_eq!(
            parse_query("tool:>x"),
            Err(QueryError::NotNumeric("tool".into()))
        );
    }

    #[test]
    fn new_text_fields() {
        for (name, field) in [
            ("is_error", Field::IsError),
            ("permission", Field::Permission),
            ("stop_reason", Field::StopReason),
            ("branch", Field::Branch),
            ("version", Field::Version),
        ] {
            assert_eq!(first(&format!("{name}:x")).field, Some(field));
            assert_eq!(field.name(), name);
        }
    }

    #[test]
    fn numbers_and_units() {
        assert_eq!(first("duration:>30s").term, Term::Compare(Op::Gt, 30_000));
        assert_eq!(first("duration:<=1.5m").term, Term::Compare(Op::Le, 90_000));
        assert_eq!(first("duration:250").term, Term::Compare(Op::Eq, 250));
        assert_eq!(
            first("result_chars:>50k").term,
            Term::Compare(Op::Gt, 50_000)
        );
        assert_eq!(
            first("usage.output:>=4000").term,
            Term::Compare(Op::Ge, 4000)
        );
        assert_eq!(first("usage.output:>=4000").field, Some(Field::UsageOutput));
        assert_eq!(number("1.25k", false), Some(1250));
        assert_eq!(number(".5s", true), Some(500));
        assert_eq!(number("2h", true), Some(7_200_000));
        assert_eq!(number("1.5ms", true), None, "not whole");
        assert_eq!(number("1.0005k", false), None);
        assert_eq!(number("5s", false), None, "seconds are not a count");
        assert_eq!(number("5k", true), None);
        assert_eq!(number("", false), None);
        assert_eq!(number(".", false), None);
        assert_eq!(number("1.2.3", false), None);
        assert_eq!(
            parse_query("duration:>soon"),
            Err(QueryError::BadNumber("soon".into()))
        );
        assert_eq!(
            parse_query("duration:>"),
            Err(QueryError::MissingValue("duration".into()))
        );
        assert_eq!(
            parse_query("result_chars:*"),
            Err(QueryError::BadNumber("*".into()))
        );
    }

    #[test]
    fn input_paths() {
        let cl = first("input.command:*cargo*");
        assert_eq!(cl.field, Some(Field::Input));
        assert_eq!(cl.path.as_deref(), Some(r#"$."command""#));
        assert_eq!(cl.term, Term::Pattern("*cargo*".into()));
        assert_eq!(
            first("input.edits[0].old_string:x").path.as_deref(),
            Some(r#"$."edits"[0]."old_string""#)
        );
        assert_eq!(first("input:*x*").path.as_deref(), Some("$"));
        assert_eq!(first("input.limit:>100").term, Term::Compare(Op::Gt, 100));
        for bad in [
            "input.:x",
            "input.a[]:x",
            "input.a[x]:x",
            "input.a$:x",
            "input..a:x",
        ] {
            assert!(
                matches!(parse_query(bad), Err(QueryError::BadPath(_))),
                "{bad}"
            );
        }
        assert_eq!(
            parse_query("inputs:x"),
            Err(QueryError::UnknownField("inputs".into()))
        );
    }

    #[test]
    fn operators_are_uppercase_standalone_tokens() {
        assert_eq!(parse_query("a AND NOT b"), parse_query("a NOT b"));
        let q = parse_query(r#""AND" OR text:OR and or "a OR b""#).unwrap();
        assert_eq!(q.clauses.len(), 5);
        assert!(q.clauses[1].or_before);
        assert_eq!(q.clauses[4].term, text("a OR b"));
    }

    #[test]
    fn operators_require_both_operands() {
        for s in ["AND a", "OR a", "a AND", "a OR", "a OR AND b", "a NOT OR b"] {
            assert!(
                matches!(parse_query(s), Err(QueryError::MisplacedOperator(_))),
                "{s}"
            );
        }
    }

    #[test]
    fn errors() {
        assert_eq!(
            parse_query("colour:red"),
            Err(QueryError::UnknownField("colour".into()))
        );
        assert_eq!(parse_query("tool:\"Read"), Err(QueryError::UnclosedQuote));
        assert_eq!(
            parse_query("tool:"),
            Err(QueryError::MissingValue("tool".into()))
        );
        assert_eq!(
            parse_query("tool:="),
            Err(QueryError::MissingValue("tool".into()))
        );
        assert_eq!(parse_query("tool:Read NOT"), Err(QueryError::DanglingNot));
    }
}
