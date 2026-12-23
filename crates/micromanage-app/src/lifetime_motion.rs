//! The Lifetime page's motion between two layouts: rows and stacks, or two
//! orders of the rows. It only shows where things went, so every change also
//! works without it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, BorderStyle, ContentMask, Context, IntoElement, ParentElement, Styled, canvas,
    div, point, px,
};
use micromanage_core::lifetime_page::Kind;

use crate::lifetime_items::{BAR_H, Cols, NAMES_W, ROW_H, RowList, kind_colour};
use crate::lifetime_marks::{diamonds, pale};
use crate::lifetime_stack::{Paint, Scale, has_mark, measure, stack, stack_x};
use crate::lifetime_view::{Data, LifetimeView, Mode};
use crate::theme::{Tokens, tokens};

pub const LENGTH: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Change {
    /// Towards `LifetimeView::mode`.
    Mode,
    /// From this order and scroll offset to the view's.
    Sort { rows: Arc<Vec<usize>>, scroll: f32 },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Motion {
    pub change: Change,
    pub start: Instant,
}

impl Motion {
    /// 0 to 1, slow at both ends. `None` when it is over.
    pub fn progress(&self, now: Instant) -> Option<f32> {
        let gone = now.saturating_duration_since(self.start);
        (gone < LENGTH).then(|| ease(gone.as_secs_f32() / LENGTH.as_secs_f32()))
    }

    /// The same motion the other way, from where it is now.
    pub fn turned(self, now: Instant) -> Motion {
        let gone = now.saturating_duration_since(self.start).min(LENGTH);
        Motion {
            // An `Instant` near the system's start may have nothing before it.
            start: now.checked_sub(LENGTH - gone).unwrap_or(now),
            ..self
        }
    }
}

/// `p` in 0..=1. `ease(1 - p) == 1 - ease(p)`, so a motion can turn back.
pub fn ease(p: f32) -> f32 {
    p * p * (3. - 2. * p)
}

fn between(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * p
}

/// The list's offset that centres row `ix`, within its ends.
pub fn centred(ix: usize, rows: usize, height: f32) -> f32 {
    let most = (rows as f32 * ROW_H - height).max(0.);
    ((ix as f32 + 0.5) * ROW_H - height / 2.).clamp(0., most)
}

/// Every item of every step on screen, `p` of the way from its row to its
/// place in the stack.
fn parts_canvas(
    d: Arc<Data>,
    rows: Arc<Vec<usize>>,
    cols: Cols,
    scroll: f32,
    p: f32,
    t: Tokens,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let mut place = vec![0; rows.len()];
            for (ix, &row) in rows.iter().enumerate() {
                place[row] = ix;
            }
            let scale = Scale {
                max: d.page.peak.as_ref().map_or(0, |p| p.value),
                h: f32::from(b.size.height),
            };
            let mask = ContentMask { bounds: b };
            window.with_content_mask(Some(mask), |window| {
                let mut paint = Paint {
                    at: b.origin,
                    window,
                };
                let mut marks = Vec::new();
                for step in cols.visible() {
                    let x = stack_x(&cols, step);
                    let x = (
                        between(cols.x(step), x.0, p),
                        between(cols.x(step + 1), x.1, p),
                    );
                    for part in stack(&d.page, step).unwrap_or_default() {
                        let top = place[part.row] as f32 * ROW_H - scroll + (ROW_H - BAR_H) / 2.;
                        let y = (
                            between(top, scale.y(part.chars.end), p),
                            between(top + BAR_H, scale.y(part.chars.start), p),
                        );
                        let r = &d.page.rows[part.row];
                        let kind = r.kind;
                        let c = if r.is_pale(step) {
                            pale(kind, &t)
                        } else {
                            kind_colour(kind, &t)
                        };
                        if has_mark(y, false) && r.marks.binary_search(&step).is_ok() {
                            marks.push(((x.0 + x.1) / 2., (y.0 + y.1) / 2.));
                        }
                        if kind == Kind::Note && y.1 - y.0 >= 3. {
                            paint.frame(x, y, c, BorderStyle::Solid);
                        } else {
                            paint.fill(x, y, c);
                        }
                    }
                }
                if !cols.is_long() {
                    diamonds(&mut paint, &marks, &t);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

impl LifetimeView {
    /// How far down the rows are scrolled.
    pub(crate) fn list_scroll(&self) -> f32 {
        -f32::from(self.list.0.borrow().base_handle.offset().y)
    }

    /// Scrolls the rows at once, in place of any scroll still to come.
    pub(crate) fn set_list_scroll(&self, scroll: f32) {
        let mut list = self.list.0.borrow_mut();
        list.deferred_scroll_to_item = None;
        list.base_handle.set_offset(point(px(0.), px(-scroll)));
    }

    /// The height of the rows' area. It is the same in both modes.
    pub(crate) fn rows_height(&self) -> f32 {
        let of = |b: gpui::Bounds<gpui::Pixels>| f32::from(b.size.height);
        match self.mode {
            Mode::Items => of(self.list.0.borrow().base_handle.bounds()),
            Mode::Stacked => of(self.stack_plot.get()),
        }
    }

    /// Starts a motion, unless the system asks for less of it.
    pub(crate) fn start_motion(&mut self, change: Change, cx: &App) {
        self.motion = (!cx.reduce_motion()).then(|| Motion {
            change,
            start: Instant::now(),
        });
    }

    /// The rows or stacks on their way, in place of the list or the plot.
    pub(crate) fn render_motion(
        &self,
        change: &Change,
        p: f32,
        list: &RowList,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match change {
            Change::Mode => {
                // From the row to the stack, or back.
                let p = match self.mode {
                    Mode::Stacked => p,
                    Mode::Items => 1. - p,
                };
                let parts = parts_canvas(
                    list.d.clone(),
                    self.rows.clone(),
                    self.cols,
                    self.list_scroll(),
                    p,
                    *tokens(cx),
                );
                div()
                    .size_full()
                    .flex()
                    .child(div().w(px(NAMES_W)).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .relative()
                            .child(measure(self.stack_plot.clone()))
                            .child(parts),
                    )
                    .into_any_element()
            }
            Change::Sort { rows, scroll } => {
                let mut from = vec![0; rows.len()];
                for (ix, &row) in rows.iter().enumerate() {
                    from[row] = ix;
                }
                let (height, to_scroll) = (self.rows_height(), self.list_scroll());
                let shown = |y: f32| y > -ROW_H && y < height;
                let moving = (0..list.count).filter_map(|ix| {
                    // The line under an older run's rows has no row.
                    let before = self.rows.get(ix).map_or(ix, |&row| from[row]);
                    let a = before as f32 * ROW_H - scroll;
                    let b = ix as f32 * ROW_H - to_scroll;
                    (shown(a) || shown(b)).then(|| {
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(between(a, b, p)))
                            // Rows that pass each other must not mix.
                            .bg(tokens(cx).board)
                            .child(list.row(ix))
                    })
                });
                div()
                    .size_full()
                    .relative()
                    .overflow_hidden()
                    .children(moving.collect::<Vec<_>>())
                    .into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn progress_runs_once() {
        let start = Instant::now();
        let m = Motion {
            change: Change::Mode,
            start,
        };
        assert_eq!(m.progress(start), Some(0.));
        assert_eq!(m.progress(start + ms(250)), Some(0.5));
        assert!(m.progress(start + ms(499)).unwrap() > 0.99);
        assert_eq!(m.progress(start + ms(500)), None);
        assert_eq!(m.progress(start + ms(9_000)), None);
    }

    #[test]
    fn ease_is_even() {
        assert_eq!((ease(0.), ease(1.)), (0., 1.));
        let mut before = 0.;
        for i in 0..=100 {
            let p = i as f32 / 100.;
            assert!(ease(p) >= before);
            before = ease(p);
            assert!((ease(1. - p) - (1. - ease(p))).abs() < 1e-5);
        }
    }

    #[test]
    fn turning_back_does_not_jump() {
        let start = Instant::now();
        let now = start + ms(125);
        let m = Motion {
            change: Change::Mode,
            start,
        };
        let before = m.progress(now).unwrap();
        let after = m.turned(now).progress(now).unwrap();
        assert!((after - (1. - before)).abs() < 1e-3);
    }

    #[test]
    fn centring_stays_inside_the_list() {
        assert_eq!(centred(0, 100, 440.), 0.);
        assert_eq!(centred(50, 100, 440.), 891.);
        assert_eq!(centred(99, 100, 440.), 1_760.);
        for ix in 0..5 {
            assert_eq!(centred(ix, 5, 440.), 0.);
        }
    }
}
