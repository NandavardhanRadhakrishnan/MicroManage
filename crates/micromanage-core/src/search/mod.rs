//! Search across every indexed event, in the style of Kibana Discover: matching
//! rows, a histogram over time and value counts per field. Every row has the
//! file and line it came from. Copies of a message owned by another file are
//! left out, as they are from token totals.

pub mod query;

use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

pub use query::{Clause, Field, Op, Query, QueryError, Term, parse_key, parse_query};

use crate::index::{Index, Result};
use crate::time::Ts;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRow {
    pub id: i64,
    pub session_id: String,
    pub agent_id: Option<String>,
    pub agent_type: String,
    pub project: String,
    /// `user`, `tool_use`, `tool_result` or `response`.
    pub kind: String,
    pub tool: Option<String>,
    pub target: Option<String>,
    pub model: Option<String>,
    pub origin: Option<String>,
    pub ts: Ts,
    pub duration_ms: Option<i64>,
    pub file: String,
    pub line: u32,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResult {
    pub rows: Vec<EventRow>,
    /// All matches, not only the rows returned.
    pub total: u64,
    pub runs: u64,
}

/// Escapes `%`, `_` and `\` for a LIKE pattern with `ESCAPE '\'`.
fn like_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A `*` pattern as a LIKE pattern over the whole value.
fn like_pattern(s: &str) -> String {
    like_escape(s).replace('*', "%")
}

/// A `*` pattern as a GLOB pattern: `?` and `[` are literal, `*` is not.
fn glob_pattern(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '?' => out.push_str("[?]"),
            '[' => out.push_str("[[]"),
            c => out.push(c),
        }
    }
    out
}

/// The SQL for the text a field holds, pushing its parameters. An `input` value
/// reads as text: numbers as written, booleans as `true` or `false`, objects and
/// arrays as JSON.
fn text_sql(field: Field, path: Option<&str>, args: &mut Vec<Value>) -> String {
    if field != Field::Input {
        return format!("e.{}", field.column());
    }
    let path = path.unwrap_or("$").to_string();
    args.extend([
        Value::Text(path.clone()),
        Value::Text(path.clone()),
        Value::Text(path),
    ]);
    "iif(json_type(e.input, ?) IN ('true', 'false'), json_type(e.input, ?), \
     CAST(json_extract(e.input, ?) AS TEXT))"
        .to_string()
}

/// The SQL for a number comparison, pushing its parameters. An `input` value
/// only compares when it is a JSON number.
fn compare_sql(
    field: Field,
    path: Option<&str>,
    op: query::Op,
    n: i64,
    args: &mut Vec<Value>,
) -> String {
    let sql = if field == Field::Input {
        let path = path.unwrap_or("$").to_string();
        args.extend([Value::Text(path.clone()), Value::Text(path)]);
        format!(
            "(json_type(e.input, ?) IN ('integer', 'real') AND json_extract(e.input, ?) {} ?)",
            op.sql()
        )
    } else if field.is_numeric() {
        format!("e.{} {} ?", field.column(), op.sql())
    } else {
        return "0".to_string();
    };
    args.push(Value::Integer(n));
    sql
}

fn clause_sql(c: &Clause, args: &mut Vec<Value>) -> String {
    let Some(f) = c.field else {
        // A bare value: text or target.
        let (op, pat) = match &c.term {
            Term::Text(v) => ("LIKE", format!("%{}%", like_escape(v))),
            Term::Pattern(v) => ("LIKE", like_pattern(v)),
            Term::Exact(v) => ("=", v.clone()),
            Term::Compare(..) => return "0".to_string(),
        };
        let esc = if op == "LIKE" { " ESCAPE '\\'" } else { "" };
        args.push(Value::Text(pat.clone()));
        args.push(Value::Text(pat));
        return format!("(e.text {op} ?{esc} OR e.target {op} ?{esc})");
    };
    let path = c.path.as_deref();
    match &c.term {
        Term::Compare(op, n) => compare_sql(f, path, *op, *n, args),
        _ if f.is_numeric() => "0".to_string(),
        Term::Text(v) if f.is_substring() => {
            let col = text_sql(f, path, args);
            args.push(Value::Text(format!("%{}%", like_escape(v))));
            format!("{col} LIKE ? ESCAPE '\\'")
        }
        Term::Pattern(v) if f.is_substring() => {
            let col = text_sql(f, path, args);
            args.push(Value::Text(like_pattern(v)));
            format!("{col} LIKE ? ESCAPE '\\'")
        }
        Term::Pattern(v) => {
            let col = text_sql(f, path, args);
            args.push(Value::Text(glob_pattern(v)));
            format!("{col} GLOB ?")
        }
        Term::Text(v) | Term::Exact(v) => {
            let col = text_sql(f, path, args);
            args.push(Value::Text(v.clone()));
            format!("{col} = ?")
        }
    }
}

/// The WHERE clause for a query and time range, with its parameters. Values are
/// always bound, never pasted into the SQL.
fn where_sql(q: &Query, range: Option<(Ts, Ts)>) -> (String, Vec<Value>) {
    let mut parts = vec![
        "NOT EXISTS (SELECT 1 FROM copies c WHERE c.message_id = e.message_id AND c.path = e.path)"
            .to_string(),
    ];
    let mut args: Vec<Value> = Vec::new();
    // SQLite binds AND before OR. Enclose the entire expression so global
    // filters (including pagination) always apply to every alternative.
    let mut expression = String::new();
    for c in &q.clauses {
        if !expression.is_empty() {
            expression.push_str(if c.or_before { " OR " } else { " AND " });
        }
        let cond = clause_sql(c, &mut args);
        // A missing value never matches, and NOT of it does.
        if c.negate {
            expression.push_str("NOT ");
        }
        expression.push_str(&format!("coalesce({cond}, 0)"));
    }
    if !expression.is_empty() {
        parts.push(format!("({expression})"));
    }
    if let Some((from, to)) = range {
        parts.push("e.ts BETWEEN ? AND ?".to_string());
        args.push(Value::Integer(from));
        args.push(Value::Integer(to));
    }
    (parts.join(" AND "), args)
}

impl Index {
    /// Matching events ordered by time, then id.
    pub fn search(
        &self,
        q: &Query,
        range: Option<(Ts, Ts)>,
        limit: usize,
        offset: usize,
    ) -> Result<SearchResult> {
        let (w, args) = where_sql(q, range);
        let (total, runs) = self.conn.query_row(
            &format!("SELECT COUNT(*), COUNT(DISTINCT e.session_id) FROM events e WHERE {w}"),
            rusqlite::params_from_iter(args.iter()),
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )?;
        let rows = self.event_rows(w, args, limit, offset)?;
        Ok(SearchResult { rows, total, runs })
    }

    /// Continue in stable timestamp/id order without recounting earlier matches.
    pub fn search_after(
        &self,
        q: &Query,
        range: Option<(Ts, Ts)>,
        after: (Ts, i64),
        limit: usize,
    ) -> Result<Vec<EventRow>> {
        let (mut w, mut args) = where_sql(q, range);
        w.push_str(" AND (e.ts, e.id) > (?, ?)");
        args.extend([Value::Integer(after.0), Value::Integer(after.1)]);
        self.event_rows(w, args, limit, 0)
    }

    fn event_rows(
        &self,
        w: String,
        mut all: Vec<Value>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<EventRow>> {
        all.push(Value::Integer(limit as i64));
        all.push(Value::Integer(offset as i64));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT e.id, e.session_id, e.agent_id, e.agent_type, e.project, e.kind, e.tool, e.target,
                    e.model, e.origin, e.ts, e.path, e.line, e.text, e.duration_ms
             FROM events e WHERE {w} ORDER BY e.ts, e.id LIMIT ? OFFSET ?"
        ))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(all.iter()), |r| {
                Ok(EventRow {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    agent_id: r.get(2)?,
                    agent_type: r.get(3)?,
                    project: r.get(4)?,
                    kind: r.get(5)?,
                    tool: r.get(6)?,
                    target: r.get(7)?,
                    model: r.get(8)?,
                    origin: r.get(9)?,
                    ts: r.get(10)?,
                    file: r.get(11)?,
                    line: r.get(12)?,
                    text: r.get(13)?,
                    duration_ms: r.get(14)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Match counts in `buckets` equal time slices of `range` (or of the matches'
    /// own span). Each entry is (slice start, count); empty slices are included.
    pub fn histogram(
        &self,
        q: &Query,
        range: Option<(Ts, Ts)>,
        buckets: usize,
    ) -> Result<Vec<(Ts, u64)>> {
        let buckets = buckets.max(1) as i64;
        let (w, args) = where_sql(q, range);
        let (from, to) = match range {
            Some(r) => r,
            None => {
                let span: (Option<i64>, Option<i64>) = self.conn.query_row(
                    &format!("SELECT MIN(e.ts), MAX(e.ts) FROM events e WHERE {w}"),
                    rusqlite::params_from_iter(args.iter()),
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                match span {
                    (Some(a), Some(b)) => (a, b),
                    _ => (0, 0),
                }
            }
        };
        // Slices are [from + i*width, from + (i+1)*width); the last one holds `to`.
        let width = ((to - from) / buckets + 1).max(1);
        let mut counts = vec![0u64; buckets as usize];
        let mut stmt = self.conn.prepare(&format!(
            "SELECT (e.ts - ?) / ? AS b, COUNT(*) FROM events e WHERE {w} GROUP BY b",
        ))?;
        // The slice placeholders come before the WHERE placeholders in the SQL.
        let mut ordered = vec![Value::Integer(from), Value::Integer(width)];
        ordered.extend(args);
        let mut rows = stmt.query(rusqlite::params_from_iter(ordered.iter()))?;
        while let Some(r) = rows.next()? {
            let b: i64 = r.get(0)?;
            let n: i64 = r.get(1)?;
            let i = b.clamp(0, buckets - 1) as usize;
            counts[i] += n as u64;
        }
        Ok(counts
            .into_iter()
            .enumerate()
            .map(|(i, n)| (from + i as i64 * width, n))
            .collect())
    }

    /// How often each value of `field` occurs in the matches, most first, then by value.
    pub fn field_counts(
        &self,
        q: &Query,
        field: Field,
        limit: usize,
    ) -> Result<Vec<(String, u64)>> {
        self.field_counts_in(q, None, field, limit)
    }

    /// Values representable in a clause within the time range, independent of
    /// the unfinished query, most frequent first. Number fields have none.
    pub fn suggest_values(
        &self,
        field: Field,
        path: Option<&str>,
        prefix: &str,
        range: Option<(Ts, Ts)>,
    ) -> Result<Vec<String>> {
        if field.is_numeric() {
            return Ok(Vec::new());
        }
        let mut args = Vec::new();
        let col = text_sql(field, path, &mut args);
        // A short excerpt is sufficient for substring fields.
        let value = if field.is_substring() {
            format!("substr({col},1,96)")
        } else {
            col
        };
        // The value expression appears five times below; bind its parameters each time.
        let value_args = args.clone();
        let (w, wargs) = where_sql(&Query::default(), range);
        let mut ordered = value_args.clone();
        ordered.extend(wargs);
        for _ in 0..5 {
            ordered.extend(value_args.iter().cloned());
        }
        ordered.push(Value::Text(format!("{}%", like_escape(prefix))));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {value} AS v, COUNT(*) AS n FROM events e
             WHERE {w} AND {value} <> '' AND instr({value}, '\"') = 0
             AND instr({value}, char(10)) = 0 AND instr({value}, char(13)) = 0
             AND {value} LIKE ? ESCAPE '\\'
             GROUP BY 1 ORDER BY n DESC, 1 LIMIT 6"
        ))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(ordered.iter()), |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Keys under `parent` (a JSON path such as `$` or `$."options"`) in the
    /// tool calls within the time range, optionally of one tool, most frequent
    /// first. Only keys a query path can name are returned.
    pub fn suggest_input_keys(
        &self,
        tool: Option<&str>,
        parent: &str,
        prefix: &str,
        range: Option<(Ts, Ts)>,
    ) -> Result<Vec<String>> {
        let (w, wargs) = where_sql(&Query::default(), range);
        let mut args = vec![Value::Text(parent.to_string())];
        args.extend(wargs);
        let tool_sql = match tool {
            Some(t) => {
                args.push(Value::Text(t.to_string()));
                "AND e.tool = ?"
            }
            None => "",
        };
        args.push(Value::Text(format!("{}%", like_escape(prefix))));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT j.key, COUNT(*) AS n FROM events e, json_each(e.input, ?) j
             WHERE {w} AND e.kind = 'tool_use' {tool_sql}
             AND typeof(j.key) = 'text' AND j.key LIKE ? ESCAPE '\\'
             GROUP BY 1 ORDER BY n DESC, 1 LIMIT 40"
        ))?;
        let keys = stmt
            .query_map(rusqlite::params_from_iter(args.iter()), |r| {
                r.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(keys
            .into_iter()
            .filter(|k| {
                !k.is_empty()
                    && k.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            })
            .take(8)
            .collect())
    }

    pub fn field_counts_in(
        &self,
        q: &Query,
        range: Option<(Ts, Ts)>,
        field: Field,
        limit: usize,
    ) -> Result<Vec<(String, u64)>> {
        Ok(self
            .facet(q, range, field, Some(limit))?
            .into_iter()
            .map(|v| (v.value, v.count))
            .collect())
    }

    /// Each value of a text field in the matches with its count and the output
    /// tokens of the matching responses that carry it. Sorted by count, then by
    /// value, never by tokens. `None` lists every value.
    pub fn facet(
        &self,
        q: &Query,
        range: Option<(Ts, Ts)>,
        field: Field,
        limit: Option<usize>,
    ) -> Result<Vec<FacetValue>> {
        let (w, mut args) = where_sql(q, range);
        let col = field.column();
        // A negative LIMIT is no limit in SQLite.
        args.push(Value::Integer(limit.map_or(-1, |n| n as i64)));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT e.{col}, COUNT(*) AS n, coalesce(SUM(e.usage_output), 0) FROM events e
             WHERE {w} AND e.{col} IS NOT NULL
             GROUP BY e.{col} ORDER BY n DESC, e.{col} ASC LIMIT ?"
        ))?;
        let out = stmt
            .query_map(rusqlite::params_from_iter(args.iter()), |r| {
                Ok(FacetValue {
                    value: r.get(0)?,
                    count: r.get::<_, i64>(1)? as u64,
                    output_tokens: r.get::<_, i64>(2)? as u64,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(out)
    }

    /// How many different values a text field has in the matches.
    pub fn distinct_values(&self, q: &Query, range: Option<(Ts, Ts)>, field: Field) -> Result<u64> {
        let (w, args) = where_sql(q, range);
        let col = field.column();
        Ok(self.conn.query_row(
            &format!("SELECT COUNT(DISTINCT e.{col}) FROM events e WHERE {w}"),
            rusqlite::params_from_iter(args.iter()),
            |r| r.get::<_, i64>(0),
        )? as u64)
    }
}

/// One value in a field's counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacetValue {
    pub value: String,
    pub count: u64,
    /// Output tokens of the matching responses with this value, counted once
    /// per message. Zero for values no response carries.
    pub output_tokens: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::tests::indexed_fixtures;

    fn q(s: &str) -> Query {
        parse_query(s).unwrap()
    }

    fn total(index: &Index, s: &str) -> u64 {
        index.search(&q(s), None, 0, 0).unwrap().total
    }

    /// One session with a failed Bash call the user approved, a long Write, and
    /// a version and branch change on its last line.
    fn indexed_session() -> (tempfile::TempDir, Index) {
        let line = |n: u32, typ: &str, ts: &str, version: &str, branch: &str, body: &str| {
            format!(
                r#"{{"type":"{typ}","uuid":"u{n}","timestamp":"2026-11-05T09:00:{ts}.000Z","cwd":"/w","sessionId":"s-t","version":"{version}","gitBranch":"{branch}",{body}}}"#
            )
        };
        let usage = |out: u32| {
            format!(
                r#""usage":{{"input_tokens":3,"cache_creation_input_tokens":40,"cache_read_input_tokens":500,"output_tokens":{out},"output_tokens_details":{{"thinking_tokens":7}}}}"#
            )
        };
        let long = "x".repeat(5000);
        let lines = [
            line(
                1,
                "user",
                "00",
                "2.1.317",
                "main",
                r#""message":{"role":"user","content":"Run the tests"},"origin":{"kind":"human"}"#,
            ),
            line(
                2,
                "assistant",
                "01",
                "2.1.317",
                "main",
                &format!(
                    r#""message":{{"model":"m-1","id":"msg_a","role":"assistant","content":[{{"type":"tool_use","id":"t1","name":"Bash","input":{{"command":"cargo test -p core","timeout":5000,"run_in_background":false}}}}],"stop_reason":"tool_use",{}}}"#,
                    usage(90)
                ),
            ),
            line(
                3,
                "user",
                "04",
                "2.1.317",
                "main",
                r#""message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"error: 3 failed","is_error":true}]},"permissionDecision":{"decision":"accept","source":"user_temporary"}"#,
            ),
            line(
                4,
                "assistant",
                "05",
                "2.1.317",
                "main",
                &format!(
                    r#""message":{{"model":"m-1","id":"msg_b","role":"assistant","content":[{{"type":"tool_use","id":"t2","name":"Write","input":{{"file_path":"/w/src/parse_x.rs","content":"{long}"}}}}],"stop_reason":"tool_use",{}}}"#,
                    usage(4000)
                ),
            ),
            line(
                5,
                "user",
                "06",
                "2.1.317",
                "main",
                r#""message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","content":"ok"}]},"permissionDecision":{"decision":"accept","source":"config"}"#,
            ),
            line(
                6,
                "assistant",
                "40",
                "2.1.318",
                "dev",
                &format!(
                    r#""message":{{"model":"m-1","id":"msg_c","role":"assistant","content":[{{"type":"text","text":"Three tests fail."}}],"stop_reason":"end_turn",{}}}"#,
                    usage(150)
                ),
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("projects").join("-w");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("s-t.jsonl"), lines.join("\n")).unwrap();
        let mut index = Index::open_in_memory().unwrap();
        index
            .update(
                &dir.path().join("projects"),
                &std::sync::atomic::AtomicBool::new(false),
                &|_| {},
            )
            .unwrap();
        (dir, index)
    }

    #[test]
    fn call_result_and_response_facts() {
        let (_dir, index) = indexed_session();
        assert_eq!(total(&index, "kind:response"), 3, "the session parsed");
        // Call facts sit on the call's row and its result's row.
        assert_eq!(total(&index, "is_error:true"), 2);
        assert_eq!(total(&index, "is_error:true kind:tool_use tool:Bash"), 1);
        assert_eq!(total(&index, "is_error:false"), 2);
        assert_eq!(total(&index, "permission:user"), 2);
        assert_eq!(total(&index, "permission:config tool:Write"), 2);
        assert_eq!(total(&index, "stop_reason:end_turn"), 1);
        assert_eq!(total(&index, "stop_reason:tool_use"), 2);
        assert_eq!(total(&index, "version:2.1.318"), 1);
        assert_eq!(total(&index, "branch:dev"), 1);
        assert_eq!(total(&index, "branch:main"), total(&index, "") - 1);
    }

    #[test]
    fn number_comparisons() {
        let (_dir, index) = indexed_session();
        assert_eq!(total(&index, "duration:>=3s kind:tool_use"), 1);
        assert_eq!(total(&index, "duration:3000"), 2);
        assert_eq!(total(&index, "duration:<2s"), 2, "the Write and its result");
        assert_eq!(total(&index, "result_chars:>10"), 2);
        assert_eq!(total(&index, "result_chars:2 kind:tool_result"), 1);
        assert_eq!(total(&index, "usage.output:>=4k"), 1);
        assert_eq!(total(&index, "usage.output:>100"), 2);
        assert_eq!(total(&index, "usage.cache_read:500"), 3);
        assert_eq!(total(&index, "usage.thinking:7"), 3);
        assert_eq!(total(&index, "usage.input:<3"), 0);
        // A missing number never matches, and NOT of it does.
        assert_eq!(
            total(&index, "NOT usage.output:>0"),
            total(&index, "NOT kind:response")
        );
    }

    #[test]
    fn input_paths_and_clipping() {
        let (_dir, index) = indexed_session();
        assert_eq!(total(&index, "input.command:*cargo*"), 1);
        assert_eq!(total(&index, "input.command:cargo*"), 1);
        assert_eq!(total(&index, "input.command:Cargo*"), 0, "with case");
        assert_eq!(total(&index, "input.command:cargo"), 0, "the whole value");
        assert_eq!(total(&index, r#"input.command:="cargo test -p core""#), 1);
        assert_eq!(total(&index, "input.timeout:5000"), 1);
        assert_eq!(total(&index, "input.timeout:>4k"), 1);
        assert_eq!(
            total(&index, "input.command:>1"),
            0,
            "strings are not numbers"
        );
        assert_eq!(total(&index, "input.run_in_background:false"), 1);
        assert_eq!(total(&index, "input:*parse_x*"), 1);
        assert_eq!(total(&index, "input.content:x*"), 1);
        let stored: i64 = index
            .conn
            .query_row(
                "SELECT length(json_extract(input, '$.content')) FROM events WHERE tool = 'Write' AND kind = 'tool_use'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, 2000, "long strings are clipped");
        let keys = index
            .suggest_input_keys(Some("Bash"), "$", "", None)
            .unwrap();
        assert_eq!(keys, ["command", "run_in_background", "timeout"]);
        assert_eq!(
            index.suggest_input_keys(None, "$", "f", None).unwrap(),
            ["file_path"]
        );
        assert_eq!(
            index
                .suggest_values(Field::Input, Some(r#"$."command""#), "car", None)
                .unwrap(),
            ["cargo test -p core"]
        );
        assert!(
            index
                .suggest_values(Field::Duration, None, "", None)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn wildcards_anywhere() {
        let (_dir, index) = indexed_session();
        assert_eq!(total(&index, "target:*parse*.rs"), 2);
        assert_eq!(total(&index, "target:*PARSE*.RS"), 2, "target ignores case");
        assert_eq!(total(&index, "target:*parse*.r"), 0, "anchored at the end");
        assert_eq!(total(&index, "target:/w/*"), 2);
        assert_eq!(total(&index, "target:*parse_x*"), 2);
        assert_eq!(total(&index, "target:*parse%x*"), 0, "% is literal");
        assert_eq!(total(&index, "target:*parse?x*"), 0, "? is literal");
        assert_eq!(total(&index, "tool:*a*"), 2, "Bash only");
        assert_eq!(total(&index, "tool:B*h"), 2);
        assert_eq!(total(&index, "tool:b*"), 0);
        assert_eq!(total(&index, "tool:*"), 4);
        assert_eq!(total(&index, "*tests*"), 2, "bare text, anchored");
        assert_eq!(total(&index, "Three*"), 1);
        assert_eq!(total(&index, "target:=/w/src/parse_x.rs"), 2);
        assert_eq!(total(&index, "target:=/W/src/parse_x.rs"), 0);
    }

    #[test]
    fn facets_carry_output_tokens_but_sort_by_count() {
        let (_dir, index) = indexed_session();
        let all = Query::default();
        let models = index.facet(&all, None, Field::Model, None).unwrap();
        assert_eq!(
            models,
            [FacetValue {
                value: "m-1".into(),
                count: 5,
                output_tokens: 90 + 4000 + 150
            }]
        );
        let kinds = index.facet(&all, None, Field::Kind, None).unwrap();
        assert_eq!(
            kinds.iter().map(|v| v.value.as_str()).collect::<Vec<_>>(),
            ["response", "tool_result", "tool_use", "user"]
        );
        assert_eq!(kinds[0].output_tokens, 4240);
        assert_eq!(kinds[1].output_tokens, 0);
        let targets = index.facet(&all, None, Field::Target, Some(1)).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(index.distinct_values(&all, None, Field::Target).unwrap(), 2);
    }

    #[test]
    fn suggestions_match_the_field_prefix_and_range() {
        let index = indexed_fixtures();
        let tools = index
            .suggest_values(Field::Tool, None, "rea", None)
            .unwrap();
        assert!(tools.iter().any(|t| t == "Read"));
        assert!(
            index
                .suggest_values(Field::Tool, None, "%", None)
                .unwrap()
                .is_empty()
        );
        assert!(
            index
                .suggest_values(Field::Tool, None, "", Some((0, 1)))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            index
                .suggest_values(Field::Kind, None, "tool_u", None)
                .unwrap(),
            ["tool_use"]
        );
        assert!(
            !index
                .suggest_values(Field::Session, None, "", None)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn search_by_tool() {
        let index = indexed_fixtures();
        assert_eq!(total(&index, "tool:Read kind:tool_use"), 7);
        assert_eq!(total(&index, "tool:Read kind:tool_result"), 7);
        assert_eq!(
            total(&index, "tool:read kind:tool_use"),
            0,
            "field values match exactly"
        );
    }

    #[test]
    fn and_binds_before_or_and_range_applies_to_both() {
        let index = indexed_fixtures();
        let s = "tool:Read AND kind:tool_use OR kind:tool_result NOT tool:Read";
        let expected = 7 + total(&index, "kind:tool_result NOT tool:Read");
        assert_eq!(total(&index, s), expected);
        assert_eq!(index.search(&q(s), Some((0, 0)), 0, 0).unwrap().total, 0);
        assert_eq!(
            total(&index, "tool:Read OR tool:Read"),
            total(&index, "tool:Read")
        );
    }

    #[test]
    fn prefix_match() {
        let index = indexed_fixtures();
        assert_eq!(total(&index, "tool:Re* kind:tool_use"), 7);
    }

    #[test]
    fn not_excludes() {
        let index = indexed_fixtures();
        let all = total(&index, "kind:tool_use");
        assert_eq!(total(&index, "NOT tool:Read kind:tool_use"), all - 7);
    }

    #[test]
    fn bare_value_matches_text_or_target_ignoring_case() {
        let index = indexed_fixtures();
        let n = total(&index, "LEXER.RS");
        assert!(n > 0);
        assert_eq!(n, total(&index, "lexer.rs"));
        assert_eq!(total(&index, "100%"), 0, "% is literal, not a wildcard");
    }

    #[test]
    fn agent_and_origin_fields() {
        let index = indexed_fixtures();
        assert_eq!(
            total(&index, "agent_type:code-reviewer kind:tool_use tool:Read"),
            2
        );
        assert_eq!(total(&index, "origin:coordinator"), 1);
        assert_eq!(
            total(
                &index,
                "project:-work-alpha session:s-worktree kind:response"
            ),
            3
        );
    }

    #[test]
    fn rows_point_to_lines() {
        let index = indexed_fixtures();
        let r = index
            .search(&q("tool:Read kind:tool_use"), None, 3, 0)
            .unwrap();
        assert_eq!(r.rows.len(), 3);
        assert!(
            r.rows
                .windows(2)
                .all(|w| (w[0].ts, w[0].id) <= (w[1].ts, w[1].id))
        );
        let row = &r.rows[0];
        let text = std::fs::read_to_string(&row.file).unwrap();
        let line = text.lines().nth(row.line as usize - 1).unwrap();
        assert!(line.contains(r#""name":"Read""#), "{line}");
        let page2 = index
            .search(&q("tool:Read kind:tool_use"), None, 3, 3)
            .unwrap();
        assert_ne!(page2.rows[0].id, row.id);
    }

    #[test]
    fn continuing_search_preserves_ties_and_filters() {
        let index = indexed_fixtures();
        let query = q("NOT kind:user");
        let all = index.search(&query, None, 10000, 0).unwrap().rows;
        let range = Some((all[1].ts, all[all.len() - 2].ts));
        let expected = index.search(&query, range, 10000, 0).unwrap().rows;
        assert!(expected.windows(2).any(|w| w[0].ts == w[1].ts));
        let mut loaded = index.search(&query, range, 1, 0).unwrap().rows;
        for _ in 0..expected.len() {
            let last = loaded.last().unwrap();
            let more = index
                .search_after(&query, range, (last.ts, last.id), 1)
                .unwrap();
            loaded.extend(more);
        }
        assert_eq!(loaded, expected);
    }

    #[test]
    fn range_narrows() {
        let index = indexed_fixtures();
        let all = index.search(&q("kind:user"), None, 1000, 0).unwrap();
        let mid = all.rows[all.rows.len() / 2].ts;
        let first = all.rows[0].ts;
        let some = index
            .search(&q("kind:user"), Some((first, mid)), 1000, 0)
            .unwrap();
        assert!(some.total < all.total && some.total > 0);
        assert!(some.rows.iter().all(|r| r.ts >= first && r.ts <= mid));
    }

    #[test]
    fn histogram_buckets_sum_to_total() {
        let index = indexed_fixtures();
        let h = index.histogram(&q("kind:tool_use"), None, 10).unwrap();
        assert_eq!(h.len(), 10);
        assert_eq!(
            h.iter().map(|b| b.1).sum::<u64>(),
            total(&index, "kind:tool_use")
        );
        assert!(h.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(
            index
                .histogram(&q("tool:NoSuchTool"), None, 10)
                .unwrap()
                .iter()
                .all(|b| b.1 == 0)
        );
    }

    #[test]
    fn discover_counts_cover_all_pages_in_range() {
        let index = indexed_fixtures();
        let query = q("kind:tool_use");
        let all = index.search(&query, None, 1000, 0).unwrap();
        assert!(all.rows.iter().any(|r| r.duration_ms.is_some()));
        let span = Some((all.rows[0].ts, all.rows[all.rows.len() / 2].ts));
        let page = index.search(&query, span, 1, 0).unwrap();
        let counts = index
            .field_counts_in(&query, span, Field::Session, 1000)
            .unwrap();
        assert!(page.total < all.total && page.total > 1);
        assert_eq!(counts.len() as u64, page.runs);
        assert_eq!(counts.iter().map(|c| c.1).sum::<u64>(), page.total);
    }

    #[test]
    fn field_counts_sorted() {
        let index = indexed_fixtures();
        let c = index
            .field_counts(&q("kind:tool_use"), Field::Tool, 3)
            .unwrap();
        assert_eq!(c.len(), 3);
        assert_eq!(c[0], ("Agent".to_string(), 9));
        assert_eq!(c[1], ("Read".to_string(), 7));
        assert!(
            c.windows(2)
                .all(|w| w[0].1 > w[1].1 || (w[0].1 == w[1].1 && w[0].0 < w[1].0))
        );
    }
}
