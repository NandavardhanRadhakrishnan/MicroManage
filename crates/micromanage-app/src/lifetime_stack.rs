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
use micromanage_core::source::{Source, SourceRole};
use rust_i18n::t;

use crate::format;
use crate::history_chart::count_step;
use crate::lifetime_axis::{labels, marks, ticks};
use crate::lifetime_items::{
    Cols, NAMES_W, kind_colour, kind_label, kind_swatch, not_counted, row_name,
};
use crate::lifetime_marks::{diamonds, pale, pale_swatch, reference_note};
use crate::lifetime_view::{Data, LifetimeView};
use crate::theme::{Text, TextStyle, Tokens, blend, tokens};
use crate::widgets::{ROW_GROUP, heading, number, unknown_tag};

/// Room above the tallest stack for its total.
const TOTAL_H: f32 = 24.;
/// A step whose context is not recorded.
const GAP_H: f32 = 24.;
/// How much of its column a stack fills.
const STACK_SHARE: f32 = 0.57;
/// How far the cache tick reaches past the stack.
const TICK: f32 = 9.;
/// The kinds of a long agent. The value labels have the rest of the names' space.
const LIST_W: f32 = 264.;
/// The tooltip's width, and the most height it needs.
const TIP_W: f32 = 260.;
const TIP_H: f32 = 178.;
/// A part lower than this has no ◇, which would cover its neighbours.
const MARK_H: f32 = 6.;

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

/// Whether a part between these edges has room for a ◇. The selected item
/// always has one.
pub(crate) fn has_mark(y: (f32, f32), selected: bool) -> bool {
    selected || y.1 - y.0 >= MARK_H
}

/// One step's kinds from the bottom up, each with its top and bottom edge. The
/// `bool` is whether the band is the kind's pale part, which is over its solid
/// one. Parts with nothing in them are left out.
fn bands(kinds: &[u64; 8], pale: &[u64; 8], scale: &Scale) -> Vec<(Kind, bool, f32, f32)> {
    let mut at = 0;
    let mut out = Vec::new();
    for ((kind, chars), pale) in Kind::STACK.into_iter().zip(kinds).zip(pale) {
        for (is_pale, chars) in [(false, chars - pale), (true, *pale)] {
            if chars > 0 {
                out.push((kind, is_pale, scale.y(at + chars), scale.y(at)));
                at += chars;
            }
        }
    }
    out
}

/// The runs of steps for which `is` holds.
fn runs(steps: impl IntoIterator<Item = bool>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, _) in steps.into_iter().enumerate().filter(|(_, is)| *is) {
        match out.last_mut().filter(|r| r.end == i) {
            Some(r) => r.end = i + 1,
            None => out.push(i..i + 1),
        }
    }
    out
}

/// Where the cache line is drawn: it breaks where the position is not known.
fn reach_runs(reach: impl IntoIterator<Item = Option<u64>>) -> Vec<Range<usize>> {
    runs(reach.into_iter().map(|r| r.is_some()))
}

/// The steps in a row whose context is not recorded.
fn gap_runs(page: &LifetimePage) -> Vec<Range<usize>> {
    runs(page.life.steps.iter().map(|s| s.context.is_err()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Cut,
    Compaction,
}

/// Names the step of a single mark, or says how many there are.
fn mark_text(mark: Mark, steps: &[usize]) -> Option<String> {
    let one = steps.first().map(|s| format::count(*s as u64 + 1))?;
    let count = format::count(steps.len() as u64);
    let text = match (mark, steps.len()) {
        (Mark::Cut, 1) => t!("life.cut_title", step = one),
        (Mark::Cut, _) => t!("life.long_cuts", count = count),
        (Mark::Compaction, 1) => t!("life.long_compact", step = one),
        (Mark::Compaction, _) => t!("life.long_compacts", count = count),
    };
    Some(text.to_string())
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
                let mut marks = Vec::new();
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
                        let c = if r.is_pale(step) {
                            pale(r.kind, &t)
                        } else {
                            kind_colour(r.kind, &t)
                        };
                        let c = blend(c, share, &t);
                        if has_mark((top, low), Some(part.row) == item)
                            && r.marks.binary_search(&step).is_ok()
                        {
                            marks.push((cols.mid(step), (top + low) / 2.));
                        }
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
                diamonds(&mut p, &marks, &t);
            });
        },
    )
    .absolute()
    .size_full()
}

/// The context by kind above LONG steps, as one shape over all steps.
fn kinds_canvas(d: Arc<Data>, cols: Cols, scale: Scale, t: Tokens) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let mask = ContentMask { bounds: b };
            window.with_content_mask(Some(mask), |window| {
                let mut p = Paint {
                    at: b.origin,
                    window,
                };
                for step in ticks(&cols) {
                    let x = cols.mid(step).floor();
                    p.fill((x, x + 1.), (0., scale.h), t.rule);
                }
                for v in scale.lines() {
                    let y = scale.y(v);
                    p.fill((0., cols.width), (y, y + 1.), t.rule);
                }
                let steps = &d.page.steps;
                let edges = |step: usize| {
                    let x = cols.pixels(step);
                    (x.start as f32, x.end as f32)
                };
                for (i, s) in steps.iter().enumerate() {
                    let x = edges(i);
                    if x.0 == x.1 {
                        continue;
                    }
                    let parts = s.kinds.iter().zip(&s.pale);
                    for (kind, is_pale, top, low) in parts.flat_map(|(k, p)| bands(k, p, &scale)) {
                        // An outline per step would fill a note's band.
                        let c = match (kind, is_pale) {
                            (Kind::Note, false) => blend(t.ink_muted, 0.3, &t),
                            (Kind::Note, true) => blend(t.ink_muted, 0.12, &t),
                            (k, false) => kind_colour(k, &t),
                            (k, true) => pale(k, &t),
                        };
                        p.fill(x, (top, low), c);
                    }
                }
                for run in gap_runs(&d.page) {
                    let x = (edges(run.start).0, edges(run.end - 1).1);
                    p.gap((x.0, x.1.max(x.0 + 1.)), scale.h, &t);
                }
                for run in reach_runs(steps.iter().map(|s| s.reach_chars)) {
                    let mut before: Option<f32> = None;
                    for i in run {
                        let x = edges(i);
                        let y = scale.y(steps[i].reach_chars.unwrap_or_default());
                        // Up or down from the step before, then along.
                        let from = before.replace(y).unwrap_or(y);
                        let side = (from.min(y) - 0.75, from.max(y) + 0.75);
                        p.fill((x.0 - 0.75, x.0 + 0.75), side, t.ink);
                        p.fill(x, (y - 0.75, y + 0.75), t.ink);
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

    /// The tooltip of the part under the pointer, in the plot's coordinates.
    pub(crate) fn hover_tip(&self, d: &Data, t: &Tokens) -> Option<Div> {
        let at = self.hover?;
        Some(part_tip(d, &self.cols, &self.scale(d), at, t))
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

    /// Stacked above LONG steps, with its own axis under the plot.
    pub(crate) fn render_long(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let (cols, scale) = (self.cols, self.scale(d));
        let plot = div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .border_b_1()
            .border_color(t.ink)
            .child(measure(self.plot.clone()))
            .child(measure(self.stack_plot.clone()))
            .child(kinds_canvas(d.clone(), cols, scale, *t))
            .child(self.step_frame(t).h_full());
        let chart = div()
            .id("life-kinds")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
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
            .child(plot)
            .child(labels(cols, self.step, t))
            .child(marks(d, cols, t));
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
                    .child(self.kind_list(d, t)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(chart)
                    .child(self.mark_lines(d, t)),
            )
            .into_any_element()
    }

    /// Each kind's size at the selected step.
    fn kind_list(&self, d: &Data, t: &Tokens) -> Div {
        let step = format::count(self.step as u64 + 1);
        let list = div()
            .w(px(LIST_W))
            .flex()
            .flex_col()
            .text(Text::Data)
            .child(heading(t!("life.long_kinds", step = step), t).pb(px(6.)));
        let what = |id: (&'static str, usize), name: &str, text: String, sources| {
            let req = self.request(d, name, text.clone(), sources, &[]);
            number(id, text, Some(req), false, t)
        };
        let line = || {
            div()
                .group(ROW_GROUP)
                .h(px(28.))
                .flex()
                .items_center()
                .gap(px(6.))
                .border_b_1()
                .border_color(t.rule)
        };
        let context = d.page.life.steps[self.step].context.as_ref();
        let list = match (d.page.kinds_at(self.step), context) {
            (Some(kinds), Ok(context)) => {
                let rows =
                    kinds.into_iter().enumerate().flat_map(|(i, k)| {
                        let name = kind_label(k.kind);
                        let count = format::count(k.items.value as u64);
                        let count = match k.items.value {
                            1 => t!("life.n_item", count = count),
                            _ => t!("life.n_items", count = count),
                        };
                        let chars = format::count(k.chars.value);
                        let pale = (k.pale.value > 0).then(|| {
                            let title = format!("{name}: {}", t!("life.k_pale_part"));
                            let chars = format::count(k.pale.value);
                            let chars = what(("life-kind-pale", i), &title, chars, k.pale.sources);
                            line()
                                .h(px(22.))
                                .pl(px(18.))
                                .text(Text::Caption)
                                .text_color(t.ink_muted)
                                .child(pale_swatch(k.kind, t))
                                .child(div().flex_1().child(t!("life.tt_no_ref").to_string()))
                                .child(chars)
                        });
                        let whole =
                            line()
                                .child(kind_swatch(k.kind, t))
                                .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                                .child(div().text(Text::Caption).text_color(t.ink_muted).child(
                                    what(
                                        ("life-kind-items", i),
                                        &name,
                                        count.to_string(),
                                        k.items.sources,
                                    ),
                                ))
                                .child(div().min_w(px(54.)).flex().justify_end().child(what(
                                    ("life-kind-chars", i),
                                    &name,
                                    chars,
                                    k.chars.sources,
                                )));
                        std::iter::once(whole).chain(pale)
                    });
                let total = t!("life.long_total").to_string();
                let sum = what(
                    ("life-kind-total", 0),
                    &total,
                    format::count(context.chars.value),
                    context.chars.sources.clone(),
                );
                list.children(rows).child(
                    line()
                        .border_b_0()
                        .child(div().flex_1().child(total))
                        .child(sum),
                )
            }
            _ => list.child(
                div()
                    .flex()
                    .child(unknown_tag(t!("life.nr").to_string(), t)),
            ),
        };
        match self.item {
            Some(_) => list.child(self.item_box(d, t).mt(px(14.)).border_t_1().w_full()),
            None => list,
        }
    }

    /// Where the cache was cut and the context compacted, in words.
    fn mark_lines(&self, d: &Data, t: &Tokens) -> Div {
        let steps = &d.page.life.steps;
        let cuts = d
            .page
            .cuts
            .iter()
            .flat_map(|&s| steps[s].cache.sources.clone());
        let compactions = d.page.compactions.iter().flat_map(|&s| {
            steps[s].compactions.iter().map(|c| Source {
                at: c.line.clone(),
                role: SourceRole::Counted,
            })
        });
        let line = |id: &'static str, text: Option<String>, sources| {
            let text = text?;
            let req = self.request(d, text.clone(), "", sources, &[]);
            Some(number(id, text, Some(req), false, t))
        };
        div()
            .group(ROW_GROUP)
            .flex_none()
            .py(px(6.))
            .flex()
            .flex_wrap()
            .gap_x(px(20.))
            .text(Text::Caption)
            .text_color(t.ink_muted)
            .children(line(
                "life-cuts",
                mark_text(Mark::Cut, &d.page.cuts),
                cuts.collect(),
            ))
            .children(line(
                "life-compactions",
                mark_text(Mark::Compaction, &d.page.compactions),
                compactions.collect(),
            ))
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
            .children(reference_note(&d.page, row, t))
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
        .children(lines)
        .children(reference_note(&d.page, row, t));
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

    #[test]
    fn bands_cover_the_stack() {
        let scale = Scale { max: 100, h: 124. };
        let b = bands(&[10, 20, 0, 5, 40, 0, 0, 25], &[0; 8], &scale);
        let kinds: Vec<Kind> = b.iter().map(|b| b.0).collect();
        assert_eq!(
            kinds,
            [
                Kind::System,
                Kind::Tools,
                Kind::Message,
                Kind::Result,
                Kind::Output
            ]
        );
        assert_eq!(b[0].3, scale.y(0));
        assert_eq!(b[4].2, scale.y(100));
        assert!(b.windows(2).all(|w| w[0].2 == w[1].3));
        assert!(b.iter().all(|b| !b.1));
        assert!(bands(&[0; 8], &[0; 8], &scale).is_empty());
    }

    #[test]
    fn bands_split_into_solid_and_pale() {
        let scale = Scale { max: 100, h: 124. };
        let at = |kind: Kind, chars: u64| {
            let mut k = [0; 8];
            k[Kind::STACK.iter().position(|s| *s == kind).unwrap()] = chars;
            k
        };
        let b = bands(&at(Kind::Result, 100), &at(Kind::Result, 60), &scale);
        assert_eq!(
            b,
            [
                (Kind::Result, false, scale.y(40), scale.y(0)),
                (Kind::Result, true, scale.y(100), scale.y(40))
            ]
        );
        // All of it, or none.
        let all = at(Kind::Note, 100);
        assert_eq!(
            bands(&all, &all, &scale),
            [(Kind::Note, true, scale.y(100), scale.y(0))]
        );
        assert_eq!(bands(&all, &[0; 8], &scale).len(), 1);
    }

    #[test]
    fn thin_parts_have_no_mark() {
        assert!(!has_mark((10., 15.), false));
        assert!(has_mark((10., 16.), false));
        assert!(has_mark((10., 12.), true));
    }

    #[test]
    fn the_reach_breaks_at_unknown_steps() {
        let runs = |r: &[Option<u64>]| reach_runs(r.iter().copied());
        assert_eq!(runs(&[Some(4), Some(0), None, Some(9)]), [0..2, 3..4]);
        assert!(runs(&[None, None]).is_empty());
        assert!(runs(&[]).is_empty());
    }

    #[test]
    fn gaps_are_one_box_each() {
        let gaps = gap_runs(&data("l-gaps", 0).page);
        assert_eq!(gaps, std::slice::from_ref(&(1..4)));
        assert!(gap_runs(&data("l-short", 0).page).is_empty());
    }

    #[test]
    fn mark_lines_count_themselves() {
        for (mark, one, more) in [
            (Mark::Cut, "life.cut_title", "life.long_cuts"),
            (Mark::Compaction, "life.long_compact", "life.long_compacts"),
        ] {
            assert_eq!(mark_text(mark, &[]), None);
            assert_eq!(
                mark_text(mark, &[187]).unwrap(),
                t!(one, step = "188").to_string()
            );
            let text = mark_text(mark, &[3, 9]).unwrap();
            assert_eq!(text, t!(more, count = "2").to_string());
            assert!(text.contains('2'), "{text}");
        }
    }
}
