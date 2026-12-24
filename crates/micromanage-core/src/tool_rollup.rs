//! Everything the Tool outputs view prints (T-60), from the stored summaries:
//! per tool of one agent group, the outputs, their sizes, the share of new
//! values referenced later, by week and by JSON field. The share is a hint,
//! like every reference. Nothing here scores or ranks a tool.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use crate::history::{RunRow, percentile, week_start};
use crate::index::{OutputStatus, StoredOutput};
use crate::references::KeyKinds;
use crate::source::{LineRef, Source, SourceRole};
use crate::time::Ts;
use crate::tool_output::OutputOutcome;

const WEEK: Ts = 7 * 86_400_000;

/// Every tool of the outputs in view, and all of them together.
#[derive(Debug, Clone, PartialEq)]
pub struct Rollup {
    pub all: ToolRow,
    /// By number of outputs, most first, then by name.
    pub tools: Vec<ToolRow>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolRow {
    /// `None` for all tools together.
    pub tool: Option<String>,
    /// Indices into the outputs given to [`rollup`]. A tool's are newest
    /// first; all tools' are largest first.
    pub outputs: Vec<usize>,
    pub chars: u64,
    pub median_chars: u64,
    /// The output whose size is the median, by nearest rank.
    pub median_output: Option<usize>,
    pub largest_chars: u64,
    pub new_values: u64,
    pub referenced: u64,
    pub outcomes: Outcomes,
    /// The outputs of each outcome, in the order of [`outcome_counts`]:
    /// Referenced, No visible reference, Nothing new to trace, Not known.
    pub by_outcome: [Vec<usize>; 4],
    /// Outputs with at least one JSON field that holds a new value.
    pub json_outputs: Vec<usize>,
    /// Outputs with new values and no JSON field: known to be text. An
    /// output with nothing new, or Not known, could be either.
    pub text_outputs: usize,
    /// Every week from the first output's to the last's, gaps included.
    pub weeks: Vec<Week>,
    /// By new values, most first, then by path.
    pub fields: Vec<FieldRow>,
}

/// How many outputs had each outcome. They are never merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Outcomes {
    pub referenced: usize,
    pub no_reference: usize,
    pub nothing_new: usize,
    pub not_known: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Week {
    /// Monday 00:00 UTC.
    pub start: Ts,
    pub outputs: Vec<usize>,
    pub new_values: u64,
    pub referenced: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRow {
    pub field: String,
    pub keys: KeyKinds,
    /// Outputs in which the field holds a new value.
    pub outputs: Vec<usize>,
    pub new_values: u64,
    pub referenced: u64,
}

/// The share of new values referenced later: a hint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Share {
    /// From 0 to 1.
    Known(f64),
    /// No output had a value that was not already in the context.
    NothingNew,
    /// Every output is Not known.
    NotKnown,
}

fn ratio(referenced: u64, new_values: u64) -> Option<f64> {
    (new_values > 0).then_some(referenced as f64 / new_values as f64)
}

impl ToolRow {
    /// All referenced values over all new values, so large outputs weigh more.
    pub fn share(&self) -> Share {
        if !self.outputs.is_empty() && self.outcomes.not_known == self.outputs.len() {
            return Share::NotKnown;
        }
        ratio(self.referenced, self.new_values).map_or(Share::NothingNew, Share::Known)
    }
}

/// The counts of [`Outcomes`] in the order of [`ToolRow::by_outcome`].
pub fn outcome_counts(o: &Outcomes) -> [usize; 4] {
    [o.referenced, o.no_reference, o.nothing_new, o.not_known]
}

/// One transcript line per output, its tool result, in the order given.
/// Each file's name is made once and shared.
pub fn output_lines(all: &[StoredOutput]) -> Vec<Source> {
    let mut names: HashMap<&str, Arc<str>> = HashMap::new();
    (all.iter())
        .map(|o| Source {
            at: LineRef {
                file: names
                    .entry(&o.path)
                    .or_insert_with(|| o.path.as_str().into())
                    .clone(),
                line: o.summary.line,
            },
            role: SourceRole::Counted,
        })
        .collect()
}

/// The lines of some outputs, from [`output_lines`].
pub fn lines_of(ids: &[usize], lines: &[Source]) -> Vec<Source> {
    ids.iter().map(|&i| lines[i].clone()).collect()
}

impl Week {
    /// `None` when the week had no new values.
    pub fn share(&self) -> Option<f64> {
        ratio(self.referenced, self.new_values)
    }
}

impl FieldRow {
    pub fn share(&self) -> Option<f64> {
        ratio(self.referenced, self.new_values)
    }
}

fn empty_week(start: Ts) -> Week {
    Week {
        start,
        outputs: Vec::new(),
        new_values: 0,
        referenced: 0,
    }
}

/// The place in a sorted list of `n` that [`percentile`] takes.
fn nearest_rank(n: usize, p: f64) -> usize {
    let rank = ((p / 100.0) * n as f64).ceil() as usize;
    rank.clamp(1, n) - 1
}

fn row(tool: Option<String>, mut ids: Vec<usize>, all: &[StoredOutput]) -> ToolRow {
    let s = |i: usize| &all[i].summary;
    if tool.is_some() {
        ids.sort_by_key(|&i| (Reverse(s(i).ts), &all[i].path, s(i).step, s(i).line));
    } else {
        ids.sort_by_key(|&i| {
            (
                Reverse(s(i).chars),
                Reverse(s(i).ts),
                &all[i].path,
                s(i).line,
            )
        });
    }
    let mut r = ToolRow {
        tool,
        ..ToolRow::default()
    };
    let mut weeks: BTreeMap<Ts, Week> = BTreeMap::new();
    let mut fields: BTreeMap<&str, FieldRow> = BTreeMap::new();
    for &i in &ids {
        let o = s(i);
        r.chars += o.chars;
        r.largest_chars = r.largest_chars.max(o.chars);
        r.new_values += u64::from(o.new_values);
        r.referenced += u64::from(o.referenced);
        let n = match o.outcome {
            OutputOutcome::Referenced { .. } => &mut r.outcomes.referenced,
            OutputOutcome::NoReference => &mut r.outcomes.no_reference,
            OutputOutcome::NothingNew => &mut r.outcomes.nothing_new,
            OutputOutcome::NotKnown => &mut r.outcomes.not_known,
        };
        *n += 1;
        let k = match o.outcome {
            OutputOutcome::Referenced { .. } => 0,
            OutputOutcome::NoReference => 1,
            OutputOutcome::NothingNew => 2,
            OutputOutcome::NotKnown => 3,
        };
        r.by_outcome[k].push(i);
        let start = week_start(o.ts);
        let w = weeks.entry(start).or_insert_with(|| empty_week(start));
        w.outputs.push(i);
        w.new_values += u64::from(o.new_values);
        w.referenced += u64::from(o.referenced);
        if !o.fields.is_empty() {
            r.json_outputs.push(i);
        } else if o.new_values > 0 {
            r.text_outputs += 1;
        }
        for f in &o.fields {
            let row = fields.entry(&f.field).or_insert_with(|| FieldRow {
                field: f.field.clone(),
                keys: KeyKinds::default(),
                outputs: Vec::new(),
                new_values: 0,
                referenced: 0,
            });
            row.keys |= f.keys;
            row.outputs.push(i);
            row.new_values += u64::from(f.new_values);
            row.referenced += u64::from(f.referenced);
        }
    }
    if !ids.is_empty() {
        // Stable, so equal sizes keep the list's order.
        let mut by_size = ids.clone();
        by_size.sort_by_key(|&i| s(i).chars);
        let sizes: Vec<f64> = by_size.iter().map(|&i| s(i).chars as f64).collect();
        let rank = nearest_rank(sizes.len(), 50.0);
        debug_assert_eq!(sizes[rank], percentile(&sizes, 50.0));
        r.median_output = Some(by_size[rank]);
        r.median_chars = s(by_size[rank]).chars;
    }
    if let (Some(&first), Some(&last)) = (weeks.keys().next(), weeks.keys().next_back()) {
        r.weeks = (0..=(last - first) / WEEK)
            .map(|k| first + k * WEEK)
            .map(|start| weeks.remove(&start).unwrap_or_else(|| empty_week(start)))
            .collect();
    }
    r.fields = fields.into_values().collect();
    r.fields.sort_by(|a, b| {
        b.new_values
            .cmp(&a.new_values)
            .then_with(|| a.field.cmp(&b.field))
    });
    r.outputs = ids;
    r
}

/// The tools of the outputs that `include` keeps.
pub fn rollup(outputs: &[StoredOutput], include: impl Fn(&StoredOutput) -> bool) -> Rollup {
    let kept: Vec<usize> = (0..outputs.len())
        .filter(|&i| include(&outputs[i]))
        .collect();
    let mut by_tool: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for &i in &kept {
        by_tool.entry(&outputs[i].summary.tool).or_default().push(i);
    }
    let mut tools: Vec<ToolRow> = by_tool
        .into_iter()
        .map(|(t, ids)| row(Some(t.to_string()), ids, outputs))
        .collect();
    tools.sort_by(|a, b| {
        b.outputs
            .len()
            .cmp(&a.outputs.len())
            .then_with(|| a.tool.cmp(&b.tool))
    });
    Rollup {
        all: row(None, kept, outputs),
        tools,
    }
}

/// How many transcripts are summarised, of the parsed ones in the project.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    /// Files that could not be summarised, with why, by path.
    pub failed: Vec<(String, String)>,
}

/// Progress for one project, or for every project.
pub fn progress(status: &[OutputStatus], project: Option<&str>) -> Progress {
    let mut p = Progress::default();
    for s in status
        .iter()
        .filter(|s| project.is_none_or(|p| s.project == p))
    {
        p.total += 1;
        if s.current {
            p.done += 1;
            if let Some(e) = &s.error {
                p.failed.push((s.path.clone(), e.clone()));
            }
        }
    }
    p.failed.sort();
    p
}

/// Runs whose transcript is summarised, of all `runs`.
pub fn covered(status: &[OutputStatus], runs: &[&RunRow]) -> (usize, usize) {
    let current: HashSet<&str> = (status.iter())
        .filter(|s| s.current)
        .map(|s| s.path.as_str())
        .collect();
    let done = runs
        .iter()
        .filter(|r| current.contains(r.file.as_str()))
        .count();
    (done, runs.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::StoredOutput;
    use crate::references::KeyKinds;
    use crate::tool_output::{FieldCount, OutputOutcome, OutputSummary};

    const DAY: Ts = 86_400_000;
    /// Monday 2026-11-02, 00:00 UTC.
    const NOV_2: Ts = 20_759 * DAY;

    struct O {
        tool: &'static str,
        path: &'static str,
        ts: Ts,
        chars: u64,
        new: u32,
        referenced: u32,
        outcome: OutputOutcome,
        fields: Vec<(&'static str, u8, u32, u32)>,
    }

    impl Default for O {
        fn default() -> Self {
            O {
                tool: "Read",
                path: "a",
                ts: NOV_2,
                chars: 100,
                new: 10,
                referenced: 1,
                outcome: OutputOutcome::Referenced { last: 2 },
                fields: Vec::new(),
            }
        }
    }

    fn out(o: O) -> StoredOutput {
        StoredOutput {
            path: o.path.into(),
            project: "p".into(),
            session_id: "s".into(),
            agent_id: None,
            agent_type: "code-reviewer".into(),
            summary: OutputSummary {
                tool: o.tool.into(),
                tool_use_id: format!("{}-{}-{}", o.tool, o.ts, o.chars),
                step: 1,
                ts: o.ts,
                line: 7,
                chars: o.chars,
                new_values: o.new,
                referenced: o.referenced,
                outcome: o.outcome,
                fields: (o.fields.into_iter())
                    .map(|(f, k, n, r)| FieldCount {
                        field: f.into(),
                        new_values: n,
                        referenced: r,
                        keys: KeyKinds(k),
                    })
                    .collect(),
            },
        }
    }

    fn all(outputs: &[StoredOutput]) -> Rollup {
        rollup(outputs, |_| true)
    }

    #[test]
    fn share_is_pooled() {
        let outs = [
            out(O {
                new: 100,
                referenced: 1,
                ..O::default()
            }),
            out(O {
                new: 10,
                referenced: 9,
                ..O::default()
            }),
        ];
        let r = all(&outs);
        assert_eq!(r.all.share(), Share::Known(10.0 / 110.0));
        assert_eq!(r.tools[0].share(), Share::Known(10.0 / 110.0));
        assert_eq!((r.all.new_values, r.all.referenced), (110, 10));
    }

    #[test]
    fn share_states() {
        let unknown = O {
            new: 0,
            referenced: 0,
            outcome: OutputOutcome::NotKnown,
            ..O::default()
        };
        let r = all(&[out(unknown)]);
        assert_eq!(r.all.share(), Share::NotKnown);
        let nothing = O {
            new: 0,
            referenced: 0,
            outcome: OutputOutcome::NothingNew,
            ..O::default()
        };
        let r = all(&[out(nothing)]);
        assert_eq!(r.all.share(), Share::NothingNew);
    }

    #[test]
    fn outcomes_stay_apart() {
        let outs = [
            out(O::default()),
            out(O {
                referenced: 0,
                outcome: OutputOutcome::NoReference,
                ..O::default()
            }),
            out(O {
                new: 0,
                referenced: 0,
                outcome: OutputOutcome::NothingNew,
                ..O::default()
            }),
            out(O {
                new: 0,
                referenced: 0,
                outcome: OutputOutcome::NotKnown,
                ..O::default()
            }),
        ];
        let r = all(&outs);
        let o = r.all.outcomes;
        assert_eq!(
            (o.referenced, o.no_reference, o.nothing_new, o.not_known),
            (1, 1, 1, 1)
        );
        assert_eq!(r.all.outputs.len(), 4);
    }

    #[test]
    fn tools_by_outputs_then_name() {
        let mut outs = Vec::new();
        for tool in ["Read", "Read", "Read", "Grep", "Grep", "Grep", "Bash"] {
            outs.push(out(O {
                tool,
                ..O::default()
            }));
        }
        let r = all(&outs);
        let names: Vec<_> = r.tools.iter().map(|t| t.tool.as_deref().unwrap()).collect();
        assert_eq!(names, ["Grep", "Read", "Bash"]);
        assert_eq!(r.all.tool, None);
        assert_eq!(r.all.outputs.len(), 7);
    }

    #[test]
    fn median_and_largest() {
        let outs: Vec<_> = [10, 20, 30, 1000]
            .map(|chars| {
                out(O {
                    chars,
                    ..O::default()
                })
            })
            .into();
        let r = all(&outs);
        let want = crate::history::percentile(&[10.0, 20.0, 30.0, 1000.0], 50.0).round() as u64;
        assert_eq!(r.all.median_chars, want);
        assert_eq!((r.all.largest_chars, r.all.chars), (1000, 1060));
    }

    #[test]
    fn weeks_keep_gaps() {
        let outs = [
            out(O {
                ts: NOV_2 + DAY,
                ..O::default()
            }),
            out(O {
                ts: NOV_2 + 14 * DAY,
                new: 4,
                referenced: 2,
                ..O::default()
            }),
        ];
        let w = &all(&outs).all.weeks;
        let starts: Vec<_> = w.iter().map(|w| w.start).collect();
        assert_eq!(starts, [NOV_2, NOV_2 + 7 * DAY, NOV_2 + 14 * DAY]);
        assert_eq!(
            w.iter().map(|w| w.outputs.len()).collect::<Vec<_>>(),
            [1, 0, 1]
        );
        assert_eq!(w[1].share(), None);
        assert_eq!(w[2].share(), Some(0.5));
    }

    #[test]
    fn fields_add_up_across_outputs() {
        let p = KeyKinds::PATHS;
        let outs = [
            out(O {
                fields: vec![("files.*", p, 3, 1), ("id", 0, 9, 0)],
                ..O::default()
            }),
            out(O {
                fields: vec![("files.*", p, 2, 0)],
                ..O::default()
            }),
            out(O::default()),
        ];
        let r = all(&outs);
        assert_eq!(r.all.json_outputs.len(), 2);
        let f = &r.all.fields;
        assert_eq!(
            f.iter().map(|f| f.field.as_str()).collect::<Vec<_>>(),
            ["id", "files.*"]
        );
        let files = &f[1];
        assert_eq!(
            (files.outputs.len(), files.new_values, files.referenced),
            (2, 5, 1)
        );
        assert!(files.keys.has(KeyKinds::PATHS));
        assert_eq!(files.share(), Some(0.2));
        assert_eq!(f[0].share(), Some(0.0));
    }

    #[test]
    fn include_narrows_everything() {
        let outs = [
            out(O {
                path: "a",
                ..O::default()
            }),
            out(O {
                path: "b",
                tool: "Grep",
                ..O::default()
            }),
        ];
        let r = rollup(&outs, |o| o.path == "a");
        assert_eq!(r.all.outputs, [0]);
        assert_eq!(r.tools.len(), 1);
        assert_eq!(r.all.chars, 100);
    }

    #[test]
    fn text_tool_outputs_newest_first_and_all_tools_largest_first() {
        let outs = [
            out(O {
                ts: NOV_2,
                chars: 50,
                ..O::default()
            }),
            out(O {
                ts: NOV_2 + DAY,
                chars: 10,
                ..O::default()
            }),
            out(O {
                tool: "Grep",
                ts: NOV_2 + 2 * DAY,
                chars: 30,
                ..O::default()
            }),
        ];
        let r = all(&outs);
        let read = r
            .tools
            .iter()
            .find(|t| t.tool.as_deref() == Some("Read"))
            .unwrap();
        assert_eq!(read.outputs, [1, 0]);
        assert_eq!(r.all.outputs, [0, 2, 1]);
    }

    #[test]
    fn each_output_is_a_source() {
        let outs = [
            out(O::default()),
            out(O {
                path: "b",
                ..O::default()
            }),
        ];
        let r = all(&outs);
        let s = lines_of(&r.all.outputs, &output_lines(&outs));
        assert_eq!(s.len(), 2);
        assert!(s.iter().all(|s| s.at.line == 7));
        assert_eq!(&*s[0].at.file, "a");
    }

    #[test]
    fn every_count_keeps_its_outputs() {
        let p = KeyKinds::PATHS;
        let gone = |chars, ts, outcome| O {
            chars,
            ts,
            new: 0,
            referenced: 0,
            outcome,
            ..O::default()
        };
        let outs = [
            out(O {
                chars: 10,
                fields: vec![("files.*", p, 3, 1)],
                ..O::default()
            }),
            out(gone(20, NOV_2 + 7 * DAY, OutputOutcome::NothingNew)),
            out(O {
                chars: 30,
                new: 5,
                referenced: 0,
                outcome: OutputOutcome::NoReference,
                ..O::default()
            }),
            out(gone(40, NOV_2, OutputOutcome::NotKnown)),
        ];
        let r = all(&outs).all;
        assert_eq!(r.outputs, [3, 2, 1, 0]);
        assert_eq!(r.by_outcome, [vec![0], vec![2], vec![1], vec![3]]);
        assert_eq!(r.json_outputs, [0]);
        // Only an output with new values and no field is known to be text.
        assert_eq!(r.text_outputs, 1);
        // The nearest-rank median is one output's size.
        assert_eq!((r.median_chars, r.median_output), (20, Some(1)));
        let weeks: Vec<_> = r.weeks.iter().map(|w| w.outputs.clone()).collect();
        assert_eq!(weeks, [vec![3, 2, 0], vec![1]]);
        assert_eq!(r.fields[0].outputs, [0]);
    }

    #[test]
    fn lines_share_one_name_per_file() {
        let outs = [
            out(O::default()),
            out(O {
                chars: 5,
                ..O::default()
            }),
            out(O {
                path: "b",
                ..O::default()
            }),
        ];
        let lines = output_lines(&outs);
        assert_eq!(lines.len(), 3);
        assert!(std::sync::Arc::ptr_eq(&lines[0].at.file, &lines[1].at.file));
        assert_eq!(&*lines[2].at.file, "b");
        let s = lines_of(&[2, 0], &lines);
        assert_eq!(
            s.iter()
                .map(|s| (&*s.at.file, s.at.line))
                .collect::<Vec<_>>(),
            [("b", 7), ("a", 7)]
        );
    }

    fn status(path: &str, project: &str, current: bool, error: Option<&str>) -> OutputStatus {
        OutputStatus {
            path: path.into(),
            project: project.into(),
            current,
            error: error.map(Into::into),
        }
    }

    #[test]
    fn progress_follows_the_project() {
        let s = [
            status("p/1", "p", true, None),
            status("p/2", "p", true, Some("gone")),
            status("p/3", "p", false, None),
            status("q/1", "q", false, None),
        ];
        let got = progress(&s, Some("p"));
        assert_eq!((got.done, got.total), (2, 3));
        assert_eq!(got.failed, [("p/2".to_string(), "gone".to_string())]);
        assert_eq!(progress(&s, None).total, 4);
        assert!(progress(&s, None).done < progress(&s, None).total);
    }

    #[test]
    fn covered_counts_runs_by_file() {
        let mut a = crate::history::tests::synthetic(0, 1, 1);
        a.file = "one".into();
        let mut b = a.clone();
        b.file = "two".into();
        let s = [
            status("one", "p", true, None),
            status("two", "p", false, None),
        ];
        assert_eq!(covered(&s, &[&a, &b]), (1, 2));
    }
}
