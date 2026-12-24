//! The small charts of the Tool outputs view (`tool-outputs.md`, Widgets):
//! a share bar, a bar of the four outcomes and a weekly sparkline. They draw
//! what `tool_rollup` counted and count nothing.

use gpui::{
    Bounds, IntoElement, ParentElement, Pixels, Point, Styled, canvas, div, fill, point, px,
    relative, size,
};
use micromanage_core::time::Ts;
use micromanage_core::tool_rollup::{Outcomes, Share, Week};

use crate::history_chart::stroke;
use crate::theme::Tokens;

const WEEK: Ts = 7 * 86_400_000;

/// The share referenced, in `hint` on `soft-hint`. Empty when there is no
/// share to draw.
pub fn share_bar(share: Share, t: &Tokens) -> impl IntoElement {
    let bar = div().w(px(56.)).h(px(8.)).flex_none();
    match share {
        Share::Known(s) => bar.bg(t.soft_hint).child(
            div()
                .h_full()
                .w(relative(s.clamp(0., 1.) as f32))
                .bg(t.hint),
        ),
        Share::NothingNew | Share::NotKnown => bar,
    }
}

/// One outcome's look: filled, outlined, grey or dashed amber.
pub fn outcome_mark(i: usize, t: &Tokens) -> gpui::Div {
    let d = div();
    match i {
        0 => d.bg(t.hint),
        1 => d.border_1().border_color(t.hint).bg(t.board),
        2 => d.bg(t.k_tools),
        _ => d
            .border_1()
            .border_dashed()
            .border_color(t.fill_hl)
            .bg(t.soft_hl),
    }
}

/// The four counts, in the order they are drawn.
pub fn outcome_counts(o: &Outcomes) -> [usize; 4] {
    [o.referenced, o.no_reference, o.nothing_new, o.not_known]
}

/// The outcomes side by side, each as wide as its share of the outputs.
pub fn outcome_bar(o: &Outcomes, width: f32, t: &Tokens) -> impl IntoElement {
    let counts = outcome_counts(o);
    let total = counts.iter().sum::<usize>().max(1) as f32;
    div().w(px(width)).h(px(10.)).flex_none().flex().children(
        (counts.into_iter().enumerate())
            .filter(|(_, n)| *n > 0)
            .map(|(i, n)| outcome_mark(i, t).h_full().w(relative(n as f32 / total))),
    )
}

/// What every sparkline of one table shares, so they line up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SparkScale {
    /// The first week's start and the last week's.
    pub first: Ts,
    pub last: Ts,
    /// The largest weekly share drawn.
    pub max: f64,
}

impl SparkScale {
    pub fn of<'a>(rows: impl IntoIterator<Item = &'a [Week]>) -> Option<SparkScale> {
        let mut s: Option<SparkScale> = None;
        for weeks in rows {
            let (Some(a), Some(z)) = (weeks.first(), weeks.last()) else {
                continue;
            };
            let max = weeks.iter().filter_map(Week::share).fold(0., f64::max);
            s = Some(match s {
                None => SparkScale {
                    first: a.start,
                    last: z.start,
                    max,
                },
                Some(s) => SparkScale {
                    first: s.first.min(a.start),
                    last: s.last.max(z.start),
                    max: s.max.max(max),
                },
            });
        }
        s
    }

    /// Where a time falls, from 0 to 1, with each week drawn at its middle.
    fn x(&self, ts: Ts) -> f32 {
        let span = (self.last - self.first + WEEK) as f32;
        (ts - self.first) as f32 / span
    }
}

/// The weekly share as a line, broken where a week had no new values, with
/// a dashed line at each definition change. Weeks are drawn at their middle.
pub fn sparkline(
    weeks: &[Week],
    scale: SparkScale,
    marks: &[(Ts, String)],
    t: &Tokens,
) -> impl IntoElement {
    let points: Vec<Option<(f32, f32)>> = weeks
        .iter()
        .map(|w| {
            let y = w.share()? / scale.max.max(0.01);
            Some((scale.x(w.start + WEEK / 2), y as f32))
        })
        .collect();
    let marks: Vec<f32> = (marks.iter())
        .map(|(ts, _)| scale.x(*ts))
        .filter(|x| (0.0..=1.0).contains(x))
        .collect();
    let t = *t;
    canvas(
        |_, _, _| (),
        move |b: Bounds<Pixels>, _, window, _| {
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
            let at = |x: f32, y: f32| -> Point<Pixels> {
                b.origin + point(px(x * w), px(2. + (1. - y) * (h - 4.)))
            };
            for x in &marks {
                stroke(&[at(*x, 1.1), at(*x, -0.1)], 1., true, t.ink_muted, window);
            }
            for run in points.split(Option::is_none) {
                let line: Vec<Point<Pixels>> =
                    run.iter().flatten().map(|&(x, y)| at(x, y)).collect();
                stroke(&line, 1.5, false, t.hint, window);
                for p in &line {
                    let r = Bounds::new(*p - point(px(1.5), px(1.5)), size(px(3.), px(3.)));
                    window.paint_quad(fill(r, t.hint));
                }
            }
        },
    )
    .w_full()
    .h(px(16.))
}
