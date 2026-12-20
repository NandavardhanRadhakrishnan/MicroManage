//! Where a number came from. Every fact and every total keeps the transcript
//! lines behind it, so the UI can open them.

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

#[cfg(test)]
mod tests {
    use super::*;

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
