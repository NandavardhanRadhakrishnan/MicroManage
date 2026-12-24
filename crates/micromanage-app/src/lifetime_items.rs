//! The Lifetime page's Items panel: each context item is a row, each step a
//! column. Core gives the rows and their spans; this file places them.

use std::ops::Range;
use std::sync::Arc;

use gpui::{
    AnyElement, App, BorderStyle, Bounds, ContentMask, Context, Div, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Rgba, ScrollEvent,
    ScrollStrategy, StatefulInteractiveElement, Styled, canvas, div, fill, font, outline, point,
    prelude::FluentBuilder, px, relative, size, uniform_list,
};
use gpui_component::tooltip::Tooltip;
use micromanage_core::lifetime_page::{Kind, Name, Recorded, Row};
use rust_i18n::t;

use crate::format;
use crate::lifetime_axis;
use crate::lifetime_marks::{
    diamond_icon, diamonds, pale, pale_swatch, reference_lines, split, ticks,
};
use crate::lifetime_motion::{Change, centred};
use crate::lifetime_stack::{Paint, measure};
use crate::lifetime_view::{Data, LifetimeView, Mode, Order, row_after_sort};
use crate::nav::SourceRequest;
use crate::theme::{Text, TextStyle, Tokens, UI_FONT, panel, space, tokens};
use crate::widgets::{ROW_GROUP, heading, number, segmented_some};

pub const MIN_COL: f32 = 64.;
/// Above this many steps, both modes use one continuous axis.
pub const LONG: usize = 40;
pub const NAMES_W: f32 = 330.;
pub const ROW_H: f32 = 22.;
/// The column header: the step, its tools and its cache bar.
const HEAD_H: f32 = 54.;
pub(crate) const BAR_H: f32 = 10.;
/// The width of an item's size, and what surrounds its name.
const SIZE_W: f32 = 84.;
const NAME_PAD: f32 = 36.;

/// Step columns in a plot `width` wide, scrolled right by `scroll`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cols {
    pub col: f32,
    pub scroll: f32,
    pub width: f32,
    pub count: usize,
}

impl Cols {
    /// Columns fill the width, but are never narrower than MIN_COL. The scroll
    /// is clamped. Above LONG steps they always fit, however narrow.
    pub fn new(width: f32, count: usize, scroll: f32) -> Cols {
        let fit = width / count.max(1) as f32;
        let (col, most) = if count > LONG {
            (fit, 0.)
        } else {
            let col = fit.max(MIN_COL);
            (col, (col * count as f32 - width).max(0.))
        };
        Cols {
            col,
            scroll: scroll.clamp(0., most),
            width,
            count,
        }
    }

    pub fn x(&self, step: usize) -> f32 {
        step as f32 * self.col - self.scroll
    }

    pub fn mid(&self, step: usize) -> f32 {
        self.x(step) + self.col / 2.
    }

    pub fn is_long(&self) -> bool {
        self.count > LONG
    }

    /// The whole pixels a step covers, so that neighbours meet without a seam.
    /// Empty when an earlier step has them.
    pub fn pixels(&self, step: usize) -> Range<i32> {
        self.x(step).floor() as i32..self.x(step + 1).floor() as i32
    }

    /// The left and right edges of a bar over these steps.
    fn edges(&self, steps: &Range<usize>) -> (f32, f32) {
        let (x0, x1) = (self.x(steps.start), self.x(steps.end));
        if self.is_long() {
            (x0.floor(), x1.floor())
        } else {
            (x0, x1)
        }
    }

    /// The steps with any part on screen.
    pub fn visible(&self) -> Range<usize> {
        if self.width <= 0. {
            return 0..0;
        }
        let first = (self.scroll / self.col).floor() as usize;
        let end = ((self.scroll + self.width) / self.col).ceil() as usize;
        first.min(self.count)..end.min(self.count)
    }

    pub fn step_at(&self, x: f32) -> Option<usize> {
        let step = ((x + self.scroll) / self.col).floor();
        (step >= 0. && step < self.count as f32).then_some(step as usize)
    }

    /// The scroll that brings `step` fully into view with the least movement.
    pub fn reveal(&self, step: usize) -> f32 {
        let left = step as f32 * self.col;
        // The left edge wins when the column is wider than the plot.
        self.scroll.max(left + self.col - self.width).min(left)
    }
}

/// The text of a row's name.
pub fn row_name(name: &Name, data: &Data) -> String {
    match name {
        Name::System => t!("life.k_system").to_string(),
        Name::Tools => t!("life.k_tools").to_string(),
        Name::Call { tool, target } => format!("{tool} {}", format::one_line(target))
            .trim_end()
            .to_string(),
        Name::Brief { from } => t!("life.k_brief", agent = data.agent_name(*from)).to_string(),
        Name::FollowUp { from } => t!("life.k_follow", agent = data.agent_name(*from)).to_string(),
        Name::Handback { from } => {
            t!("life.k_handback", agent = data.agent_name(*from)).to_string()
        }
        Name::Started { agent } => {
            t!("life.k_started", agent = data.agent_name(*agent)).to_string()
        }
        Name::User => t!("life.k_user").to_string(),
        Name::Output { step: Some(s) } => {
            t!("life.k_output", step = format::count(*s as u64 + 1)).to_string()
        }
        Name::Output { step: None } => t!("life.k_output_unknown").to_string(),
        Name::Text(s) if s.is_empty() => t!("life.k_note").to_string(),
        Name::Text(s) => s.clone(),
    }
}

pub fn kind_colour(kind: Kind, t: &Tokens) -> Rgba {
    match kind {
        Kind::System => t.k_sys,
        Kind::Tools => t.k_tools,
        Kind::Message => t.ink,
        Kind::Output => t.fill_model,
        Kind::Result => t.fill_tool,
        Kind::Started => t.k_start,
        Kind::Handback => t.k_hbf,
        Kind::Note => t.ink_muted,
    }
}

/// The colour square beside a name. Notes are an outline.
pub fn kind_swatch(kind: Kind, t: &Tokens) -> Div {
    let s = div().size(px(12.)).flex_none();
    let c = kind_colour(kind, t);
    match kind {
        Kind::Note => s.border_1().border_color(c),
        _ => s.bg(c),
    }
}

pub(crate) fn kind_label(kind: Kind) -> String {
    match kind {
        Kind::System | Kind::Tools => t!("life.kind_fixed"),
        Kind::Message => t!("life.kind_msg"),
        Kind::Output => t!("life.kind_out"),
        Kind::Result => t!("life.kind_res"),
        Kind::Started => t!("life.kind_start"),
        Kind::Handback => t!("life.kind_hb"),
        Kind::Note => t!("life.kind_note"),
    }
    .to_string()
}

/// The full name, size and arrival, what the size leaves out, and the last
/// visible reference.
fn row_tip(d: &Data, row: usize, name: &str) -> String {
    let r = &d.page.rows[row];
    let count = |n: u64| format::count(n);
    let mut lines = vec![
        crate::widgets::clip(name, 300).to_string(),
        t!("life.sel_size", chars = count(r.chars)).to_string(),
        t!("life.tt_arrived", step = count(r.first as u64 + 1)).to_string(),
    ];
    lines.extend(not_counted(r));
    lines.extend(reference_lines(&d.page, row).unwrap_or_default());
    lines.join("\n")
}

/// What an item's size leaves out.
pub(crate) fn not_counted(r: &Row) -> Vec<String> {
    let count = |n: u64| format::count(n);
    let mut lines = Vec::new();
    if r.other_parts > 0 {
        lines.push(t!("life.tt_parts", count = count(r.other_parts.into())).to_string());
    }
    if r.empty_thinking > 0 {
        lines.push(t!("life.tt_thinking", count = count(r.empty_thinking.into())).to_string());
    }
    lines
}

/// How many characters of the UI font fit in a row's name.
fn name_chars(cx: &App) -> usize {
    let (font_size, _) = Text::Data.size();
    let text = cx.text_system();
    let id = text.resolve_font(&font(UI_FONT));
    let one = text
        .advance(id, font_size, '0')
        .map_or(8., |s| f32::from(s.width));
    ((NAMES_W - SIZE_W - NAME_PAD) / one.max(1.)).floor() as usize
}

fn rect(b: Bounds<Pixels>, x0: f32, x1: f32, y: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(b.origin.x + px(x0), b.origin.y + px(y)),
        size(px((x1 - x0).max(1.)), px(h)),
    )
}

/// The grid lines and one item's bar, over the steps on screen.
fn bar_canvas(
    d: Arc<Data>,
    row: Option<usize>,
    cols: Cols,
    selected: bool,
    t: Tokens,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
                let h = f32::from(b.size.height);
                let shown = cols.visible();
                let lines: Vec<f32> = if cols.is_long() {
                    let ticks = lifetime_axis::ticks(&cols).into_iter();
                    ticks.map(|s| cols.mid(s).floor()).collect()
                } else {
                    shown.clone().map(|s| cols.x(s)).collect()
                };
                for x in lines {
                    window.paint_quad(fill(rect(b, x, x + 1., 0., h), t.rule));
                }
                let Some(r) = row.and_then(|i| d.page.rows.get(i)) else {
                    return;
                };
                let y = ((h - BAR_H) / 2.).floor();
                for s in &r.spans {
                    if s.steps.end <= shown.start || s.steps.start >= shown.end {
                        continue;
                    }
                    // Cut far edges just outside the plot, so an outline does
                    // not close where the item goes on.
                    let (x0, x1) = cols.edges(&s.steps);
                    let (x0, x1) = (x0.max(-4.), x1.min(cols.width + 4.));
                    let bar = rect(b, x0, x1, y, BAR_H);
                    if !s.recorded {
                        window.paint_quad(fill(bar, t.soft_hl));
                        window.paint_quad(outline(bar, t.fill_hl, BorderStyle::Dashed));
                    } else {
                        // Last to first, so that a solid part under 1 px wide
                        // stays in view.
                        for (steps, is_pale) in split(&s.steps, r.pale_from).into_iter().rev() {
                            let (a, z) = cols.edges(&steps);
                            let (a, z) = (a.max(x0), z.min(x1));
                            if z < a {
                                continue;
                            }
                            let part = rect(b, a, z, y, BAR_H);
                            let c = if is_pale {
                                pale(r.kind, &t)
                            } else {
                                kind_colour(r.kind, &t)
                            };
                            if r.kind == Kind::Note {
                                window.paint_quad(outline(part, c, BorderStyle::Solid));
                            } else {
                                window.paint_quad(fill(part, c));
                            }
                        }
                    }
                    if selected {
                        window.paint_quad(fill(rect(b, x0, x1, y - 1., 2.), t.ink));
                        window.paint_quad(fill(rect(b, x0, x1, y + BAR_H - 1., 2.), t.ink));
                    }
                }
                let mut p = Paint {
                    at: b.origin,
                    window,
                };
                if cols.is_long() {
                    for (x, crosses) in ticks(&cols, &r.marks) {
                        let (x, top, low) = ((x - 1., x + 1.), y - 3., y + BAR_H + 3.);
                        if crosses {
                            p.fill(x, (top, low), t.hint);
                        } else {
                            p.fill(x, (top, y), t.hint);
                            p.fill(x, (y + BAR_H, low), t.hint);
                        }
                    }
                } else {
                    let marks = r.marks.iter().filter(|s| shown.contains(s));
                    let at: Vec<_> = marks.map(|&s| (cols.mid(s), y + BAR_H / 2.)).collect();
                    diamonds(&mut p, &at, &t);
                }
            });
        },
    )
    .size_full()
}

impl LifetimeView {
    /// Sideways and Shift scrolling move the columns. The rest is the list's.
    fn scroll_cols(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(ROW_H));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        if self.motion.take().is_some() {
            cx.notify();
        }
        if !e.modifiers.shift && dx.abs() <= dy.abs() {
            return;
        }
        let by = if dx.abs() > dy.abs() { dx } else { dy };
        self.scroll_x = (self.cols.scroll - by).max(0.);
        self.hover = None;
        cx.stop_propagation();
        cx.notify();
    }

    fn set_order(&mut self, order: Order, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        if self.order == order {
            return;
        }
        self.order = order;
        let scroll = self.list_scroll();
        let rows = std::mem::replace(&mut self.rows, Arc::new(order.rows(&d.page)));
        let new = d.page.steps.get(self.step).and_then(|s| s.new.as_deref());
        let to = row_after_sort(order, self.item_index(), new)
            .map_or(0., |ix| centred(ix, self.rows.len(), self.rows_height()));
        self.set_list_scroll(to);
        self.start_motion(Change::Sort { rows, scroll }, cx);
        cx.notify();
    }

    /// Scrolls the selected row into view.
    pub(crate) fn reveal_row(&self, strategy: ScrollStrategy) {
        if let Some(ix) = self.item_index() {
            self.list.scroll_to_item(ix, strategy);
        }
    }

    /// Where the selected item is among the rows.
    pub(crate) fn item_index(&self) -> Option<usize> {
        self.rows.iter().position(|r| Some(*r) == self.item)
    }

    /// The selected step: a frame round its column, or a line above LONG steps.
    /// The caller sets the height.
    pub(crate) fn step_frame(&self, t: &Tokens) -> Div {
        let cols = self.cols;
        let at = div().absolute().top_0();
        if cols.is_long() {
            let x = (cols.mid(self.step) - 1.).floor();
            return at.left(px(x)).w(px(2.)).bg(t.fill_hl);
        }
        at.left(px(cols.x(self.step)))
            .w(px(cols.col + 1.))
            .border_2()
            .border_color(t.fill_hl)
    }

    /// How many items there are, and how many are in the context at the step.
    fn counts(&self, d: &Data, t: &Tokens) -> Div {
        let rows = &d.page.rows;
        let one = |id: &'static str, text: String, sources| {
            let req = self.request(d, text.clone(), "", sources, &[]);
            number(id, text, Some(req), false, t)
        };
        let sources = |r: &Row| r.sources.clone();
        let all = one(
            "life-items",
            t!("life.n_items", count = format::count(rows.len() as u64)).to_string(),
            rows.iter().flat_map(sources).collect(),
        );
        let here = d.page.life.steps[self.step].context.as_ref().ok().map(|c| {
            one(
                "life-alive",
                t!(
                    "life.alive_at",
                    count = format::count(c.items.len() as u64),
                    step = format::count(self.step as u64 + 1)
                )
                .to_string(),
                c.items.iter().flat_map(|&i| sources(&rows[i])).collect(),
            )
        });
        div()
            .group(ROW_GROUP)
            .flex()
            .gap(px(12.))
            .text(Text::Data)
            .text_color(t.ink_muted)
            .child(all)
            .children(here)
    }

    /// The step header, with the rows or the stacks under it.
    fn render_body(&self, d: &Arc<Data>, count: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let now = std::time::Instant::now();
        let moving = self.motion.as_ref();
        let moving = moving.and_then(|m| Some((m.change.clone(), m.progress(now)?)));
        // The frame runs from the header to the last row, or to the bottom
        // edge when the rows go on past it.
        let stacks = matches!(moving, Some((Change::Mode, _)));
        let frame = match self.mode {
            _ if stacks => self.step_frame(t).h_full(),
            Mode::Items => self.step_frame(t).h(px(HEAD_H + count as f32 * ROW_H)),
            Mode::Stacked => self.step_frame(t).h_full(),
        };
        let frame = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(NAMES_W))
            .right_0()
            .overflow_hidden()
            .child(frame);
        // Over the rows, so it sees a sideways scroll before the list does.
        let sideways = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| v.scroll_cols(e, cx)));

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(self.render_steps(d, cx))
            .child(div().flex_1().min_h_0().child(match (moving, self.mode) {
                (Some((change, p)), _) => {
                    let list = self.row_list(d, count, cx);
                    self.render_motion(&change, p, &list, cx)
                }
                (None, Mode::Items) => self.render_rows(d, count, cx),
                (None, Mode::Stacked) => self.render_stacked(d, cx),
            }))
            .child(frame)
            // Over the frame of the selected step.
            .children(self.hover_tip(d, t).map(|tip| {
                div()
                    .absolute()
                    .top(px(HEAD_H))
                    .bottom_0()
                    .left(px(NAMES_W))
                    .right_0()
                    .child(tip)
            }))
            .child(sideways)
            .into_any_element()
    }

    pub(crate) fn render_items(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let nothing = matches!(d.page.recorded, Recorded::Nothing { .. });
        let cols = self.cols;
        // The last row of an older run says the rest is not known.
        let count = self.rows.len() + usize::from(nothing);

        // A long agent's stacks have their axis under them, not a header.
        let whole = cols.is_long() && self.mode == Mode::Stacked;
        let body = if whole {
            self.render_long(d, cx)
        } else {
            self.render_body(d, count, cx)
        };
        let body = div()
            .flex_1()
            .min_h_0()
            .mx(space::PANEL_PAD)
            .mt(px(8.))
            .child(body);

        let this = cx.entity();
        let modes = segmented_some(
            "life-mode",
            vec![
                t!("life.mode_items").to_string(),
                t!("life.mode_stacked").to_string(),
            ],
            self.mode as usize,
            |i| i == Mode::Items as usize || !nothing,
            t,
            {
                let this = this.clone();
                move |i, _, cx| {
                    this.update(cx, |v, cx| {
                        if v.mode as usize != i {
                            v.toggle_mode(cx);
                        }
                    })
                }
            },
        );
        let sorts = self.mode == Mode::Items;
        panel(t)
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(36.))
                    .flex_none()
                    .px(space::PANEL_PAD)
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .border_b_1()
                    .border_color(t.frame)
                    .child(heading(t!("life.lanes"), t))
                    .child(modes)
                    .when(!whole, |el| {
                        el.child(
                            div()
                                .text(Text::Data)
                                .text_color(t.ink_muted)
                                .child(t!("life.sort_by").to_string()),
                        )
                        .child(segmented_some(
                            "life-sort",
                            vec![
                                t!("life.sort_arrival").to_string(),
                                t!("life.sort_size").to_string(),
                            ],
                            if sorts { self.order as usize } else { 0 },
                            |_| sorts,
                            t,
                            move |i, _, cx| {
                                let order = if i == 0 { Order::Arrival } else { Order::Size };
                                this.update(cx, |v, cx| v.set_order(order, cx));
                            },
                        ))
                    })
                    .when(cols.is_long() && sorts, |el| el.child(self.counts(d, t)))
                    .when(!nothing, |el| el.child(hint_note(t))),
            )
            .child(body)
            .child(legend(d, cols, self.mode, t))
            .into_any_element()
    }

    /// One header cell per step on screen.
    fn step_heads(&self, d: &Data, t: &Tokens) -> Vec<AnyElement> {
        let cols = self.cols;
        let head = |i: usize| {
            let s = &d.page.life.steps[i];
            let tools: Vec<&str> = s.tool_uses.iter().map(|u| u.name.as_str()).collect();
            let tools = if tools.is_empty() {
                t!("run.no_calls").to_string()
            } else {
                tools.join(", ")
            };
            div()
                .absolute()
                .left(px(cols.x(i)))
                .top_0()
                .w(px(cols.col))
                .h_full()
                .pt(px(2.))
                .pl(px(5.))
                .pr(px(4.))
                .border_l_1()
                .border_color(t.rule)
                .overflow_hidden()
                .whitespace_nowrap()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text(Text::Data)
                        .child(format::count(i as u64 + 1))
                        .when(s.cache.cut, |el| {
                            el.child(div().text_color(t.trace).child("▼"))
                        })
                        .when(!s.compactions.is_empty(), |el| {
                            el.child(lifetime_axis::compact_sign(t))
                        }),
                )
                .child(
                    div()
                        .text(Text::Caption)
                        .text_color(t.ink_muted)
                        .truncate()
                        .child(tools),
                )
                .child(
                    div()
                        .mt(px(3.))
                        .h(px(4.))
                        .bg(t.rule)
                        .child(div().h_full().w(relative(s.cache.share())).bg(t.ink)),
                )
                .into_any_element()
        };
        cols.visible().map(head).collect()
    }

    /// The step header. It stays put while the rows scroll.
    fn render_steps(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let cols = self.cols;
        let steps = if cols.is_long() {
            let axis = div()
                .size_full()
                .child(lifetime_axis::marks(d, cols, t))
                .child(lifetime_axis::labels(cols, self.step, t))
                .child(lifetime_axis::cache_strip(d.clone(), cols, *t));
            vec![axis.into_any_element()]
        } else {
            self.step_heads(d, t)
        };
        let label = |key: &str| {
            div()
                .text(Text::Data)
                .text_color(t.ink_muted)
                .child(t!(key).to_string())
        };
        div()
            .h(px(HEAD_H))
            .flex_none()
            .flex()
            .border_b_1()
            .border_color(t.ink)
            .child(
                div()
                    .w(px(NAMES_W))
                    .flex_none()
                    .pr(px(12.))
                    .pb(px(2.))
                    .flex()
                    .items_end()
                    .justify_between()
                    .when(self.mode == Mode::Items, |el| {
                        el.child(label("life.col_item"))
                            .child(label("life.col_size"))
                    }),
            )
            .child(
                div()
                    .id("life-steps-head")
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|v, e: &MouseDownEvent, _, cx| {
                            let x = f32::from(e.position.x - v.plot.get().origin.x);
                            if let Some(step) = v.cols.step_at(x) {
                                v.select_step(step, cx);
                            }
                        }),
                    )
                    .child(measure(self.plot.clone()))
                    .children(steps),
            )
    }

    fn row_list(&self, d: &Arc<Data>, count: usize, cx: &mut Context<Self>) -> RowList {
        let long = self.cols.is_long();
        RowList {
            view: cx.entity(),
            subject: self.subject(d),
            d: d.clone(),
            rows: self.rows.clone(),
            count,
            cols: self.cols,
            item: self.item,
            here: (long && d.page.life.steps[self.step].context.is_ok()).then_some(self.step),
            max: name_chars(cx),
            t: *tokens(cx),
        }
    }

    fn render_rows(&self, d: &Arc<Data>, count: usize, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.row_list(d, count, cx);
        uniform_list("life-rows", count, move |range, _, _| {
            range.map(|ix| rows.row(ix)).collect::<Vec<_>>()
        })
        .track_scroll(&self.list)
        .size_full()
        .into_any_element()
    }
}

/// What the rows are drawn from. The page draws rows itself during a motion,
/// when its own entity cannot be read, so everything they need is here.
pub(crate) struct RowList {
    view: gpui::Entity<LifetimeView>,
    subject: String,
    pub d: Arc<Data>,
    rows: Arc<Vec<usize>>,
    /// With the last line of an older run, which has no row.
    pub count: usize,
    cols: Cols,
    item: Option<usize>,
    /// The step whose missing items are grey: the selected one in a long
    /// agent. None when that step is not recorded, since it is not known then.
    here: Option<usize>,
    /// Characters that fit in a name.
    max: usize,
    t: Tokens,
}

impl RowList {
    pub fn row(&self, ix: usize) -> AnyElement {
        let t = &self.t;
        let Some(&row) = self.rows.get(ix) else {
            let bars = bar_canvas(self.d.clone(), None, self.cols, false, *t);
            return line(t)
                .child(
                    div()
                        .w(px(NAMES_W))
                        .flex_none()
                        .text_color(t.ink_muted)
                        .child(t!("life.nr_items").to_string()),
                )
                .child(div().flex_1().h_full().child(bars))
                .into_any_element();
        };
        let spans = &self.d.page.rows[row].spans;
        let missing = |step: usize| !spans.iter().any(|s| s.recorded && s.steps.contains(&step));
        let look = Look {
            cols: self.cols,
            selected: self.item == Some(row),
            grey: self.here.is_some_and(missing),
            max: self.max,
        };
        self.item_row(row, look)
    }

    fn item_row(&self, row: usize, look: Look) -> AnyElement {
        let (d, t) = (&self.d, &self.t);
        let Look {
            cols,
            selected,
            grey,
            max,
        } = look;
        let r = &d.page.rows[row];
        let name = row_name(&r.name, d);
        let size_text = format::count(r.chars);
        let req = SourceRequest {
            occurrences: Default::default(),
            what: name.clone(),
            subject: self.subject.clone(),
            value: size_text.clone(),
            sources: r.sources.clone().into(),
            marks: &[],
        };
        // The size opens its lines, so only the name and the bar select.
        let part = |id: &'static str| {
            let (view, d, name) = (self.view.clone(), d.clone(), name.clone());
            div()
                .id((id, row))
                .h_full()
                .cursor_pointer()
                // An item can have many values to count, so only on hover.
                .tooltip(move |window, cx| Tooltip::new(row_tip(&d, row, &name)).build(window, cx))
                .on_click(move |_, _, cx| view.update(cx, |v, cx| v.select_item(row, cx)))
        };
        line(t)
            .group(ROW_GROUP)
            .relative()
            .when(grey, |el| el.text_color(t.ink_muted))
            .when(selected, |el| {
                el.bg(t.soft_hl).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(3.))
                        .bg(t.fill_hl),
                )
            })
            .child(
                part("life-name")
                    .w(px(NAMES_W - SIZE_W))
                    .flex_none()
                    .pl(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(kind_swatch(r.kind, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format::middle(&name, max)),
                    ),
            )
            .child(
                div()
                    .w(px(SIZE_W))
                    .flex_none()
                    .pr(px(12.))
                    .flex()
                    .justify_end()
                    .child(number(("life-size", row), size_text, Some(req), false, t)),
            )
            .child(part("life-bar").flex_1().child(bar_canvas(
                d.clone(),
                Some(row),
                cols,
                selected,
                *t,
            )))
            .into_any_element()
    }
}

/// Says that references are hints, and what a hint is.
pub(crate) fn hint_note(t: &Tokens) -> impl IntoElement + use<> {
    div()
        .id("life-hint")
        .ml_auto()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .text(Text::Data)
        .text_color(t.hint)
        .child(diamond_icon(t))
        .child(t!("life.legend_hint").to_string())
        .tooltip(|window, cx| {
            Tooltip::element(|_, _| {
                div()
                    .max_w(px(420.))
                    .child(t!("life.hint_help").to_string())
            })
            .build(window, cx)
        })
}

/// An empty row of the list.
fn line(t: &Tokens) -> Div {
    div()
        .w_full()
        .h(px(ROW_H))
        .flex()
        .items_center()
        .border_b_1()
        .border_color(t.rule)
        .text(Text::Data)
}

/// How a row is drawn.
#[derive(Clone, Copy)]
struct Look {
    cols: Cols,
    selected: bool,
    /// Not in the context at the selected step.
    grey: bool,
    /// Characters that fit in its name.
    max: usize,
}

/// The kinds and marks on the page. The system prompt and tools share one.
fn legend(d: &Data, cols: Cols, mode: Mode, t: &Tokens) -> Div {
    let mut kinds: Vec<Kind> = d.page.rows.iter().map(|r| r.kind).collect();
    kinds.sort();
    kinds.dedup();
    if kinds.contains(&Kind::System) {
        kinds.retain(|k| *k != Kind::Tools);
    }
    let gaps = d
        .page
        .rows
        .iter()
        .any(|r| r.spans.iter().any(|s| !s.recorded));
    let entry = |swatch: Div, text: String| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(swatch)
            .child(text)
    };
    let recorded = !matches!(d.page.recorded, Recorded::Nothing { .. });
    let faded = recorded.then(|| {
        let swatch = pale_swatch(Kind::Result, t);
        entry(swatch, t!("life.legend_faded").to_string())
    });
    // The chart by kind has no marks.
    let refs = (recorded && !(cols.is_long() && mode == Mode::Stacked)).then(|| {
        let sign = if cols.is_long() {
            let tick = div().w(px(2.)).h(px(BAR_H + 6.)).bg(t.hint);
            div().w(px(12.)).flex().justify_center().child(tick)
        } else {
            div().child(diamond_icon(t))
        };
        entry(sign, t!("life.legend_refs").to_string())
    });
    let unknown = gaps.then(|| {
        entry(
            div()
                .w(px(22.))
                .h(px(BAR_H))
                .flex_none()
                .bg(t.soft_hl)
                .border_1()
                .border_dashed()
                .border_color(t.fill_hl),
            t!("life.leg_nr").to_string(),
        )
    });
    let reach = (mode == Mode::Stacked).then(|| {
        let line = div().w(px(14.)).h(px(2.)).flex_none().bg(t.ink);
        entry(line, t!("life.legend_cache").to_string())
    });
    let strip = (cols.is_long() && mode == Mode::Items).then(|| {
        let swatch = div().w(px(22.)).h(px(BAR_H)).flex_none().bg(t.k_sys);
        entry(swatch, t!("life.cache_strip").to_string())
    });
    let cut = (!d.page.cuts.is_empty()).then(|| {
        let sign = div().text_color(t.trace).child("▼");
        entry(sign, t!("life.leg_cut").to_string())
    });
    let compacted = (!d.page.compactions.is_empty()).then(|| {
        entry(
            lifetime_axis::compact_sign(t),
            t!("life.leg_compact").to_string(),
        )
    });
    div()
        .flex_none()
        .px(space::PANEL_PAD)
        .py(px(7.))
        .flex()
        .flex_wrap()
        .gap_x(px(16.))
        .border_t_1()
        .border_color(t.rule)
        .text(Text::Caption)
        .text_color(t.ink_muted)
        .children(
            kinds
                .into_iter()
                .map(|k| entry(kind_swatch(k, t), kind_label(k))),
        )
        .children(faded)
        .children(refs)
        .children(unknown)
        .children(reach)
        .children(strip)
        .children(cut)
        .children(compacted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifetime_view::tests::data;

    #[test]
    fn few_steps_fill_the_width() {
        let c = Cols::new(800., 8, 0.);
        assert_eq!(c.col, 100.);
        assert_eq!(c.visible(), 0..8);
        assert_eq!(c.step_at(250.), Some(2));
    }

    #[test]
    fn many_steps_scroll() {
        let c = Cols::new(640., 40, 1e9);
        assert_eq!((c.col, c.scroll), (64., 1920.));
        assert_eq!(c.visible(), 30..40);
        assert_eq!(c.x(30), 0.);
        assert_eq!(c.step_at(0.), Some(30));
        assert_eq!(Cols::new(640., 40, -5.).scroll, 0.);
    }

    #[test]
    fn reveal_moves_as_little_as_possible() {
        let c = Cols::new(640., 40, 0.);
        assert_eq!(c.reveal(3), 0.);
        assert_eq!(c.reveal(12), 192.);
        // Back to the left, the step's left edge is what comes into view.
        assert_eq!(Cols::new(640., 40, 640.).reveal(2), 128.);
    }

    #[test]
    fn no_steps_do_not_divide_by_zero() {
        let c = Cols::new(800., 0, 0.);
        assert_eq!(c.visible(), 0..0);
        assert_eq!(c.step_at(10.), None);
        // Before the first paint the plot has no width.
        assert_eq!(Cols::new(0., 5, 0.).visible(), 0..0);
    }

    #[test]
    fn every_name_has_text() {
        for (id, agent) in [
            ("l-parent", 0),
            ("l-parent", 1),
            ("s-background", 0),
            ("s-background", 1),
            ("s-solo", 0),
        ] {
            let d = data(id, agent);
            for r in &d.page.rows {
                let name = row_name(&r.name, &d);
                assert!(!name.trim().is_empty(), "{id} {agent} {:?}", r.name);
                assert!(!name.contains("life."), "{name}");
            }
        }
        let d = data("s-solo", 0);
        assert!(!row_name(&Name::Text(String::new()), &d).is_empty());
        assert!(!row_name(&Name::Output { step: None }, &d).is_empty());
    }

    #[test]
    fn forty_steps_still_scroll() {
        let c = Cols::new(640., 40, 0.);
        assert!(!c.is_long());
        assert_eq!(c.col, 64.);
        let c = Cols::new(640., 41, 99.);
        assert!(c.is_long());
        assert_eq!((c.scroll, c.visible()), (0., 0..41));
    }

    #[test]
    fn steps_cover_every_pixel_once() {
        for count in [41, 400, 1_000] {
            let c = Cols::new(700., count, 0.);
            let mut end = 0;
            for step in 0..count {
                let p = c.pixels(step);
                assert_eq!(p.start, end, "{count} {step}");
                assert!(p.end >= p.start);
                end = p.end;
            }
            assert!((699..=701).contains(&end), "{count} {end}");
        }
    }

    #[test]
    fn a_click_finds_its_step() {
        let c = Cols::new(700., 400, 0.);
        for s in 0..400 {
            assert_eq!(c.step_at(c.x(s) + c.col / 2.), Some(s));
        }
    }
}
