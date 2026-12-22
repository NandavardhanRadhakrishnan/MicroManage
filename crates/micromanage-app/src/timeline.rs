//! Where things sit on the run timeline (widgets.md "Timeline", interactions.md
//! "Zooming the timeline"). Only geometry: the view, the axis, fitting and
//! zooming, and which bars touch. No number shown on screen comes from here.

use micromanage_core::time::Ts;

/// The shortest view.
pub const MIN_VIEW_MS: i64 = 5_000;
/// Labels on the axis are at least this far apart.
pub const LABEL_GAP_PX: f32 = 90.0;
/// + and − zoom by this much.
pub const ZOOM_STEP: f64 = 1.5;

const SEC: i64 = 1_000;
const MIN: i64 = 60 * SEC;
/// Axis steps, smallest first.
const STEPS: [i64; 13] = [
    SEC,
    2 * SEC,
    5 * SEC,
    10 * SEC,
    15 * SEC,
    30 * SEC,
    MIN,
    2 * MIN,
    5 * MIN,
    10 * MIN,
    15 * MIN,
    30 * MIN,
    60 * MIN,
];

/// The visible time range: a start and a length in milliseconds. Every
/// position comes from these two values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub start: Ts,
    pub len: i64,
}

impl View {
    pub fn end(&self) -> Ts {
        self.start + self.len
    }

    /// The view of the whole run.
    pub fn whole(run: (Ts, Ts)) -> View {
        View {
            start: run.0,
            len: (run.1 - run.0).max(1),
        }
    }

    pub fn is_whole(&self, run: (Ts, Ts)) -> bool {
        self.start <= run.0 && self.end() >= run.1
    }

    /// The x of a time, from the left of the plot.
    pub fn x(&self, t: Ts, width: f32) -> f32 {
        ((t - self.start) as f64 / self.len as f64 * width as f64) as f32
    }

    /// The time at an x from the left of the plot.
    pub fn time(&self, x: f32, width: f32) -> Ts {
        self.start + (x as f64 / width.max(1.0) as f64 * self.len as f64).round() as i64
    }

    /// Keeps the view inside the run and no shorter than [`MIN_VIEW_MS`].
    fn clamp(self, run: (Ts, Ts)) -> View {
        let run_len = (run.1 - run.0).max(1);
        let len = self.len.clamp(MIN_VIEW_MS.min(run_len), run_len);
        let start = self.start.clamp(run.0, run.1 - len);
        View { start, len }
    }
}

/// The smallest step whose labels are at least [`LABEL_GAP_PX`] apart.
pub fn axis_step(len: i64, width: f32) -> i64 {
    let per_ms = width as f64 / len.max(1) as f64;
    STEPS
        .iter()
        .copied()
        .find(|s| *s as f64 * per_ms >= LABEL_GAP_PX as f64)
        .unwrap_or(STEPS[STEPS.len() - 1])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

/// One axis label: its x in the plot, the time since the run's start, and
/// how the text sits on the x.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    pub x: f32,
    pub since_start: i64,
    pub align: Align,
}

/// The axis labels. Times count from the run's start. The first label aligns
/// left; the last one, the run's end when it is in view, aligns right. A
/// label that would touch the last one is skipped. `label_w` is the widest
/// label's width.
pub fn ticks(run: (Ts, Ts), view: View, width: f32, label_w: f32) -> Vec<Tick> {
    let step = axis_step(view.len, width);
    let first = run.0 + (view.start - run.0 + step - 1).div_euclid(step) * step;
    let mut out = Vec::new();
    let mut t = first;
    while t <= view.end() {
        out.push(Tick {
            x: view.x(t, width),
            since_start: t - run.0,
            align: Align::Centre,
        });
        t += step;
    }
    if let Some(f) = out.first_mut()
        && f.x < label_w / 2.0
    {
        f.align = Align::Left;
    }
    if run.1 <= view.end() && run.1 >= view.start {
        // The run's end is the last label.
        out.retain(|k| view.x(run.1, width) - k.x >= label_w * 1.5);
        out.push(Tick {
            x: view.x(run.1, width),
            since_start: run.1 - run.0,
            align: Align::Right,
        });
    } else if let Some(l) = out.last_mut()
        && width - l.x < label_w / 2.0
    {
        l.align = Align::Right;
    }
    out
}

/// How much room a fit leaves around what it fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pad {
    /// A call or a wait: a third of its length on each side.
    Third,
    /// An agent: 5% of its span on each side.
    Twentieth,
}

/// The view that fits a span: padded, grown outwards to whole axis steps,
/// inside the run and no shorter than [`MIN_VIEW_MS`].
pub fn fit(span: (Ts, Ts), pad: Pad, run: (Ts, Ts), width: f32) -> View {
    let len = (span.1 - span.0).max(1);
    let p = match pad {
        Pad::Third => (len + 2) / 3,
        Pad::Twentieth => (len + 19) / 20,
    };
    let (mut s, mut e) = (span.0 - p, span.1 + p);
    if e - s < MIN_VIEW_MS {
        let mid = (s + e) / 2;
        s = mid - MIN_VIEW_MS / 2;
        e = s + MIN_VIEW_MS;
    }
    let step = axis_step(e - s, width);
    let s = run.0 + (s - run.0).div_euclid(step) * step;
    let e = run.0 + (e - run.0 + step - 1).div_euclid(step) * step;
    let (s, e) = (s.max(run.0), e.min(run.1));
    View {
        start: s,
        len: e - s,
    }
    .clamp(run)
}

/// Zooms by `factor` (above 1 zooms out) keeping `anchor` where it is.
pub fn zoom(view: View, factor: f64, anchor: Ts, run: (Ts, Ts)) -> View {
    let len = (view.len as f64 * factor).round() as i64;
    let frac = (anchor - view.start) as f64 / view.len.max(1) as f64;
    let start = anchor - (frac * len as f64).round() as i64;
    View { start, len }.clamp(run)
}

/// Moves the view through time.
pub fn pan(view: View, by_ms: i64, run: (Ts, Ts)) -> View {
    View {
        start: view.start + by_ms,
        len: view.len,
    }
    .clamp(run)
}

/// Keep the current zoom unless the call itself is longer than the view.
pub fn reveal(view: View, span: (Ts, Ts), run: (Ts, Ts)) -> View {
    if span.0 >= view.start && span.1 <= view.end() && span.0 < view.end() {
        return view;
    }
    let len = view.len.max(span.1 - span.0);
    View {
        start: span.0 - (len - (span.1 - span.0)) / 2,
        len,
    }
    .clamp(run)
}

/// The view for a dragged range of times.
pub fn range(a: Ts, b: Ts, run: (Ts, Ts)) -> View {
    let (s, e) = (a.min(b), a.max(b));
    let len = (e - s).max(MIN_VIEW_MS);
    let mid = (s + e) / 2;
    View {
        start: if e - s < MIN_VIEW_MS {
            mid - len / 2
        } else {
            s
        },
        len,
    }
    .clamp(run)
}

/// A bar's left and right x in the plot, cut at the edges, at least `min`
/// wide. `None` when it is out of view.
pub fn bar_x(start: Ts, end: Ts, view: View, width: f32, min: f32) -> Option<(f32, f32)> {
    if end < view.start || start > view.end() {
        return None;
    }
    let x0 = view.x(start, width).max(0.0);
    let x1 = view.x(end, width).min(width);
    Some((x0, x1.max(x0 + min)))
}

/// Calls drawn as one bar because they would touch. Each group keeps the
/// indexes of its calls.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub x0: f32,
    pub x1: f32,
    pub items: Vec<usize>,
}

/// Groups bars, given in start order, that would touch.
pub fn merge(bars: impl IntoIterator<Item = (usize, f32, f32)>) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for (i, x0, x1) in bars {
        match out.last_mut() {
            Some(g) if x0 <= g.x1 + 1.0 => {
                g.x1 = g.x1.max(x1);
                g.items.push(i);
            }
            _ => out.push(Group {
                x0,
                x1,
                items: vec![i],
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: (Ts, Ts) = (1_000_000, 1_000_000 + 43 * MIN + 15 * SEC);

    #[test]
    fn step_keeps_labels_apart() {
        // 43:15 over 1,130 px: 5 min is 131 px, 2 min is 52 px.
        assert_eq!(axis_step(RUN.1 - RUN.0, 1130.0), 5 * MIN);
        assert_eq!(axis_step(10 * SEC, 1000.0), SEC);
        assert_eq!(axis_step(100 * 60 * MIN, 100.0), 60 * MIN);
    }

    #[test]
    fn whole_run_ticks() {
        let v = View::whole(RUN);
        let t = ticks(RUN, v, 1130.0, 40.0);
        assert_eq!(t[0].since_start, 0);
        assert_eq!(t[0].align, Align::Left);
        let last = t.last().unwrap();
        assert_eq!(last.since_start, RUN.1 - RUN.0);
        assert_eq!(last.align, Align::Right);
        assert_eq!(t[t.len() - 2].since_start, 40 * MIN);
        assert!(t.windows(2).all(|w| w[0].x < w[1].x));
    }

    #[test]
    fn zoomed_in_has_no_extra_end_label() {
        let v = View {
            start: RUN.0 + 11 * SEC,
            len: 7_300,
        };
        let t = ticks(RUN, v, 1130.0, 40.0);
        let secs: Vec<i64> = t.iter().map(|k| k.since_start / SEC).collect();
        assert_eq!(secs, [11, 12, 13, 14, 15, 16, 17, 18]);
    }

    #[test]
    fn label_touching_the_end_is_skipped() {
        let run = (0, 40 * MIN + 10 * SEC);
        let t = ticks(run, View::whole(run), 1130.0, 40.0);
        assert!(!t.iter().any(|k| k.since_start == 40 * MIN));
    }

    #[test]
    fn fit_a_call_leaves_a_third_and_snaps_to_steps() {
        let s = RUN.0 + 12 * MIN;
        let v = fit((s, s + 90 * SEC), Pad::Third, RUN, 1130.0);
        assert!(v.start <= s - 30 * SEC);
        assert!(v.end() >= s + 120 * SEC);
        let step = axis_step(150 * SEC, 1130.0);
        assert_eq!((v.start - RUN.0) % step, 0);
        assert_eq!((v.end() - RUN.0) % step, 0);
    }

    #[test]
    fn fit_never_leaves_the_run_and_is_at_least_5_s() {
        let v = fit((RUN.0, RUN.0 + 10), Pad::Third, RUN, 1130.0);
        assert_eq!(v.start, RUN.0);
        assert!(v.len >= MIN_VIEW_MS);
        let v = fit((RUN.1 - 10, RUN.1), Pad::Twentieth, RUN, 1130.0);
        assert!(v.end() <= RUN.1 && v.len >= MIN_VIEW_MS);
        let v = fit(RUN, Pad::Twentieth, RUN, 1130.0);
        assert_eq!(v, View::whole(RUN));
    }

    #[test]
    fn zoom_keeps_the_anchor_still() {
        let v = View::whole(RUN);
        let a = RUN.0 + 10 * MIN;
        let z = zoom(v, 1.0 / ZOOM_STEP, a, RUN);
        assert!((v.x(a, 1000.0) - z.x(a, 1000.0)).abs() < 0.5);
        assert!(z.len < v.len);
        assert_eq!(zoom(z, 100.0, a, RUN), v);
        let tiny = zoom(v, 1e-9, a, RUN);
        assert_eq!(tiny.len, MIN_VIEW_MS);
    }

    #[test]
    fn pan_stops_at_the_ends() {
        let v = View {
            start: RUN.0,
            len: 5 * MIN,
        };
        assert_eq!(pan(v, -MIN, RUN).start, RUN.0);
        assert_eq!(pan(v, 100 * MIN, RUN).end(), RUN.1);
        assert_eq!(pan(v, MIN, RUN).start, RUN.0 + MIN);
    }

    #[test]
    fn dragged_range() {
        let v = range(RUN.0 + 2 * MIN, RUN.0 + MIN, RUN);
        assert_eq!((v.start, v.len), (RUN.0 + MIN, MIN));
        assert_eq!(range(RUN.0 + MIN, RUN.0 + MIN + 10, RUN).len, MIN_VIEW_MS);
    }

    #[test]
    fn bars_are_cut_at_the_edges_and_have_a_minimum() {
        let v = View {
            start: 100,
            len: 100,
        };
        assert_eq!(bar_x(50, 150, v, 100.0, 2.0), Some((0.0, 50.0)));
        assert_eq!(bar_x(120, 120, v, 100.0, 2.0), Some((20.0, 22.0)));
        assert_eq!(bar_x(0, 50, v, 100.0, 2.0), None);
    }

    #[test]
    fn touching_calls_merge() {
        let g = merge([(0, 0.0, 2.0), (1, 2.5, 5.0), (2, 10.0, 12.0)]);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].items, [0, 1]);
        assert_eq!((g[0].x0, g[0].x1), (0.0, 5.0));
        assert_eq!(g[1].items, [2]);
    }
}
