//! The Lifetime page above 40 steps: one continuous step axis in place of
//! columns, with its marks and the cache strip.

use std::sync::Arc;

use gpui::{Bounds, Div, IntoElement, ParentElement, Styled, canvas, div, fill, point, px, size};

use crate::format;
use crate::lifetime_items::Cols;
use crate::lifetime_view::Data;
use crate::theme::{Text, TextStyle, Tokens};

/// The least room between two labels, and the width a label is centred in.
const LABEL_W: f32 = 48.;

/// The steps with a label: the first, then every 10, 50, 100, 500 or 1,000,
/// whichever is the first to leave room.
pub fn ticks(cols: &Cols) -> Vec<usize> {
    let sizes = [10, 50, 100, 500, 1_000, 5_000, 10_000];
    let every = sizes.into_iter().find(|s| *s as f32 * cols.col >= LABEL_W);
    let rest = every.into_iter().flat_map(|e| {
        (e - 1..cols.count)
            .step_by(e)
            .filter(|i| *i as f32 * cols.col >= LABEL_W)
    });
    (0..cols.count.min(1)).chain(rest).collect()
}

/// ▼ and □ at their steps.
pub(crate) fn marks(d: &Data, cols: Cols, t: &Tokens) -> Div {
    let mark = |step: usize, sign: &'static str, colour| {
        div()
            .absolute()
            .left(px(cols.mid(step) - LABEL_W / 2.))
            .w(px(LABEL_W))
            .text_center()
            .text_color(colour)
            .child(sign)
    };
    let cuts = d.page.cuts.iter().map(|&s| mark(s, "▼", t.trace));
    let compactions = d.page.compactions.iter().map(|&s| mark(s, "□", t.ink));
    div()
        .relative()
        .w_full()
        .h(px(15.))
        .text(Text::Caption)
        .children(cuts)
        .children(compactions)
}

/// Tick labels. The selected step's, when it has one, is amber.
pub(crate) fn labels(cols: Cols, selected: usize, t: &Tokens) -> Div {
    let label = |step: usize| {
        let (mid, half) = (cols.mid(step), LABEL_W / 2.);
        let at = div().absolute().w(px(LABEL_W)).whitespace_nowrap();
        // The ends stay inside the plot.
        let at = if mid < half {
            at.left_0()
        } else if mid + half > cols.width {
            at.right_0().text_right()
        } else {
            at.left(px(mid - half)).text_center()
        };
        at.text_color(if step == selected { t.readout } else { t.ink })
            .child(format::count(step as u64 + 1))
    };
    div()
        .relative()
        .w_full()
        .h(px(18.))
        .text(Text::Data)
        .children(ticks(&cols).into_iter().map(label))
}

/// The share of each step's prompt read from the cache.
pub(crate) fn cache_strip(d: Arc<Data>, cols: Cols, t: Tokens) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            window.paint_quad(fill(b, t.rule));
            let h = f32::from(b.size.height);
            for (i, s) in d.page.life.steps.iter().enumerate() {
                let x = cols.pixels(i);
                let read = h * s.cache.share();
                if x.is_empty() || read <= 0. {
                    continue;
                }
                window.paint_quad(fill(
                    Bounds::new(
                        point(b.origin.x + px(x.start as f32), b.origin.y + px(h - read)),
                        size(px(x.len() as f32), px(read)),
                    ),
                    t.k_sys,
                ));
            }
        },
    )
    .w_full()
    .h(px(14.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_leave_room() {
        let labels = |count| ticks(&Cols::new(700., count, 0.));
        assert_eq!(labels(400), [0, 49, 99, 149, 199, 249, 299, 349, 399]);
        assert_eq!(labels(60), [0, 9, 19, 29, 39, 49, 59]);
        assert_eq!(labels(1_000)[..3], [0, 99, 199]);
        // Before the first paint the plot has no width.
        assert_eq!(ticks(&Cols::new(0., 400, 0.)), [0]);
    }
}
