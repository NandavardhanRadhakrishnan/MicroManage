//! The Lifetime page's Stacked mode: each step's context as one stack.

use std::ops::Range;
use std::sync::Arc;

use gpui::{
    AnyElement, BorderStyle, Bounds, ContentMask, Context, Div, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, PathBuilder, Pixels, Point,
    StatefulInteractiveElement, Styled, Window, canvas, div, fill, outline, point,
    prelude::FluentBuilder, px, size,
};
use micromanage_core::lifetime_page::{Kind, LifetimePage, Row};
use rust_i18n::t;

use crate::format;
use crate::history_chart::count_step;
use crate::lifetime_items::{Cols, NAMES_W, kind_colour, kind_swatch, not_counted, row_name};
use crate::lifetime_view::{Data, LifetimeView};
use crate::theme::{Text, TextStyle, Tokens, blend, tokens};
use crate::widgets::{ROW_GROUP, heading, number};

/// Room above the tallest stack for its total.
const TOTAL_H: f32 = 24.;
/// A step whose context is not recorded.
const GAP_H: f32 = 24.;
/// How much of its column a stack fills.
const STACK_SHARE: f32 = 0.57;
/// How far the cache tick reaches past the stack.
const TICK: f32 = 9.;
/// The tooltip's width, and the most height it needs.
const TIP_W: f32 = 260.;
const TIP_H: f32 = 124.;

/// Characters to pixels in a plot `h` high.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    pub max: u64,
    pub h: f32,
}

impl Scale {
    pub fn y(&self, chars: u64) -> f32 {
        let room = (self.h - TOTAL_H).max(0.);
        self.h - (chars as f64 / self.max.max(1) as f64) as f32 * room
    }

    /// The values with a line across the plot.
    pub fn lines(&self) -> Vec<u64> {
        let step = count_step(self.max as f64) as u64;
        (1..=self.max / step).map(|i| i * step).collect()
    }
}

/// One item in one step's stack.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub row: usize,
    /// From the start of the step's prompt.
    pub chars: Range<u64>,
}

/// Bottom to top, in prompt order, so that the cached part is in one piece.
/// `None` when the step is not recorded.
pub fn stack(page: &LifetimePage, step: usize) -> Option<Vec<Part>> {
    let items = &page.life.steps[step].context.as_ref().ok()?.items;
    let mut at = 0;
    let parts = items.iter().map(|&row| {
        let start = at;
        at += page.rows[row].chars;
        Part {
            row,
            chars: start..at,
        }
    });
    Some(parts.collect())
}

/// The left and right edges of a step's stack.
pub fn stack_x(cols: &Cols, step: usize) -> (f32, f32) {
    let half = cols.col * STACK_SHARE / 2.;
    (cols.mid(step) - half, cols.mid(step) + half)
}

/// The step and row under a point of the plot.
pub fn hit(
    page: &LifetimePage,
    cols: &Cols,
    scale: &Scale,
    x: f32,
    y: f32,
) -> Option<(usize, usize)> {
    let step = cols.step_at(x)?;
    let (x0, x1) = stack_x(cols, step);
    if x < x0 || x >= x1 {
        return None;
    }
    stack(page, step)?
        .iter()
        .find(|p| y >= scale.y(p.chars.end) && y < scale.y(p.chars.start))
        .map(|p| (step, p.row))
}

/// The steps an item was in the context, as far as they are recorded.
pub fn span_text(r: &Row) -> String {
    let no = |step: usize| format::count(step as u64);
    let Some(last) = r.spans.iter().rposition(|s| s.recorded) else {
        return String::new();
    };
    let (a, b) = (r.first + 1, r.spans[last].steps.end);
    let text = if a == b {
        t!("life.sel_span_one", a = no(a))
    } else {
        t!("life.sel_span", a = no(a), b = no(b))
    };
    if r.spans[..last].iter().all(|s| s.recorded) {
        return text.to_string();
    }
    format!("{text}\n{}", t!("life.sel_span_gaps"))
}

/// Paints in the plot's own coordinates.
pub(crate) struct Paint<'a> {
    pub at: Point<Pixels>,
    pub window: &'a mut Window,
}

impl Paint<'_> {
    fn bounds(&self, x: (f32, f32), y: (f32, f32)) -> Bounds<Pixels> {
        Bounds::new(
            point(self.at.x + px(x.0), self.at.y + px(y.0)),
            size(px(x.1 - x.0), px(y.1 - y.0)),
        )
    }

    pub fn fill(&mut self, x: (f32, f32), y: (f32, f32), c: gpui::Rgba) {
        let b = self.bounds(x, y);
        self.window.paint_quad(fill(b, c));
    }

    pub fn frame(&mut self, x: (f32, f32), y: (f32, f32), c: gpui::Rgba, style: BorderStyle) {
        let b = self.bounds(x, y);
        self.window.paint_quad(outline(b, c, style));
    }

    /// A 2 px outline round a part, however thin the part is.
    fn ring(&mut self, x: (f32, f32), y: (f32, f32), c: gpui::Rgba) {
        let b = self.bounds((x.0 - 2., x.1 + 2.), (y.0 - 2., y.1 + 2.));
        self.window
            .paint_quad(outline(b, c, BorderStyle::Solid).border_widths(px(2.)));
    }

    /// A four-sided shape between two upright edges.
    fn band(&mut self, x: (f32, f32), left: (f32, f32), right: (f32, f32), c: gpui::Rgba) {
        let at = |x: f32, y: f32| point(self.at.x + px(x), self.at.y + px(y));
        let mut b = PathBuilder::fill();
        b.move_to(at(x.0, left.0));
        b.line_to(at(x.1, right.0));
        b.line_to(at(x.1, right.1));
        b.line_to(at(x.0, left.1));
        b.close();
        if let Ok(path) = b.build() {
            self.window.paint_path(path, c);
        }
    }

    /// A step whose context is not recorded.
    fn gap(&mut self, x: (f32, f32), h: f32, t: &Tokens) {
        self.fill(x, (h - GAP_H, h), t.soft_hl);
        self.frame(x, (h - GAP_H, h), t.fill_hl, BorderStyle::Dashed);
    }
}

/// Everything on the plot that is not text.
fn stacks_canvas(
    d: Arc<Data>,
    cols: Cols,
    scale: Scale,
    item: Option<usize>,
    hover: Option<(usize, usize)>,
    t: Tokens,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let mask = ContentMask { bounds: b };
            window.with_content_mask(Some(mask), |window| {
                let mut p = Paint {
                    at: b.origin,
                    window,
                };
                let shown = cols.visible();
                for step in shown.clone() {
                    let x = cols.x(step);
                    p.fill((x, x + 1.), (0., scale.h), t.rule);
                }
                for v in scale.lines() {
                    let y = scale.y(v);
                    p.fill((0., cols.width), (y, y + 1.), t.rule);
                }
                // Where the selected item is in a step's stack.
                let place = |step: usize| {
                    let parts = stack(&d.page, step)?;
                    let part = parts.into_iter().find(|p| Some(p.row) == item)?;
                    Some((scale.y(part.chars.end), scale.y(part.chars.start)))
                };
                if item.is_some() {
                    let ribbon = blend(t.fill_hl, 0.26, &t);
                    let last = shown.end.min(cols.count.saturating_sub(1));
                    for step in shown.start.saturating_sub(1)..last {
                        if let (Some(a), Some(b)) = (place(step), place(step + 1)) {
                            let x = (stack_x(&cols, step).1, stack_x(&cols, step + 1).0);
                            p.band(x, a, b, ribbon);
                        }
                    }
                }
                for step in shown.clone() {
                    let x = stack_x(&cols, step);
                    let Some(parts) = stack(&d.page, step) else {
                        p.gap(x, scale.h, &t);
                        continue;
                    };
                    for part in &parts {
                        let (top, low) = (scale.y(part.chars.end), scale.y(part.chars.start));
                        // A line of the board keeps neighbours apart.
                        let top = if low - top >= 3. { top + 1. } else { top };
                        let r = &d.page.rows[part.row];
                        let faded = item.is_some_and(|i| i != part.row);
                        let share = if faded { 0.45 } else { 1. };
                        let c = blend(kind_colour(r.kind, &t), share, &t);
                        if r.kind == Kind::Note && low - top >= 3. {
                            p.frame(x, (top, low), c, BorderStyle::Solid);
                        } else {
                            p.fill(x, (top, low), c);
                        }
                    }
                    if let Some(reach) = d.page.steps[step].reach_chars {
                        let y = scale.y(reach);
                        p.fill((x.0 - TICK, x.1 + TICK), (y - 1., y + 1.), t.ink);
                    }
                }
                for step in shown {
                    if let Some(y) = place(step) {
                        p.ring(stack_x(&cols, step), y, t.ink);
                    }
                }
                if let Some((step, row)) = hover {
                    let parts = stack(&d.page, step).unwrap_or_default();
                    if let Some(part) = parts.iter().find(|p| p.row == row) {
                        let y = (scale.y(part.chars.end), scale.y(part.chars.start));
                        p.ring(stack_x(&cols, step), y, t.fill_hl);
                    }
                }
            });
        },
    )
    .absolute()
    .size_full()
}

impl LifetimeView {
    pub(crate) fn scale(&self, d: &Data) -> Scale {
        Scale {
            max: d.page.peak.as_ref().map_or(0, |p| p.value),
            h: f32::from(self.stack_plot.get().size.height),
        }
    }

    /// The step and row under the pointer.
    fn part_at(&self, at: Point<Pixels>) -> Option<(usize, usize)> {
        let d = self.data()?;
        let at = at - self.stack_plot.get().origin;
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        hit(&d.page, &self.cols, &self.scale(&d), x, y)
    }

    fn set_hover(&mut self, hover: Option<(usize, usize)>, cx: &mut Context<Self>) {
        if self.hover != hover {
            self.hover = hover;
            cx.notify();
        }
    }

    /// What is under the step header in Stacked mode.
    pub(crate) fn render_stacked(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let (cols, scale) = (self.cols, self.scale(d));
        let totals = cols.visible().filter_map(|step| {
            let c = d.page.life.steps[step].context.as_ref().ok()?;
            let text = format::count(c.chars.value);
            let what = t!("life.step_title", step = format::count(step as u64 + 1));
            let sources = c.chars.sources.clone();
            let req = self.request(d, what.to_string(), text.clone(), sources, &[]);
            let label = div()
                .group(ROW_GROUP)
                .absolute()
                .left(px(cols.x(step)))
                .w(px(cols.col))
                .top(px(scale.y(c.chars.value) - 19.))
                .flex()
                .justify_center()
                .text(Text::Caption)
                .child(number(("life-total", step), text, Some(req), false, t));
            Some(label)
        });
        let plot = div()
            .id("life-stacks")
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .overflow_hidden()
            .when(self.hover.is_some(), |el| el.cursor_pointer())
            .child(measure(self.stack_plot.clone()))
            .child(stacks_canvas(
                d.clone(),
                cols,
                scale,
                self.item,
                self.hover,
                *t,
            ))
            .children(totals)
            .children(self.hover.map(|at| part_tip(d, &cols, &scale, at, t)))
            .on_mouse_move(cx.listener(|v, e: &MouseMoveEvent, _, cx| {
                let at = v.part_at(e.position);
                v.set_hover(at, cx);
            }))
            .on_hover(cx.listener(|v, over: &bool, _, cx| {
                if !over {
                    v.set_hover(None, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, e: &MouseDownEvent, _, cx| {
                    if let Some((_, row)) = v.part_at(e.position) {
                        v.select_item(row, cx);
                    }
                }),
            );
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .w(px(NAMES_W))
                    .flex_none()
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    .children(value_labels(&scale, t))
                    .child(self.item_box(d, t)),
            )
            .child(plot)
            .into_any_element()
    }

    /// The selected item, where the row names are in Items.
    fn item_box(&self, d: &Data, t: &Tokens) -> Div {
        let card = div()
            .w(px(270.))
            .flex_none()
            .p(px(12.))
            .border_1()
            .border_t_0()
            .border_color(t.rule)
            .bg(t.board)
            .text(Text::Data)
            .text_color(t.ink_muted);
        let Some(row) = self.item else {
            return card.child(t!("life.sel_none").to_string());
        };
        let r = &d.page.rows[row];
        let name = row_name(&r.name, d);
        let count = format::count(r.chars);
        let req = self.request(d, name.clone(), count.clone(), r.sources.clone(), &[]);
        let size_text = t!("life.sel_size", chars = count).to_string();
        card.group(ROW_GROUP)
            .child(heading(t!("life.sel_h"), t))
            .child(
                div()
                    .py(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_color(t.ink)
                    .child(kind_swatch(r.kind, t))
                    .child(div().flex_1().min_w_0().truncate().child(name)),
            )
            .child(
                div()
                    .flex()
                    .child(number("life-sel-size", size_text, Some(req), false, t)),
            )
            .child(span_text(r))
    }
}

/// The value of each line across the plot, at its left.
fn value_labels(scale: &Scale, t: &Tokens) -> Vec<Div> {
    let label = |v: u64| {
        div()
            .absolute()
            .right(px(10.))
            .top(px(scale.y(v) - 8.))
            .text(Text::Caption)
            .text_color(t.ink_muted)
            .child(format::count(v))
    };
    scale.lines().into_iter().map(label).collect()
}

/// What a part is, above it, or below it when there is no room.
fn part_tip(d: &Data, cols: &Cols, scale: &Scale, (step, row): (usize, usize), t: &Tokens) -> Div {
    let r = &d.page.rows[row];
    let no = |step: usize| format::count(step as u64 + 1);
    let mut lines = vec![
        t!(
            "life.tt_step",
            step = no(step),
            chars = format::count(r.chars)
        )
        .to_string(),
        t!("life.tt_arrived", step = no(r.first)).to_string(),
    ];
    lines.extend(not_counted(r));
    let parts = stack(&d.page, step).unwrap_or_default();
    let (top, low) = parts
        .iter()
        .find(|p| p.row == row)
        .map_or((0., 0.), |p| (scale.y(p.chars.end), scale.y(p.chars.start)));
    let left = (cols.mid(step) - TIP_W / 2.).clamp(0., (cols.width - TIP_W).max(0.));
    let tip = div()
        .absolute()
        .left(px(left))
        .w(px(TIP_W))
        .px(px(10.))
        .py(px(8.))
        .bg(t.board)
        .border_1()
        .border_color(t.ink)
        .text(Text::Data)
        .child(div().truncate().child(row_name(&r.name, d)))
        .children(lines);
    if top >= TIP_H {
        tip.bottom(px(scale.h - top + 8.))
    } else {
        // A part that fills the plot has the box inside it.
        tip.top(px((low + 8.).min(scale.h - TIP_H).max(0.)))
    }
}

/// Keeps a part's bounds from the last paint. A refresh asked for while
/// drawing is dropped, so what depends on them is placed in the next frame.
pub(crate) fn measure(to: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(
        move |b, window, _| {
            if to.get().size != b.size {
                window.on_next_frame(|window, _| window.refresh());
            }
            to.set(b);
        },
        |_, _, _, _| (),
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifetime_view::tests::data;

    #[test]
    fn a_stack_is_as_tall_as_its_context() {
        for (id, agent) in [
            ("l-short", 0),
            ("l-cache", 0),
            ("l-leave", 0),
            ("l-gaps", 0),
            ("l-parent", 1),
        ] {
            let d = data(id, agent);
            for (i, s) in d.page.life.steps.iter().enumerate() {
                let Ok(c) = &s.context else { continue };
                let parts = stack(&d.page, i).unwrap();
                assert_eq!(parts[0].chars.start, 0);
                for w in parts.windows(2) {
                    assert_eq!(w[0].chars.end, w[1].chars.start);
                }
                assert_eq!(parts.last().unwrap().chars.end, c.chars.value, "{id} {i}");
            }
        }
    }

    #[test]
    fn a_gap_is_not_an_empty_stack() {
        let d = data("l-gaps", 0);
        assert_eq!(stack(&d.page, 1), None);
        assert!(stack(&d.page, 0).is_some());
    }

    #[test]
    fn the_scale_leaves_room_for_totals() {
        let s = Scale {
            max: 125_308,
            h: 500.,
        };
        assert_eq!((s.y(0), s.y(125_308)), (500., 24.));
        assert_eq!(s.lines(), [50_000, 100_000]);
        let empty = Scale { max: 0, h: 500. };
        assert!(empty.y(0).is_finite() && empty.y(1).is_finite());
        // Before the first paint the plot has no height.
        assert!(Scale { max: 9, h: 0. }.y(9) >= 0.);
    }

    #[test]
    fn a_point_finds_its_part() {
        let d = data("l-short", 0);
        let cols = Cols::new(600., d.page.life.steps.len(), 0.);
        let scale = Scale {
            max: d.page.peak.as_ref().unwrap().value,
            h: 500.,
        };
        let mut found = 0;
        for step in 0..cols.count {
            let parts = stack(&d.page, step).unwrap();
            for p in &parts {
                let (low, high) = (scale.y(p.chars.start), scale.y(p.chars.end));
                if low - high < 1. {
                    continue;
                }
                let at = hit(&d.page, &cols, &scale, cols.mid(step), (low + high) / 2.);
                assert_eq!(at, Some((step, p.row)));
                found += 1;
            }
            let top = scale.y(parts.last().unwrap().chars.end);
            assert_eq!(hit(&d.page, &cols, &scale, cols.mid(step), top - 2.), None);
            assert_eq!(hit(&d.page, &cols, &scale, cols.x(step) + 1., 499.), None);
        }
        assert!(found > 5);
        let gaps = data("l-gaps", 0);
        let cols = Cols::new(600., gaps.page.life.steps.len(), 0.);
        assert_eq!(hit(&gaps.page, &cols, &scale, cols.mid(1), 499.), None);
    }

    #[test]
    fn the_steps_of_an_item_are_named() {
        let d = data("l-gaps", 0);
        let prompt = &d.page.rows.iter().find(|r| r.spans.len() == 3).unwrap();
        let text = span_text(prompt);
        assert!(
            text.contains(&*t!("life.sel_span", a = "1", b = "5")),
            "{text}"
        );
        assert!(text.contains(&*t!("life.sel_span_gaps")), "{text}");
        let d = data("l-short", 0);
        let last = d.page.life.steps.len();
        let row = d.page.rows.iter().find(|r| r.first + 1 == last).unwrap();
        assert_eq!(
            span_text(row),
            t!("life.sel_span_one", a = last.to_string())
        );
    }
}
