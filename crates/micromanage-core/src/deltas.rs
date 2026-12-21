//! "Why was this one different?": which attribute values are more common in a
//! selection of runs than in the rest. Pure counting.
//!
//! Numeric attributes are bucketed by quartiles of every run in view (selection
//! plus rest), using nearest-rank percentiles, and the cut points are returned so
//! the UI can show them (D-7). Bucket 0 is `<= cut[0]`, bucket 1 is
//! `(cut[0], cut[1]]`, bucket 2 is `(cut[1], cut[2]]` and bucket 3 is `> cut[2]`.
//!
//! Ranking: the largest gap between the selected share and the rest's share
//! first, then attribute name, then value.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use crate::history::{AgentKey, RunRow, percentile};
use crate::version::DefVersion;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AttrValue {
    Text(String),
    Bucket { index: u8, low: f64, high: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub attribute: String,
    pub value: AttrValue,
    pub selected: u32,
    pub selected_total: u32,
    pub rest: u32,
    pub rest_total: u32,
}

impl Delta {
    pub fn selected_share(&self) -> f64 {
        share(self.selected, self.selected_total)
    }

    pub fn rest_share(&self) -> f64 {
        share(self.rest, self.rest_total)
    }
}

fn share(n: u32, total: u32) -> f64 {
    if total == 0 {
        0.0
    } else {
        f64::from(n) / f64::from(total)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quartiles {
    pub attribute: String,
    pub cuts: [f64; 3],
}

/// The 25th, 50th and 75th nearest-rank percentiles.
pub fn quartile_cuts(values: &[f64]) -> Option<[f64; 3]> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    Some([
        percentile(&v, 25.0),
        percentile(&v, 50.0),
        percentile(&v, 75.0),
    ])
}

/// Which bucket a value falls in, given the cuts.
pub fn bucket(value: f64, cuts: &[f64; 3]) -> u8 {
    cuts.iter().position(|&c| value <= c).unwrap_or(3) as u8
}

fn version_text(v: &DefVersion) -> String {
    match v {
        DefVersion::Commit { hash, .. } => hash.clone(),
        DefVersion::Unknown(_) => "unknown".to_string(),
        DefVersion::BuiltIn => "built-in".to_string(),
    }
}

/// Every attribute's value for each row, in row order.
struct Attrs {
    text: BTreeMap<String, Vec<String>>,
    numeric: BTreeMap<String, Vec<f64>>,
}

fn attrs(rows: &[&RunRow]) -> Attrs {
    let mut text: BTreeMap<String, Vec<String>> = BTreeMap::new();
    text.insert(
        "model".into(),
        rows.iter().map(|r| r.model.clone()).collect(),
    );
    text.insert(
        "definition_version".into(),
        rows.iter().map(|r| version_text(&r.version)).collect(),
    );
    // An orchestrator's definition is CLAUDE.md, so it is only added apart
    // for subagents.
    if rows
        .iter()
        .any(|r| matches!(r.key, AgentKey::Subagent { .. }))
    {
        text.insert(
            "claude_md".into(),
            rows.iter().map(|r| version_text(&r.claude_md)).collect(),
        );
    }
    text.insert(
        "project".into(),
        rows.iter().map(|r| r.project.clone()).collect(),
    );
    let mut numeric: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    numeric.insert(
        "brief_chars".into(),
        rows.iter().map(|r| r.brief_chars as f64).collect(),
    );
    let tools: BTreeSet<&String> = rows.iter().flat_map(|r| r.tool_counts.keys()).collect();
    for t in tools {
        let v = rows
            .iter()
            .map(|r| f64::from(r.tool_counts.get(t).copied().unwrap_or(0)))
            .collect();
        numeric.insert(format!("tool_calls.{t}"), v);
    }
    Attrs { text, numeric }
}

/// The rows, by index into `rows`, that have `value` for `attribute`: the
/// runs behind a delta's counts. Buckets use the same cuts as
/// [`event_deltas`] over the same rows.
pub fn runs_with(rows: &[&RunRow], attribute: &str, value: &AttrValue) -> Vec<usize> {
    let a = attrs(rows);
    match value {
        AttrValue::Text(t) => a.text.get(attribute).map_or_else(Vec::new, |vals| {
            vals.iter()
                .enumerate()
                .filter(|(_, v)| *v == t)
                .map(|(i, _)| i)
                .collect()
        }),
        AttrValue::Bucket { index, .. } => {
            let Some(vals) = a.numeric.get(attribute) else {
                return Vec::new();
            };
            let Some(cuts) = quartile_cuts(vals) else {
                return Vec::new();
            };
            vals.iter()
                .enumerate()
                .filter(|(_, v)| bucket(**v, &cuts) == *index)
                .map(|(i, _)| i)
                .collect()
        }
    }
}

/// Deltas for the selected rows (by session id and agent index) against the rest
/// of `rows`, ranked, and the quartile cuts used.
pub fn event_deltas(
    rows: &[&RunRow],
    selected: &HashSet<(String, usize)>,
) -> (Vec<Delta>, Vec<Quartiles>) {
    let is_sel = |r: &RunRow| selected.contains(&(r.session_id.clone(), r.agent));
    let selected_total = rows.iter().filter(|r| is_sel(r)).count() as u32;
    let rest_total = rows.len() as u32 - selected_total;
    let Attrs { text, numeric } = attrs(rows);

    let mut quartiles = Vec::new();
    // (attribute, value) -> (selected, rest)
    let mut counts: Vec<(String, AttrValue, u32, u32)> = Vec::new();
    for (attr, values) in &text {
        let mut by_value: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
        for (r, v) in rows.iter().zip(values) {
            let c = by_value.entry(v).or_default();
            if is_sel(r) { c.0 += 1 } else { c.1 += 1 }
        }
        for (v, (s, o)) in by_value {
            counts.push((attr.clone(), AttrValue::Text(v.to_string()), s, o));
        }
    }
    for (attr, values) in &numeric {
        let Some(cuts) = quartile_cuts(values) else {
            continue;
        };
        quartiles.push(Quartiles {
            attribute: attr.clone(),
            cuts,
        });
        let min = values.iter().copied().fold(f64::INFINITY, f64::min);
        let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mut by_bucket: BTreeMap<u8, (u32, u32)> = BTreeMap::new();
        for (r, &v) in rows.iter().zip(values) {
            let c = by_bucket.entry(bucket(v, &cuts)).or_default();
            if is_sel(r) { c.0 += 1 } else { c.1 += 1 }
        }
        for (index, (s, o)) in by_bucket {
            let i = usize::from(index);
            let low = if i == 0 { min } else { cuts[i - 1] };
            let high = if i == 3 { max } else { cuts[i] };
            counts.push((attr.clone(), AttrValue::Bucket { index, low, high }, s, o));
        }
    }

    if selected_total == 0 {
        return (Vec::new(), quartiles);
    }
    let mut deltas: Vec<Delta> = counts
        .into_iter()
        .map(|(attribute, value, s, o)| Delta {
            attribute,
            value,
            selected: s,
            selected_total,
            rest: o,
            rest_total,
        })
        .collect();
    let gap = |d: &Delta| d.selected_share() - d.rest_share();
    let value_key = |v: &AttrValue| match v {
        AttrValue::Text(t) => (0, t.clone()),
        AttrValue::Bucket { index, .. } => (1, format!("{index}")),
    };
    deltas.sort_by(|a, b| {
        gap(b)
            .total_cmp(&gap(a))
            .then_with(|| a.attribute.cmp(&b.attribute))
            .then_with(|| value_key(&a.value).cmp(&value_key(&b.value)))
    });
    (deltas, quartiles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attribution::{TimeSplit, Tokens};

    fn row(id: &str, model: &str, brief: usize, reads: u32) -> RunRow {
        let mut tool_counts = BTreeMap::new();
        if reads > 0 {
            tool_counts.insert("Read".to_string(), reads);
        }
        RunRow {
            session_id: id.into(),
            agent: 1,
            key: AgentKey::Subagent {
                agent_type: "code-reviewer".into(),
            },
            start: 0,
            wall_ms: 0,
            split: TimeSplit::default(),
            tokens: Tokens::default(),
            tool_counts,
            model: model.into(),
            brief_chars: brief,
            project: "-work-alpha".into(),
            version: DefVersion::Commit {
                hash: "abc".into(),
                time: 0,
            },
            claude_md: DefVersion::BuiltIn,
            estimate: crate::prices::Estimate::default(),
            split_sources: vec![],
            token_sources: vec![],
        }
    }

    fn eight() -> Vec<RunRow> {
        (1..=8)
            .map(|i| {
                row(
                    &format!("s{i}"),
                    if i >= 7 { "opus" } else { "sonnet" },
                    i * 1000,
                    i as u32,
                )
            })
            .collect()
    }

    fn sel(ids: &[&str]) -> HashSet<(String, usize)> {
        ids.iter().map(|s| (s.to_string(), 1)).collect()
    }

    #[test]
    fn quartile_cuts_known_values() {
        let v: Vec<f64> = (1..=8).map(f64::from).collect();
        assert_eq!(quartile_cuts(&v), Some([2.0, 4.0, 6.0]));
        assert_eq!(quartile_cuts(&[]), None);
    }

    #[test]
    fn bucket_edges_inclusive_upper() {
        let cuts = [2.0, 4.0, 6.0];
        assert_eq!(bucket(2.0, &cuts), 0);
        assert_eq!(bucket(2.5, &cuts), 1);
        assert_eq!(bucket(4.0, &cuts), 1);
        assert_eq!(bucket(6.0, &cuts), 2);
        assert_eq!(bucket(6.1, &cuts), 3);
    }

    #[test]
    fn over_represented_model_ranks_first() {
        let rows = eight();
        let refs: Vec<&RunRow> = rows.iter().collect();
        let (deltas, quartiles) = event_deltas(&refs, &sel(&["s7", "s8"]));
        let top = &deltas[0];
        assert_eq!(top.attribute, "brief_chars");
        assert_eq!(
            top.value,
            AttrValue::Bucket {
                index: 3,
                low: 6000.0,
                high: 8000.0
            }
        );
        assert_eq!(
            (top.selected, top.selected_total, top.rest, top.rest_total),
            (2, 2, 0, 6)
        );
        let model = deltas
            .iter()
            .find(|d| d.attribute == "model" && d.value == AttrValue::Text("opus".into()))
            .unwrap();
        assert_eq!((model.selected, model.rest), (2, 0));
        let names: Vec<_> = quartiles.iter().map(|q| q.attribute.as_str()).collect();
        assert_eq!(names, ["brief_chars", "tool_calls.Read"]);
        assert_eq!(quartiles[0].cuts, [2000.0, 4000.0, 6000.0]);
    }

    #[test]
    fn version_and_project_are_attributes() {
        let rows = eight();
        let refs: Vec<&RunRow> = rows.iter().collect();
        let (deltas, _) = event_deltas(&refs, &sel(&["s1"]));
        let attrs: BTreeSet<_> = deltas.iter().map(|d| d.attribute.as_str()).collect();
        assert_eq!(
            attrs.into_iter().collect::<Vec<_>>(),
            [
                "brief_chars",
                "claude_md",
                "definition_version",
                "model",
                "project",
                "tool_calls.Read"
            ]
        );
        let v = deltas
            .iter()
            .find(|d| d.attribute == "definition_version")
            .unwrap();
        assert_eq!(v.value, AttrValue::Text("abc".into()));
    }

    #[test]
    fn empty_selection_gives_no_deltas() {
        let rows = eight();
        let refs: Vec<&RunRow> = rows.iter().collect();
        let (deltas, quartiles) = event_deltas(&refs, &HashSet::new());
        assert!(deltas.is_empty());
        assert_eq!(quartiles.len(), 2, "cut points are still shown");
    }

    #[test]
    fn runs_with_a_value_or_bucket() {
        let rows = eight();
        let refs: Vec<&RunRow> = rows.iter().collect();
        let (deltas, _) = event_deltas(&refs, &sel(&["s7", "s8"]));
        for d in &deltas {
            let behind = runs_with(&refs, &d.attribute, &d.value);
            let selected = behind
                .iter()
                .filter(|&&i| ["s7", "s8"].contains(&refs[i].session_id.as_str()))
                .count() as u32;
            assert_eq!(selected, d.selected, "{d:?}");
            assert_eq!(behind.len() as u32 - selected, d.rest, "{d:?}");
        }
        let opus = runs_with(&refs, "model", &AttrValue::Text("opus".into()));
        assert_eq!(opus, [6, 7]);
        assert!(runs_with(&refs, "nothing", &AttrValue::Text("x".into())).is_empty());
    }

    #[test]
    fn orchestrators_have_no_separate_claude_md() {
        let mut rows = eight();
        for r in &mut rows {
            r.key = AgentKey::Orchestrator {
                project: "-work-alpha".into(),
            };
        }
        let refs: Vec<&RunRow> = rows.iter().collect();
        let (deltas, _) = event_deltas(&refs, &sel(&["s1"]));
        assert!(deltas.iter().all(|d| d.attribute != "claude_md"));
    }

    #[test]
    fn ranking_is_deterministic() {
        let rows = eight();
        let forward: Vec<&RunRow> = rows.iter().collect();
        let mut shuffled = forward.clone();
        shuffled.reverse();
        shuffled.swap(1, 5);
        let s = sel(&["s2", "s7", "s8"]);
        assert_eq!(event_deltas(&forward, &s), event_deltas(&shuffled, &s));
    }
}
