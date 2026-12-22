//! The query language.
//!
//! ```text
//! query  := [group ("OR" group)*]
//! group  := clause (["AND"] clause)*
//! clause := ["NOT"] (field ":" value | value)
//! value  := word | "quoted words"   (a trailing * matches a prefix)
//! ```
//!
//! Fields: `agent_type`, `tool`, `kind`, `model`, `project`, `session`, `origin`,
//! `target`, `text`. `target` and `text` match a substring; the others match the
//! whole value. A bare value matches `text` or `target` as a substring. Substring
//! matches ignore ASCII case. Field names are part of the language and are not
//! translated.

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
}

impl Field {
    pub fn parse(name: &str) -> Option<Field> {
        Some(match name {
            "agent_type" => Field::AgentType,
            "tool" => Field::Tool,
            "kind" => Field::Kind,
            "model" => Field::Model,
            "project" => Field::Project,
            "session" => Field::Session,
            "origin" => Field::Origin,
            "target" => Field::Target,
            "text" => Field::Text,
            _ => return None,
        })
    }

    /// The `events` column behind the field.
    pub fn column(self) -> &'static str {
        match self {
            Field::AgentType => "agent_type",
            Field::Tool => "tool",
            Field::Kind => "kind",
            Field::Model => "model",
            Field::Project => "project",
            Field::Session => "session_id",
            Field::Origin => "origin",
            Field::Target => "target",
            Field::Text => "text",
        }
    }

    pub fn is_substring(self) -> bool {
        matches!(self, Field::Target | Field::Text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clause {
    /// Starts a new alternative. Otherwise this clause is ANDed with the previous one.
    #[serde(default)]
    pub or_before: bool,
    pub negate: bool,
    /// `None` for a bare value.
    pub field: Option<Field>,
    pub value: String,
    pub prefix: bool,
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
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QueryError::UnknownField(n) => write!(f, "unknown field \"{n}\""),
            QueryError::UnclosedQuote => write!(f, "a quote is not closed"),
            QueryError::MissingValue(n) => write!(f, "\"{n}:\" has no value"),
            QueryError::DanglingNot => write!(f, "NOT has nothing after it"),
            QueryError::MisplacedOperator(op) => write!(f, "{op} needs a clause on each side"),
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
        let (field, raw) = if token.starts_with('"') {
            (None, token.as_str())
        } else if let Some((name, rest)) = token.split_once(':') {
            let field =
                Field::parse(name).ok_or_else(|| QueryError::UnknownField(name.to_string()))?;
            if rest.is_empty() {
                return Err(QueryError::MissingValue(name.to_string()));
            }
            (Some(field), rest)
        } else {
            (None, token.as_str())
        };
        let mut value = raw
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(raw)
            .to_string();
        let prefix = value.len() > 1 && value.ends_with('*');
        if prefix {
            value.pop();
        }
        clauses.push(Clause {
            or_before: pending.take().as_deref() == Some("OR"),
            negate,
            field,
            value,
            prefix,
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

    fn c(negate: bool, field: Option<Field>, value: &str, prefix: bool) -> Clause {
        Clause {
            or_before: false,
            negate,
            field,
            value: value.into(),
            prefix,
        }
    }

    #[test]
    fn parse_field_and_bare() {
        let q = parse_query("tool:Read parser").unwrap();
        assert_eq!(
            q.clauses,
            [
                c(false, Some(Field::Tool), "Read", false),
                c(false, None, "parser", false)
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
                c(true, Some(Field::Model), "claude opus", false),
                c(false, None, "a b", false),
                c(false, Some(Field::Session), "s-1", false),
            ]
        );
    }

    #[test]
    fn prefix_and_paths() {
        let q = parse_query(r"tool:Re* target:C:\work\a.rs").unwrap();
        assert_eq!(q.clauses[0], c(false, Some(Field::Tool), "Re", true));
        assert_eq!(
            q.clauses[1],
            c(false, Some(Field::Target), r"C:\work\a.rs", false)
        );
    }

    #[test]
    fn operators_are_uppercase_standalone_tokens() {
        assert_eq!(parse_query("a AND NOT b"), parse_query("a NOT b"));
        let q = parse_query(r#""AND" OR text:OR and or "a OR b""#).unwrap();
        assert_eq!(q.clauses.len(), 5);
        assert!(q.clauses[1].or_before);
        assert_eq!(q.clauses[4].value, "a OR b");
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
        assert_eq!(parse_query("tool:Read NOT"), Err(QueryError::DanglingNot));
    }
}
