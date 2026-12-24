//! Run breakdown (screens 02, 02b, 02c and the long-run and deep-nesting
//! states): the time split, a canvas-painted waterfall of every agent and
//! call on one timeline, and tokens per agent and per turn.
//!
//! Every number comes from core's [`RunBreakdown`]. This file only places
//! things: the view, the rows, hit testing, and the text of the detail pane
//! that opens on a selected bar (T-29).

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, BorderStyle, Bounds, Context, Entity, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Render, Rgba, ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, TextAlign, TextRun, Window, canvas, div, fill, font, outline,
    pattern_slash, point, px, size,
};
use gpui_component::table::ColumnSort;
use gpui_component::{Icon, IconName};
use micromanage_core::attribution::{Category, Segment, Tokens, WaitKind};
use micromanage_core::breakdown::{Call, Lane, RunBreakdown, breakdown, first_open};
use micromanage_core::findings::{Fact, Finding, Kind, Ratio, Report};
use micromanage_core::prices::{Estimate, default_table};
use micromanage_core::source::{Source, Traced};
use micromanage_core::time::Ts;
use rust_i18n::t;

use crate::detail_pane::{DetailEvent, DetailPane, SpanSection, SpanView};
use crate::format;
use crate::nav::{self, MARK_TIME, MARK_TOKENS, SourceRequest};
use crate::pane::{self, RUN_DETAIL, RUN_TOKENS};
use crate::store::Store;
use crate::theme::{Text, TextStyle, Tokens as Colours, UI_FONT, panel, space, tokens};
use crate::timeline::{self, Align, Pad, View};
use crate::widgets::{ButtonKind, ROW_GROUP, button, heading, number, split_bar, swatch};

const AGENT_ROW: f32 = 30.0;
const TOOL_ROW: f32 = 22.0;
const INDENT: f32 = 16.0;
/// From this level the depth is printed as a number and indenting stops.
const MAX_INDENT_LEVEL: u32 = 8;
const AXIS_H: f32 = 22.0;
/// A press that moves this far along the axis is a drag, not a click.
const DRAG_PX: f32 = 4.0;
/// Overview edges can be grabbed this far away.
const EDGE_PX: f32 = 5.0;
/// Runs with more calls than this always show the overview (widgets.md).
const LONG_RUN_CALLS: usize = 200;

enum Load {
    Reading,
    Ready(Arc<RunBreakdown>),
    Unparsed,
    Missing,
    Failed(String),
}

/// What is selected on the timeline.
#[derive(Debug, Clone, PartialEq)]
enum Sel {
    Agent(usize),
    /// One time segment in an agent's row.
    Bar {
        lane: usize,
        bar: usize,
    },
    /// Calls drawn as one bar in a tool row, by index into the lane's calls.
    Calls {
        lane: usize,
        calls: Vec<usize>,
    },
}

/// Start time, lane and call index give simultaneous calls a stable order.
type CallKey = (Ts, usize, usize);

fn call_order(b: &RunBreakdown) -> Vec<CallKey> {
    let mut order = Vec::with_capacity(b.calls);
    for (lane, l) in b.lanes.iter().enumerate() {
        order.extend(l.calls.iter().enumerate().map(|(i, c)| (c.start, lane, i)));
    }
    order.sort_unstable();
    order
}

fn adjacent_call(
    order: &[CallKey],
    b: &RunBreakdown,
    sel: Option<&Sel>,
    forward: bool,
) -> Option<CallKey> {
    let index = match sel {
        None => {
            if forward {
                0
            } else {
                order.len()
            }
        }
        Some(Sel::Agent(lane)) => {
            let calls = &b.lanes[*lane].calls;
            if !calls.is_empty() {
                let i = if forward { 0 } else { calls.len() - 1 };
                return Some((calls[i].start, *lane, i));
            }
            order.partition_point(|k| k.0 < b.lanes[*lane].span.0)
        }
        Some(Sel::Bar { lane, bar }) => {
            let start = b.lanes[*lane].bars[*bar].start;
            order.partition_point(|k| k.0 < start)
        }
        Some(Sel::Calls { lane, calls }) => {
            // A mouse click can select a merged group. Step past its outer edge.
            let i = *if forward {
                calls.last()?
            } else {
                calls.first()?
            };
            let key = (b.lanes[*lane].calls[i].start, *lane, i);
            order.binary_search(&key).ok()? + usize::from(forward)
        }
    };
    order
        .get(if forward {
            index
        } else {
            index.checked_sub(1)?
        })
        .copied()
}

impl Sel {
    fn lane(&self) -> usize {
        match self {
            Sel::Agent(l) | Sel::Bar { lane: l, .. } | Sel::Calls { lane: l, .. } => *l,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Row {
    Agent(usize),
    /// A lane and the index of one of its tools.
    Tool(usize, usize),
}

impl Row {
    fn lane(self) -> usize {
        match self {
            Row::Agent(l) | Row::Tool(l, _) => l,
        }
    }

    fn height(self) -> f32 {
        match self {
            Row::Agent(_) => AGENT_ROW,
            Row::Tool(..) => TOOL_ROW,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Grab {
    Move,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    /// A press in a row or on the axis. A long enough move zooms to the range.
    Range {
        row: Option<Row>,
        from_x: f32,
        to_x: f32,
        double: bool,
    },
    /// Moving or resizing the box in the overview.
    Overview { grab: Grab, from_x: f32, view: View },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenTab {
    Findings,
    PerAgent,
    PerTurn,
}

impl TokenTab {
    fn ix(self) -> usize {
        match self {
            TokenTab::Findings => unreachable!("findings have no sortable columns"),
            TokenTab::PerAgent => 0,
            TokenTab::PerTurn => 1,
        }
    }
}

pub struct RunView {
    session_id: String,
    inspection: Inspection,
    title: String,
    load: Load,
    view: View,
    /// Lanes whose tool rows are shown.
    open: HashSet<usize>,
    sel: Option<Sel>,
    call_order: Vec<CallKey>,
    tab: TokenTab,
    /// The sorted column of each token table, by [`TokenTab::ix`].
    token_sort: [Option<(usize, ColumnSort)>; 2],
    drag: Option<Drag>,
    /// The plot in window coordinates, from the last paint.
    plot: Rc<Cell<Bounds<Pixels>>>,
    /// The overview's plot, from the last paint.
    overview: Rc<Cell<Bounds<Pixels>>>,
    rows_scroll: ScrollHandle,
    /// The name column's width in the last frame. With the plot's, it gives
    /// the room the column is fitted into.
    names_drawn: Cell<f32>,
    /// The detail pane for the selected bar.
    detail: Entity<DetailPane>,
    /// The pane is on screen. It shows only while a bar is selected.
    detail_open: bool,
    _task: Option<Task<()>>,
    _detail_sub: Subscription,
}

enum Loaded {
    Ready(Box<RunBreakdown>, Inspection),
    Unparsed,
    Missing,
    Failed(String),
}

impl RunView {
    pub fn new(
        store: Entity<Store>,
        session_id: String,
        title: String,
        agent: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = session_id.clone();
        let snapshot = store.read(cx).snapshot.clone();
        let index = store.read(cx).index();
        let task = cx.background_executor().spawn(async move {
            let Some(index) = index else {
                return Loaded::Missing;
            };
            let session = match index.lock() {
                Ok(i) => i.session(&session_id),
                Err(p) => return Loaded::Failed(p.to_string()),
            };
            match session {
                Ok(Some(s)) if s.is_unparsed() => Loaded::Unparsed,
                Ok(Some(s)) => match breakdown(&s, &default_table()) {
                    Some(b) => {
                        let names = b.lanes.iter().map(|l| (l.agent, lane_name(l))).collect();
                        Loaded::Ready(
                            Box::new(b),
                            inspection(&snapshot.findings, &session_id, &names),
                        )
                    }
                    None => Loaded::Missing,
                },
                Ok(None) => Loaded::Missing,
                Err(e) => Loaded::Failed(e.to_string()),
            }
        });
        let task = cx.spawn(async move |this, cx| {
            let loaded = task.await;
            this.update(cx, |v, cx| {
                v.load = match loaded {
                    Loaded::Ready(b, rows) => {
                        v.inspection = rows;
                        let b = Arc::new(*b);
                        v.view = View::whole((b.start, b.end));
                        v.open = first_open(&b).into_iter().collect();
                        v.call_order = call_order(&b);
                        // Opened for one agent: that agent starts selected.
                        v.sel = agent
                            .and_then(|a| b.lanes.iter().position(|l| l.agent == a))
                            .map(Sel::Agent);
                        Load::Ready(b)
                    }
                    Loaded::Unparsed => Load::Unparsed,
                    Loaded::Missing => Load::Missing,
                    Loaded::Failed(e) => Load::Failed(e),
                };
                cx.notify();
            })
            .ok();
        });
        let detail = cx.new(|_| DetailPane::new());
        let detail_sub = cx.subscribe(&detail, |v, _, e: &DetailEvent, cx| {
            if let DetailEvent::Close = e {
                v.detail_open = false;
                cx.notify();
            }
        });
        RunView {
            session_id: id,
            title,
            load: Load::Reading,
            view: View { start: 0, len: 1 },
            open: HashSet::new(),
            sel: None,
            call_order: Vec::new(),
            inspection: Default::default(),
            tab: TokenTab::Findings,
            token_sort: [None, None],
            drag: None,
            plot: Rc::new(Cell::new(Bounds::default())),
            overview: Rc::new(Cell::new(Bounds::default())),
            rows_scroll: ScrollHandle::new(),
            names_drawn: Cell::new(0.),
            detail,
            detail_open: false,
            _task: Some(task),
            _detail_sub: detail_sub,
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Selects an agent's row and scrolls to it. The zoom stays.
    pub fn select_agent(&mut self, agent: usize, cx: &mut Context<Self>) {
        let Some(b) = self.data() else { return };
        let Some(lane) = b.lanes.iter().position(|l| l.agent == agent) else {
            return;
        };
        self.sel = Some(Sel::Agent(lane));
        self.detail_open = false;
        if let Some(ix) = self.rows(&b).iter().position(|r| *r == Row::Agent(lane)) {
            self.rows_scroll.scroll_to_item(ix);
        }
        cx.notify();
    }

    fn data(&self) -> Option<Arc<RunBreakdown>> {
        match &self.load {
            Load::Ready(b) => Some(b.clone()),
            _ => None,
        }
    }

    fn run(&self) -> Option<(Ts, Ts)> {
        self.data().map(|b| (b.start, b.end))
    }

    fn width(&self) -> f32 {
        f32::from(self.plot.get().size.width).max(1.0)
    }

    fn rows(&self, b: &RunBreakdown) -> Vec<Row> {
        let mut out = Vec::new();
        for (i, lane) in b.lanes.iter().enumerate() {
            out.push(Row::Agent(i));
            if self.open.contains(&i) {
                out.extend((0..lane.tools.len()).map(|t| Row::Tool(i, t)));
            }
        }
        out
    }

    // ---- selection and zoom -------------------------------------------------

    pub fn step_call(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(b) = self.data() else { return };
        let Some((_, lane, i)) = adjacent_call(&self.call_order, &b, self.sel.as_ref(), by > 0)
        else {
            return;
        };
        let l = &b.lanes[lane];
        let call = &l.calls[i];
        self.open.insert(lane);
        self.sel = Some(Sel::Calls {
            lane,
            calls: vec![i],
        });
        if let Some(tool) = l.tools.iter().position(|t| t.name == call.name)
            && let Some(ix) = self
                .rows(&b)
                .iter()
                .position(|r| *r == Row::Tool(lane, tool))
        {
            self.rows_scroll.scroll_to_item(ix);
        }
        self.view = timeline::reveal(self.view, (call.start, call.end), (b.start, b.end));
        self.sync_detail(cx);
        cx.notify();
    }

    /// The time span of the selection.
    fn sel_span(&self, b: &RunBreakdown) -> Option<((Ts, Ts), Pad)> {
        match self.sel.as_ref()? {
            Sel::Agent(l) => Some((b.lanes[*l].span, Pad::Twentieth)),
            Sel::Bar { lane, bar } => {
                let s = &b.lanes[*lane].bars[*bar];
                Some(((s.start, s.end), Pad::Third))
            }
            Sel::Calls { lane, calls } => {
                let c = &b.lanes[*lane].calls;
                let s = calls.iter().map(|&i| c[i].start).min()?;
                let e = calls.iter().map(|&i| c[i].end).max()?;
                Some(((s, e), Pad::Third))
            }
        }
    }

    fn fitted(&self, b: &RunBreakdown) -> Option<View> {
        let (span, pad) = self.sel_span(b)?;
        Some(timeline::fit(span, pad, (b.start, b.end), self.width()))
    }

    /// F, or a double-click: fits the selection and scrolls its row into view.
    pub fn fit_selection(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.data() else { return };
        if let Some(v) = self.fitted(&b) {
            self.view = v;
            if let Some(sel) = &self.sel {
                let want = sel.lane();
                if let Some(ix) = self.rows(&b).iter().position(|r| *r == Row::Agent(want)) {
                    self.rows_scroll.scroll_to_item(ix);
                }
            }
            cx.notify();
        }
    }

    /// 0: shows the whole run again.
    pub fn fit_run(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.run() {
            self.view = View::whole(run);
            cx.notify();
        }
    }

    /// Zooms by a factor, for + and −. The selection stays in place if it is
    /// visible, otherwise the centre does.
    pub fn zoom_by(&mut self, factor: f64, cx: &mut Context<Self>) {
        let Some(b) = self.data() else { return };
        let centre = self.view.start + self.view.len / 2;
        let anchor = self
            .sel_span(&b)
            .map(|((s, e), _)| (s + e) / 2)
            .filter(|m| *m >= self.view.start && *m <= self.view.end())
            .unwrap_or(centre);
        self.view = timeline::zoom(self.view, factor, anchor, (b.start, b.end));
        cx.notify();
    }

    /// Left and Right: hides or shows the selected agent's tool rows.
    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if let Some(l) = self.sel.as_ref().map(Sel::lane) {
            if open {
                self.open.insert(l);
            } else {
                self.open.remove(&l);
            }
            cx.notify();
        }
    }

    /// Esc closes the detail pane first, then clears the selection. Returns
    /// whether there was either.
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if self.detail_shown() {
            self.detail_open = false;
            cx.notify();
            return true;
        }
        let had = self.sel.take().is_some();
        if had {
            cx.notify();
        }
        had
    }

    /// The selection is a bar, which the detail pane can show.
    fn sel_is_bar(&self) -> bool {
        matches!(self.sel, Some(Sel::Bar { .. } | Sel::Calls { .. }))
    }

    fn detail_shown(&self) -> bool {
        self.detail_open && self.sel_is_bar()
    }

    /// Enter: opens the detail pane on the selected bar.
    pub fn open_detail(&mut self, cx: &mut Context<Self>) {
        if self.sel_is_bar() {
            self.detail_open = true;
            self.sync_detail(cx);
            cx.notify();
        }
    }

    /// Shows the selected bar in the pane, when the pane is open.
    fn sync_detail(&mut self, cx: &mut Context<Self>) {
        if !self.detail_open {
            return;
        }
        let span = match (self.data(), &self.sel) {
            (Some(b), Some(sel)) => self.span_view(&b, sel),
            _ => None,
        };
        match span {
            Some(span) => self.detail.update(cx, |d, cx| d.show_span(span, cx)),
            None => self.detail_open = false,
        }
    }

    /// The detail pane's text for a selected bar. Formatting only: every
    /// value is a field of core's lane, call or segment.
    fn span_view(&self, b: &RunBreakdown, sel: &Sel) -> Option<SpanView> {
        let lane = b.lanes.get(sel.lane())?;
        let agent = lane_name(lane);
        let k = |key: &str| t!(key).to_string();
        let at = |ts: Ts| {
            t!(
                "detail.at",
                clock = format::clock_secs(ts),
                offset = format::duration(ts - b.start)
            )
            .to_string()
        };
        let when = |start: Ts, end: Ts| {
            vec![
                (k("detail.start"), at(start)),
                (k("detail.end"), at(end)),
                (k("detail.duration"), format::duration(end - start)),
            ]
        };
        let subject = format!("{agent} · {}", self.title);
        match sel {
            Sel::Agent(_) => None,
            Sel::Bar { bar, .. } => {
                let s = lane.bars.get(*bar)?;
                let (title, _) = bar_text(lane, s);
                let kind = match &s.category {
                    Category::Model => k("time.model"),
                    Category::Other => k("time.other"),
                    Category::Tool(name) => format!("{} · {name}", k("time.tools")),
                    Category::Waiting(w) => wait_kind(*w),
                };
                let mut facts = vec![(k("detail.kind"), kind), (k("detail.agent"), agent)];
                facts.extend(when(s.start, s.end));
                let last = s.sources.len().saturating_sub(1);
                let lines = s
                    .sources
                    .iter()
                    .enumerate()
                    .map(|(i, src)| {
                        let label = match i {
                            0 => k("detail.span_start"),
                            i if i == last => k("detail.span_end"),
                            _ => k("detail.span_inside"),
                        };
                        (label, src.at.clone())
                    })
                    .collect();
                Some(SpanView {
                    source: SourceRequest {
                        occurrences: Default::default(),
                        what: title.clone(),
                        subject,
                        value: format::duration(s.end - s.start),
                        sources: s.sources.clone().into(),
                        marks: MARK_TIME,
                    },
                    title,
                    sections: vec![SpanSection {
                        heading: None,
                        facts,
                        lines,
                    }],
                })
            }
            Sel::Calls { calls, .. } => {
                let calls: Vec<&Call> = calls.iter().filter_map(|&i| lane.calls.get(i)).collect();
                let first = *calls.first()?;
                let start = calls.iter().map(|c| c.start).min()?;
                let end = calls.iter().map(|c| c.end).max()?;
                let sources: Vec<Source> = calls
                    .iter()
                    .flat_map(|c| c.sources.iter().cloned())
                    .collect();
                let source = SourceRequest {
                    occurrences: Default::default(),
                    what: call_title(first),
                    subject,
                    value: format::duration(end - start),
                    sources: sources.into(),
                    marks: MARK_TIME,
                };
                if let [one] = calls.as_slice() {
                    let mut facts = vec![
                        (k("detail.tool"), one.name.clone()),
                        (k("detail.agent"), agent),
                    ];
                    facts.extend(call_facts(one, &when));
                    return Some(SpanView {
                        title: call_title(one),
                        sections: vec![SpanSection {
                            heading: None,
                            facts,
                            lines: call_lines(one),
                        }],
                        source,
                    });
                }
                let mut head = vec![
                    (k("detail.tool"), first.name.clone()),
                    (k("detail.agent"), agent),
                ];
                head.extend(when(start, end));
                let mut sections = vec![SpanSection {
                    heading: None,
                    facts: head,
                    lines: Vec::new(),
                }];
                sections.extend(calls.iter().map(|c| SpanSection {
                    heading: Some(call_title(c)),
                    facts: call_facts(c, &when),
                    lines: call_lines(c),
                }));
                Some(SpanView {
                    title: t!("run.calls", count = format::count(calls.len() as u64)).to_string(),
                    sections,
                    source,
                })
            }
        }
    }

    fn toggle(&mut self, lane: usize, cx: &mut Context<Self>) {
        if !self.open.remove(&lane) {
            self.open.insert(lane);
        }
        cx.notify();
    }

    /// What is under `x` (in plot coordinates) in a row.
    fn hit(&self, b: &RunBreakdown, row: Row, x: f32) -> Sel {
        let w = self.width();
        let lane = &b.lanes[row.lane()];
        match row {
            Row::Agent(l) => {
                // Reverse paint order: tools, other, waiting, model.
                let order = |c: &Category| match c {
                    Category::Tool(_) => 0,
                    Category::Other => 1,
                    Category::Waiting(_) => 2,
                    Category::Model => 3,
                };
                let mut hit: Option<(usize, usize)> = None;
                for (i, s) in lane.bars.iter().enumerate() {
                    let min = if s.category == Category::Other {
                        4.0
                    } else {
                        2.0
                    };
                    if let Some((x0, x1)) = timeline::bar_x(s.start, s.end, self.view, w, min)
                        && x >= x0 - 1.0
                        && x <= x1 + 1.0
                    {
                        let o = order(&s.category);
                        if hit.is_none_or(|(ho, _)| o < ho) {
                            hit = Some((o, i));
                        }
                    }
                }
                match hit {
                    Some((_, bar)) => Sel::Bar { lane: l, bar },
                    None => Sel::Agent(l),
                }
            }
            Row::Tool(l, t) => {
                let groups = tool_groups(lane, t, self.view, w);
                groups
                    .into_iter()
                    .find(|g| x >= g.x0 - 1.0 && x <= g.x1 + 1.0)
                    .map(|g| Sel::Calls {
                        lane: l,
                        calls: g.items,
                    })
                    .unwrap_or(Sel::Agent(l))
            }
        }
    }

    // ---- mouse ----------------------------------------------------------------

    fn plot_x(&self, window_x: Pixels) -> f32 {
        f32::from(window_x - self.plot.get().origin.x)
    }

    fn press_row(&mut self, row: Option<Row>, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let x = self.plot_x(e.position.x);
        self.drag = Some(Drag::Range {
            row,
            from_x: x,
            to_x: x,
            double: e.click_count >= 2,
        });
        cx.notify();
    }

    fn press_overview(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(run) = self.run() else { return };
        let ob = self.overview.get();
        let w = f32::from(ob.size.width).max(1.0);
        let x = f32::from(e.position.x - ob.origin.x);
        let whole = View::whole(run);
        let (x0, x1) = (whole.x(self.view.start, w), whole.x(self.view.end(), w));
        let grab = if (x - x0).abs() <= EDGE_PX {
            Grab::Left
        } else if (x - x1).abs() <= EDGE_PX {
            Grab::Right
        } else if x > x0 && x < x1 {
            Grab::Move
        } else {
            // Outside the box: centre the view there, then move it.
            let t = whole.time(x, w);
            self.view = timeline::pan(self.view, t - (self.view.start + self.view.len / 2), run);
            Grab::Move
        };
        self.drag = Some(Drag::Overview {
            grab,
            from_x: x,
            view: self.view,
        });
        cx.notify();
    }

    fn drag_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if e.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some(run) = self.run() else { return };
        match self.drag {
            Some(Drag::Range {
                row,
                from_x,
                double,
                ..
            }) => {
                self.drag = Some(Drag::Range {
                    row,
                    from_x,
                    to_x: self.plot_x(e.position.x),
                    double,
                });
                cx.notify();
            }
            Some(Drag::Overview { grab, from_x, view }) => {
                let ob = self.overview.get();
                let w = f32::from(ob.size.width).max(1.0);
                let x = f32::from(e.position.x - ob.origin.x);
                let per_px = (run.1 - run.0) as f64 / w as f64;
                let by = ((x - from_x) as f64 * per_px).round() as i64;
                self.view = match grab {
                    Grab::Move => timeline::pan(view, by, run),
                    Grab::Left => timeline::range(view.start + by, view.end(), run),
                    Grab::Right => timeline::range(view.start, view.end() + by, run),
                };
                cx.notify();
            }
            None => {}
        }
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.data() else { return };
        let Some(Drag::Range {
            row,
            from_x,
            to_x,
            double,
        }) = self.drag.take()
        else {
            self.drag = None;
            cx.notify();
            return;
        };
        let w = self.width();
        if (to_x - from_x).abs() >= DRAG_PX {
            // D-9: a drag along the time axis zooms into that range.
            let (a, z) = (self.view.time(from_x, w), self.view.time(to_x, w));
            self.view = timeline::range(a, z, (b.start, b.end));
        } else {
            match row {
                Some(r) => {
                    self.sel = Some(self.hit(&b, r, from_x));
                    // Clicking a bar opens the detail pane (T-29).
                    self.detail_open = self.sel_is_bar();
                    self.sync_detail(cx);
                    if double {
                        self.fit_selection(cx);
                    }
                }
                None => {
                    self.sel = None;
                    self.detail_open = false;
                }
            }
        }
        cx.notify();
    }

    fn scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.run() else { return };
        let d = e.delta.pixel_delta(px(16.));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        let ctrl = e.modifiers.control || e.modifiers.platform;
        if ctrl {
            let t = self.view.time(self.plot_x(e.position.x), self.width());
            let factor = if dy > 0.0 {
                1.0 / timeline::ZOOM_STEP
            } else {
                timeline::ZOOM_STEP
            };
            self.view = timeline::zoom(self.view, factor, t, run);
        } else if e.modifiers.shift || dx.abs() > dy.abs() {
            let px_moved = if dx.abs() > dy.abs() { dx } else { dy };
            let by = (-(px_moved as f64) / self.width() as f64 * self.view.len as f64) as i64;
            self.view = timeline::pan(self.view, by, run);
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    // ---- rendering ------------------------------------------------------------

    fn render_header(&self, b: Option<&RunBreakdown>, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let mut meta = div()
            .flex()
            .gap(px(20.))
            .text(Text::Data)
            .text_color(t.ink_muted);
        let mut view_transcript = None;
        if let Some(b) = b {
            meta = meta.child(b.session.project_name.clone());
            if let Some(br) = b.branch.as_ref().or(b.session.worktree_branch.as_ref()) {
                meta = meta.child(br.clone());
            }
            if let Some(s) = &b.session.started {
                meta = meta.child(format::day_time(s.value));
            }
            if !b.spawn_path.is_empty() {
                meta = meta.child(t!("run.levels", count = b.depth).to_string());
            } else if b.calls > LONG_RUN_CALLS {
                meta =
                    meta.child(t!("run.calls", count = format::count(b.calls as u64)).to_string());
            }
            let firsts: Vec<Source> = b
                .session
                .started
                .iter()
                .flat_map(|s| s.sources.iter().cloned())
                .chain(
                    b.lanes
                        .iter()
                        .filter_map(|l| l.bars.first().and_then(|s| s.sources.first().cloned())),
                )
                .collect();
            view_transcript = Some(SourceRequest {
                occurrences: Default::default(),
                what: t!("common.view_transcript").to_string(),
                subject: self.title.clone(),
                value: String::new(),
                sources: firsts.into(),
                marks: &[],
            });
        }
        let muted = t.ink_muted;
        div()
            .flex()
            .items_start()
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
                            .gap(px(10.))
                            .text(Text::Title)
                            .child(
                                div()
                                    .id("run-crumb")
                                    .flex_none()
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_click(|_, _, cx| nav::back(cx))
                                    .child(format!("{} /", t!("nav.runs"))),
                            )
                            .child(div().min_w_0().truncate().child(self.title.clone())),
                    )
                    .child(meta),
            )
            .children(view_transcript.map(|req| {
                button(
                    "run-view-transcript",
                    t!("common.view_transcript"),
                    ButtonKind::Primary,
                    true,
                    t,
                    move |_, _, cx| nav::open_source(req.clone(), cx),
                )
            }))
    }

    fn render_split(&self, b: &RunBreakdown, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let subject = self.title.clone();
        let wall = &b.split;
        let hero = number(
            "run-wall",
            format::duration(wall.value.wall_ms),
            Some(SourceRequest {
                occurrences: Default::default(),
                what: t!("time.wall").to_string(),
                subject: subject.clone(),
                value: format::duration(wall.value.wall_ms),
                sources: wall.sources.clone().into(),
                marks: MARK_TIME,
            }),
            true,
            t,
        );
        let keys = ["time.model", "time.tools", "time.waiting", "time.other"];
        let colours = [t.trace, t.trace_cyan, t.trace_magenta, t.ink_muted];
        let parts = b.parts.iter().enumerate().map(|(i, p)| {
            let v = format::duration(p.ms.value);
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text(Text::Caption)
                        .text_color(t.ink_muted)
                        .child(swatch(i, t))
                        .child(t!(keys[i]).to_string()),
                )
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(10.))
                        .child(
                            div()
                                .text(Text::Number)
                                .text_color(colours[i])
                                .child(number(
                                    ("run-part", i),
                                    v.clone(),
                                    Some(SourceRequest {
                                        occurrences: Default::default(),
                                        what: t!(keys[i]).to_string(),
                                        subject: subject.clone(),
                                        value: v,
                                        sources: p.ms.sources.clone().into(),
                                        marks: MARK_TIME,
                                    }),
                                    true,
                                    t,
                                )),
                        )
                        .child(
                            div()
                                .text(Text::Caption)
                                .text_color(t.ink_muted)
                                .child(t!("time.percent", value = p.percent).to_string()),
                        ),
                )
        });
        panel(t)
            .flex_none()
            .p(space::PANEL_PAD)
            .flex()
            .gap(px(24.))
            .child(
                div()
                    .w(px(224.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text(Text::Caption)
                            .text_color(t.ink_muted)
                            .child(t!("time.wall").to_string()),
                    )
                    .child(div().text(Text::Hero).child(hero))
                    .child(div().text(Text::Data).child(b.lanes[0].agent_type.clone())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(split_bar(&wall.value, wall.value.wall_ms, 34., t))
                    .child(div().flex().gap(px(16.)).children(parts)),
            )
    }

    fn render_controls(&self, b: &RunBreakdown, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let run = (b.start, b.end);
        let whole = self.view.is_whole(run);
        let fitted = self.fitted(b);
        let show_fit_sel = self.sel.is_some() && fitted.is_some_and(|v| v != self.view);
        let this = cx.entity();
        let small = |id: &'static str, label: String, enabled: bool, f: Rc<dyn Fn(&mut App)>| {
            let el = div()
                .id(id)
                .h(px(24.))
                .min_w(px(24.))
                .px(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(t.ink_muted)
                .bg(t.board)
                .text(Text::Data)
                .child(label);
            if enabled {
                el.cursor_pointer()
                    .hover(|s| s.border_color(t.label))
                    .on_click(move |_, _, cx| f(cx))
            } else {
                el.opacity(0.45)
            }
        };
        let fit_label = if show_fit_sel {
            Some(t!("run.fit_selection").to_string())
        } else if !whole {
            Some(t!("run.fit_run").to_string())
        } else {
            None
        };
        let (e1, e2, e3) = (this.clone(), this.clone(), this.clone());
        div()
            .flex()
            .gap(px(8.))
            .children(fit_label.map(|l| {
                small(
                    "run-fit",
                    l,
                    true,
                    Rc::new(move |cx| {
                        e1.update(cx, |v, cx| {
                            if show_fit_sel {
                                v.fit_selection(cx)
                            } else {
                                v.fit_run(cx)
                            }
                        })
                    }),
                )
            }))
            .child(
                div()
                    .flex()
                    .child(small(
                        "run-zoom-out",
                        "−".into(),
                        !whole,
                        Rc::new(move |cx| {
                            e2.update(cx, |v, cx| v.zoom_by(timeline::ZOOM_STEP, cx))
                        }),
                    ))
                    .child(small(
                        "run-zoom-in",
                        "+".into(),
                        self.view.len > timeline::MIN_VIEW_MS,
                        Rc::new(move |cx| {
                            e3.update(cx, |v, cx| v.zoom_by(1.0 / timeline::ZOOM_STEP, cx))
                        }),
                    )),
            )
    }

    /// The name column's width: the user's or the default, fitted to the
    /// room the last frame had.
    fn name_width(&self, b: &RunBreakdown, cx: &App) -> f32 {
        let split = pane::run_names(!b.spawn_path.is_empty());
        let stored = split.stored(cx);
        let plot = f32::from(self.plot.get().size.width);
        let w = if plot > 0. && self.names_drawn.get() > 0. {
            split.fit(stored, self.names_drawn.get() + plot)
        } else {
            stored
        };
        self.names_drawn.set(w);
        w
    }

    fn render_timeline(&self, b: &Arc<RunBreakdown>, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let names = pane::run_names(!b.spawn_path.is_empty());
        let name_w = self.name_width(b, cx);
        let run = (b.start, b.end);
        let zoomed = !self.view.is_whole(run);
        let show_overview = zoomed || b.calls > LONG_RUN_CALLS;
        let rows = self.rows(b);
        let deepest = b.spawn_path.last().copied();

        let mut body = div()
            .flex_1()
            .min_h_0()
            .px(space::PANEL_PAD)
            .pt(px(10.))
            .flex()
            .flex_col();

        if !b.spawn_path.is_empty() {
            let mut path = div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .pb(px(8.))
                .text(Text::Data)
                .child(
                    div()
                        .text_color(t.ink_muted)
                        .child(t!("run.spawn_path").to_string()),
                );
            for (i, &l) in b.spawn_path.iter().enumerate() {
                if i > 0 {
                    path = path.child(div().text_color(t.ink_muted).child("/"));
                }
                let last = i + 1 == b.spawn_path.len();
                path = path.child(
                    div()
                        .text_color(if last { t.readout } else { t.ink })
                        .child(lane_name(&b.lanes[l])),
                );
            }
            body = body.child(path);
        }

        if show_overview {
            let h = if b.calls > LONG_RUN_CALLS { 46.0 } else { 28.0 };
            body = body.child(
                div()
                    .flex()
                    .h(px(h))
                    .mb(px(6.))
                    .child(
                        div()
                            .w(px(name_w))
                            .flex_none()
                            .text(Text::Data)
                            .text_color(t.ink_muted)
                            .child(t!("run.whole_run").to_string()),
                    )
                    .child(
                        div()
                            .id("run-overview")
                            .flex_1()
                            .h_full()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|v, e: &MouseDownEvent, _, cx| v.press_overview(e, cx)),
                            )
                            .child(overview_canvas(
                                b.clone(),
                                self.view,
                                *t,
                                self.overview.clone(),
                            )),
                    ),
            );
        }

        // The axis stays put while the rows scroll.
        let drag = match self.drag {
            Some(Drag::Range { from_x, to_x, .. }) if (to_x - from_x).abs() >= DRAG_PX => {
                Some((from_x.min(to_x), from_x.max(to_x)))
            }
            _ => None,
        };
        body = body.child(
            div()
                .flex()
                .h(px(AXIS_H))
                .child(div().w(px(name_w)).flex_none())
                .child(
                    div()
                        .id("run-axis")
                        .flex_1()
                        .h_full()
                        .cursor_crosshair()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|v, e: &MouseDownEvent, _, cx| v.press_row(None, e, cx)),
                        )
                        .child(axis_canvas(run, self.view, *t, drag)),
                ),
        );

        // ScrollHandle indexes direct children, including newly expanded tools.
        let list = rows
            .into_iter()
            .enumerate()
            .map(|(ix, row)| self.render_row(b, row, ix, name_w, deepest, drag, cx))
            .collect::<Vec<_>>();
        let grid_plot = self.plot.clone();
        body = body.child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(name_w))
                        .right_0()
                        .child(grid_canvas(run, self.view, *t, drag, grid_plot)),
                )
                .child(
                    div()
                        .id("run-rows")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.rows_scroll)
                        .flex()
                        .flex_col()
                        .on_scroll(cx.listener(|v, e: &ScrollEvent, w, cx| v.scroll(e, w, cx)))
                        .children(list)
                        // Empty space below the rows clears the selection.
                        .child(
                            div()
                                .id("run-rows-below")
                                .flex_1()
                                .min_h(px(24.))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|v, e: &MouseDownEvent, _, cx| {
                                        v.press_row(None, e, cx)
                                    }),
                                ),
                        ),
                )
                // The separator between the names and the plot.
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(name_w))
                        .w(px(0.))
                        .child(names.handle()),
                ),
        );
        let body = names.track(body, space::PANEL_PAD);

        RUN_TOKENS
            .other(panel(t))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(36.))
                    .flex_none()
                    .px(space::PANEL_PAD)
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(t.frame)
                    .child(heading(t!("run.timeline"), t))
                    .child(self.render_controls(b, cx)),
            )
            .child(body)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_row(
        &self,
        b: &Arc<RunBreakdown>,
        row: Row,
        ix: usize,
        name_w: f32,
        deepest: Option<usize>,
        drag: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let lane_ix = row.lane();
        let lane = &b.lanes[lane_ix];
        let agent = lane.agent;
        let level = lane.depth.min(MAX_INDENT_LEVEL - 1);
        let indent = level as f32 * INDENT;
        let subject = self.title.clone();
        let name: AnyElement = match row {
            Row::Agent(l) => {
                let has_tools = !lane.tools.is_empty();
                let open = self.open.contains(&l);
                let wall = format::duration(lane.wall.value);
                let wall_req = SourceRequest {
                    occurrences: Default::default(),
                    what: t!("time.wall").to_string(),
                    subject: format!("{} · {}", lane_name(lane), subject),
                    value: wall.clone(),
                    sources: lane.wall.sources.clone().into(),
                    marks: MARK_TIME,
                };
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(4. + indent))
                    .pr(px(10.))
                    .child(
                        div()
                            .id(("run-tri", l))
                            .w(px(12.))
                            .flex_none()
                            .text(Text::Caption)
                            .text_color(t.ink_muted)
                            .when(has_tools, |d| {
                                d.cursor_pointer()
                                    .on_click(cx.listener(move |v, _, _, cx| v.toggle(l, cx)))
                                    .child(if open { "▾" } else { "▸" })
                            }),
                    )
                    .when(lane.depth >= MAX_INDENT_LEVEL, |d| {
                        d.child(
                            div()
                                .text(Text::Caption)
                                .text_color(t.ink_muted)
                                .child(lane.depth.to_string()),
                        )
                    })
                    .child(
                        div()
                            .id(("run-name", l))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.sel = Some(Sel::Agent(l));
                                nav::go(
                                    nav::Page::Lifetime {
                                        session_id: v.session_id.clone(),
                                        title: v.title.clone(),
                                        agent,
                                        step: None,
                                        flag: None,
                                        item: None,
                                    },
                                    cx,
                                );
                                v.tab = TokenTab::Findings;
                                v.detail_open = false;
                                cx.notify();
                            }))
                            .child(lane_name(lane)),
                    )
                    .child(div().flex_none().text(Text::Data).child(number(
                        ("run-lane-wall", l),
                        wall,
                        Some(wall_req),
                        false,
                        t,
                    )))
                    .into_any_element()
            }
            Row::Tool(_, ti) => {
                let tool = &lane.tools[ti];
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .pl(px(4. + indent + 18.))
                    .pr(px(10.))
                    .text(Text::Data)
                    .text_color(t.ink_muted)
                    .child(div().flex_1().min_w_0().truncate().child(tool.name.clone()))
                    .child(div().flex_none().child(format::count(tool.count as u64)))
                    .into_any_element()
            }
        };

        let sel = self.sel.clone().filter(|s| s.lane() == lane_ix);
        let agent_selected = matches!(sel, Some(Sel::Agent(_))) && matches!(row, Row::Agent(_));
        let highlight =
            agent_selected || (deepest == Some(lane_ix) && matches!(row, Row::Agent(_)));

        let canvas_el = row_canvas(b.clone(), row, self.view, *t, sel, drag);
        div()
            .id(("run-row", ix))
            .group(ROW_GROUP)
            .h(px(row.height()))
            .flex_none()
            .flex()
            .when(highlight, |d| d.bg(t.soft_hl))
            .child(div().w(px(name_w)).flex_none().h_full().child(name))
            .child(
                div()
                    .id(("run-plot", ix))
                    .flex_1()
                    .h_full()
                    .relative()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            v.press_row(Some(row), e, cx)
                        }),
                    )
                    .child(canvas_el),
            )
            .into_any_element()
    }

    fn render_tokens(&self, b: &RunBreakdown, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let tab = |id: &'static str, key: &str, which: TokenTab| {
            let on = self.tab == which;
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
                    v.tab = which;
                    cx.notify();
                }))
                .child(t!(key).to_string().to_uppercase())
        };
        let mut head = div()
            .h(px(36.))
            .flex_none()
            .px(space::PANEL_PAD)
            .flex()
            .gap(px(24.))
            .border_b_1()
            .border_color(t.frame)
            .child(tab("run-findings", "nav.findings", TokenTab::Findings))
            .child(tab(
                "run-tab-agent",
                "run.tab_per_agent",
                TokenTab::PerAgent,
            ))
            .child(tab("run-tab-turn", "run.tab_per_turn", TokenTab::PerTurn));

        let mut table = div()
            .id("run-tokens")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .px(space::PANEL_PAD)
            .pb(px(6.))
            .flex()
            .flex_col();
        match self.tab {
            TokenTab::Findings => {
                let lane = self.sel.as_ref().map(|sel| &b.lanes[sel.lane()]);
                let scope = lane.map(|l| l.agent);
                if let Some(l) = lane {
                    head = head.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(space::GAP)
                            .child(div().truncate().text(Text::Data).child(lane_name(l)))
                            .child(button(
                                "all-run-agents",
                                t!("scope.all"),
                                ButtonKind::Outline,
                                true,
                                t,
                                cx.listener(|v, _, _, cx| {
                                    v.sel = None;
                                    v.detail_open = false;
                                    cx.notify();
                                }),
                            )),
                    );
                }
                let rows = self.inspection.get(&scope).cloned().unwrap_or_default();
                let list = gpui::uniform_list(
                    ("inspection", scope.map_or(0, |i| i + 1)),
                    rows.len(),
                    move |range, _, _| {
                        range
                            .map(|i| {
                                let req = rows[i].as_ref();
                                if req.sources.is_empty() {
                                    return div()
                                        .h(px(32.))
                                        .flex()
                                        .items_center()
                                        .px(space::PANEL_PAD)
                                        .bg(t.soft_hl)
                                        .text(Text::Data)
                                        .child(req.value.clone())
                                        .into_any_element();
                                }
                                div()
                                    .group(ROW_GROUP)
                                    .h(px(32.))
                                    .px(space::PANEL_PAD)
                                    .flex()
                                    .items_center()
                                    .gap(space::GAP)
                                    .text(Text::Data)
                                    .border_b_1()
                                    .border_color(t.rule)
                                    .child(
                                        div()
                                            .w(px(190.))
                                            .flex_none()
                                            .truncate()
                                            .text_color(t.ink_muted)
                                            .child(req.subject.clone()),
                                    )
                                    .child(div().flex_1().min_w_0().truncate().child(number(
                                        ("inspect", i),
                                        req.value.clone(),
                                        Some(req.clone()),
                                        false,
                                        t,
                                    )))
                                    .into_any_element()
                            })
                            .collect()
                    },
                )
                .size_full();
                table = div().id("run-inspect").flex_1().min_h_0().child(list);
            }
            TokenTab::PerAgent => {
                let max = b
                    .lanes
                    .iter()
                    .map(|l| l.tokens.value.total())
                    .max()
                    .unwrap_or(1);
                let sort = self.token_sort[TokenTab::PerAgent.ix()];
                table = table.child(token_head("common.agent", TokenTab::PerAgent, sort, t, cx));
                let keys = b
                    .lanes
                    .iter()
                    .map(|l| (None, lane_name(l).to_lowercase()))
                    .collect();
                let rows: Vec<_> = b.lanes.iter().map(|l| (&l.tokens, l.estimate)).collect();
                for i in token_order(sort, keys, &rows) {
                    let l = &b.lanes[i];
                    // Spawn order shows nesting; a sorted list does not.
                    let indent = if sort.is_none() {
                        l.depth.min(MAX_INDENT_LEVEL) as f32 * 12.
                    } else {
                        0.
                    };
                    let name = div()
                        .flex()
                        .gap(px(8.))
                        .pl(px(indent))
                        .child(lane_name(l))
                        .child(div().text_color(t.ink_muted).child(short_models(&l.models)));
                    table = table.child(token_row(
                        ("run-tok-agent", i),
                        name.into_any_element(),
                        &l.tokens,
                        l.estimate,
                        max,
                        &format!("{} · {}", lane_name(l), self.title),
                        false,
                        t,
                    ));
                }
                table = table.child(token_row(
                    ("run-tok-all", 0),
                    div()
                        .child(t!("run.all_agents").to_string())
                        .into_any_element(),
                    &b.tokens,
                    b.estimate,
                    0,
                    &self.title,
                    true,
                    t,
                ));
            }
            TokenTab::PerTurn => {
                let l = &b.lanes[self.sel.as_ref().map_or(0, Sel::lane)];
                let sort = self.token_sort[TokenTab::PerTurn.ix()];
                let max = l
                    .turns
                    .iter()
                    .map(|x| x.tokens.value.total())
                    .max()
                    .unwrap_or(1);
                table = table
                    .child(
                        div()
                            .pt(px(10.))
                            .text(Text::Data)
                            .text_color(t.ink_muted)
                            .child(t!("run.per_turn_agent", agent = lane_name(l)).to_string()),
                    )
                    .child(token_head("run.turn", TokenTab::PerTurn, sort, t, cx));
                let keys = l
                    .turns
                    .iter()
                    .map(|x| (Some(x.number as u64), String::new()))
                    .collect();
                let rows: Vec<_> = l.turns.iter().map(|x| (&x.tokens, x.estimate)).collect();
                for i in token_order(sort, keys, &rows) {
                    let turn = &l.turns[i];
                    let tools = if turn.tools.is_empty() {
                        t!("run.no_calls").to_string()
                    } else {
                        turn.tools.join(", ")
                    };
                    let name = div()
                        .flex()
                        .gap(px(10.))
                        .min_w_0()
                        .child(div().flex_none().child(turn.number.to_string()))
                        .child(div().min_w_0().truncate().child(tools));
                    table = table.child(token_row(
                        ("run-tok-turn", i),
                        name.into_any_element(),
                        &turn.tokens,
                        turn.estimate,
                        max,
                        &format!("{} · {}", lane_name(l), self.title),
                        false,
                        t,
                    ));
                }
            }
        }
        RUN_TOKENS
            .sized(panel(t), cx)
            .flex()
            .flex_col()
            .child(head)
            .child(table)
    }
}

// ---- free helpers -----------------------------------------------------------

pub(crate) fn finding_text(f: &Finding) -> String {
    let target = f.target.replace('\u{1f}', " ").replace(['\n', '\r'], " ");
    let ms = format::duration(f.ms as i64);
    match f.kind {
        Kind::Cache => t!(
            "inspect.cache",
            tokens = f.tokens,
            count = f.count,
            target = target
        ),
        Kind::Error => t!(
            "inspect.errors",
            tokens = f.tokens,
            count = f.count,
            time = ms,
            target = target
        ),
        Kind::Permission => t!(
            "inspect.permission",
            time = ms,
            count = f.count,
            target = target
        ),
        kind => {
            let label = match kind {
                Kind::Rediscovery => t!("inspect.rediscovery"),
                Kind::Overlap => t!("inspect.overlap"),
                _ => t!("inspect.repeated"),
            };
            t!(
                "inspect.duplicate",
                label = label,
                time = ms,
                count = f.count,
                target = target
            )
        }
    }
    .to_string()
}

fn metric_text(r: Ratio, value: f64) -> String {
    match r {
        Ratio::TokensPerCall => format!("{value:.1}"),
        Ratio::HandbackPerToken => format!("{value:.5}"),
        _ => format!("{:.2}%", value * 100.),
    }
}

fn fact_text(f: &Fact) -> String {
    match f {
        Fact::SerialMs(ms) => t!("inspect.serial", time = format::duration(*ms)),
        Fact::Context { read, change } => t!(
            "inspect.context",
            read = read,
            delta = format!("{change:+}")
        ),
        Fact::Delegation { chars, tokens } => {
            t!("inspect.delegation", chars = chars, tokens = tokens)
        }
        Fact::Result { tool, chars } => t!("inspect.result", tool = tool, chars = chars),
        Fact::Compactions(n) => t!("inspect.compactions", count = n),
    }
    .to_string()
}

// Each row and its evidence are shared between the full list and one lane.
type Inspection = BTreeMap<Option<usize>, Arc<Vec<Arc<SourceRequest>>>>;
fn inspection(report: &Report, session: &str, names: &BTreeMap<usize, String>) -> Inspection {
    let mut lists: BTreeMap<_, Vec<Arc<SourceRequest>>> =
        names.keys().map(|&i| (Some(i), vec![])).collect();
    lists.insert(None, vec![]);
    let mut rows = Vec::new();
    let section = |key: &str| SourceRequest {
        occurrences: Default::default(),
        subject: String::new(),
        what: String::new(),
        value: t!(key).to_string(),
        sources: Default::default(),
        marks: &[],
    };
    let mut append = |rows: Vec<(usize, SourceRequest)>, header: Option<&str>| {
        let mut seen = HashSet::new();
        for (agent, req) in rows {
            let req = Arc::new(req);
            for scope in [None, Some(agent)] {
                let list = lists.entry(scope).or_default();
                if let Some(key) = header
                    && seen.insert(scope)
                {
                    list.push(Arc::new(section(key)));
                }
                list.push(req.clone());
            }
        }
        if header.is_none() {
            for (scope, list) in &mut lists {
                if list.is_empty() {
                    list.push(Arc::new(section(if scope.is_some() {
                        "scope.empty"
                    } else {
                        "inspect.empty"
                    })));
                }
            }
        }
    };
    for (m, f) in report.ranked(session) {
        rows.push((
            m.index,
            SourceRequest {
                occurrences: f.occurrences.clone().into(),
                subject: names[&m.index].clone(),
                what: t!("nav.findings").to_string(),
                value: finding_text(f),
                sources: f.sources.clone().into(),
                marks: match f.kind {
                    Kind::Cache => MARK_TOKENS,
                    Kind::Error => &["is_error", "timestamp"],
                    _ => MARK_TIME,
                },
            },
        ));
    }
    append(rows, None);
    let mut rows = Vec::new();
    let members: Vec<_> = report
        .members
        .iter()
        .filter(|m| m.session == session)
        .collect();
    for m in &members {
        let subject = t!(
            "inspect.subject",
            agent = &names[&m.index],
            group = &m.group
        )
        .to_string();
        for (&key, current) in &m.ratios {
            let what = t!(match key {
                Ratio::CacheHit => "inspect.hit",
                Ratio::WaitShare => "inspect.wait",
                Ratio::RepeatShare => "inspect.repeat",
                Ratio::ErrorShare => "inspect.error",
                Ratio::TokensPerCall => "inspect.per_call",
                Ratio::HandbackPerToken => "inspect.efficiency",
                Ratio::PeakShare => "inspect.peak",
            })
            .to_string();
            let mut sources = current.sources.clone();
            let comparison = if let Some(base) = report.baseline(m, key) {
                sources.extend(base.sources);
                t!(
                    "inspect.baseline",
                    median = metric_text(key, base.value.median),
                    high = metric_text(key, base.value.p90),
                    n = base.value.n
                )
            } else {
                t!("inspect.no_history")
            };
            rows.push((
                m.index,
                SourceRequest {
                    occurrences: Default::default(),
                    subject: subject.clone(),
                    what: what.clone(),
                    value: t!(
                        "inspect.ratio",
                        name = what,
                        current = metric_text(key, current.value),
                        comparison = comparison
                    )
                    .to_string(),
                    sources: sources.into(),
                    marks: &[],
                },
            ));
        }
    }
    append(rows, Some("inspect.ratios"));
    let mut rows = Vec::new();
    for m in members {
        for fact in &m.measures {
            rows.push((
                m.index,
                SourceRequest {
                    occurrences: Default::default(),
                    subject: names[&m.index].clone(),
                    what: t!("inspect.measures").to_string(),
                    value: match &fact.value {
                        Fact::Context { read, .. } if fact.sources.len() == 1 => {
                            t!("inspect.initial", read = read).to_string()
                        }
                        other => fact_text(other),
                    },
                    sources: fact.sources.clone().into(),
                    marks: &[],
                },
            ));
        }
    }
    append(rows, Some("inspect.facts"));
    lists
        .into_iter()
        .map(|(scope, rows)| (scope, Arc::new(rows)))
        .collect()
}

pub(crate) fn lane_name(l: &Lane) -> String {
    match l.ordinal {
        Some(n) => format!("{} #{n}", l.agent_type),
        None => l.agent_type.clone(),
    }
}

/// `claude-opus-5-5` reads as `opus-5-5`, as in the mockups.
pub(crate) fn short_models(models: &[String]) -> String {
    models
        .iter()
        .map(|m| m.strip_prefix("claude-").unwrap_or(m))
        .collect::<Vec<_>>()
        .join(", ")
}

fn wait_label(kind: WaitKind, ms: i64) -> String {
    let time = format::duration(ms);
    match kind {
        WaitKind::User => t!("run.waiting_on_user", time = time),
        WaitKind::Permission => t!("run.waiting_on_permission", time = time),
        WaitKind::Coordinator => t!("run.waiting_on_coordinator", time = time),
        WaitKind::Subagent => t!("run.waiting_on_subagent", time = time),
    }
    .to_string()
}

/// The calls of tool `ti` in a lane, grouped where their bars would touch.
fn tool_groups(lane: &Lane, ti: usize, view: View, w: f32) -> Vec<timeline::Group> {
    let name = &lane.tools[ti].name;
    timeline::merge(
        lane.calls
            .iter()
            .enumerate()
            .filter(|(_, c)| &c.name == name)
            .filter_map(|(i, c)| {
                timeline::bar_x(c.start, c.end, view, w, 2.0).map(|(a, b)| (i, a, b))
            }),
    )
}

/// The title of a segment in an agent row, and its time.
fn bar_text(lane: &Lane, s: &Segment) -> (String, Vec<String>) {
    let ms = s.end - s.start;
    match &s.category {
        Category::Model => (t!("time.model").to_string(), vec![format::duration(ms)]),
        Category::Other => (t!("time.other").to_string(), vec![format::duration(ms)]),
        Category::Waiting(k) => (wait_label(*k, ms), Vec::new()),
        Category::Tool(name) => {
            // The open call that gave the segment its category.
            let call = lane
                .calls
                .iter()
                .filter(|c| &c.name == name && c.start <= s.start && c.end >= s.end)
                .min_by_key(|c| c.start);
            let title = call
                .map(|c| format::one_line(&c.target).to_string())
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| name.clone());
            (title, vec![format!("{name}  {}", format::duration(ms))])
        }
    }
}

/// The kind of a wait, without its time.
fn wait_kind(kind: WaitKind) -> String {
    match kind {
        WaitKind::User => t!("detail.wait_user"),
        WaitKind::Permission => t!("detail.wait_permission"),
        WaitKind::Coordinator => t!("detail.wait_coordinator"),
        WaitKind::Subagent => t!("detail.wait_subagent"),
    }
    .to_string()
}

/// A call's target on one line, or its tool when it has none.
pub(crate) fn call_title(c: &Call) -> String {
    Some(format::one_line(&c.target))
        .filter(|x| !x.is_empty())
        .map(|x| crate::widgets::clip(x, 90).to_string())
        .unwrap_or_else(|| c.name.clone())
}

/// A call's times, target and outcome, for the detail pane.
pub(crate) fn call_facts(
    c: &Call,
    when: &dyn Fn(Ts, Ts) -> Vec<(String, String)>,
) -> Vec<(String, String)> {
    let k = |key: &str| t!(key).to_string();
    let mut facts = when(c.start, c.end);
    if !c.target.is_empty() {
        facts.push((k("detail.target"), c.target.clone()));
    }
    let result = if !c.has_result {
        k("run.no_result")
    } else if c.is_error {
        k("run.call_error")
    } else {
        k("detail.returned")
    };
    facts.push((k("detail.result"), result));
    if c.asked_user {
        facts.push((k("detail.permission"), k("detail.asked_user")));
    }
    facts
}

/// The lines behind a call: its `tool_use` line, then its result line, which
/// also holds the permission answer when the user was asked.
pub(crate) fn call_lines(c: &Call) -> Vec<(String, micromanage_core::source::LineRef)> {
    c.sources
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let label = match i {
                0 => t!("detail.line_tool_use"),
                _ if c.asked_user => t!("detail.line_result_permission"),
                _ => t!("detail.line_tool_result"),
            };
            (label.to_string(), s.at.clone())
        })
        .collect()
}

const TOKEN_COLS: [(&str, f32); 6] = [
    ("tokens.input", 100.),
    ("tokens.cache_read", 120.),
    ("tokens.cache_write", 120.),
    ("tokens.output", 120.),
    ("tokens.thinking", 120.),
    ("tokens.estimate", 90.),
];
const TOKENS_COL: f32 = 290.;
/// The narrowest the token tables get: a 180 px name column, the fixed
/// columns and the row padding. A narrower panel scrolls sideways, as when
/// the detail pane is open.
const TOKEN_TABLE_MIN: f32 = 180.
    + TOKENS_COL
    + TOKEN_COLS[0].1
    + TOKEN_COLS[1].1
    + TOKEN_COLS[2].1
    + TOKEN_COLS[3].1
    + TOKEN_COLS[4].1
    + TOKEN_COLS[5].1
    + 20.;
const TOKEN_BAR: f32 = 180.;

/// Column 0 is the agent or turn, 1 is tokens, then [`TOKEN_COLS`] in order.
type SortKey = (Option<u64>, String);

/// The sort key of a row in column `col`. Missing values sort lowest, and a
/// partial estimate counts as missing, as it is not shown.
fn token_key(col: usize, name: &SortKey, tk: &Tokens, e: Estimate) -> SortKey {
    let n = |v: u64| (Some(v), String::new());
    match col {
        0 => name.clone(),
        1 => n(tk.total()),
        2 => n(tk.input),
        3 => n(tk.cache_read),
        4 => n(tk.cache_write),
        5 => n(tk.output),
        6 => (tk.thinking, String::new()),
        _ => (
            (e.unpriced == 0).then(|| (e.dollars * 1e6).round() as u64),
            String::new(),
        ),
    }
}

/// The order rows are shown in: as given, or sorted on one column. Ties keep
/// the given order, so the result is always the same.
fn token_order(
    sort: Option<(usize, ColumnSort)>,
    names: Vec<SortKey>,
    rows: &[(&Traced<Tokens>, Estimate)],
) -> Vec<usize> {
    let mut ix: Vec<usize> = (0..rows.len()).collect();
    let Some((col, dir)) = sort.filter(|(_, d)| *d != ColumnSort::Default) else {
        return ix;
    };
    let keys: Vec<SortKey> = rows
        .iter()
        .zip(&names)
        .map(|((tk, e), name)| token_key(col, name, &tk.value, *e))
        .collect();
    ix.sort_by(|&a, &b| {
        let o = keys[a].cmp(&keys[b]);
        let o = if dir == ColumnSort::Descending {
            o.reverse()
        } else {
            o
        };
        o.then(a.cmp(&b))
    });
    ix
}

/// Off, then descending, then ascending, as in the other tables.
fn next_sort(cur: Option<(usize, ColumnSort)>, col: usize) -> Option<(usize, ColumnSort)> {
    match cur {
        Some((c, ColumnSort::Descending)) if c == col => Some((col, ColumnSort::Ascending)),
        Some((c, ColumnSort::Ascending)) if c == col => None,
        _ => Some((col, ColumnSort::Descending)),
    }
}

fn token_head(
    first: &str,
    tab: TokenTab,
    sort: Option<(usize, ColumnSort)>,
    t: &Colours,
    cx: &mut Context<RunView>,
) -> impl IntoElement {
    let ink = t.ink;
    let head_cell = |col: usize, key: &str, w: Option<f32>, right: bool| {
        let dir = sort.filter(|(c, _)| *c == col).map(|(_, d)| d);
        let (icon, on) = match dir {
            Some(ColumnSort::Ascending) => (IconName::SortAscending, true),
            Some(ColumnSort::Descending) => (IconName::SortDescending, true),
            _ => (IconName::ChevronsUpDown, false),
        };
        let el = div()
            .id(("run-tok-head", tab.ix() * 16 + col))
            .flex()
            .items_center()
            .gap(px(4.))
            .cursor_pointer()
            .hover(move |s| s.text_color(ink))
            .when(on, |d| d.text_color(ink))
            .on_click(cx.listener(move |v, _, _, cx| {
                let s = &mut v.token_sort[tab.ix()];
                *s = next_sort(*s, col);
                cx.notify();
            }))
            .child(t!(key).to_string())
            .child(
                div()
                    .when(!on, |d| d.opacity(0.5))
                    .child(Icon::new(icon).size_3()),
            );
        match w {
            Some(w) => div()
                .w(px(w))
                .flex_none()
                .flex()
                .when(right, |d| d.justify_end())
                .child(el),
            None => div().flex_1().min_w_0().flex().child(el),
        }
    };
    let mut row = div()
        .h(px(27.))
        .min_w(px(TOKEN_TABLE_MIN))
        .flex_none()
        .flex()
        .items_end()
        .pb(px(4.))
        .px(px(10.))
        .border_b_1()
        .border_color(t.rule)
        .text(Text::Caption)
        .text_color(t.ink_muted)
        .child(head_cell(0, first, None, false))
        .child(head_cell(1, "tokens.total", Some(TOKENS_COL), false));
    for (i, (k, w)) in TOKEN_COLS.iter().enumerate() {
        row = row.child(head_cell(i + 2, k, Some(*w), true));
    }
    row
}

#[allow(clippy::too_many_arguments)]
fn token_row(
    id: (&'static str, usize),
    name: AnyElement,
    tk: &Traced<Tokens>,
    estimate: Estimate,
    max: u64,
    subject: &str,
    total_row: bool,
    t: &Colours,
) -> impl IntoElement {
    let v = tk.value;
    let req = |what: &str, value: String| {
        Some(SourceRequest {
            occurrences: Default::default(),
            what: t!(what).to_string(),
            subject: subject.to_string(),
            value,
            sources: tk.sources.clone().into(),
            marks: MARK_TOKENS,
        })
    };
    let cell = |w: f32, e: AnyElement| div().w(px(w)).flex_none().flex().justify_end().child(e);
    let num = |col: usize, what: &str, n: u64| {
        let s = format::count(n);
        number(
            (SharedString::from(format!("{}-{col}", id.0)), id.1),
            s.clone(),
            req(what, s),
            false,
            t,
        )
    };
    let thinking = match v.thinking {
        Some(n) => num(4, "tokens.thinking", n),
        None => div()
            .text_color(t.ink_muted)
            .child(t!("run.thinking_missing").to_string())
            .into_any_element(),
    };
    let dollars = if estimate.unpriced == 0 {
        format::dollars(estimate.dollars)
    } else {
        String::new()
    };
    let total = v.total();
    let bar_w = if max > 0 {
        (total as f64 / max as f64 * TOKEN_BAR as f64) as f32
    } else {
        0.0
    };
    let muted = t.ink_muted;
    div()
        .id(id)
        .group(ROW_GROUP)
        .h(px(27.))
        .min_w(px(TOKEN_TABLE_MIN))
        .flex_none()
        .flex()
        .items_center()
        .px(px(10.))
        .when(!total_row, |d| d.border_b_1().border_color(t.rule))
        .when(total_row, |d| d.border_t_1().border_color(t.frame))
        .hover(|s| s.bg(t.ground))
        .text(Text::Data)
        .child(div().flex_1().min_w_0().child(name))
        .child(
            div()
                .w(px(TOKENS_COL))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(cell(100., num(9, "tokens.total", total)))
                .when(!total_row, |d| {
                    d.child(
                        div()
                            .w(px(bar_w.max(1.0)))
                            .h(px(12.))
                            .bg(Rgba { a: 0.5, ..muted }),
                    )
                }),
        )
        .child(cell(TOKEN_COLS[0].1, num(0, "tokens.input", v.input)))
        .child(cell(
            TOKEN_COLS[1].1,
            num(1, "tokens.cache_read", v.cache_read),
        ))
        .child(cell(
            TOKEN_COLS[2].1,
            num(2, "tokens.cache_write", v.cache_write),
        ))
        .child(cell(TOKEN_COLS[3].1, num(3, "tokens.output", v.output)))
        .child(cell(TOKEN_COLS[4].1, thinking))
        .child(cell(
            TOKEN_COLS[5].1,
            div().text_color(muted).child(dollars).into_any_element(),
        ))
}

// ---- painting ---------------------------------------------------------------

fn text_run(len: usize, colour: Rgba) -> TextRun {
    TextRun {
        len,
        font: font(UI_FONT),
        color: colour.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// Shapes a caption-size line.
fn shape(text: String, colour: Rgba, window: &mut Window) -> gpui::ShapedLine {
    let (size, _) = Text::Caption.size();
    let len = text.len();
    window
        .text_system()
        .shape_line(text.into(), size, &[text_run(len, colour)], None)
}

fn paint_line(
    line: &gpui::ShapedLine,
    x: f32,
    y: f32,
    origin: gpui::Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let (_, lh) = Text::Caption.size();
    let _ = line.paint(
        point(origin.x + px(x), origin.y + px(y)),
        lh,
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

fn rect(origin: gpui::Point<Pixels>, x0: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(origin.x + px(x0), origin.y + px(y)),
        size(px(w), px(h)),
    )
}

fn paint_grid(run: (Ts, Ts), view: View, t: &Colours, b: Bounds<Pixels>, window: &mut Window) {
    let w = f32::from(b.size.width);
    for k in timeline::ticks(run, view, w, 40.0) {
        let x = k.x.clamp(0.0, w - 1.0);
        window.paint_quad(fill(
            rect(b.origin, x, 0.0, 1.0, f32::from(b.size.height)),
            t.rule,
        ));
    }
}

fn paint_drag(drag: Option<(f32, f32)>, t: &Colours, b: Bounds<Pixels>, window: &mut Window) {
    if let Some((x0, x1)) = drag {
        let w = f32::from(b.size.width);
        let (x0, x1) = (x0.clamp(0.0, w), x1.clamp(0.0, w));
        window.paint_quad(fill(
            rect(b.origin, x0, 0.0, x1 - x0, f32::from(b.size.height)),
            Rgba {
                a: 0.18,
                ..t.fill_hl
            },
        ));
    }
}

fn grid_canvas(
    run: (Ts, Ts),
    view: View,
    t: Colours,
    drag: Option<(f32, f32)>,
    plot: Rc<Cell<Bounds<Pixels>>>,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            if plot.get().size.width != bounds.size.width {
                window.refresh();
            }
            plot.set(bounds);
        },
        move |bounds, _, window, _| {
            paint_grid(run, view, &t, bounds, window);
            paint_drag(drag, &t, bounds, window);
        },
    )
    .size_full()
}

fn axis_canvas(
    run: (Ts, Ts),
    view: View,
    t: Colours,
    drag: Option<(f32, f32)>,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, cx| {
            let w = f32::from(b.size.width);
            paint_drag(drag, &t, b, window);
            for k in timeline::ticks(run, view, w, 40.0) {
                let line = shape(format::duration(k.since_start), t.ink_muted, window);
                let lw = f32::from(line.width());
                let x = match k.align {
                    Align::Left => k.x.max(0.0),
                    Align::Centre => k.x - lw / 2.0,
                    Align::Right => k.x.min(w) - lw,
                };
                paint_line(
                    &line,
                    x.clamp(0.0, (w - lw).max(0.0)),
                    2.0,
                    b.origin,
                    window,
                    cx,
                );
            }
        },
    )
    .size_full()
}

fn overview_canvas(
    b: Arc<RunBreakdown>,
    view: View,
    t: Colours,
    cell: Rc<Cell<Bounds<Pixels>>>,
) -> impl IntoElement {
    canvas(
        move |bounds, _, _| cell.set(bounds),
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let whole = View::whole((b.start, b.end));
            let max = b.overview.iter().copied().max().unwrap_or(0).max(1);
            let bucket = b.overview_bucket_ms;
            for (i, &n) in b.overview.iter().enumerate() {
                if n == 0 {
                    continue;
                }
                let s = b.start + i as i64 * bucket;
                let x0 = whole.x(s, w);
                let x1 = whole.x((s + bucket).min(b.end), w);
                let bh = (n as f32 / max as f32 * (h - 4.0)).max(2.0);
                let inside = s + bucket > view.start && s < view.end();
                let colour = if inside {
                    t.fill_hl
                } else {
                    Rgba { a: 0.16, ..t.ink }
                };
                window.paint_quad(fill(
                    rect(
                        bounds.origin,
                        x0,
                        h - 2.0 - bh,
                        (x1 - x0 - 1.0).max(1.0),
                        bh,
                    ),
                    colour,
                ));
            }
            let (x0, x1) = (whole.x(view.start, w), whole.x(view.end(), w));
            let r = rect(bounds.origin, x0, 0.0, (x1 - x0).max(4.0), h);
            window.paint_quad(outline(r, t.ink, BorderStyle::Solid));
        },
    )
    .size_full()
}

fn paint_wait(r: Bounds<Pixels>, t: &Colours, window: &mut Window) {
    window.paint_quad(fill(r, t.soft_wait));
    window.paint_quad(fill(r, pattern_slash(t.fill_wait, 2.0, 7.0)));
    window.paint_quad(outline(r, t.fill_wait, BorderStyle::Solid));
}

fn row_canvas(
    b: Arc<RunBreakdown>,
    row: Row,
    view: View,
    t: Colours,
    sel: Option<Sel>,
    drag: Option<(f32, f32)>,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let o = bounds.origin;
            let lane = &b.lanes[row.lane()];
            let mid = h / 2.0;
            let mut outline_at: Option<Bounds<Pixels>> = None;
            match row {
                Row::Agent(_) => {
                    let tall = |x0: f32, x1: f32| rect(o, x0, mid - 9.0, x1 - x0, 18.0);
                    let sel_bar = match &sel {
                        Some(Sel::Bar { bar, .. }) => Some(*bar),
                        _ => None,
                    };
                    // Paint order: model, waiting, other, tools.
                    let pass = |want: fn(&Category) -> bool| {
                        lane.bars
                            .iter()
                            .enumerate()
                            .filter(move |(_, s)| want(&s.category))
                    };
                    let mut labels: Vec<(f32, f32, WaitKind, i64)> = Vec::new();
                    for (i, s) in pass(|c| matches!(c, Category::Model)) {
                        if let Some((x0, x1)) = timeline::bar_x(s.start, s.end, view, w, 2.0) {
                            window.paint_quad(fill(
                                rect(o, x0, mid - 5.0, x1 - x0, 10.0),
                                t.fill_model,
                            ));
                            if sel_bar == Some(i) {
                                outline_at = Some(tall(x0, x1));
                            }
                        }
                    }
                    for (i, s) in pass(|c| matches!(c, Category::Waiting(_))) {
                        if let Some((x0, x1)) = timeline::bar_x(s.start, s.end, view, w, 2.0) {
                            paint_wait(tall(x0, x1), &t, window);
                            if let Category::Waiting(k) = s.category {
                                labels.push((x0, x1, k, s.end - s.start));
                            }
                            if sel_bar == Some(i) {
                                outline_at = Some(tall(x0, x1));
                            }
                        }
                    }
                    for (i, s) in pass(|c| matches!(c, Category::Other)) {
                        if let Some((x0, x1)) = timeline::bar_x(s.start, s.end, view, w, 4.0) {
                            window.paint_quad(outline(
                                tall(x0, x1),
                                t.ink_muted,
                                BorderStyle::Solid,
                            ));
                            if sel_bar == Some(i) {
                                outline_at = Some(tall(x0, x1));
                            }
                        }
                    }
                    for (i, s) in pass(|c| matches!(c, Category::Tool(_))) {
                        if let Some((x0, x1)) = timeline::bar_x(s.start, s.end, view, w, 2.0) {
                            window.paint_quad(fill(tall(x0, x1), t.fill_tool));
                            if sel_bar == Some(i) {
                                outline_at = Some(tall(x0, x1));
                            }
                        }
                    }
                    // Markers.
                    for m in &lane.from_parent {
                        let x = view.x(m.value, w);
                        if (0.0..=w).contains(&x) {
                            window.paint_quad(fill(rect(o, x - 4.5, mid - 4.5, 9.0, 9.0), t.ink));
                        }
                    }
                    if let Some(hb) = &lane.handback {
                        let x = view.x(hb.value, w);
                        if (0.0..=w).contains(&x) {
                            let r = rect(o, x - 4.5, mid - 4.5, 9.0, 9.0);
                            window.paint_quad(fill(r, t.board));
                            window.paint_quad(outline(r, t.ink, BorderStyle::Solid));
                        }
                    }
                    if let Some(u) = &lane.unfinished {
                        let x = view.x(u.value, w).max(0.0);
                        let mut dx = x;
                        while dx < w {
                            window.paint_quad(fill(
                                rect(o, dx, mid - 1.0, 4.0_f32.min(w - dx), 2.0),
                                t.fill_hl,
                            ));
                            dx += 7.0;
                        }
                        // The dashed amber tag for what the app does not know.
                        let text = t!(
                            "run.not_finished_bar",
                            time = format::duration(u.value - b.start)
                        )
                        .to_string();
                        let line = shape(text, t.readout, window);
                        let lw = f32::from(line.width());
                        let (_, lh) = Text::Caption.size();
                        let lh = f32::from(lh);
                        let tw = lw + 14.0;
                        let tx = if x + 8.0 + tw <= w {
                            x + 8.0
                        } else {
                            (w - tw - 2.0).max(0.0)
                        };
                        let tag = rect(o, tx, mid - lh / 2.0 - 1.0, tw, lh + 2.0);
                        window.paint_quad(fill(tag, t.soft_hl));
                        window.paint_quad(outline(tag, t.fill_hl, BorderStyle::Dashed));
                        paint_line(&line, tx + 7.0, mid - lh / 2.0, o, window, cx);
                    }
                    // Labels on waiting bars: full text, then the time alone.
                    for (x0, x1, k, ms) in labels {
                        let avail = x1 - x0 - 30.0;
                        let full = shape(wait_label(k, ms), t.trace_magenta, window);
                        let line = if f32::from(full.width()) + 8.0 <= avail {
                            Some(full)
                        } else {
                            let short = shape(format::duration(ms), t.trace_magenta, window);
                            (f32::from(short.width()) + 8.0 <= avail).then_some(short)
                        };
                        if let Some(line) = line {
                            let lw = f32::from(line.width());
                            let (_, lh) = Text::Caption.size();
                            let lh = f32::from(lh);
                            let cx_mid = (x0 + x1) / 2.0;
                            window.paint_quad(fill(
                                rect(o, cx_mid - lw / 2.0 - 4.0, mid - 9.0 + 1.0, lw + 8.0, 16.0),
                                t.board,
                            ));
                            paint_line(&line, cx_mid - lw / 2.0, mid - lh / 2.0, o, window, cx);
                        }
                    }
                }
                Row::Tool(_, ti) => {
                    let sel_calls = match &sel {
                        Some(Sel::Calls { calls, .. }) => calls.clone(),
                        _ => Vec::new(),
                    };
                    for g in tool_groups(lane, ti, view, w) {
                        let r = rect(o, g.x0, mid - 6.0, g.x1 - g.x0, 12.0);
                        window.paint_quad(fill(r, t.fill_tool));
                        if let [i] = sel_calls.as_slice() {
                            if g.items.contains(i) {
                                let c = &lane.calls[*i];
                                outline_at = timeline::bar_x(c.start, c.end, view, w, 2.0)
                                    .map(|(a, b)| rect(o, a, mid - 8.0, b - a, 16.0));
                            }
                        } else if g.items == sel_calls {
                            outline_at = Some(rect(o, g.x0, mid - 8.0, g.x1 - g.x0, 16.0));
                        }
                    }
                }
            }
            paint_drag(drag, &t, bounds, window);
            if let Some(r) = outline_at {
                let r = Bounds::new(
                    r.origin - point(px(2.), px(2.)),
                    r.size + size(px(4.), px(4.)),
                );
                window.paint_quad(outline(r, t.ink, BorderStyle::Solid).border_widths(px(2.)));
            }
        },
    )
    .size_full()
}

impl Render for RunView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let b = self.data();
        let mut page = div()
            .id("run-page")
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
            .child(self.render_header(b.as_deref(), cx));
        let message = |text: String| {
            panel(t)
                .p(space::PANEL_PAD)
                .text(Text::Body)
                .child(text)
                .into_any_element()
        };
        page = match (&self.load, b) {
            (Load::Ready(_), Some(b)) => {
                let main = RUN_TOKENS.track(
                    RUN_DETAIL
                        .other(div())
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(self.render_timeline(&b, cx))
                        .child(RUN_TOKENS.gap())
                        .child(self.render_tokens(&b, cx)),
                    px(0.),
                );
                let detail = self.detail_shown().then(|| {
                    RUN_DETAIL
                        .sized(panel(t), cx)
                        .h_full()
                        .child(self.detail.clone())
                });
                page.child(self.render_split(&b, cx)).child(
                    RUN_DETAIL.track(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(main)
                            .children(detail.is_some().then(|| RUN_DETAIL.gap()))
                            .children(detail),
                        px(0.),
                    ),
                )
            }
            (Load::Reading, _) => page.child(message(t!("run.loading").to_string())),
            (Load::Unparsed, _) => page.child(
                panel(t)
                    .border_dashed()
                    .border_color(t.fill_hl)
                    .p(space::PANEL_PAD)
                    .text(Text::Body)
                    .child(t!("run.unparsed").to_string()),
            ),
            (Load::Missing, _) => page.child(message(t!("run.missing").to_string())),
            (Load::Failed(e), _) => {
                page.child(message(t!("error.index", detail = e.clone()).to_string()))
            }
            (Load::Ready(_), None) => page,
        };
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_across_lanes_in_both_directions_without_wrapping() {
        use micromanage_core::index::Index;
        let mut index = Index::open_in_memory().unwrap();
        let projects = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../micromanage-core/tests/fixtures/claude/projects");
        index
            .update(&projects, &Default::default(), &|_| {})
            .unwrap();
        let session = index.session("s-orchestrator").unwrap().unwrap();
        let mut b = breakdown(&session, &default_table()).unwrap();
        b.lanes.truncate(2);
        b.lanes[0].calls = vec![call(false, &[1]), call(false, &[2])];
        b.lanes[1].calls = vec![call(false, &[3])];
        b.lanes[0].calls[1].start = 2000;
        let order = call_order(&b);
        assert_eq!(order, [(1000, 0, 0), (1000, 1, 0), (2000, 0, 1)]);
        let step = |sel: Option<&Sel>, forward| adjacent_call(&order, &b, sel, forward);
        assert_eq!(step(None, true), Some(order[0]));
        assert_eq!(step(None, false), Some(order[2]));
        assert_eq!(step(Some(&Sel::Agent(1)), true), Some(order[1]));
        for (ix, &(_, lane, i)) in order.iter().enumerate() {
            let sel = Sel::Calls {
                lane,
                calls: vec![i],
            };
            assert_eq!(step(Some(&sel), true), order.get(ix + 1).copied());
            assert_eq!(step(Some(&sel), false), ix.checked_sub(1).map(|j| order[j]));
        }
        let group = Sel::Calls {
            lane: 0,
            calls: vec![0, 1],
        };
        assert_eq!(step(Some(&group), true), None);
        assert_eq!(step(Some(&group), false), None);
        assert_eq!(adjacent_call(&[], &b, None, false), None);
    }

    #[test]
    fn reveal_keeps_visible_calls_still_and_centers_distant_calls() {
        let run = (0, 100_000);
        let view = View {
            start: 10_000,
            len: 10_000,
        };
        assert_eq!(timeline::reveal(view, (12_000, 14_000), run), view);
        for span in [
            (0, 1),
            (20_000, 20_000),
            (65_000, 70_000),
            (80_000, 100_000),
        ] {
            let shown = timeline::reveal(view, span, run);
            assert!(shown.start <= span.0 && shown.end() >= span.1);
            assert_eq!(shown.len, view.len.max(span.1 - span.0));
        }
    }

    #[test]
    fn inspection_isolates_two_instances_of_the_same_agent() {
        use micromanage_core::{findings::analyze, index::Index};
        let mut index = Index::open_in_memory().unwrap();
        let projects = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../micromanage-core/tests/fixtures/claude/projects");
        index
            .update(&projects, &Default::default(), &|_| {})
            .unwrap();
        let session = index.session("s-respawn").unwrap().unwrap();
        let b = breakdown(&session, &default_table()).unwrap();
        let names: BTreeMap<_, _> = b.lanes.iter().map(|l| (l.agent, lane_name(l))).collect();
        let mut report = analyze(&[session], &Default::default());
        assert_eq!(report.members[1].agent, report.members[2].agent);
        report.members[1].findings.clear();
        let lists = inspection(&report, "s-respawn", &names);
        assert_eq!(lists[&Some(1)][0].value, t!("scope.empty"));
        assert!(lists[&None].iter().any(|r| r.what == t!("nav.findings")));
        for i in [1, 2] {
            let rows = &lists[&Some(i)];
            assert!(rows.iter().any(|r| r.what == t!("inspect.measures")));
            for row in rows.iter().filter(|r| !r.subject.is_empty()) {
                assert!(row.subject.starts_with(&names[&i]));
                assert!(lists[&None].iter().any(|r| Arc::ptr_eq(row, r)));
            }
        }
    }

    fn tk(input: u64, thinking: Option<u64>) -> Traced<Tokens> {
        Traced::new(
            Tokens {
                input,
                thinking,
                ..Tokens::default()
            },
            Vec::new(),
        )
    }

    #[test]
    fn token_rows_sort_and_ties_keep_spawn_order() {
        let (a, b, c) = (tk(5, Some(1)), tk(9, None), tk(5, Some(3)));
        let priced = Estimate::default();
        let unpriced = Estimate {
            dollars: 9.0,
            unpriced: 1,
        };
        let rows = [(&a, priced), (&b, unpriced), (&c, priced)];
        let names = || -> Vec<SortKey> {
            ["b", "c", "a"]
                .iter()
                .map(|n| (None, n.to_string()))
                .collect()
        };
        let by = |col: usize, dir: ColumnSort| token_order(Some((col, dir)), names(), &rows);
        assert_eq!(token_order(None, names(), &rows), [0, 1, 2]);
        assert_eq!(by(1, ColumnSort::Descending), [1, 0, 2]);
        assert_eq!(by(2, ColumnSort::Ascending), [0, 2, 1]);
        // Missing thinking sorts lowest; a partial estimate counts as missing.
        assert_eq!(by(6, ColumnSort::Descending), [2, 0, 1]);
        assert_eq!(by(7, ColumnSort::Ascending), [1, 0, 2]);
        assert_eq!(by(0, ColumnSort::Ascending), [2, 0, 1]);
    }

    #[test]
    fn sort_cycles_like_the_other_tables() {
        let d = next_sort(None, 3);
        assert_eq!(d, Some((3, ColumnSort::Descending)));
        assert_eq!(next_sort(d, 3), Some((3, ColumnSort::Ascending)));
        assert_eq!(next_sort(Some((3, ColumnSort::Ascending)), 3), None);
        assert_eq!(next_sort(d, 4), Some((4, ColumnSort::Descending)));
    }

    fn call(asked_user: bool, lines: &[u32]) -> Call {
        let f: Arc<str> = "agent-a.jsonl".into();
        Call {
            id: "toolu_1".into(),
            name: "Bash".into(),
            target: "cargo test".into(),
            start: 1_000,
            end: 21_000,
            has_result: lines.len() > 1,
            is_error: false,
            asked_user,
            sources: lines
                .iter()
                .map(|&line| Source {
                    at: micromanage_core::source::LineRef {
                        file: f.clone(),
                        line,
                    },
                    role: micromanage_core::source::SourceRole::Counted,
                })
                .collect(),
        }
    }

    #[test]
    fn a_call_lists_its_tool_use_then_its_result() {
        let labels = |c: &Call| {
            call_lines(c)
                .into_iter()
                .map(|(l, at)| (l, at.line))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(&call(false, &[6, 7])),
            vec![
                (t!("detail.line_tool_use").to_string(), 6),
                (t!("detail.line_tool_result").to_string(), 7)
            ]
        );
        // The result line holds the permission answer.
        assert_eq!(
            labels(&call(true, &[6, 7]))[1].0,
            t!("detail.line_result_permission").to_string()
        );
        assert_eq!(labels(&call(false, &[6])).len(), 1);
    }

    #[test]
    fn call_facts_say_how_the_call_ended() {
        let when = |a: Ts, b: Ts| vec![("span".to_string(), format!("{a}-{b}"))];
        let facts = call_facts(&call(true, &[6, 7]), &when);
        let get = |k: &str| {
            facts
                .iter()
                .find(|(n, _)| n.as_str() == t!(k))
                .map(|(_, v)| v.clone())
        };
        assert_eq!(facts[0].1, "1000-21000");
        assert_eq!(get("detail.target").as_deref(), Some("cargo test"));
        assert_eq!(
            get("detail.result"),
            Some(t!("detail.returned").to_string())
        );
        assert_eq!(
            get("detail.permission"),
            Some(t!("detail.asked_user").to_string())
        );
        let open = call_facts(&call(false, &[6]), &when);
        assert!(open.iter().any(|(_, v)| v.as_str() == t!("run.no_result")));
        assert!(
            !open
                .iter()
                .any(|(n, _)| n.as_str() == t!("detail.permission"))
        );
    }

    #[test]
    fn model_names_drop_the_vendor_prefix() {
        assert_eq!(
            short_models(&["claude-opus-5-5".into(), "other".into()]),
            "opus-5-5, other"
        );
    }
}
