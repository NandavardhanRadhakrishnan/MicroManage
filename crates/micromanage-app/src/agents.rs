//! Agent history (screens 03 and 03b): every run of one group side by
//! side, a heatmap and a trend of them over time, and, for the runs the user
//! selects, the attribute values more common in the selection than in the
//! rest (Event Deltas).
//!
//! Every number comes from core: `history` gives the rows, the heatmap cells,
//! the weekly trend and the commits; `deltas` gives the counts, the quartile
//! cut points and the runs behind each count. This file chooses what is in
//! view and places it. It scores nothing.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    Render, Stateful, StatefulInteractiveElement, Styled, Subscription, Window, canvas, div, point,
    px, relative,
};
use gpui_component::table::{Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState};
use micromanage_core::deltas::{AttrValue, Delta, Quartiles, event_deltas, runs_with};
use micromanage_core::history::{
    self, Metric, RunRow, heatmap, row_edges, version_marks, weekly_trend,
};
use micromanage_core::source::Source;
use micromanage_core::version::DefVersion;
use rust_i18n::t;

use crate::format;
use crate::history_chart::{
    self as chart, CLICK_PX, DOT_HIT_PX, HeatGeom, HeatPaint, TrendGeom, TrendPaint,
};
use crate::nav::{self, MARK_TIME, MARK_TOKENS, Page, SourceRequest};
use crate::pane::{AGENTS_PANEL, AGENTS_RUNS};
use crate::scope::{Picker, Scoped};
use crate::store::{Changed, Snapshot, Store};
use crate::theme::{Text, TextStyle, Tokens, panel, space, tokens};
use crate::tool_outputs::{ToolOutputsView, ToolScope};
use crate::widgets::{
    ButtonKind, ROW_GROUP, button, heading, number, segmented, split_bar, unknown_tag,
};

/// A run: its session and the index of its agent there.
type RunId = (String, usize);

fn run_id(r: &RunRow) -> RunId {
    (r.session_id.clone(), r.agent)
}

/// Attributes shown before "Show more" (interactions.md).
const FIRST_DELTAS: usize = 4;
/// Date labels on the charts stay this far apart.
const DATE_GAP: f32 = 64.0;
const DATE_HOUR_GAP: f32 = 96.0;
const DAY: i64 = 86_400_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chart {
    Heatmap,
    Trend,
    /// The Tool outputs view, in place of the charts and the runs.
    Tools,
}

/// What a session is called on screen: its first prompt and project.
#[derive(Debug, Clone, Default)]
struct Names {
    title: String,
    project: String,
}

/// A press on a chart, in chart coordinates.
#[derive(Debug, Clone, Copy)]
struct ChartDrag {
    from: Point<f32>,
    to: Point<f32>,
    /// Shift was held: the runs are added to the selection.
    add: bool,
}

impl ChartDrag {
    fn is_click(&self) -> bool {
        (self.to.x - self.from.x).abs() < CLICK_PX && (self.to.y - self.from.y).abs() < CLICK_PX
    }
}

/// The charts as laid out in the last frame, for hit testing.
#[derive(Debug, Clone)]
struct Layout {
    heat: HeatGeom,
    trend: TrendGeom,
}

/// The heatmap a set of selection outlines was drawn on. They are shown only
/// on the same grid.
type GridKey = (Metric, i64, i64, usize, usize);

fn grid_key(g: &HeatGeom) -> GridKey {
    (
        g.map.metric,
        g.map.start,
        g.map.bucket_ms,
        g.map.cols,
        g.map.rows(),
    )
}

// ---- the runs table ---------------------------------------------------------

const COLS: [(&str, f32, bool); 9] = [
    ("common.started", 130., false),
    ("common.project", 120., false),
    ("common.model", 130., false),
    ("agents.definition", 150., false),
    ("time.wall", 90., true),
    ("runs.where_time_went", 180., false),
    ("tokens.total", 110., true),
    ("tokens.estimate", 70., true),
    ("agents.tool_mix", 380., false),
];
const WALL_COL: usize = 4;

pub struct AgentRows {
    base: Vec<RunRow>,
    rows: Vec<RunRow>,
    sort: Option<(usize, ColumnSort)>,
    selected: HashSet<RunId>,
    names: Arc<HashMap<String, Names>>,
    /// What the agent is called, for the source view's subject.
    label: String,
    /// The longest wall time shown, so every bar uses one scale.
    scale_ms: i64,
    /// The selected row, by run, so a sort keeps it.
    focused: Option<RunId>,
}

fn short_model(m: &str) -> &str {
    m.strip_prefix("claude-").unwrap_or(m)
}

fn short_hash(h: &str) -> &str {
    h.get(..7).unwrap_or(h)
}

fn version_cell(v: &DefVersion) -> String {
    match v {
        DefVersion::Commit { hash, .. } => short_hash(hash).to_string(),
        DefVersion::Unknown(_) => t!("common.unknown_version").to_string(),
        DefVersion::BuiltIn => t!("agents.built_in").to_string(),
    }
}

/// `Read 22  Grep 2`: most calls first, then by name.
fn tool_mix(r: &RunRow) -> String {
    let mut tools: Vec<(&String, &u32)> = r.tool_counts.iter().collect();
    tools.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    tools
        .iter()
        .map(|(name, n)| format!("{name} {n}"))
        .collect::<Vec<_>>()
        .join("  ")
}

impl AgentRows {
    fn set_rows(&mut self, rows: Vec<RunRow>) {
        self.scale_ms = rows.iter().map(|r| r.wall_ms).max().unwrap_or(1).max(1);
        self.base = rows;
        self.apply_sort();
    }

    fn project(&self, r: &RunRow) -> String {
        self.names
            .get(&r.session_id)
            .map_or_else(|| r.project.clone(), |n| n.project.clone())
    }

    fn apply_sort(&mut self) {
        let mut rows = self.base.clone();
        if let Some((col, dir)) = self.sort {
            let dollars = |r: &RunRow| (r.estimate.unpriced == 0).then_some(r.estimate.dollars);
            rows.sort_by(|a, b| {
                let o = match col {
                    0 => a.start.cmp(&b.start),
                    1 => self.project(a).cmp(&self.project(b)),
                    2 => a.model.cmp(&b.model),
                    3 => version_cell(&a.version).cmp(&version_cell(&b.version)),
                    4 | 5 => a.wall_ms.cmp(&b.wall_ms),
                    6 => a.tokens.total().cmp(&b.tokens.total()),
                    7 => dollars(a)
                        .partial_cmp(&dollars(b))
                        .unwrap_or(std::cmp::Ordering::Equal),
                    _ => a.tool_calls().cmp(&b.tool_calls()),
                };
                // Ties keep start order, so the table is the same every time.
                let o = o.then_with(|| a.start.cmp(&b.start));
                if dir == ColumnSort::Descending {
                    o.reverse()
                } else {
                    o
                }
            });
        }
        self.rows = rows;
    }

    fn index_of(&self, id: &RunId) -> Option<usize> {
        self.rows.iter().position(|r| run_id(r) == *id)
    }
}

impl TableDelegate for AgentRows {
    fn columns_count(&self, _: &App) -> usize {
        COLS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let (key, w, right) = COLS[col_ix];
        let c = Column::new(col_ix.to_string(), t!(key).to_string()).width(px(w));
        // The longest runs first, as the design shows.
        let c = if col_ix == WALL_COL {
            c.descending()
        } else {
            c.sortable()
        };
        if right { c.text_right() } else { c }
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        self.sort = (sort != ColumnSort::Default).then_some((col_ix, sort));
        self.apply_sort();
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<gpui::Div> {
        let t = tokens(cx);
        let row = div().id(("agents-row", row_ix)).group(ROW_GROUP);
        let sel = self
            .rows
            .get(row_ix)
            .is_some_and(|r| self.selected.contains(&run_id(r)));
        if sel {
            row.border_l_3().border_color(t.fill_hl).bg(t.soft_hl)
        } else {
            row.border_l_3().border_color(gpui::transparent_black())
        }
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let t = tokens(cx);
        let Some(r) = self.rows.get(row_ix) else {
            return div().into_any_element();
        };
        let subject = format!("{}, {}", self.label, format::day_time(r.start));
        let right = |e: AnyElement| div().w_full().flex().justify_end().child(e);
        let req = |what: &str, value: String, sources: &[Source], marks| SourceRequest {
            occurrences: Default::default(),
            what: t!(what).to_string(),
            subject: subject.clone(),
            value,
            sources: sources.into(),
            marks,
        };
        match col_ix {
            0 => div().child(format::day_time(r.start)).into_any_element(),
            1 => div()
                .truncate()
                .text_color(t.ink_muted)
                .child(self.project(r))
                .into_any_element(),
            2 => div()
                .truncate()
                .child(short_model(&r.model).to_string())
                .into_any_element(),
            3 => match &r.version {
                DefVersion::Unknown(_) => div()
                    .flex()
                    .child(unknown_tag(t!("common.unknown_version").to_string(), t))
                    .into_any_element(),
                v => {
                    let (id, i) = run_id(r);
                    div()
                        .id(("compare-run", row_ix))
                        .cursor_pointer()
                        .underline()
                        .child(version_cell(v))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            nav::compare(id.clone(), i, cx);
                        })
                        .into_any_element()
                }
            },
            4 => {
                let v = format::duration(r.wall_ms);
                right(number(
                    ("agents-wall", row_ix),
                    v.clone(),
                    Some(req("time.wall", v, &r.split_sources, MARK_TIME)),
                    false,
                    t,
                ))
                .into_any_element()
            }
            5 => {
                let open = req(
                    "runs.where_time_went",
                    format::duration(r.wall_ms),
                    &r.split_sources,
                    MARK_TIME,
                );
                div()
                    .id(("agents-bar", row_ix))
                    .w_full()
                    .cursor_pointer()
                    .child(split_bar(&r.split, self.scale_ms, 12., t))
                    .on_click(move |_, _, cx| nav::open_source(open.clone(), cx))
                    .into_any_element()
            }
            6 => {
                let v = format::count(r.tokens.total());
                right(number(
                    ("agents-tokens", row_ix),
                    v.clone(),
                    Some(req("tokens.total", v, &r.token_sources, MARK_TOKENS)),
                    false,
                    t,
                ))
                .into_any_element()
            }
            7 => match r.estimate {
                // A partial estimate is not shown: some responses had no price.
                e if e.unpriced == 0 => right(
                    div()
                        .text_color(t.ink_muted)
                        .child(format::dollars(e.dollars))
                        .into_any_element(),
                )
                .into_any_element(),
                _ => div().into_any_element(),
            },
            _ => div().truncate().child(tool_mix(r)).into_any_element(),
        }
    }
}

// ---- the view ---------------------------------------------------------------

pub struct AgentsView {
    store: Entity<Store>,
    snap: Arc<Snapshot>,
    names: Arc<HashMap<String, Names>>,
    agent: Picker,
    /// A project slug, or every project.
    project: Picker,
    metric: Metric,
    chart: Chart,
    /// The rows in view, as indices into the snapshot's history, by start.
    shown: Vec<usize>,
    selected: HashSet<RunId>,
    deltas: Vec<Delta>,
    quartiles: Vec<Quartiles>,
    /// "Show more" is open.
    more: bool,
    /// Runs listed in the table by a click, and what was clicked.
    listed: Option<(String, Vec<RunId>)>,
    /// Heatmap selection outlines and the grid they were drawn on.
    outlines: Vec<((usize, usize), (usize, usize))>,
    outline_grid: Option<GridKey>,
    drag: Option<ChartDrag>,
    layout: Option<Layout>,
    /// The chart's canvas in window coordinates, from the last paint.
    chart_bounds: Rc<Cell<Bounds<Pixels>>>,
    tools: Entity<ToolOutputsView>,
    table: Entity<TableState<AgentRows>>,
    _subs: Vec<Subscription>,
}

fn local_groups<'a>(rows: &'a [RunRow], project: Option<&'a str>) -> impl Iterator<Item = &'a str> {
    rows.iter()
        .filter(move |r| Some(r.project.as_str()) == project)
        .map(|r| r.group.as_str())
}
fn scoped_rows<'a>(
    rows: &'a [RunRow],
    project: Option<&'a str>,
    group: Option<&'a str>,
) -> impl Iterator<Item = (usize, &'a RunRow)> {
    history::group_rows(rows, group).filter(move |(_, r)| project.is_none_or(|p| r.project == p))
}
impl Scoped for AgentsView {
    fn project(&self) -> &Picker {
        &self.project
    }
    fn agent(&self) -> &Picker {
        &self.agent
    }
    fn change_project(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.key == key {
            return;
        }
        self.project.pick(key, window, cx);
        self.agent.key = None;
        self.refresh_agents(window, cx);
        self.reset_selection();
        self.refilter(cx);
    }
    fn change_agent(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.agent.pick(key, window, cx);
        self.reset_selection();
        self.refilter(cx);
    }
}

impl AgentsView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rows = AgentRows {
            base: Vec::new(),
            rows: Vec::new(),
            sort: Some((WALL_COL, ColumnSort::Descending)),
            selected: HashSet::new(),
            names: Arc::new(HashMap::new()),
            label: String::new(),
            scale_ms: 1,
            focused: None,
        };
        let table = cx.new(|cx| {
            TableState::new(rows, window, cx)
                .col_movable(false)
                .col_selectable(false)
        });
        let subs = vec![
            cx.subscribe_in(&store, window, |this, _, _: &Changed, window, cx| {
                this.reload(window, cx)
            }),
            cx.subscribe(&table, |this, table, e: &TableEvent, cx| match e {
                TableEvent::SelectRow(ix) => {
                    let ix = *ix;
                    table.update(cx, |s, _| {
                        let d = s.delegate_mut();
                        d.focused = d.rows.get(ix).map(run_id);
                    });
                }
                TableEvent::DoubleClickedRow(ix) => {
                    let r = table.read(cx).delegate().rows.get(*ix).cloned();
                    if let Some(r) = r {
                        this.open_run(&r, cx);
                    }
                }
                _ => {}
            }),
            // A sort moves rows; keep the table's selected row on the same run.
            cx.observe(&table, |_, table, cx| {
                let (now, want) = {
                    let s = table.read(cx);
                    let d = s.delegate();
                    (
                        s.selected_row(),
                        d.focused.as_ref().and_then(|id| d.index_of(id)),
                    )
                };
                if let Some(want) = want
                    && now != Some(want)
                {
                    table.update(cx, |s, cx| s.set_selected_row(want, cx));
                }
            }),
        ];
        let tools = cx.new(|cx| ToolOutputsView::new(store.clone(), window, cx));
        let mut v = AgentsView {
            store,
            snap: Arc::new(Snapshot::default()),
            names: Arc::new(HashMap::new()),
            agent: Picker::new(window, cx, Self::change_agent),
            project: Picker::new(window, cx, Self::change_project),
            metric: Metric::WallMs,
            chart: Chart::Heatmap,
            shown: Vec::new(),
            selected: HashSet::new(),
            deltas: Vec::new(),
            quartiles: Vec::new(),
            more: false,
            listed: None,
            outlines: Vec::new(),
            outline_grid: None,
            drag: None,
            layout: None,
            chart_bounds: Rc::new(Cell::new(Bounds::default())),
            tools,
            table,
            _subs: subs,
        };
        v.reload(window, cx);
        v
    }

    // ---- data -------------------------------------------------------------

    /// Takes a new snapshot. The group and project stay when they still have
    /// runs; the selection keeps the runs that are still there.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.snap = self.store.read(cx).snapshot.clone();
        let names: HashMap<String, Names> = self
            .snap
            .runs
            .iter()
            .map(|r| {
                let title = r
                    .session
                    .first_prompt
                    .as_ref()
                    .map(|p| format::one_line(&p.value).to_string())
                    .unwrap_or_else(|| r.session.session_id.clone());
                (
                    r.session.session_id.clone(),
                    Names {
                        title,
                        project: r.session.project_name.clone(),
                    },
                )
            })
            .collect();
        self.names = Arc::new(names);
        self.project.projects(
            self.snap
                .findings
                .projects
                .iter()
                .map(|(slug, p)| (slug.as_str(), p.name.as_str())),
            window,
            cx,
        );
        self.refresh_agents(window, cx);
        self.tools.update(cx, |v, cx| v.refresh(cx));
        self.refilter(cx);
    }

    fn refresh_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.project.key.as_deref();
        self.agent
            .agents(local_groups(&self.snap.history, project), window, cx);
    }

    /// The name of a project slug: the name of a session in it.
    fn project_name(&self, slug: &str) -> String {
        self.snap
            .history
            .iter()
            .find(|r| r.project == slug)
            .and_then(|r| self.names.get(&r.session_id))
            .map_or_else(|| slug.to_string(), |n| n.project.clone())
    }

    fn label(&self) -> String {
        self.agent
            .key
            .clone()
            .unwrap_or_else(|| t!("scope.all").to_string())
    }

    fn rows_shown(&self) -> Vec<&RunRow> {
        self.shown.iter().map(|&i| &self.snap.history[i]).collect()
    }

    /// Picks the rows in view after the group or project changed.
    fn refilter(&mut self, cx: &mut Context<Self>) {
        let mut shown: Vec<usize> = scoped_rows(
            &self.snap.history,
            self.project.key.as_deref(),
            self.agent.key.as_deref(),
        )
        .map(|(i, _)| i)
        .collect();
        shown.sort_by_key(|&i| {
            let r = &self.snap.history[i];
            (r.start, r.session_id.clone(), r.agent)
        });
        self.shown = shown;
        let ids: HashSet<RunId> = self.rows_shown().into_iter().map(run_id).collect();
        self.selected.retain(|id| ids.contains(id));
        if self.selected.is_empty() {
            self.outlines.clear();
        }
        if let Some((_, l)) = &mut self.listed {
            l.retain(|id| ids.contains(id));
            if l.is_empty() {
                self.listed = None;
            }
        }
        self.selection_changed(cx);
    }

    /// Recounts the deltas and refreshes the table after the selection or
    /// the list changed.
    fn selection_changed(&mut self, cx: &mut Context<Self>) {
        let (deltas, quartiles) = event_deltas(&self.rows_shown(), &self.selected);
        self.deltas = deltas;
        self.quartiles = quartiles;
        let listed: Option<HashSet<&RunId>> = self.listed.as_ref().map(|(_, l)| l.iter().collect());
        let rows: Vec<RunRow> = self
            .rows_shown()
            .into_iter()
            .filter(|r| listed.as_ref().is_none_or(|l| l.contains(&run_id(r))))
            .cloned()
            .collect();
        let (selected, names, label) = (self.selected.clone(), self.names.clone(), self.label());
        let shown = self.rows_shown();
        let titles: HashMap<String, String> = (self.names.iter())
            .map(|(id, n)| (id.clone(), n.title.clone()))
            .collect();
        let scope = ToolScope {
            titles: Arc::new(titles),
            group: label.clone(),
            project: self.project.key.clone(),
            runs: shown.iter().map(|&r| r.clone()).collect(),
            selected: (!selected.is_empty()).then(|| {
                (shown.iter())
                    .filter(|r| selected.contains(&run_id(r)))
                    .map(|&r| r.clone())
                    .collect()
            }),
        };
        self.tools.update(cx, |v, cx| v.set_scope(scope, cx));
        self.table.update(cx, |s, cx| {
            let d = s.delegate_mut();
            d.selected = selected;
            d.names = names;
            d.label = label;
            d.set_rows(rows);
            s.refresh(cx);
        });
        cx.notify();
    }

    fn reset_selection(&mut self) {
        self.selected.clear();
        self.outlines.clear();
        self.listed = None;
        self.more = false;
    }

    /// Esc, or Clear: clears the selection and any list of runs, which may
    /// have come from it. False when there was neither.
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if self.chart == Chart::Tools && self.tools.update(cx, |v, cx| v.back(cx)) {
            return true;
        }
        if self.selected.is_empty() && self.listed.is_none() {
            return false;
        }
        self.selected.clear();
        self.outlines.clear();
        self.more = false;
        self.listed = None;
        self.selection_changed(cx);
        true
    }

    fn select(&mut self, runs: Vec<RunId>, add: bool, cx: &mut Context<Self>) {
        // A list of runs was made from the old selection or chart; it no
        // longer matches what is selected.
        self.listed = None;
        if !add {
            self.selected.clear();
            self.more = false;
        }
        self.selected.extend(runs);
        if self.selected.is_empty() {
            self.outlines.clear();
        }
        self.selection_changed(cx);
    }

    fn list(&mut self, what: String, runs: Vec<RunId>, cx: &mut Context<Self>) {
        if runs.is_empty() {
            return;
        }
        self.listed = Some((what, runs));
        self.selection_changed(cx);
    }

    fn open_run(&self, r: &RunRow, cx: &mut App) {
        let title = self
            .names
            .get(&r.session_id)
            .map_or_else(|| r.session_id.clone(), |n| n.title.clone());
        nav::go(
            Page::Run {
                session_id: r.session_id.clone(),
                title,
                agent: Some(r.agent),
            },
            cx,
        );
    }

    /// J and K: the next or previous row.
    /// `[` and `]` on the Tool outputs tab: Fields or Outputs.
    pub fn switch_tab(&mut self, cx: &mut Context<Self>) {
        if self.chart == Chart::Tools {
            self.tools.update(cx, |v, cx| v.switch_tab(cx));
        }
    }

    pub fn step_row(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.chart == Chart::Tools {
            self.tools.update(cx, |v, cx| v.step(by, cx));
            return;
        }
        self.table.update(cx, |s, cx| {
            let n = s.delegate().rows.len() as isize;
            if n == 0 {
                return;
            }
            let cur = s.selected_row().map_or(-1, |i| i as isize);
            let next = (cur + by).clamp(0, n - 1) as usize;
            s.set_selected_row(next, cx);
            s.scroll_to_row(next, cx);
        });
    }

    pub fn open_selected(&mut self, cx: &mut Context<Self>) {
        if self.chart == Chart::Tools {
            self.tools.update(cx, |v, cx| v.open(cx));
            return;
        }
        let r = {
            let s = self.table.read(cx);
            s.selected_row()
                .and_then(|i| s.delegate().rows.get(i).cloned())
        };
        if let Some(r) = r {
            self.open_run(&r, cx);
        }
    }

    // ---- charts -----------------------------------------------------------

    /// Lays out both charts for the canvas size of the last frame.
    fn lay_out(&self) -> Option<Layout> {
        let rows = self.rows_shown();
        let b = self.chart_bounds.get();
        let (w, h) = if b.size.width > px(0.) {
            (f32::from(b.size.width), f32::from(b.size.height))
        } else {
            (800.0, 360.0)
        };
        let (pw, ph) = chart::plot_size(w, h);
        let max = rows
            .iter()
            .map(|r| r.metric(self.metric))
            .fold(0.0, f64::max);
        let n_rows = row_edges(self.metric, max).len() - 1;
        let map = heatmap(&rows, self.metric, chart::max_cols(pw, ph, n_rows))?;
        let side = chart::side(pw, ph, map.rows(), map.cols);
        let first = rows.iter().map(|r| r.start).min()?;
        let last = rows.iter().map(|r| r.start).max()?;
        let weeks = weekly_trend(&rows, self.metric);
        let top = weeks.iter().map(|w| w.stats.p90).fold(max, f64::max);
        Some(Layout {
            heat: HeatGeom { map, side },
            trend: TrendGeom::new(first, last, top, self.metric, pw, ph),
        })
    }

    fn local(&self, p: Point<Pixels>) -> Point<f32> {
        let o = self.chart_bounds.get().origin;
        point(f32::from(p.x - o.x), f32::from(p.y - o.y))
    }

    fn press(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let p = self.local(e.position);
        self.drag = Some(ChartDrag {
            from: p,
            to: p,
            add: e.modifiers.shift,
        });
        cx.notify();
    }

    fn drag_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if e.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let to = self.local(e.position);
        if let Some(d) = &mut self.drag {
            d.to = to;
            cx.notify();
        }
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.drag.take() else { return };
        let Some(layout) = self.layout.clone() else {
            cx.notify();
            return;
        };
        let rows: Vec<RunRow> = self.rows_shown().into_iter().cloned().collect();
        match self.chart {
            // No chart is drawn on this tab.
            Chart::Tools => {}
            Chart::Heatmap => {
                let g = &layout.heat;
                if d.is_click() {
                    // D-9: a click opens the runs behind the cell.
                    if let Some((r, c)) = g.cell_at((d.from.x, d.from.y), false) {
                        let runs: Vec<RunId> =
                            g.map.cell(r, c).iter().map(|&i| run_id(&rows[i])).collect();
                        let what = self.cell_text(g, r, c);
                        self.list(what, runs, cx);
                    }
                } else {
                    let a = g.cell_at((d.from.x, d.from.y), true);
                    let z = g.cell_at((d.to.x, d.to.y), true);
                    if let (Some(a), Some(z)) = (a, z) {
                        let runs = g
                            .map
                            .runs_in(a, z)
                            .iter()
                            .map(|&i| run_id(&rows[i]))
                            .collect();
                        let key = grid_key(g);
                        if !d.add || self.outline_grid != Some(key) {
                            self.outlines.clear();
                        }
                        self.outlines.push((a, z));
                        self.outline_grid = Some(key);
                        self.select(runs, d.add, cx);
                    }
                }
            }
            Chart::Trend => {
                let g = &layout.trend;
                let at = |r: &RunRow| (g.x(r.start), g.y(r.metric(self.metric)));
                if d.is_click() {
                    let near: Vec<&RunRow> = rows
                        .iter()
                        .filter(|r| {
                            let (x, y) = at(r);
                            (x - d.from.x).abs() <= DOT_HIT_PX && (y - d.from.y).abs() <= DOT_HIT_PX
                        })
                        .collect();
                    if let Some(first) = near.first() {
                        let what = t!("agents.listed_dots", time = format::day_time(first.start))
                            .to_string();
                        let runs = near.iter().map(|r| run_id(r)).collect();
                        self.list(what, runs, cx);
                    }
                } else {
                    let (x0, x1) = (d.from.x.min(d.to.x), d.from.x.max(d.to.x));
                    let (y0, y1) = (d.from.y.min(d.to.y), d.from.y.max(d.to.y));
                    let runs = rows
                        .iter()
                        .filter(|r| {
                            let (x, y) = at(r);
                            (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
                        })
                        .map(run_id)
                        .collect();
                    // A trend selection has no cells to outline.
                    self.outlines.clear();
                    self.select(runs, d.add, cx);
                }
            }
        }
        cx.notify();
    }

    fn value_text(&self, v: f64) -> String {
        match self.metric {
            Metric::WallMs => format::duration(v as i64),
            _ => format::count(v as u64),
        }
    }

    fn edge_text(&self, v: f64) -> String {
        match self.metric {
            Metric::WallMs => {
                t!("agents.minutes", count = (v / 60_000.0).round() as i64).to_string()
            }
            _ => format::compact(v),
        }
    }

    /// "12 to 16 min, started 1 Nov to 3 Nov".
    fn cell_text(&self, g: &HeatGeom, row: usize, col: usize) -> String {
        let (lo, hi) = (g.map.edges[row], g.map.edges[row + 1]);
        let range = match self.metric {
            Metric::WallMs => t!(
                "agents.range_minutes",
                low = (lo / 60_000.0).round() as i64,
                high = (hi / 60_000.0).round() as i64
            ),
            _ => t!(
                "agents.range_tokens",
                low = format::count(lo as u64),
                high = format::count(hi as u64)
            ),
        };
        let from = g.map.col_start(col);
        let to = g.map.col_start(col + 1) - 1;
        let date = |ts| {
            if g.map.bucket_ms >= DAY {
                format::day_utc(ts)
            } else {
                format::day_hour_utc(ts)
            }
        };
        t!(
            "agents.listed_cell",
            range = range,
            from = date(from),
            to = date(to)
        )
        .to_string()
    }

    fn heat_paint(&self, g: &HeatGeom) -> HeatPaint {
        let rows = self.rows_shown();
        let selected = rows
            .iter()
            .map(|r| self.selected.contains(&run_id(r)))
            .collect();
        let daily = g.map.bucket_ms >= DAY;
        let every = g.label_every(if daily { DATE_GAP } else { DATE_HOUR_GAP });
        let col_labels = (0..g.map.cols)
            .step_by(every)
            .map(|c| {
                let ts = g.map.col_start(c);
                let text = if daily {
                    format::day_utc(ts)
                } else {
                    format::day_hour_utc(ts)
                };
                (c, text)
            })
            .collect();
        let same_grid = self.outline_grid == Some(grid_key(g));
        let live = self.drag.filter(|d| !d.is_click()).and_then(|d| {
            self.chart_is(Chart::Heatmap).then_some(())?;
            Some((
                g.cell_at((d.from.x, d.from.y), true)?,
                g.cell_at((d.to.x, d.to.y), true)?,
            ))
        });
        HeatPaint {
            geom: g.clone(),
            selected,
            outlines: if same_grid {
                self.outlines.clone()
            } else {
                Vec::new()
            },
            live,
            edge_labels: g.map.edges.iter().map(|&e| self.edge_text(e)).collect(),
            col_labels,
        }
    }

    fn chart_is(&self, c: Chart) -> bool {
        self.chart == c
    }

    fn trend_paint(&self, g: TrendGeom) -> TrendPaint {
        let rows = self.rows_shown();
        let dots = rows
            .iter()
            .map(|r| {
                (
                    r.start,
                    r.metric(self.metric),
                    self.selected.contains(&run_id(r)),
                )
            })
            .collect();
        let mut value_labels = Vec::new();
        let mut v = 0.0;
        while v <= g.vmax + g.vstep / 2.0 {
            value_labels.push((v, self.edge_text(v)));
            v += g.vstep;
        }
        let (step, ticks) = g.ticks(DATE_HOUR_GAP);
        let time_labels = ticks
            .into_iter()
            .map(|ts| {
                let text = if step >= DAY {
                    format::day_utc(ts)
                } else {
                    format::day_hour_utc(ts)
                };
                (ts, text)
            })
            .collect();
        let marks = version_marks(&rows)
            .into_iter()
            .map(|(ts, h)| (ts, short_hash(&h).to_string()))
            .collect();
        let live = self
            .drag
            .filter(|d| !d.is_click() && self.chart == Chart::Trend)
            .map(|d| (d.from, d.to));
        TrendPaint {
            geom: g,
            dots,
            weeks: weekly_trend(&rows, self.metric),
            marks,
            value_labels,
            time_labels,
            live,
        }
    }

    // ---- rendering --------------------------------------------------------

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let rows = self.rows_shown();
        let values: Vec<f64> = rows.iter().map(|r| r.metric(self.metric)).collect();
        let sources: Vec<Source> = rows
            .iter()
            .flat_map(|r| match self.metric {
                Metric::WallMs => r.split_sources.iter(),
                _ => r.token_sources.iter(),
            })
            .cloned()
            .collect();
        let marks = if self.metric == Metric::WallMs {
            MARK_TIME
        } else {
            MARK_TOKENS
        };
        let label = self.label();
        let what = if self.metric == Metric::WallMs {
            t!("time.wall").to_string()
        } else {
            t!("tokens.total").to_string()
        };
        let stat = |id: &'static str, key: &str, v: f64| {
            let text = self.value_text(v);
            let shown = t!(key, time = text.clone()).to_string();
            number(
                id,
                shown,
                Some(SourceRequest {
                    occurrences: Default::default(),
                    what: what.clone(),
                    subject: label.clone(),
                    value: text,
                    sources: sources.clone().into(),
                    marks,
                }),
                false,
                t,
            )
        };
        let mut meta = div()
            .flex()
            .items_center()
            .gap(px(18.))
            .text(Text::Data)
            .text_color(t.ink_muted)
            .child(t!("common.run_count", count = format::count(rows.len() as u64)).to_string());
        if let Some(s) = history::stats(&values) {
            meta = meta
                .child(stat("agents-median", "agents.median", s.median))
                .child(stat("agents-p90", "agents.p90", s.p90));
        }
        let unknown: Vec<RunId> = rows
            .iter()
            .filter(|r| matches!(r.version, DefVersion::Unknown(_)))
            .map(|r| run_id(r))
            .collect();
        if !unknown.is_empty() {
            let n = unknown.len();
            meta = meta.child(
                div()
                    .id("agents-unknown")
                    .cursor_pointer()
                    .child(unknown_tag(
                        t!("status.unknown_version", count = format::count(n as u64)).to_string(),
                        t,
                    ))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.list(t!("agents.listed_unknown").to_string(), unknown.clone(), cx)
                    })),
            );
        }
        let this = cx.entity();
        let on = usize::from(self.metric != Metric::WallMs);
        let metric = segmented(
            "agents-metric",
            vec![
                t!("agents.metric_time").to_string(),
                t!("agents.metric_tokens").to_string(),
            ],
            on,
            t,
            move |i, _, cx| {
                this.update(cx, |v, cx| {
                    v.metric = if i == 0 {
                        Metric::WallMs
                    } else {
                        Metric::TotalTokens
                    };
                    cx.notify();
                })
            },
        );
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .text(Text::Title)
                            .child(
                                div()
                                    .text_color(t.ink_muted)
                                    .child(format!("{} /", t!("nav.agents"))),
                            )
                            .child(div().truncate().child(label)),
                    )
                    .child(meta),
            )
            .child(metric)
    }

    /// Heatmap, Trend and Tool outputs.
    fn render_tabs(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = tokens(cx);
        let tab = |id: &'static str, key: &str, which: Chart| {
            let on = self.chart == which;
            div()
                .id(id)
                .h_full()
                .flex()
                .items_center()
                .border_b_2()
                .border_color(if on {
                    t.trace
                } else {
                    gpui::transparent_black().into()
                })
                .text(Text::Data)
                .text_color(if on { t.trace } else { t.ink_muted })
                .cursor_pointer()
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.chart = which;
                    v.tools
                        .update(cx, |v, cx| v.set_on(which == Chart::Tools, cx));
                    cx.notify();
                }))
                .child(t!(key).to_string().to_uppercase())
        };
        div()
            .h(px(36.))
            .flex_none()
            .px(space::PANEL_PAD)
            .flex()
            .items_center()
            .gap(px(24.))
            .border_b_1()
            .border_color(t.frame)
            .child(tab(
                "agents-tab-heat",
                "agents.chart_heatmap",
                Chart::Heatmap,
            ))
            .child(tab("agents-tab-trend", "agents.chart_trend", Chart::Trend))
            .child(tab("agents-tab-tools", "tools.tab", Chart::Tools))
            .child(div().flex_1())
            .children((self.chart == Chart::Trend).then(|| trend_legend(t)))
    }

    fn render_chart(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let head = self.render_tabs(cx);

        self.layout = self.lay_out();
        let painted: Option<(Option<HeatPaint>, Option<TrendPaint>)> =
            self.layout.as_ref().map(|l| match self.chart {
                Chart::Heatmap | Chart::Tools => (Some(self.heat_paint(&l.heat)), None),
                Chart::Trend => (None, Some(self.trend_paint(l.trend))),
            });
        let bounds = self.chart_bounds.clone();
        let tk = *t;
        let plot = canvas(
            move |b, window, _| {
                if bounds.get().size != b.size {
                    window.refresh();
                }
                bounds.set(b);
            },
            move |b, _, window, cx| match &painted {
                Some((Some(h), _)) => chart::paint_heatmap(h, &tk, b, window, cx),
                Some((_, Some(tr))) => chart::paint_trend(tr, &tk, b, window, cx),
                _ => {}
            },
        )
        .size_full();
        panel(t).size_full().flex().flex_col().child(head).child(
            div().flex_1().min_h_0().p(space::PANEL_PAD).child(
                div()
                    .id("agents-chart")
                    .size_full()
                    .cursor_crosshair()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|v, e: &MouseDownEvent, _, cx| v.press(e, cx)),
                    )
                    .child(plot),
            ),
        )
    }

    fn attr_label(&self, attr: &str) -> String {
        let orchestrator = self
            .shown
            .iter()
            .all(|&i| self.snap.history[i].orchestrator);
        match attr {
            "model" => t!("agents.attr_model").to_string(),
            "definition_version" if orchestrator => t!("agents.attr_claude_md").to_string(),
            "definition_version" => t!("agents.attr_definition").to_string(),
            "claude_md" => t!("agents.attr_claude_md").to_string(),
            "project" => t!("agents.attr_project").to_string(),
            "brief_chars" => t!("agents.attr_brief").to_string(),
            other => match other.strip_prefix("tool_calls.") {
                Some(tool) => t!("agents.attr_tool", tool = tool).to_string(),
                None => other.to_string(),
            },
        }
    }

    fn attr_value(&self, attr: &str, v: &AttrValue) -> String {
        match v {
            AttrValue::Text(s) => match attr {
                "model" => short_model(s).to_string(),
                "project" => self.project_name(s),
                "definition_version" | "claude_md" => match s.as_str() {
                    "unknown" => t!("common.unknown_version").to_string(),
                    "built-in" => t!("agents.built_in").to_string(),
                    h => short_hash(h).to_string(),
                },
                _ => s.clone(),
            },
            AttrValue::Bucket { index, low, high } => {
                let chars = attr == "brief_chars";
                let n = |x: f64| format::count(x.max(0.0) as u64);
                match index {
                    0 if chars => t!("agents.value_up_to_chars", count = n(*high)),
                    0 => t!("agents.value_up_to", count = n(*high)),
                    3 if !chars && *low == 0.0 => t!("agents.value_at_least_one"),
                    3 if chars => t!("agents.value_over_chars", count = n(*low)),
                    3 => t!("agents.value_over", count = n(*low)),
                    _ if chars => t!("agents.value_range_chars", low = n(*low), high = n(*high)),
                    _ => t!("agents.value_range", low = n(*low), high = n(*high)),
                }
                .to_string()
            }
        }
    }

    /// Lists the runs behind one side of a delta's counts.
    fn list_delta(&mut self, d: &Delta, selected: bool, cx: &mut Context<Self>) {
        let rows = self.rows_shown();
        let runs: Vec<RunId> = runs_with(&rows, &d.attribute, &d.value)
            .into_iter()
            .map(|i| run_id(rows[i]))
            .filter(|id| self.selected.contains(id) == selected)
            .collect();
        let what = format!(
            "{} {}",
            self.attr_label(&d.attribute),
            self.attr_value(&d.attribute, &d.value)
        );
        let what = if selected {
            t!("agents.listed_selected", what = what)
        } else {
            t!("agents.listed_rest", what = what)
        }
        .to_string();
        self.list(what, runs, cx);
    }

    fn render_delta(&self, i: usize, d: &Delta, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let bar = |share: f64, colour| {
            div()
                .flex_1()
                .h(px(8.))
                .child(div().h_full().w(relative(share as f32)).bg(colour))
        };
        let count = |id: &'static str, text: String, colour, selected: bool, d: Delta| {
            div().id((id, i)).w(px(130.)).flex_none().flex().child(
                div()
                    .id((id, i + 10_000))
                    .cursor_pointer()
                    .text_color(colour)
                    .border_b_1()
                    .border_dashed()
                    .border_color(colour)
                    .hover(|s| s.bg(t.label).text_color(t.board))
                    .child(text)
                    .on_click(cx.listener(move |v, _, _, cx| v.list_delta(&d, selected, cx))),
            )
        };
        let line = |b, c| div().flex().items_center().gap(px(14.)).child(b).child(c);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .text(Text::Body)
                    .child(
                        div()
                            .text_color(t.ink_muted)
                            .child(self.attr_label(&d.attribute)),
                    )
                    .child(self.attr_value(&d.attribute, &d.value)),
            )
            .child(line(
                bar(d.selected_share(), t.fill_hl),
                count(
                    "delta-sel",
                    t!(
                        "agents.of_selected",
                        count = d.selected,
                        total = d.selected_total
                    )
                    .to_string(),
                    t.readout,
                    true,
                    d.clone(),
                ),
            ))
            .child(line(
                bar(d.rest_share(), t.frame),
                count(
                    "delta-rest",
                    t!("agents.of_rest", count = d.rest, total = d.rest_total).to_string(),
                    t.ink_muted,
                    false,
                    d.clone(),
                ),
            ))
    }

    fn render_cuts(&self, t: &Tokens) -> impl IntoElement {
        let shown = self.shown.len();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pt(px(8.))
            .child(heading(t!("agents.cut_points"), t))
            .child(
                div()
                    .text(Text::Caption)
                    .text_color(t.ink_muted)
                    .child(t!("agents.cut_points_note", count = shown).to_string()),
            )
            .children(self.quartiles.iter().map(|q| {
                let cuts = q
                    .cuts
                    .iter()
                    .map(|c| format::count(c.max(0.0) as u64))
                    .collect::<Vec<_>>()
                    .join(" · ");
                div()
                    .flex()
                    .justify_between()
                    .gap(px(10.))
                    .text(Text::Data)
                    .child(
                        div()
                            .text_color(t.ink_muted)
                            .child(self.attr_label(&q.attribute)),
                    )
                    .child(cuts)
            }))
    }

    fn render_selection(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let mut body = div()
            .id("agents-selection")
            .size_full()
            .overflow_y_scroll()
            .p(space::PANEL_PAD)
            .flex()
            .flex_col()
            .gap(px(14.));
        if self.selected.is_empty() {
            body = body
                .child(
                    div()
                        .text(Text::Title)
                        .text_color(t.ink_muted)
                        .child(t!("agents.no_selection").to_string()),
                )
                .child(
                    div()
                        .text(Text::Body)
                        .text_color(t.ink_muted)
                        .child(t!("agents.select_hint").to_string()),
                );
            return body.child(self.render_cuts(t));
        }
        let this = cx.entity();
        body = body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div().text(Text::Title).text_color(t.readout).child(
                        t!(
                            "agents.selected",
                            count = format::count(self.selected.len() as u64)
                        )
                        .to_string(),
                    ),
                )
                .child(button(
                    "agents-clear",
                    t!("agents.clear"),
                    ButtonKind::Outline,
                    true,
                    t,
                    move |_, _, cx| {
                        this.update(cx, |v, cx| {
                            v.clear_selection(cx);
                        })
                    },
                )),
        );
        body = body.child(heading(t!("agents.more_common"), t));
        let more: Vec<&Delta> = self
            .deltas
            .iter()
            .filter(|d| d.selected_share() > d.rest_share())
            .collect();
        if more.is_empty() {
            body = body.child(
                div()
                    .text(Text::Body)
                    .text_color(t.ink_muted)
                    .child(t!("agents.nothing_more_common").to_string()),
            );
        }
        let n = if self.more {
            more.len()
        } else {
            more.len().min(FIRST_DELTAS)
        };
        let items: Vec<_> = more
            .iter()
            .take(n)
            .enumerate()
            .map(|(i, d)| self.render_delta(i, d, cx).into_any_element())
            .collect();
        body = body.children(items);
        if more.len() > FIRST_DELTAS {
            let text = if self.more {
                t!("agents.show_fewer").to_string()
            } else {
                t!("agents.show_more", count = more.len() - FIRST_DELTAS).to_string()
            };
            body = body.child(
                div().flex().child(
                    div()
                        .id("agents-more")
                        .cursor_pointer()
                        .text(Text::Data)
                        .text_color(t.label)
                        .hover(|s| s.text_color(t.ink))
                        .child(text.to_uppercase())
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.more = !v.more;
                            cx.notify();
                        })),
                ),
            );
        }
        body.child(self.render_cuts(t))
    }

    fn render_table(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let listed = self.listed.as_ref().map(|(what, runs)| {
            div()
                .h(px(36.))
                .flex_none()
                .px(space::PANEL_PAD)
                .flex()
                .items_center()
                .gap(px(16.))
                .border_b_1()
                .border_color(t.frame)
                .bg(t.soft_hl)
                .child(
                    div().flex_1().min_w_0().truncate().text(Text::Data).child(
                        t!(
                            "agents.listed",
                            count = format::count(runs.len() as u64),
                            total = format::count(self.shown.len() as u64),
                            what = what.clone()
                        )
                        .to_string(),
                    ),
                )
                .child(
                    div()
                        .id("agents-show-all")
                        .cursor_pointer()
                        .text(Text::Data)
                        .text_color(t.label)
                        .hover(|s| s.text_color(t.ink))
                        .child(t!("agents.show_all").to_string().to_uppercase())
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.listed = None;
                            v.selection_changed(cx);
                        })),
                )
        });
        panel(t)
            .size_full()
            .flex()
            .flex_col()
            .children(listed)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(DataTable::new(&self.table).bordered(false)),
            )
    }
}

fn trend_legend(t: &Tokens) -> impl IntoElement {
    let item = |mark: AnyElement, key: &str| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(mark)
            .child(t!(key).to_string())
    };
    let solid = div()
        .w(px(18.))
        .h(px(2.5))
        .bg(t.fill_tool)
        .into_any_element();
    let dashed = div()
        .flex()
        .gap(px(3.))
        .children((0..3).map(|_| div().w(px(4.)).h(px(2.)).bg(t.fill_tool)))
        .into_any_element();
    let square = div().size(px(9.)).bg(t.fill_hl).into_any_element();
    div()
        .flex()
        .gap(px(16.))
        .text(Text::Caption)
        .text_color(t.ink_muted)
        .child(item(solid, "agents.weekly_median"))
        .child(item(dashed, "agents.weekly_p90"))
        .child(item(square, "agents.in_selection"))
}

impl Render for AgentsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        if self.snap.history.is_empty() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .max_w(px(560.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            div()
                                .text(Text::Title)
                                .child(t!("agents.none_title").to_string()),
                        )
                        .child(
                            div()
                                .text(Text::Body)
                                .text_color(t.ink_muted)
                                .child(t!("agents.none_body").to_string()),
                        ),
                )
                .into_any_element();
        }
        let header = self.render_header(cx).into_any_element();
        if self.chart == Chart::Tools {
            let tabs = self.render_tabs(cx);
            return div()
                .id("agents-page")
                .size_full()
                .flex()
                .flex_col()
                .gap(space::GAP)
                .child(self.filter(cx))
                .child(header)
                .child(
                    panel(t)
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(tabs)
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .p(space::PANEL_PAD)
                                .child(self.tools.clone()),
                        ),
                )
                .into_any_element();
        }
        let chart = self.render_chart(cx).into_any_element();
        let selection = self.render_selection(cx).into_any_element();
        let table = self.render_table(cx).into_any_element();
        let top = AGENTS_PANEL.track(
            AGENTS_RUNS
                .other(div())
                .flex()
                .child(AGENTS_PANEL.other(div()).h_full().child(chart))
                .child(AGENTS_PANEL.gap())
                .child(AGENTS_PANEL.sized(panel(t), cx).h_full().child(selection)),
            px(0.),
        );
        div()
            .id("agents-page")
            .size_full()
            .flex()
            .flex_col()
            .gap(space::GAP)
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| v.drag_move(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _: &MouseUpEvent, _, cx| v.release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _: &MouseUpEvent, _, cx| v.release(cx)),
            )
            .child(self.filter(cx))
            .child(header)
            .child(
                AGENTS_RUNS.track(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(top)
                        .child(AGENTS_RUNS.gap())
                        .child(AGENTS_RUNS.sized(div(), cx).child(table)),
                    px(0.),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use micromanage_core::attribution::{TimeSplit, Tokens as Tk};
    use micromanage_core::prices::Estimate;
    use std::collections::BTreeMap;

    #[test]
    fn project_limits_both_group_choices_and_displayed_runs() {
        let mut rows = [row(&[]), row(&[]), row(&[])];
        rows[1].project = "beta".into();
        rows[2].project = "beta".into();
        rows[2].group = "other".into();
        let alpha = Some(rows[0].project.as_str());
        assert_eq!(local_groups(&rows, None).count(), 0);
        assert_eq!(
            local_groups(&rows, alpha).collect::<Vec<_>>(),
            ["code-reviewer"]
        );
        assert_eq!(scoped_rows(&rows, None, None).count(), 3);
        assert_eq!(scoped_rows(&rows, Some("beta"), None).count(), 2);
        assert_eq!(
            scoped_rows(&rows, Some("beta"), Some("code-reviewer"))
                .map(|(i, _)| i)
                .collect::<Vec<_>>(),
            [1]
        );
        assert_eq!(scoped_rows(&rows, alpha, Some("other")).count(), 0);
    }

    pub(crate) fn row(tools: &[(&str, u32)]) -> RunRow {
        RunRow {
            cwd: None,
            agent_type: String::new(),
            session_id: "s".into(),
            agent: 1,
            file: String::new(),
            claude_code: None,
            group: "code-reviewer".into(),
            orchestrator: false,
            start: 0,
            wall_ms: 0,
            split: TimeSplit::default(),
            tokens: Tk::default(),
            tool_counts: tools
                .iter()
                .map(|(n, c)| (n.to_string(), *c))
                .collect::<BTreeMap<_, _>>(),
            model: "claude-opus-5-5".into(),
            brief_chars: 0,
            project: "-work-alpha".into(),
            version: DefVersion::BuiltIn,
            claude_md: DefVersion::BuiltIn,
            estimate: Estimate::default(),
            split_sources: vec![],
            token_sources: vec![],
        }
    }

    #[test]
    fn tool_mix_lists_most_calls_first() {
        let r = row(&[("Bash", 2), ("Read", 22), ("Grep", 2), ("Agent", 1)]);
        assert_eq!(tool_mix(&r), "Read 22  Bash 2  Grep 2  Agent 1");
        assert_eq!(tool_mix(&row(&[])), "");
    }

    #[test]
    fn names_are_shortened_for_cells() {
        assert_eq!(short_model("claude-opus-5-5"), "opus-5-5");
        assert_eq!(short_hash("c7e92d1ab"), "c7e92d1");
        assert_eq!(short_hash("abc"), "abc");
        assert_eq!(
            version_cell(&DefVersion::Commit {
                hash: "c7e92d1ab".into(),
                time: 0
            }),
            "c7e92d1"
        );
    }

    #[test]
    fn a_small_move_is_a_click() {
        let d = |dx: f32| ChartDrag {
            from: point(10.0, 10.0),
            to: point(10.0 + dx, 10.0),
            add: false,
        };
        assert!(d(3.0).is_click());
        assert!(!d(4.0).is_click());
    }
}
