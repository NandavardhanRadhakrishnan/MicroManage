//! Before / after, scoped to one project, editable group and file.
use crate::{
    format, nav,
    pane::{Side, Split},
    scope::Picker,
    store::{Changed, Store},
    theme::{panel, space, tokens},
    widgets::{ButtonKind, button, heading, segmented},
};
use gpui::{
    AnyElement, App, Axis, Context, Div, Entity, Task, Window, div, prelude::*, px, relative,
};
use gpui_component::scroll::ScrollableElement;
use micromanage_core::{
    history::{RunRow, stats},
    version::{DefVersion, definition_diff},
};
use rust_i18n::t;
use std::collections::BTreeSet;

const WALL: Split = Split {
    key: "compare.wall",
    axis: Axis::Vertical,
    sized: Side::First,
    default: 184.,
    min: 110.,
    min_other: 210.,
    gapped: true,
};
const METRICS: Split = Split {
    key: "compare.metrics",
    axis: Axis::Horizontal,
    sized: Side::Last,
    default: 580.,
    min: 340.,
    min_other: 240.,
    gapped: true,
};
const CLAUDE: &str = "CLAUDE.md";

fn definition(r: &RunRow) -> String {
    if r.orchestrator || matches!(r.version, DefVersion::BuiltIn) {
        CLAUDE.into()
    } else {
        format!(".claude/agents/{}.md", r.agent_type)
    }
}
fn version<'a>(r: &'a RunRow, file: &str) -> Option<&'a DefVersion> {
    if file == CLAUDE {
        Some(&r.claude_md)
    } else if definition(r) == file {
        Some(&r.version)
    } else {
        None
    }
}
fn choices(names: BTreeSet<String>) -> Vec<(String, String)> {
    names.into_iter().map(|s| (s.clone(), s)).collect()
}
fn pair(commits: &[(i64, String)], focus: Option<&str>) -> [Option<String>; 2] {
    let end = commits
        .iter()
        .position(|(_, h)| Some(h.as_str()) == focus)
        .unwrap_or(commits.len().saturating_sub(1))
        .max(1);
    [end - 1, end].map(|i| commits.get(i).map(|(_, h)| h.clone()))
}

pub struct Compare {
    store: Entity<Store>,
    project: Picker,
    group: Picker,
    file: Picker,
    before: Picker,
    after: Picker,
    diff: String,
    request: Option<Task<()>>,
    tab: usize,
    show_unknown: bool,
    sides: [Vec<usize>; 2],
    unknown: Vec<usize>,
}
impl Compare {
    pub fn new(store: Entity<Store>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe_in(&store, w, |v, _, _: &Changed, w, cx| v.refresh(None, w, cx))
            .detach();
        let mut v = Self {
            store,
            project: Picker::new(w, cx, Self::change::<0>),
            group: Picker::new(w, cx, Self::change::<1>),
            file: Picker::new(w, cx, Self::change::<2>),
            before: Picker::new(w, cx, Self::change::<3>),
            after: Picker::new(w, cx, Self::change::<4>),
            diff: String::new(),
            request: None,
            tab: 0,
            show_unknown: false,
            sides: Default::default(),
            unknown: vec![],
        };
        v.refresh(None, w, cx);
        v
    }
    fn picker(&mut self, i: usize) -> &mut Picker {
        [
            &mut self.project,
            &mut self.group,
            &mut self.file,
            &mut self.before,
            &mut self.after,
        ][i]
    }
    fn change<const I: usize>(
        &mut self,
        key: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if key.is_none() || self.picker(I).key == key {
            return;
        }
        if I >= 3 && self.picker(7 - I).key == key {
            self.picker(7 - I).key = self.picker(I).key.clone();
        }
        self.picker(I).key = key;
        if I < 3 {
            for j in I + 1..5 {
                self.picker(j).key = None;
            }
        }
        self.refresh(None, w, cx);
    }
    pub fn focus_run(&mut self, id: &str, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let snap = self.store.read(cx).snapshot.clone();
        if let Some(r) = snap
            .history
            .iter()
            .find(|r| r.session_id == id && r.agent == i)
        {
            self.project.key = Some(r.project.clone());
            self.group.key = Some(r.group.clone());
            self.file.key = Some(definition(r));
            self.before.key = None;
            self.after.key = None;
            self.refresh(
                version(r, self.file.key.as_deref().unwrap()).and_then(DefVersion::hash),
                w,
                cx,
            );
        }
    }
    fn refresh(&mut self, focus: Option<&str>, w: &mut Window, cx: &mut Context<Self>) {
        let snap = self.store.read(cx).snapshot.clone();
        let rows = &snap.history;
        let projects: BTreeSet<_> = rows.iter().map(|r| r.project.clone()).collect();
        self.project.required(
            projects
                .into_iter()
                .map(|slug| {
                    let title = snap
                        .findings
                        .projects
                        .get(&slug)
                        .map_or_else(|| slug.clone(), |p| format!("{} ({slug})", p.name));
                    (slug, title)
                })
                .collect(),
            w,
            cx,
        );
        let local = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| Some(&r.project) == self.project.key.as_ref());
        self.group.required(
            choices(local.clone().map(|(_, r)| r.group.clone()).collect()),
            w,
            cx,
        );
        let group = local.filter(|(_, r)| Some(&r.group) == self.group.key.as_ref());
        let mut files = choices(
            group
                .clone()
                .map(|(_, r)| definition(r))
                .filter(|f| f != CLAUDE)
                .collect(),
        );
        files.push((CLAUDE.into(), CLAUDE.into()));
        self.file.required(files, w, cx);
        let file = self.file.key.clone().unwrap();
        let scoped = group.filter_map(|(i, r)| version(r, &file).map(|v| (i, v)));
        let commits: Vec<_> = scoped
            .clone()
            .filter_map(|(_, v)| match v {
                DefVersion::Commit { time, hash } => Some((*time, hash.clone())),
                _ => None,
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let valid = |p: &Picker| commits.iter().any(|(_, h)| Some(h) == p.key.as_ref());
        if !valid(&self.before) || !valid(&self.after) {
            [self.before.key, self.after.key] = pair(&commits, focus);
        }
        let options: Vec<_> = commits
            .iter()
            .map(|(time, h)| {
                (
                    h.clone(),
                    format!("{} · {}", &h[..7], format::day_utc(*time)),
                )
            })
            .collect();
        self.before.required(options.clone(), w, cx);
        self.after
            .required(if commits.len() > 1 { options } else { vec![] }, w, cx);
        self.sides = Default::default();
        self.unknown.clear();
        self.show_unknown = false;
        for (i, v) in scoped {
            match v.hash() {
                None => self.unknown.push(i),
                Some(h) if Some(h) == self.before.key.as_deref() => self.sides[0].push(i),
                Some(h) if Some(h) == self.after.key.as_deref() => self.sides[1].push(i),
                _ => {}
            }
        }
        self.request = None;
        self.diff = t!("compare.insufficient").to_string();
        if let (Some(a), Some(b)) = (self.before.key.clone(), self.after.key.clone())
            && a != b
        {
            let dir = self
                .sides
                .iter()
                .flatten()
                .find_map(|&i| rows[i].cwd.clone());
            self.diff = t!("compare.loading").to_string();
            self.request = Some(cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { definition_diff(&dir?, &file, &a, &b) })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    v.diff = match result {
                        None => t!("compare.unavailable").to_string(),
                        Some(s) if s.is_empty() => t!("compare.identical").to_string(),
                        Some(s) => s,
                    };
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }
    fn control<const I: usize>(
        &self,
        id: &'static str,
        label: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = [
            &self.project,
            &self.group,
            &self.file,
            &self.before,
            &self.after,
        ][I];
        if p.key.is_none() {
            return div().into_any_element();
        }
        let weak = cx.weak_entity();
        p.control(id, label, cx, move |by, w, cx| {
            let _ = weak.update(cx, |v, cx| {
                let next = v.picker(I).next(by);
                v.change::<I>(next, w, cx);
            });
        })
    }
}

#[derive(Clone, Copy)]
enum Unit {
    Count,
    Time,
    Cost,
}
fn display(value: Option<f64>, unit: Unit, signed: bool) -> String {
    let Some(v) = value else { return "—".into() };
    let n = v.abs();
    let text = match unit {
        Unit::Time => format::duration(n.round() as i64),
        Unit::Cost => format!("{n:.2}"),
        Unit::Count if n.fract() != 0. => format!("{}.5", format::count(n as u64)),
        Unit::Count => format::count(n as u64),
    };
    if v < 0. {
        format!("−{text}")
    } else if signed && v > 0. {
        format!("+{text}")
    } else {
        text
    }
}
fn metrics(sides: [&[&RunRow]; 2], tab: usize, cx: &App) -> Div {
    let t = tokens(cx);
    let mut table = div().min_w(px(490.));
    let mut add = |name: String, unit: Unit, value: &dyn Fn(&RunRow) -> Option<f64>| {
        let [a, b] = sides.map(|rs| {
            stats(&rs.iter().filter_map(|r| value(r)).collect::<Vec<_>>()).map(|s| s.median)
        });
        let delta = a.zip(b).map(|(x, y)| y - x);
        let max = a
            .unwrap_or_default()
            .max(b.unwrap_or_default())
            .max(f64::EPSILON);
        let mut bars = div().w(px(76.)).flex().flex_col().gap(px(3.));
        for (v, color) in [(a, t.frame), (b, t.readout)] {
            bars = bars.child(
                div()
                    .h(px(6.))
                    .w(relative((v.unwrap_or_default() / max) as f32))
                    .bg(color),
            );
        }
        let mut row = div()
            .flex()
            .items_center()
            .py(px(8.))
            .border_t_1()
            .border_color(t.rule)
            .child(div().flex_1().min_w(px(110.)).child(name))
            .child(bars);
        for (i, v) in [a, b, delta].into_iter().enumerate() {
            row = row.child(
                div()
                    .w(px(102.))
                    .text_right()
                    .text_color([t.ink, t.readout, t.ink_muted][i])
                    .child(display(v, unit, i == 2)),
            );
        }
        table.extend([row.into_any_element()]);
    };
    use Unit::*;
    match tab {
        0 => {
            add(t!("tokens.total").into_owned(), Count, &|r| {
                Some(r.tokens.total() as f64)
            });
            add(t!("tokens.input").into_owned(), Count, &|r| {
                Some(r.tokens.input as f64)
            });
            add(t!("tokens.cache_read").into_owned(), Count, &|r| {
                Some(r.tokens.cache_read as f64)
            });
            add(t!("tokens.cache_write").into_owned(), Count, &|r| {
                Some(r.tokens.cache_write as f64)
            });
            add(t!("tokens.output").into_owned(), Count, &|r| {
                Some(r.tokens.output as f64)
            });
            add(t!("tokens.thinking").into_owned(), Count, &|r| {
                if r.tokens.thinking_missing == 0 {
                    r.tokens.thinking.map(|n| n as f64)
                } else {
                    None
                }
            });
            add(t!("tokens.estimate").into_owned(), Cost, &|r| {
                (r.estimate.unpriced == 0).then_some(r.estimate.dollars)
            });
        }
        1 => {
            add(t!("time.wall").into_owned(), Time, &|r| {
                Some(r.wall_ms as f64)
            });
            add(t!("time.model").into_owned(), Time, &|r| {
                Some(r.split.model_ms as f64)
            });
            add(t!("time.tools").into_owned(), Time, &|r| {
                Some(r.split.tools_total() as f64)
            });
            add(t!("time.waiting").into_owned(), Time, &|r| {
                Some(r.split.waiting_total() as f64)
            });
            add(t!("time.other").into_owned(), Time, &|r| {
                Some(r.split.other_ms as f64)
            });
        }
        _ => {
            add(t!("compare.tab_tools").into_owned(), Count, &|r| {
                Some(r.tool_calls() as f64)
            });
            for name in sides
                .into_iter()
                .flatten()
                .flat_map(|r| r.tool_counts.keys())
                .collect::<BTreeSet<_>>()
            {
                add(name.clone(), Count, &|r| {
                    Some(*r.tool_counts.get(name).unwrap_or(&0) as f64)
                });
            }
        }
    }
    table
}
fn open(r: &RunRow) -> nav::Page {
    nav::Page::Run {
        session_id: r.session_id.clone(),
        title: format!("{} · {}", r.group, format::day_time(r.start)),
        agent: Some(r.agent),
    }
}
impl Render for Compare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let snap = self.store.read(cx).snapshot.clone();
        let rows = &snap.history;
        let sides = self
            .sides
            .each_ref()
            .map(|ix| ix.iter().map(|&i| &rows[i]).collect::<Vec<_>>());
        let hashes = [&self.before, &self.after]
            .map(|p| p.key.as_deref().map_or("—", |s| &s[..7]).to_owned());
        let controls = div()
            .flex()
            .flex_wrap()
            .gap(space::GAP)
            .items_center()
            .child(self.control::<0>("cmp-project", &t!("common.project"), cx))
            .child(self.control::<1>("cmp-group", &t!("common.agent"), cx))
            .child(self.control::<2>("cmp-file", &t!("compare.by_definition"), cx))
            .child(self.control::<3>("cmp-before", &t!("compare.before"), cx))
            .child(t!("compare.from_to").into_owned())
            .child(self.control::<4>("cmp-after", &t!("compare.after"), cx));
        let max = sides
            .iter()
            .flatten()
            .map(|r| r.wall_ms)
            .max()
            .unwrap_or(0)
            .max(1);
        let mut wall = panel(t)
            .id("cmp-wall")
            .overflow_y_scroll()
            .p(space::PANEL_PAD)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(heading(t!("compare.wall_of_runs"), t))
                    .child(t!("compare.matching").into_owned()),
            );
        for (i, rs) in sides.iter().enumerate() {
            let Some(s) = stats(&rs.iter().map(|r| r.wall_ms as f64).collect::<Vec<_>>()) else {
                continue;
            };
            let color = [t.ink, t.readout][i];
            let pos = |n: f64| relative((n / max as f64) as f32);
            let mut chart = div()
                .relative()
                .flex_1()
                .h(px(42.))
                .mr(px(10.))
                .border_l_1()
                .border_color(t.rule);
            for (j, r) in rs.iter().enumerate() {
                let page = open(r);
                chart = chart.child(
                    div()
                        .id((if i == 0 { "before-dot" } else { "after-dot" }, j))
                        .absolute()
                        .left(pos(r.wall_ms as f64))
                        .top(px((j % 4 * 10) as f32))
                        .size(px(7.))
                        .bg(color)
                        .cursor_pointer()
                        .hover(|d| d.bg(t.trace))
                        .on_click(move |_, _, cx| nav::go(page.clone(), cx)),
                );
            }
            chart = chart.child(
                div()
                    .absolute()
                    .left(pos(s.median))
                    .w(px(3.))
                    .h_full()
                    .bg(color),
            );
            wall = wall.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::GAP)
                    .mt(px(9.))
                    .text_color(color)
                    .child(
                        div()
                            .w(px(130.))
                            .child(hashes[i].clone())
                            .child(div().child(t!("compare.runs", count = s.n).into_owned())),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .child(t!("compare.median").into_owned())
                            .child(div().child(format::duration(s.median as i64))),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .child(t!("compare.p90").into_owned())
                            .child(div().child(format::duration(s.p90 as i64))),
                    )
                    .child(chart),
            );
        }
        if max > 1 {
            wall = wall.child(div().text_right().child(format::duration(max)));
        }
        let mut title = div()
            .flex()
            .gap(space::GAP)
            .child(heading(t!("compare.diff_title"), t));
        if self.diff.starts_with("diff --git") {
            let body = self.diff.lines().skip_while(|line| !line.starts_with("@@"));
            let added = body.clone().filter(|l| l.starts_with('+')).count();
            let removed = body.filter(|l| l.starts_with('-')).count();
            title = title
                .child(t!("compare.lines_added", count = added).into_owned())
                .child(t!("compare.lines_removed", count = removed).into_owned());
        }
        // Keep the full intrinsic width of long definition lines. The scroll
        // viewport must measure the content, not the clipped panel width.
        let mut lines = div()
            .flex_none()
            .min_w_full()
            .flex()
            .flex_col()
            .p(space::PANEL_PAD);
        for line in self.diff.lines() {
            let color = match line.chars().next() {
                Some('+') => t.soft_tool,
                Some('-') => t.soft_hl,
                _ => t.board,
            };
            lines = lines.child(
                crate::widgets::code(t)
                    .flex_none()
                    .bg(color)
                    .whitespace_nowrap()
                    .child(line.to_owned()),
            );
        }
        let diff = panel(t)
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                title
                    .flex_none()
                    .flex_wrap()
                    .p(space::PANEL_PAD)
                    .border_b_1()
                    .border_color(t.rule),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .child(lines)
                    .overflow_scrollbar()
                    .id(gpui::SharedString::from(format!(
                        "cmp-diff-{:?}-{:?}-{:?}",
                        self.file.key, self.before.key, self.after.key
                    ))),
            );
        let weak = cx.weak_entity();
        let mut right = panel(t)
            .id("cmp-table")
            .overflow_scroll()
            .p(space::PANEL_PAD);
        if !self.unknown.is_empty() {
            right = right.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mb(px(8.))
                    .bg(t.soft_wait)
                    .child(
                        div()
                            .flex_1()
                            .child(t!("compare.unknown", count = self.unknown.len()).into_owned()),
                    )
                    .child(button(
                        "cmp-unknown",
                        if self.show_unknown {
                            t!("compare.hide_runs")
                        } else {
                            t!("compare.show_runs")
                        },
                        ButtonKind::Outline,
                        true,
                        t,
                        cx.listener(|v, _, _, cx| {
                            v.show_unknown = !v.show_unknown;
                            cx.notify();
                        }),
                    )),
            );
            if self.show_unknown {
                for &i in &self.unknown {
                    let r = &rows[i];
                    let page = open(r);
                    right = right.child(
                        div()
                            .id(("unknown-run", i))
                            .cursor_pointer()
                            .hover(|d| d.underline())
                            .child(format!(
                                "{} · {} · {} · #{}",
                                format::day_time(r.start),
                                format::duration(r.wall_ms),
                                r.session_id,
                                r.agent
                            ))
                            .on_click(move |_, _, cx| nav::go(page.clone(), cx)),
                    );
                }
            }
        }
        if sides[1].is_empty() && self.unknown.is_empty() {
            right = right.child(t!("compare.insufficient").into_owned());
        }
        if !sides[1].is_empty() {
            right = right
                .child(segmented(
                    "cmp-metric",
                    vec![
                        t!("compare.tab_tokens").into_owned(),
                        t!("compare.tab_time").into_owned(),
                        t!("compare.tab_tools").into_owned(),
                    ],
                    self.tab,
                    t,
                    move |i, _, cx| {
                        let _ = weak.update(cx, |v, cx| {
                            v.tab = i;
                            cx.notify();
                        });
                    },
                ))
                .child(
                    div()
                        .flex()
                        .min_w(px(490.))
                        .my(px(10.))
                        .text_color(t.ink_muted)
                        .child(
                            div()
                                .flex_1()
                                .child(t!("compare.median_per_run").into_owned()),
                        )
                        .children(
                            hashes
                                .into_iter()
                                .chain([t!("compare.difference").into_owned()])
                                .map(|s| div().w(px(102.)).text_right().child(s)),
                        ),
                )
                .child(metrics([&sides[0], &sides[1]], self.tab, cx));
        }
        let bottom = METRICS.track(
            WALL.other(div())
                .flex()
                .child(METRICS.other(diff))
                .child(METRICS.gap())
                .child(METRICS.sized(right, cx)),
            px(0.),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space::GAP)
            .child(controls)
            .child(
                WALL.track(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(WALL.sized(wall, cx))
                        .child(WALL.gap())
                        .child(bottom),
                    px(0.),
                ),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_group_keeps_definitions_separate_and_shares_claude_md() {
        use micromanage_core::version::UnknownReason;
        let mut a = crate::agents::tests::row(&[]);
        a.agent_type = "reviewer".into();
        a.version = DefVersion::Unknown(UnknownReason::NotCommitted);
        a.claude_md = DefVersion::Commit {
            hash: "shared".into(),
            time: 1,
        };
        let mut b = a.clone();
        b.agent_type = "writer".into();
        let file = definition(&a);
        assert_eq!(version(&a, &file), Some(&a.version));
        assert_eq!(version(&b, &file), None);
        assert_eq!(version(&a, CLAUDE), Some(&a.claude_md));
        assert_eq!(version(&b, CLAUDE), Some(&a.claude_md));
        b.version = DefVersion::BuiltIn;
        assert_eq!(definition(&b), CLAUDE);
    }
    #[test]
    fn adjacent_pair_includes_requested_version() {
        let commits = [(1, "a".into()), (2, "b".into()), (3, "c".into())];
        let hashes = |focus| pair(&commits, focus).map(|h| h.unwrap());
        assert_eq!(hashes(None), ["b", "c"]);
        assert_eq!(hashes(Some("a")), ["a", "b"]);
        assert_eq!(hashes(Some("b")), ["a", "b"]);
        assert_eq!(pair(&commits[..1], None), [Some("a".into()), None]);
        assert_eq!(pair(&[], None), [None, None]);
    }
    #[test]
    fn missing_values_and_signed_medians() {
        assert_eq!(display(None, Unit::Cost, true), "—");
        assert_eq!(display(Some(-2.5), Unit::Count, true), "−2.5");
        assert_eq!(display(Some(2000.), Unit::Time, true), "+00:02");
    }
}
