//! Where a number came from. Every fact and every total keeps the transcript
//! lines behind it, so the UI can open them.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// One line of one transcript file. `line` is 1-based.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LineRef {
    pub file: Arc<str>,
    pub line: u32,
}

/// Whether a line was added into a number, or repeats a line that was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SourceRole {
    Counted,
    /// Another line of the same API response. Shown as "same message", not added.
    SameMessage,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Source {
    pub at: LineRef,
    pub role: SourceRole,
}

/// A value with the lines it was computed from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Traced<T> {
    pub value: T,
    pub sources: Vec<Source>,
}

impl<T> Traced<T> {
    pub fn new(value: T, sources: Vec<Source>) -> Self {
        Self { value, sources }
    }
}

impl<T: std::ops::Add<Output = T> + Default> Traced<T> {
    /// Adds the values and keeps every source, in order.
    pub fn sum(items: impl IntoIterator<Item = Traced<T>>) -> Traced<T> {
        let mut out = Traced::new(T::default(), Vec::new());
        for t in items {
            out.value = out.value + t.value;
            out.sources.extend(t.sources);
        }
        out
    }
}

/// What kind of line a transcript line is, for the source view's label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    /// A message sent to the agent: a prompt, a brief or a coordinator message.
    Message,
    ToolResult,
    Assistant,
    /// Any other line type, such as `custom-title`, or a line that is not JSON.
    Other(String),
}

/// Reads the line's `type` and, for user lines, whether it holds a tool result.
pub fn line_kind(text: &str) -> LineKind {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return LineKind::Other(String::new());
    };
    match v.get("type").and_then(|t| t.as_str()) {
        Some("assistant") => LineKind::Assistant,
        Some("user") => {
            let blocks = v.pointer("/message/content").and_then(|c| c.as_array());
            let result = blocks.is_some_and(|b| {
                b.iter()
                    .any(|x| x.get("type").and_then(|t| t.as_str()) == Some("tool_result"))
            });
            if result {
                LineKind::ToolResult
            } else {
                LineKind::Message
            }
        }
        Some(other) => LineKind::Other(other.to_string()),
        None => LineKind::Other(String::new()),
    }
}

/// Every line of a transcript file, without line endings. Line 1 is `[0]`.
pub fn read_lines(path: &Path) -> std::io::Result<Vec<String>> {
    let f = std::fs::File::open(path)?;
    let mut out = Vec::new();
    for line in BufReader::new(f).split(b'\n') {
        let mut bytes = line?;
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
        out.push(String::from_utf8_lossy(&bytes).into_owned());
    }
    Ok(out)
}

/// One line, counted from 1, without reading the lines after it.
pub fn read_line(path: &Path, line: u32) -> std::io::Result<Option<String>> {
    let f = std::fs::File::open(path)?;
    let Some(skip) = line.checked_sub(1) else {
        return Ok(None);
    };
    let mut lines = BufReader::new(f).split(b'\n').skip(skip as usize);
    let bytes = lines.next().transpose()?;
    Ok(bytes.map(|b| {
        String::from_utf8_lossy(&b)
            .trim_end_matches('\r')
            .to_string()
    }))
}

/// The number of lines in the file and its last `n` lines, numbered from 1.
pub fn tail(path: &Path, n: usize) -> std::io::Result<(u32, Vec<(u32, String)>)> {
    let lines = read_lines(path)?;
    let total = lines.len();
    let from = total.saturating_sub(n);
    let last = lines
        .into_iter()
        .enumerate()
        .skip(from)
        .map(|(i, t)| (i as u32 + 1, t))
        .collect();
    Ok((total as u32, last))
}

/// A number's lines grouped by file, in the order the files first appear.
/// Each file's lines are sorted. A line listed twice keeps "counted" if either
/// listing counted it.
pub fn by_file(sources: &[Source]) -> Vec<(Arc<str>, BTreeMap<u32, SourceRole>)> {
    let mut out: Vec<(Arc<str>, BTreeMap<u32, SourceRole>)> = Vec::new();
    for s in sources {
        let i = match out.iter().position(|(f, _)| *f == s.at.file) {
            Some(i) => i,
            None => {
                out.push((s.at.file.clone(), BTreeMap::new()));
                out.len() - 1
            }
        };
        let role = out[i].1.entry(s.at.line).or_insert(s.role);
        if s.role == SourceRole::Counted {
            *role = SourceRole::Counted;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/claude/projects/-work-alpha")
            .join(name)
    }

    #[test]
    fn reads_every_line_numbered_from_one() {
        let lines = read_lines(&fixture("s-orchestrator.jsonl")).unwrap();
        assert_eq!(lines.len(), 18);
        assert!(lines[0].contains("custom-title"));
        let (total, last) = tail(&fixture("s-orchestrator.jsonl"), 3).unwrap();
        assert_eq!(total, 18);
        assert_eq!(
            last.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            vec![16, 17, 18]
        );
        assert_eq!(last[2].1, lines[17]);
    }

    #[test]
    fn tail_of_short_file_is_whole_file() {
        let (total, last) = tail(&fixture("s-orphan.jsonl"), 10).unwrap();
        assert_eq!(total, 2);
        assert_eq!(last.len(), 2);
    }

    #[test]
    fn kinds_of_lines() {
        let lines = read_lines(&fixture("s-orchestrator.jsonl")).unwrap();
        assert_eq!(line_kind(&lines[0]), LineKind::Other("custom-title".into()));
        assert_eq!(line_kind(&lines[1]), LineKind::Message);
        assert_eq!(line_kind(&lines[2]), LineKind::Assistant);
        assert!(lines.iter().any(|l| line_kind(l) == LineKind::ToolResult));
        assert_eq!(line_kind("{not json"), LineKind::Other(String::new()));
    }

    #[test]
    fn by_file_groups_and_keeps_counted() {
        let a: Arc<str> = "a.jsonl".into();
        let b: Arc<str> = "b.jsonl".into();
        let src = |f: &Arc<str>, line, role| Source {
            at: LineRef {
                file: f.clone(),
                line,
            },
            role,
        };
        let got = by_file(&[
            src(&b, 4, SourceRole::SameMessage),
            src(&a, 2, SourceRole::Counted),
            src(&b, 1, SourceRole::Counted),
            src(&b, 4, SourceRole::Counted),
        ]);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, b);
        assert_eq!(
            got[0].1.iter().map(|(l, r)| (*l, *r)).collect::<Vec<_>>(),
            vec![(1, SourceRole::Counted), (4, SourceRole::Counted)]
        );
        assert_eq!(got[1].0, a);
    }

    #[test]
    fn sum_adds_values_and_keeps_sources() {
        let f: Arc<str> = "a.jsonl".into();
        let src = |line| Source {
            at: LineRef {
                file: f.clone(),
                line,
            },
            role: SourceRole::Counted,
        };
        let total = Traced::sum([
            Traced::new(2u64, vec![src(1)]),
            Traced::new(3, vec![src(4)]),
        ]);
        assert_eq!(total.value, 5);
        assert_eq!(total.sources, vec![src(1), src(4)]);
    }
}
