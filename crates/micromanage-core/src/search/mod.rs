//! Search across every indexed event, in the style of Kibana Discover: matching
//! rows, a histogram over time and value counts per field. Every row has the
//! file and line it came from. Copies of a message owned by another file are
//! left out, as they are from token totals.

pub mod query;

use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

pub use query::{Clause, Field, Query, QueryError, parse_query};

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
        let cond = match c.field {
            None => {
                let pat = format!(
                    "%{}{}",
                    like_escape(&c.value),
                    if c.prefix { "" } else { "%" }
                );
                args.push(Value::Text(pat.clone()));
                args.push(Value::Text(pat));
                "(e.text LIKE ? ESCAPE '\\' OR e.target LIKE ? ESCAPE '\\')".to_string()
            }
            Some(f) if f.is_substring() => {
                args.push(Value::Text(format!("%{}%", like_escape(&c.value))));
                format!("e.{} LIKE ? ESCAPE '\\'", f.column())
            }
            Some(f) if c.prefix => {
                args.push(Value::Integer(c.value.chars().count() as i64));
                args.push(Value::Text(c.value.clone()));
                format!("substr(e.{}, 1, ?) = ?", f.column())
            }
            Some(f) => {
                args.push(Value::Text(c.value.clone()));
                format!("e.{} = ?", f.column())
            }
        };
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

    /// Rank representable values within the time range independently of the unfinished query.
    pub fn suggest_values(
        &self,
        field: Field,
        prefix: &str,
        range: Option<(Ts, Ts)>,
    ) -> Result<Vec<String>> {
        let (w, mut args) = where_sql(&Query::default(), range);
        let col = field.column();
        // A short excerpt is sufficient for substring fields.
        let value = if field.is_substring() {
            format!("substr(e.{col},1,96)")
        } else {
            format!("e.{col}")
        };
        args.push(Value::Text(format!("{}%", like_escape(prefix))));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {value}, COUNT(*) AS n FROM events e
             WHERE {w} AND {value} LIKE ? ESCAPE '\\'
             AND {value} <> '' AND instr({value}, '\"') = 0
             AND instr({value}, char(10)) = 0 AND instr({value}, char(13)) = 0
             AND substr({value},-1) <> '*'
             GROUP BY 1 ORDER BY n DESC, 1 LIMIT 6"
        ))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn field_counts_in(
        &self,
        q: &Query,
        range: Option<(Ts, Ts)>,
        field: Field,
        limit: usize,
    ) -> Result<Vec<(String, u64)>> {
        let (w, mut args) = where_sql(q, range);
        let col = field.column();
        args.push(Value::Integer(limit as i64));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT e.{col}, COUNT(*) AS n FROM events e WHERE {w} AND e.{col} IS NOT NULL
             GROUP BY e.{col} ORDER BY n DESC, e.{col} ASC LIMIT ?"
        ))?;
        let out = stmt
            .query_map(rusqlite::params_from_iter(args.iter()), |r| {
                Ok((r.get(0)?, r.get::<_, i64>(1)? as u64))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(out)
    }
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

    #[test]
    fn suggestions_match_the_field_prefix_and_range() {
        let index = indexed_fixtures();
        let tools = index.suggest_values(Field::Tool, "rea", None).unwrap();
        assert!(tools.iter().any(|t| t == "Read"));
        assert!(
            index
                .suggest_values(Field::Tool, "%", None)
                .unwrap()
                .is_empty()
        );
        assert!(
            index
                .suggest_values(Field::Tool, "", Some((0, 1)))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            index.suggest_values(Field::Kind, "tool_u", None).unwrap(),
            ["tool_use"]
        );
        assert!(
            !index
                .suggest_values(Field::Session, "", None)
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
