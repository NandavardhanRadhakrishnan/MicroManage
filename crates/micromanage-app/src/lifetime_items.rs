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
use crate::lifetime_view::{Data, LifetimeView, Order};
use crate::theme::{Text, TextStyle, Tokens, UI_FONT, panel, space, tokens};
use crate::widgets::{ROW_GROUP, heading, number, segmented};

pub const MIN_COL: f32 = 64.;
pub const NAMES_W: f32 = 330.;
pub const ROW_H: f32 = 22.;
/// The column header: the step, its tools and its cache bar.
const HEAD_H: f32 = 54.;
const BAR_H: f32 = 10.;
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
    /// is clamped.
    pub fn new(width: f32, count: usize, scroll: f32) -> Cols {
        let col = (width / count.max(1) as f32).max(MIN_COL);
        let most = (col * count as f32 - width).max(0.);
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

fn kind_label(kind: Kind) -> String {
    match kind {
        Kind::System | Kind::Tools => t!("life.kind_fixed"),
        Kind::Message => t!("life.kind_msg"),
        Kind::Output => t!("life.kind_out"),
        Kind::Result => t!("life.kind_res"),
        Kind::Handback => t!("life.kind_hb"),
        Kind::Note => t!("life.kind_note"),
    }
    .to_string()
}

/// The full name, size and arrival, and what the size leaves out.
fn row_tip(r: &Row, name: &str) -> String {
    let count = |n: u64| format::count(n);
    let mut lines = vec![
        crate::widgets::clip(name, 300).to_string(),
        t!("life.sel_size", chars = count(r.chars)).to_string(),
        t!("life.tt_arrived", step = count(r.first as u64 + 1)).to_string(),
    ];
    if r.other_parts > 0 {
        lines.push(t!("life.tt_parts", count = count(r.other_parts.into())).to_string());
    }
    if r.empty_thinking > 0 {
        lines.push(t!("life.tt_thinking", count = count(r.empty_thinking.into())).to_string());
    }
    lines.join("\n")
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
                for step in shown.clone() {
                    let x = cols.x(step);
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
                    let x0 = cols.x(s.steps.start).max(-4.);
                    let x1 = cols.x(s.steps.end).min(cols.width + 4.);
                    let bar = rect(b, x0, x1, y, BAR_H);
                    if !s.recorded {
                        window.paint_quad(fill(bar, t.soft_hl));
                        window.paint_quad(outline(bar, t.fill_hl, BorderStyle::Dashed));
                    } else if r.kind == Kind::Note {
                        window.paint_quad(outline(bar, t.ink_muted, BorderStyle::Solid));
                    } else {
                        window.paint_quad(fill(bar, kind_colour(r.kind, &t)));
                    }
                    if selected {
                        window.paint_quad(fill(rect(b, x0, x1, y - 1., 2.), t.ink));
                        window.paint_quad(fill(rect(b, x0, x1, y + BAR_H - 1., 2.), t.ink));
                    }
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
        if !e.modifiers.shift && dx.abs() <= dy.abs() {
            return;
        }
        let by = if dx.abs() > dy.abs() { dx } else { dy };
        self.scroll_x = (self.cols.scroll - by).max(0.);
        cx.stop_propagation();
        cx.notify();
    }

    fn set_order(&mut self, order: Order, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        self.order = order;
        self.rows = Arc::new(order.rows(&d.page));
        self.reveal_row(ScrollStrategy::Center);
        cx.notify();
    }

    /// Scrolls the selected row into view.
    pub(crate) fn reveal_row(&self, strategy: ScrollStrategy) {
        if let Some(ix) = self
            .item
            .and_then(|i| self.rows.iter().position(|r| *r == i))
        {
            self.list.scroll_to_item(ix, strategy);
        }
    }

    pub(crate) fn render_items(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let nothing = matches!(d.page.recorded, Recorded::Nothing { .. });
        let cols = self.cols;
        // The last row of an older run says the rest is not known.
        let count = self.rows.len() + usize::from(nothing);

        // The frame runs from the header to the last row, or to the bottom
        // edge when the rows go on past it.
        let frame = div()
            .absolute()
            .left(px(cols.x(self.step)))
            .top_0()
            .w(px(cols.col + 1.))
            .h(px(HEAD_H + count as f32 * ROW_H))
            .border_2()
            .border_color(t.fill_hl);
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

        let body = div()
            .flex_1()
            .min_h_0()
            .mx(space::PANEL_PAD)
            .mt(px(8.))
            .relative()
            .flex()
            .flex_col()
            .child(self.render_steps(d, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_rows(d, count, cx)),
            )
            .child(frame)
            .child(sideways);

        let this = cx.entity();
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
                    .child(
                        div()
                            .text(Text::Data)
                            .text_color(t.ink_muted)
                            .child(t!("life.sort_by").to_string()),
                    )
                    .child(segmented(
                        "life-sort",
                        vec![
                            t!("life.sort_arrival").to_string(),
                            t!("life.sort_size").to_string(),
                        ],
                        self.order as usize,
                        t,
                        move |i, _, cx| {
                            let order = if i == 0 { Order::Arrival } else { Order::Size };
                            this.update(cx, |v, cx| v.set_order(order, cx));
                        },
                    )),
            )
            .child(body)
            .child(legend(d, t))
            .into_any_element()
    }

    /// The column header. It stays put while the rows scroll.
    fn render_steps(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let cols = self.cols;
        let steps = cols.visible().map(|i| {
            let s = &d.page.life.steps[i];
            let tools: Vec<&str> = s.tool_uses.iter().map(|u| u.name.as_str()).collect();
            let tools = if tools.is_empty() {
                t!("run.no_calls").to_string()
            } else {
                tools.join(", ")
            };
            let read = if s.cache.prompt == 0 {
                0.
            } else {
                (s.cache.read as f32 / s.cache.prompt as f32).min(1.)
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
                        .gap(px(5.))
                        .text(Text::Data)
                        .child(format::count(i as u64 + 1))
                        .when(s.cache.cut, |el| {
                            el.child(div().text_color(t.trace).child("▼"))
                        })
                        .when(!s.compactions.is_empty(), |el| el.child("□")),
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
                        .child(div().h_full().w(relative(read)).bg(t.ink)),
                )
        });
        let plot = self.plot.clone();
        let measure = canvas(
            move |b, window, _| {
                // A refresh asked for while drawing is dropped, so the columns
                // are placed again in the next frame.
                if plot.get().size.width != b.size.width {
                    window.on_next_frame(|window, _| window.refresh());
                }
                plot.set(b);
            },
            |_, _, _, _| (),
        )
        .absolute()
        .size_full();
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
                    .child(label("life.col_item"))
                    .child(label("life.col_size")),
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
                    .child(measure)
                    .children(steps),
            )
    }

    fn render_rows(&self, d: &Arc<Data>, count: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let (d, rows, cols, item) = (d.clone(), self.rows.clone(), self.cols, self.item);
        let max = name_chars(cx);
        let view = cx.entity();
        let list = uniform_list("life-rows", count, move |range, _, cx| {
            range
                .map(|ix| match rows.get(ix) {
                    Some(&row) => item_row(&view, &d, row, cols, item == Some(row), max, &t, cx),
                    None => line(&t)
                        .child(
                            div()
                                .w(px(NAMES_W))
                                .flex_none()
                                .text_color(t.ink_muted)
                                .child(t!("life.nr_items").to_string()),
                        )
                        .child(div().flex_1().h_full().child(bar_canvas(
                            d.clone(),
                            None,
                            cols,
                            false,
                            t,
                        )))
                        .into_any_element(),
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.list)
        .size_full();
        list.into_any_element()
    }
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

#[expect(clippy::too_many_arguments, reason = "one row of the list")]
fn item_row(
    view: &gpui::Entity<LifetimeView>,
    d: &Arc<Data>,
    row: usize,
    cols: Cols,
    selected: bool,
    max: usize,
    t: &Tokens,
    cx: &App,
) -> AnyElement {
    let r = &d.page.rows[row];
    let name = row_name(&r.name, d);
    let size_text = format::count(r.chars);
    let req = view
        .read(cx)
        .request(d, name.clone(), size_text.clone(), r.sources.clone(), &[]);
    let tip = row_tip(r, &name);
    // The size opens its lines, so only the name and the bar select.
    let part = |id: &'static str| {
        let (view, tip) = (view.clone(), tip.clone());
        div()
            .id((id, row))
            .h_full()
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(move |_, _, cx| view.update(cx, |v, cx| v.select_item(row, cx)))
    };
    line(t)
        .group(ROW_GROUP)
        .relative()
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

/// The kinds on the page, in order. The system prompt and tools share one.
fn legend(d: &Data, t: &Tokens) -> Div {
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
        .children(unknown)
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
}
