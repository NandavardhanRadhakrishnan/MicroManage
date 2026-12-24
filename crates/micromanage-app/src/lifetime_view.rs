//! The Lifetime page: one agent's steps and what was in its context at each.
//! Core builds everything it prints (`lifetime_page`); this file loads it and
//! holds what is selected.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Div, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, ScrollHandle, ScrollStrategy, StatefulInteractiveElement,
    Styled, Subscription, Task, UniformListScrollHandle, Window, div, px,
};
use micromanage_core::breakdown::{RunBreakdown, breakdown};
use micromanage_core::handoff::Handoff;
use micromanage_core::index::Index;
use micromanage_core::lifetime_page::{LifetimePage, Recorded, load_page};
use micromanage_core::page_flags::{PageFlag, find, page_flags};
use micromanage_core::prices::default_table;
use micromanage_core::run::Session;
use micromanage_core::source::{LineRef, Source, SourceRole};
use rust_i18n::t;

use crate::detail_pane::{DetailEvent, DetailPane};
use crate::format;
use crate::lifetime_handoff::{Handoffs, agent_handoffs};
use crate::lifetime_items::{Cols, ROW_H};
use crate::lifetime_motion::{Change, Motion, centred};
use crate::lifetime_open::{Opened, after_close};
use crate::nav::{self, MARK_TIME, Page, SourceRequest, Tab};
use crate::pane::{LIFETIME_PANE, LIFETIME_STEP};
use crate::run_view::{lane_name, short_models};
use crate::theme::{Text, TextStyle, Tokens, panel, space, tokens};
use crate::widgets::{ButtonKind, ROW_GROUP, button, number, unknown_tag};

/// One agent's page, with the run around it.
pub struct Data {
    pub session: Session,
    pub run: RunBreakdown,
    pub page: LifetimePage,
    pub agent: usize,
    /// The messages this agent received or sent, with its children's.
    pub handoffs: Vec<Handoff>,
    /// Delegation flags on this agent's calls, in step order.
    pub flags: Vec<PageFlag>,
}

impl Data {
    /// `Ok(None)` when the session or agent is not there.
    pub fn load(session: Session, agent: usize) -> std::io::Result<Option<Data>> {
        if agent >= session.agents.len() {
            return Ok(None);
        }
        let Some(run) = breakdown(&session, &default_table()) else {
            return Ok(None);
        };
        let page = load_page(&session, agent)?;
        let handoffs = agent_handoffs(&session, agent);
        let flags = page_flags(&session, &run, &page, agent);
        Ok(Some(Data {
            session,
            run,
            page,
            agent,
            handoffs,
            flags,
        }))
    }

    pub fn agent_name(&self, agent: usize) -> String {
        lane_name(&self.run.lanes[agent])
    }
}

enum Load {
    Reading,
    /// Why there is nothing to show.
    Failed(String),
    Ready(Arc<Data>),
}

/// The step and item each agent was left at, for as long as the app runs.
#[derive(Default)]
struct Kept(HashMap<(String, usize), (usize, Option<usize>)>);

impl Global for Kept {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    #[default]
    Arrival,
    Size,
}

impl Order {
    pub(crate) fn rows(self, page: &LifetimePage) -> Vec<usize> {
        match self {
            Order::Arrival => (0..page.rows.len()).collect(),
            Order::Size => page.by_size(),
        }
    }
}

/// How the context is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// A row per item.
    #[default]
    Items,
    /// A stack per step.
    Stacked,
}

/// What is beside the items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// The selected step.
    Card,
    Prompt,
    Output,
    /// An item's line, or a call.
    Detail,
    /// A flag's two calls, one above the other.
    Both,
    /// The selected item, with its references.
    Item,
    /// A line opened from `Item`.
    ItemLine,
}

/// The step `by` away, stopping at both ends.
fn moved(step: usize, by: isize, count: usize) -> usize {
    step.saturating_add_signed(by).min(count.saturating_sub(1))
}

/// The row J and K bring into view: the first new one. None when an item is
/// selected or the rows are sorted by size, so what is being read stays put.
fn row_to_show(order: Order, item: Option<usize>, new: Option<&[usize]>) -> Option<usize> {
    if order != Order::Arrival || item.is_some() {
        return None;
    }
    new?.first().copied()
}

/// The place to centre after a sort: the selected item's, or in order of
/// arrival the first new one's. None goes to the top, where the largest are.
pub(crate) fn row_after_sort(
    order: Order,
    selected: Option<usize>,
    new: Option<&[usize]>,
) -> Option<usize> {
    selected.or_else(|| row_to_show(order, None, new))
}

/// What is known when Stacked goes back to Items.
struct Return<'a> {
    order: Order,
    /// The selected item's place among the rows.
    selected: Option<usize>,
    /// The rows new at the selected step.
    new: Option<&'a [usize]>,
    /// The step changed since the rows were last shown.
    step_changed: bool,
    /// The pieces are still on their way to the stacks.
    turning: bool,
    scroll: f32,
    rows: usize,
    height: f32,
}

impl Return<'_> {
    /// How far down the rows are when they come back.
    fn scroll(&self) -> f32 {
        // Every piece is placed from the scroll, so changing it would make
        // them all jump.
        if self.turning {
            return self.scroll;
        }
        // At the same step, the rows come back as they were left.
        let new = self.new.filter(|_| self.step_changed);
        let Some(ix) = row_after_sort(self.order, self.selected, new) else {
            return self.scroll;
        };
        let y = ix as f32 * ROW_H;
        if y < self.scroll || y + ROW_H > self.scroll + self.height {
            centred(ix, self.rows, self.height)
        } else {
            self.scroll
        }
    }
}

/// Where the page opens: the step asked for, else where the agent was left,
/// within the steps and rows there are.
fn restored(
    asked: Option<usize>,
    kept: Option<(usize, Option<usize>)>,
    steps: usize,
    rows: usize,
) -> (usize, Option<usize>) {
    let (step, item) = match (asked, kept) {
        (Some(s), _) => (s, None),
        (None, Some(k)) => k,
        (None, None) => (0, None),
    };
    (
        step.min(steps.saturating_sub(1)),
        item.filter(|i| *i < rows),
    )
}

pub struct LifetimeView {
    session_id: String,
    title: String,
    agent: usize,
    load: Load,
    pub(crate) step: usize,
    /// The selected row, as an index into `LifetimePage::rows`.
    pub(crate) item: Option<usize>,
    pub(crate) mode: Mode,
    /// The step when Items was last left.
    items_step: usize,
    pub(crate) motion: Option<Motion>,
    /// The step and row of the part under the pointer, in Stacked.
    pub(crate) hover: Option<(usize, usize)>,
    pub(crate) order: Order,
    /// Indices into `LifetimePage::rows`, in the order shown.
    pub(crate) rows: Arc<Vec<usize>>,
    pub(crate) list: UniformListScrollHandle,
    /// The step columns of the last frame, and the scroll asked for since.
    pub(crate) cols: Cols,
    pub(crate) scroll_x: f32,
    /// Bring the selected step into view in the next frame.
    reveal: bool,
    /// The columns' plot in window coordinates, from the last paint.
    pub(crate) plot: Rc<Cell<Bounds<Pixels>>>,
    /// The same for the stacks.
    pub(crate) stack_plot: Rc<Cell<Bounds<Pixels>>>,
    pub(crate) side: Side,
    /// The item in `Side::Item`, and behind `Side::ItemLine`.
    pub(crate) opened: Option<Rc<Opened>>,
    /// A line, a call or the step's output.
    pub(crate) detail: Entity<DetailPane>,
    pub(crate) prompt: UniformListScrollHandle,
    pub(crate) card: ScrollHandle,
    /// The handoff view, in place of the items and the side.
    pub(crate) handoff: Option<Handoffs>,
    /// The selected flag, as an index into `Data::flags`.
    pub(crate) flag: Option<usize>,
    /// The flag's earlier call, above `detail` in `Side::Both`.
    pub(crate) detail_first: Entity<DetailPane>,
    _detail: Subscription,
    _detail_first: Subscription,
    _load: Task<()>,
}

/// Where a Lifetime page opens: see [`crate::nav::Page::Lifetime`].
pub struct OpenAt {
    pub step: Option<usize>,
    pub flag: Option<(String, String)>,
    pub item: Option<String>,
}

impl LifetimeView {
    pub fn new(
        index: Option<Arc<Mutex<Index>>>,
        session_id: String,
        title: String,
        agent: usize,
        at: OpenAt,
        cx: &mut Context<Self>,
    ) -> Self {
        let OpenAt { step, flag, item } = at;
        let id = session_id.clone();
        let read = cx.background_executor().spawn(async move {
            let missing = || t!("run.missing").to_string();
            let failed = |e: String| t!("error.index", detail = e).to_string();
            let index = index.ok_or_else(missing)?;
            // The lock is held only while the session is read.
            let session = index
                .lock()
                .map_err(|e| failed(e.to_string()))?
                .session(&id)
                .map_err(|e| failed(e.to_string()))?
                .ok_or_else(missing)?;
            Data::load(session, agent)
                .map_err(|e| t!("life.read_failed", detail = e.to_string()).to_string())?
                .ok_or_else(missing)
        });
        let load = cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |v, cx| {
                match result {
                    Ok(d) => {
                        let kept = cx
                            .default_global::<Kept>()
                            .0
                            .get(&(v.session_id.clone(), agent))
                            .copied();
                        let asked = flag.as_ref().and_then(|(a, b)| find(&d.flags, a, b));
                        let wanted = (asked.is_none())
                            .then_some(item.as_deref())
                            .flatten()
                            .and_then(|id| {
                                let t = &d.session.agents.get(agent)?.transcript;
                                d.page.row_of_call(t, id)
                            });
                        let step = asked
                            .map(|i| d.flags[i].step)
                            .or(wanted.map(|r| d.page.rows[r].first))
                            .or(step);
                        (v.step, v.item) =
                            restored(step, kept, d.page.life.steps.len(), d.page.rows.len());
                        if wanted.is_some() {
                            v.item = wanted;
                        }
                        v.flag = asked;
                        if v.title.is_empty() {
                            v.title = run_title(&d.session);
                        }
                        v.rows = Arc::new(v.order.rows(&d.page));
                        v.load = Load::Ready(Arc::new(d));
                        v.keep(cx);
                        v.reveal_row(ScrollStrategy::Center);
                    }
                    Err(e) => v.load = Load::Failed(e),
                }
                cx.notify();
            })
            .ok();
        });
        let detail = cx.new(|_| DetailPane::new());
        let detail_sub = cx.subscribe(&detail, |v, _, e: &DetailEvent, cx| {
            if let DetailEvent::Close = e {
                v.show(after_close(v.side), cx);
            }
        });
        let detail_first = cx.new(|_| DetailPane::new());
        let first_sub = cx.subscribe(&detail_first, |v, _, e: &DetailEvent, cx| {
            if let DetailEvent::Close = e {
                v.show(after_close(v.side), cx);
            }
        });
        LifetimeView {
            session_id,
            title,
            agent,
            load: Load::Reading,
            step: 0,
            item: None,
            mode: Mode::default(),
            items_step: 0,
            motion: None,
            hover: None,
            order: Order::default(),
            rows: Arc::default(),
            list: UniformListScrollHandle::new(),
            cols: Cols::new(0., 0, 0.),
            scroll_x: 0.,
            reveal: true,
            plot: Rc::default(),
            stack_plot: Rc::default(),
            side: Side::Card,
            opened: None,
            detail,
            prompt: UniformListScrollHandle::new(),
            card: ScrollHandle::new(),
            handoff: None,
            flag: None,
            detail_first,
            _detail: detail_sub,
            _detail_first: first_sub,
            _load: load,
        }
    }

    pub(crate) fn data(&self) -> Option<Arc<Data>> {
        match &self.load {
            Load::Ready(d) => Some(d.clone()),
            _ => None,
        }
    }

    /// Remembers the selection for the next time this agent is opened.
    fn keep(&self, cx: &mut Context<Self>) {
        cx.default_global::<Kept>().0.insert(
            (self.session_id.clone(), self.agent),
            (self.step, self.item),
        );
    }

    pub fn step_by(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        self.select_step(moved(self.step, by, d.page.life.steps.len()), cx);
        let new = d.page.steps.get(self.step).and_then(|s| s.new.as_deref());
        // Sorted by arrival, a row's place is its index. `Center` leaves a row
        // that is already on screen where it is.
        if let Some(row) = row_to_show(self.order, self.item, new) {
            self.list.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    pub fn select_step(&mut self, step: usize, cx: &mut Context<Self>) {
        if self.step != step {
            self.card.set_offset(gpui::point(px(0.), px(0.)));
            self.flag = None;
        }
        self.step = step;
        self.hover = None;
        self.motion = None;
        self.reveal = true;
        self.keep(cx);
        self.follow_step(cx);
        cx.notify();
    }

    /// S and the toggle. Does nothing when no step is recorded, because there
    /// is nothing to stack.
    pub fn toggle_mode(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        if matches!(d.page.recorded, Recorded::Nothing { .. }) {
            return;
        }
        let now = Instant::now();
        let running = self
            .motion
            .take()
            .filter(|m| m.change == Change::Mode && m.progress(now).is_some());
        let height = self.rows_height();
        self.mode = match self.mode {
            Mode::Items => {
                self.items_step = self.step;
                Mode::Stacked
            }
            Mode::Stacked => Mode::Items,
        };
        self.hover = None;
        // The rows go where they will be, so nothing moves twice.
        if self.mode == Mode::Items {
            let to = Return {
                order: self.order,
                selected: self.item_index(),
                new: d.page.steps.get(self.step).and_then(|s| s.new.as_deref()),
                step_changed: self.step != self.items_step,
                turning: running.is_some(),
                scroll: self.list_scroll(),
                rows: self.rows.len(),
                height,
            }
            .scroll();
            self.set_list_scroll(to);
        }
        // The forms above LONG steps have no pieces in common.
        if let Some(m) = running {
            self.motion = Some(m.turned(now));
        } else if !self.cols.is_long() {
            self.start_motion(Change::Mode, cx);
        }
        cx.notify();
    }

    /// Selects the row and its arrival step. The selected row again clears it.
    pub fn select_item(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        if self.item == Some(row) {
            self.item = None;
            self.motion = None;
            self.keep(cx);
            cx.notify();
        } else if let Some(r) = d.page.rows.get(row) {
            self.item = Some(row);
            self.select_step(r.first, cx);
            self.reveal_row(ScrollStrategy::Nearest);
        }
    }

    /// Fits the columns into the plot as it was last painted.
    fn place_cols(&mut self, count: usize) {
        let width = f32::from(self.plot.get().size.width);
        if width != self.cols.width {
            self.reveal = true;
            self.motion = None;
        }
        self.cols = Cols::new(width, count, self.scroll_x);
        if self.reveal && width > 0. {
            self.cols = Cols::new(width, count, self.cols.reveal(self.step));
            self.reveal = false;
        }
        self.scroll_x = self.cols.scroll;
    }

    /// Esc: closes the handoff view or the pane, then clears the item. False
    /// when none is there.
    pub fn close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.close_handoff(cx) {
            return true;
        }
        if self.side != Side::Card {
            self.show(after_close(self.side), cx);
            return true;
        }
        let had = self.item.take().is_some();
        if had {
            self.keep(cx);
            cx.notify();
            return true;
        }
        let had = self.flag.take().is_some();
        if had {
            cx.notify();
        }
        had
    }

    /// Puts the card or a pane beside the items.
    pub(crate) fn show(&mut self, side: Side, cx: &mut Context<Self>) {
        self.side = side;
        cx.notify();
    }

    /// The run's title, for pages opened from this one.
    pub(crate) fn title_of(&self) -> String {
        self.title.clone()
    }

    pub(crate) fn subject(&self, d: &Data) -> String {
        format!("{} · {}", d.agent_name(d.agent), self.title)
    }

    /// A number's request, for this agent.
    pub(crate) fn request(
        &self,
        d: &Data,
        what: impl Into<String>,
        value: impl Into<String>,
        sources: Vec<Source>,
        marks: &'static [&'static str],
    ) -> SourceRequest {
        SourceRequest {
            occurrences: Default::default(),
            what: what.into(),
            subject: self.subject(d),
            value: value.into(),
            sources: sources.into(),
            marks,
        }
    }

    fn crumbs(&self, d: Option<&Data>, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let link = |id: &'static str, text: String| {
            div()
                .id(id)
                .text_color(t.ink_muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.ink))
                .child(text)
        };
        let slash = || div().flex_none().text_color(t.ink_muted).child("/");
        let (id, title, agent) = (self.session_id.clone(), self.title.clone(), self.agent);
        let mut row = div()
            .flex()
            .gap(px(10.))
            .text(Text::Title)
            .whitespace_nowrap()
            .child(
                link("life-runs", t!("nav.runs").to_string())
                    .flex_none()
                    .on_click(|_, _, cx| nav::go(Page::Tab(Tab::Runs), cx)),
            )
            .child(slash())
            .child(
                link("life-run", self.title.clone())
                    .min_w_0()
                    .truncate()
                    .on_click(move |_, _, cx| {
                        nav::show_in_timeline(id.clone(), title.clone(), agent, cx)
                    }),
            );
        let Some(d) = d else { return row };
        if let Some(parent) = d.session.agents[d.agent].parent {
            let page = Page::Lifetime {
                session_id: self.session_id.clone(),
                title: self.title.clone(),
                agent: parent,
                step: d.page.spawned_at.as_ref().map(|s| s.step),
                flag: None,
                item: None,
            };
            row = row.child(slash()).child(
                link("life-parent", d.agent_name(parent))
                    .flex_none()
                    .on_click(move |_, _, cx| nav::go(page.clone(), cx)),
            );
        }
        row.child(slash())
            .child(div().flex_none().child(d.agent_name(d.agent)))
    }

    fn facts(&self, d: &Data, t: &Tokens) -> Div {
        let p = &d.page;
        let lane = &d.run.lanes[d.agent];
        let count = |n: usize| format::count(n as u64);
        let fact = |id: &'static str, text: String, sources: Vec<Source>, marks| {
            let req = self.request(d, text.clone(), "", sources, marks);
            number(id, text, Some(req), false, t)
        };
        let starts = p
            .life
            .steps
            .iter()
            .map(|s| Source {
                at: s.start.line.clone(),
                role: SourceRole::Counted,
            })
            .collect();
        let mut row = div()
            .group(ROW_GROUP)
            .flex()
            .flex_wrap()
            .gap_x(px(20.))
            .text(Text::Data)
            .text_color(t.ink_muted)
            .child(short_models(&lane.models))
            .child(fact(
                "life-steps",
                t!("life.f_steps", count = count(p.life.steps.len())).to_string(),
                starts,
                &[],
            ))
            .child(fact(
                "life-calls",
                t!("run.calls", count = count(p.calls.value)).to_string(),
                p.calls.sources.clone(),
                &[],
            ))
            .child(fact(
                "life-wall",
                format!("{} {}", t!("time.wall"), format::duration(lane.wall.value)),
                lane.wall.sources.clone(),
                MARK_TIME,
            ));
        if d.session.agents[d.agent].agent_id.is_none() {
            row = row.child(t!("life.f_main").to_string());
        }
        if let Some(s) = &p.spawned_at {
            let text = t!(
                "life.f_spawned",
                agent = d.agent_name(s.agent),
                step = count(s.step + 1)
            );
            row = row.child(fact(
                "life-spawned",
                text.to_string(),
                vec![s.source.clone()],
                &[],
            ));
        }
        if p.handbacks.value > 0 {
            let text = match p.handbacks.value {
                1 => t!("life.f_handback_one"),
                n => t!("life.f_handbacks", count = count(n)),
            };
            row = row.child(fact(
                "life-handbacks",
                text.to_string(),
                p.handbacks.sources.clone(),
                &[],
            ));
        }
        if let Some(peak) = &p.peak {
            row = row.child(fact(
                "life-peak",
                t!("life.f_peak", chars = format::count(peak.value)).to_string(),
                peak.sources.clone(),
                &[],
            ));
        }
        row
    }

    fn header(&self, d: Option<&Data>, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let crumbs = self.crumbs(d, cx);
        let (id, title, agent) = (self.session_id.clone(), self.title.clone(), self.agent);
        let stepper = d.and_then(|d| self.flag_stepper(d, cx));
        div()
            .flex_none()
            .flex()
            .items_start()
            .gap(px(16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(crumbs)
                    .children(d.map(|d| self.facts(d, t))),
            )
            .children(stepper)
            .child(button(
                "life-timeline",
                t!("delegation.show_in_timeline"),
                ButtonKind::Outline,
                true,
                t,
                move |_, _, cx| nav::show_in_timeline(id.clone(), title.clone(), agent, cx),
            ))
    }

    /// What applies to the whole agent: not recorded, then not finished.
    fn agent_notices(&self, d: &Data, t: &Tokens) -> Vec<Div> {
        let mut out = Vec::new();
        if let Recorded::Nothing { version } = &d.page.recorded {
            let body = match version {
                Some(v) => t!("life.nr_body", version = v),
                None => t!("life.nr_body_missing"),
            };
            out.push(notice(
                Some(t!("life.nr").to_string()),
                t!("life.nr_title").to_string(),
                vec![body.to_string().into_any_element()],
                t,
            ));
        }
        if let Some(u) = &d.page.unfinished {
            let mut lines = vec![self.line_link(d, "life-last", &u.last, t)];
            if let Some(step) = u.open_call {
                lines.push(
                    t!("life.unf_call", step = format::count(step as u64 + 1))
                        .to_string()
                        .into_any_element(),
                );
            }
            out.push(notice(
                None,
                t!("life.unf_title", agent = d.agent_name(d.agent)).to_string(),
                lines,
                t,
            ));
        }
        out
    }

    /// "The transcript stops at line N", which opens that line.
    fn line_link(&self, d: &Data, id: &'static str, at: &LineRef, t: &Tokens) -> AnyElement {
        let text = t!("life.unf_line", line = format::count(at.line as u64)).to_string();
        let source = Source {
            at: at.clone(),
            role: SourceRole::Counted,
        };
        let req = self.request(d, text.clone(), "", vec![source], &[]);
        number(id, text, Some(req), false, t)
    }
}

/// A dashed amber box: an optional tag, a title and lines under it.
pub(crate) fn notice(
    tag: Option<String>,
    title: impl IntoElement,
    lines: Vec<AnyElement>,
    t: &Tokens,
) -> Div {
    div()
        .group(ROW_GROUP)
        .flex_none()
        .flex()
        .items_center()
        .gap(px(16.))
        .px(space::PANEL_PAD)
        .py(px(8.))
        .bg(t.soft_hl)
        .border_1()
        .border_dashed()
        .border_color(t.fill_hl)
        .children(tag.map(|tag| unknown_tag(tag, t)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text(Text::Heading).child(title))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(px(8.))
                        .text(Text::Data)
                        // A line wraps at the box's edge.
                        .children(lines.into_iter().map(|l| div().max_w_full().child(l))),
                ),
        )
}

impl Render for LifetimeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let d = self.data();
        let page = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space::GAP)
            .child(self.header(d.as_deref(), cx));
        let message = |text: String| {
            panel(t)
                .flex_none()
                .p(space::PANEL_PAD)
                .text(Text::Body)
                .child(text)
        };
        let Some(d) = d else {
            return page.child(message(match &self.load {
                Load::Failed(e) => e.clone(),
                _ => t!("run.loading").to_string(),
            }));
        };
        let page = page.children(self.agent_notices(&d, t));
        if d.page.life.steps.is_empty() {
            return page.child(message(t!("life.no_steps").to_string()));
        }
        if self.handoff.is_some() {
            return page.child(self.render_handoff(&d, cx));
        }
        self.place_cols(d.page.life.steps.len());
        // This frame draws where a motion ended, so only a running one needs
        // another.
        self.motion
            .take_if(|m| m.progress(Instant::now()).is_none());
        if self.motion.is_some() {
            window.request_animation_frame();
        }
        let split = match self.side {
            Side::Card => LIFETIME_STEP,
            _ => LIFETIME_PANE,
        };
        let bar = self.flag_bar(&d, cx);
        let items = split.other(div()).h_full().child(self.render_items(&d, cx));
        let side = split
            .sized(panel(t), cx)
            .h_full()
            .child(self.render_side(&d, cx));
        page.child(
            split.track(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(items)
                    .child(split.gap())
                    .child(side),
                px(0.),
            ),
        )
        .children(bar)
    }
}

/// The run's first user message, for a page opened without a title.
fn run_title(s: &Session) -> String {
    let first = s.agents[0].transcript.user_messages().next();
    first.map_or_else(
        || s.session_id.clone(),
        |m| format::one_line(&m.text).to_string(),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn projects(folder: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../micromanage-core/tests/fixtures/claude")
            .join(folder)
    }
    fn indexed(projects: &Path, id: &str) -> Session {
        let mut index = Index::open_in_memory().unwrap();
        index
            .update(projects, &Default::default(), &|_| {})
            .unwrap();
        index.session(id).unwrap().unwrap()
    }

    /// The page data of a fixture session.
    pub(crate) fn data(id: &str, agent: usize) -> Data {
        let folder = if id.starts_with("l-") {
            "lifetime/projects"
        } else {
            "projects"
        };
        Data::load(indexed(&projects(folder), id), agent)
            .unwrap()
            .unwrap()
    }

    #[test]
    fn loads_the_main_agent_and_a_subagent() {
        let s = indexed(&projects("lifetime/projects"), "l-parent");
        for agent in [0, 1] {
            let d = Data::load(s.clone(), agent).unwrap().unwrap();
            assert_eq!(d.agent, agent);
            assert!(!d.page.life.steps.is_empty());
        }
        assert!(Data::load(s, 2).unwrap().is_none());
    }

    #[test]
    fn a_deleted_transcript_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("-work-beta/l-short.jsonl");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::copy(
            projects("lifetime/projects/-work-beta/l-short.jsonl"),
            &file,
        )
        .unwrap();
        let s = indexed(dir.path(), "l-short");
        std::fs::remove_file(&file).unwrap();
        assert!(Data::load(s, 0).is_err());
    }

    #[test]
    fn steps_stop_at_both_ends() {
        assert_eq!(moved(0, -1, 3), 0);
        assert_eq!(moved(0, 1, 3), 1);
        assert_eq!(moved(2, 1, 3), 2);
        assert_eq!(moved(0, 1, 0), 0);
    }

    #[test]
    fn a_requested_step_wins_over_the_kept_selection() {
        let kept = Some((4, Some(7)));
        assert_eq!(restored(None, None, 9, 20), (0, None));
        assert_eq!(restored(None, kept, 9, 20), (4, Some(7)));
        assert_eq!(restored(Some(2), kept, 9, 20), (2, None));
        // The run may have fewer steps and items than when it was left.
        assert_eq!(restored(None, kept, 3, 5), (2, None));
        assert_eq!(restored(Some(9), None, 0, 0), (0, None));
    }

    #[test]
    fn new_rows_come_into_view() {
        let new: &[usize] = &[7, 8];
        assert_eq!(row_to_show(Order::Arrival, None, Some(new)), Some(7));
        assert_eq!(row_to_show(Order::Size, None, Some(new)), None);
        assert_eq!(row_to_show(Order::Arrival, Some(3), Some(new)), None);
        assert_eq!(row_to_show(Order::Arrival, None, Some(&[])), None);
        assert_eq!(row_to_show(Order::Arrival, None, None), None);
    }

    #[test]
    fn sorting_shows_what_was_asked_for() {
        let new: &[usize] = &[7, 8];
        // The selected item stays in view.
        assert_eq!(row_after_sort(Order::Size, Some(30), Some(new)), Some(30));
        assert_eq!(row_after_sort(Order::Arrival, Some(3), Some(new)), Some(3));
        // Else the largest items, or the ones new at the step.
        assert_eq!(row_after_sort(Order::Size, None, Some(new)), None);
        assert_eq!(row_after_sort(Order::Arrival, None, Some(new)), Some(7));
    }

    /// 100 rows in a list that shows 20 of them, scrolled to row 80.
    fn back(selected: Option<usize>, new: &[usize]) -> Return<'_> {
        Return {
            order: Order::Arrival,
            selected,
            new: Some(new),
            step_changed: false,
            turning: false,
            scroll: 80. * ROW_H,
            rows: 100,
            height: 20. * ROW_H,
        }
    }

    #[test]
    fn turning_back_leaves_the_rows_where_they_are() {
        // Row 5 is off screen, but moving the rows now would move every piece.
        let r = Return {
            turning: true,
            ..back(Some(5), &[])
        };
        assert_eq!(r.scroll(), 80. * ROW_H);
        // At rest it comes into view.
        assert_eq!(back(Some(5), &[]).scroll(), centred(5, 100, 20. * ROW_H));
        assert_eq!(back(Some(85), &[]).scroll(), 80. * ROW_H);
    }

    #[test]
    fn items_follows_a_step_chosen_in_stacked() {
        let new = [40, 41];
        let moved = |order, selected| Return {
            order,
            step_changed: true,
            ..back(selected, &new)
        };
        let at = |ix| centred(ix, 100, 20. * ROW_H);
        assert_eq!(moved(Order::Arrival, None).scroll(), at(40));
        // The selected item comes first, and by size the place stays.
        assert_eq!(moved(Order::Arrival, Some(5)).scroll(), at(5));
        assert_eq!(moved(Order::Size, None).scroll(), 80. * ROW_H);
        // S twice at the same step comes back to the same place.
        assert_eq!(back(None, &new).scroll(), 80. * ROW_H);
    }
}
