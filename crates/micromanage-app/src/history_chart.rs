//! The Agents screen's two charts (widgets.md: Heatmap, Trend chart),
//! painted on a canvas. Core gives the cells, the weekly numbers and the
//! commits; this file turns them into pixels and pointer positions back into
//! cells and runs. It computes no metric.

use gpui::{
    App, BorderStyle, Bounds, PathBuilder, Pixels, Point, Rgba, TextAlign, TextRun, Window, fill,
    font, outline, point, px, size,
};
use micromanage_core::history::{BUCKETS, Heatmap, Metric, WeekPoint, week_start};
use micromanage_core::time::Ts;

use crate::theme::{Text, Tokens, UI_FONT};

/// The column of row labels on the left of both charts.
pub const Y_LABELS: f32 = 64.0;
/// The row of date labels under both charts.
pub const X_LABELS: f32 = 22.0;
/// Room above the plot for the top label, which sits on the top edge.
pub const TOP: f32 = 8.0;
/// The gap between heatmap cells.
pub const CELL_GAP: f32 = 2.0;
/// A press that moves less than this is a click.
pub const CLICK_PX: f32 = 4.0;
/// Dots within this distance of a click are the runs behind it.
pub const DOT_HIT_PX: f32 = 6.0;

const MAX_SIDE: f32 = 40.0;
const WANT_SIDE: f32 = 24.0;
const MIN_SIDE: f32 = 12.0;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
const MINUTE: f64 = 60_000.0;

/// The plot inside a chart of `w` by `h`: what is left after the labels.
pub fn plot_size(w: f32, h: f32) -> (f32, f32) {
    ((w - Y_LABELS).max(1.0), (h - X_LABELS - TOP).max(1.0))
}

/// The most heatmap columns that keep cells at least 24 px wide (widgets.md),
/// or as wide as the plot's height allows when that is less.
pub fn max_cols(w: f32, h: f32, rows: usize) -> usize {
    let by_height = h / rows.max(1) as f32;
    let want = by_height.clamp(MIN_SIDE, WANT_SIDE);
    ((w / want).floor() as usize).max(1)
}

/// The side of a square cell, gap included: as large as the plot allows, up
/// to 40 px.
pub fn side(w: f32, h: f32, rows: usize, cols: usize) -> f32 {
    (w / cols.max(1) as f32)
        .min(h / rows.max(1) as f32)
        .clamp(4.0, MAX_SIDE)
}

/// A heatmap laid out in a chart.
#[derive(Debug, Clone)]
pub struct HeatGeom {
    pub map: Heatmap,
    pub side: f32,
}

impl HeatGeom {
    /// The (row, col) under a point in chart coordinates. Outside the grid it
    /// is the nearest cell when `clamp`, otherwise `None`.
    pub fn cell_at(&self, p: (f32, f32), clamp: bool) -> Option<(usize, usize)> {
        let (rows, cols) = (self.map.rows() as f32, self.map.cols as f32);
        let c = ((p.0 - Y_LABELS) / self.side).floor();
        let from_top = ((p.1 - TOP) / self.side).floor();
        let inside = (0.0..cols).contains(&c) && (0.0..rows).contains(&from_top);
        if !inside && !clamp {
            return None;
        }
        let c = c.clamp(0.0, cols - 1.0) as usize;
        let from_top = from_top.clamp(0.0, rows - 1.0) as usize;
        Some((self.map.rows() - 1 - from_top, c))
    }

    /// A cell's left, top and side, gap included, in chart coordinates.
    pub fn cell_box(&self, row: usize, col: usize) -> (f32, f32) {
        let top_row = self.map.rows() - 1 - row;
        (
            Y_LABELS + col as f32 * self.side,
            TOP + top_row as f32 * self.side,
        )
    }

    /// The box around the cells from `a` to `b`, each a (row, col): left,
    /// top, width, height.
    pub fn rect(&self, a: (usize, usize), b: (usize, usize)) -> (f32, f32, f32, f32) {
        let (r0, r1) = (a.0.min(b.0), a.0.max(b.0));
        let (c0, c1) = (a.1.min(b.1), a.1.max(b.1));
        let (x, y) = self.cell_box(r1, c0);
        let w = (c1 - c0 + 1) as f32 * self.side - CELL_GAP;
        let h = (r1 - r0 + 1) as f32 * self.side - CELL_GAP;
        (x, y, w, h)
    }

    /// Every `k`-th column boundary gets a date, so that labels stay at least
    /// `gap` px apart.
    pub fn label_every(&self, gap: f32) -> usize {
        (gap / self.side).ceil().max(1.0) as usize
    }
}

/// The trend chart's scales.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrendGeom {
    pub t0: Ts,
    pub t1: Ts,
    pub vmax: f64,
    pub vstep: f64,
    pub w: f32,
    pub h: f32,
}

/// A step for the value axis that gives at most four steps up to `max`.
pub fn value_step(metric: Metric, max: f64) -> f64 {
    let max = max.max(1.0);
    if metric == Metric::WallMs {
        let mins = [1., 2., 5., 10., 15., 20., 30., 60., 120., 240., 480.];
        return mins
            .iter()
            .map(|m| m * MINUTE)
            .find(|s| max / s <= 4.0)
            .unwrap_or(960.0 * MINUTE);
    }
    count_step(max)
}

/// A round step that gives at most four steps up to `max`.
pub fn count_step(max: f64) -> f64 {
    let max = max.max(1.0);
    let mut p = 1.0;
    loop {
        for m in [1.0, 2.0, 5.0] {
            if max / (m * p) <= 4.0 {
                return m * p;
            }
        }
        p *= 10.0;
    }
}

impl TrendGeom {
    /// Scales for runs started from `first` to `last` with values up to
    /// `max`, in a plot `w` by `h`. Time gets a little room at each end.
    pub fn new(first: Ts, last: Ts, max: f64, metric: Metric, w: f32, h: f32) -> TrendGeom {
        let pad = ((last - first) / 40).max(HOUR);
        let vstep = value_step(metric, max);
        TrendGeom {
            t0: first - pad,
            t1: last + pad,
            vmax: ((max / vstep).ceil() * vstep).max(vstep),
            vstep,
            w,
            h,
        }
    }

    /// The x of a time, in chart coordinates.
    pub fn x(&self, t: Ts) -> f32 {
        Y_LABELS + ((t - self.t0) as f64 / (self.t1 - self.t0).max(1) as f64 * self.w as f64) as f32
    }

    /// The y of a value, in chart coordinates.
    pub fn y(&self, v: f64) -> f32 {
        TOP + self.h - (v / self.vmax * self.h as f64) as f32
    }

    /// Times for date labels, at least `gap` px apart, on bucket boundaries.
    pub fn ticks(&self, gap: f32) -> (i64, Vec<Ts>) {
        let span = (self.t1 - self.t0).max(1) as f64;
        let step = BUCKETS
            .iter()
            .copied()
            .find(|&b| b as f64 / span * self.w as f64 >= f64::from(gap))
            .unwrap_or(BUCKETS[BUCKETS.len() - 1]);
        let mut t = if step % WEEK == 0 {
            week_start(self.t0)
        } else {
            self.t0.div_euclid(step) * step
        };
        let mut out = Vec::new();
        while t <= self.t1 {
            if t >= self.t0 {
                out.push(t);
            }
            t += step;
        }
        (step, out)
    }
}

/// Weekly points as runs of consecutive weeks: a week with no runs leaves a
/// gap in the line (widgets.md).
pub fn week_runs(weeks: &[WeekPoint]) -> Vec<&[WeekPoint]> {
    let mut out = Vec::new();
    let mut from = 0;
    for i in 1..=weeks.len() {
        if i == weeks.len() || weeks[i].week_start - weeks[i - 1].week_start > WEEK {
            out.push(&weeks[from..i]);
            from = i;
        }
    }
    out
}

/// The middle of a week, where its point is drawn.
pub fn week_mid(w: &WeekPoint) -> Ts {
    w.week_start + WEEK / 2
}

// ---- painting ---------------------------------------------------------------

/// What the heatmap paints. Labels are already text.
pub struct HeatPaint {
    pub geom: HeatGeom,
    /// Per run given to core, whether it is selected.
    pub selected: Vec<bool>,
    /// The selection outlines, each two (row, col) corners.
    pub outlines: Vec<((usize, usize), (usize, usize))>,
    /// The rectangle being dragged.
    pub live: Option<((usize, usize), (usize, usize))>,
    /// One label per row edge, bottom up.
    pub edge_labels: Vec<String>,
    /// Date labels, by column boundary.
    pub col_labels: Vec<(usize, String)>,
}

/// What the trend paints.
pub struct TrendPaint {
    pub geom: TrendGeom,
    /// Each run's start, value and whether it is selected.
    pub dots: Vec<(Ts, f64, bool)>,
    pub weeks: Vec<WeekPoint>,
    /// Definition commits: time and short hash.
    pub marks: Vec<(Ts, String)>,
    pub value_labels: Vec<(f64, String)>,
    pub time_labels: Vec<(Ts, String)>,
    /// The rectangle being dragged, in chart coordinates.
    pub live: Option<(Point<f32>, Point<f32>)>,
}

pub(crate) fn at(o: Point<Pixels>, x: f32, y: f32) -> Point<Pixels> {
    point(o.x + px(x), o.y + px(y))
}

pub(crate) fn rect(o: Point<Pixels>, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(at(o, x, y), size(px(w.max(0.0)), px(h.max(0.0))))
}

fn alpha(c: Rgba, a: f32) -> Rgba {
    Rgba { a, ..c }
}

#[derive(Clone, Copy)]
pub(crate) enum Anchor {
    Left,
    Centre,
    Right,
}

/// Paints a caption-size text with its middle at `y`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn label(
    text: &str,
    o: Point<Pixels>,
    x: f32,
    y: f32,
    anchor: Anchor,
    colour: Rgba,
    window: &mut Window,
    cx: &mut App,
) {
    let (size, lh) = Text::Caption.size();
    let run = TextRun {
        len: text.len(),
        font: font(UI_FONT),
        color: colour.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.to_string().into(), size, &[run], None);
    let w = f32::from(line.width());
    let x = match anchor {
        Anchor::Left => x,
        Anchor::Centre => x - w / 2.0,
        Anchor::Right => x - w,
    };
    let _ = line.paint(
        at(o, x, y - f32::from(lh) / 2.0),
        lh,
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

/// The four sides of a box as filled strips, `w` px thick, inside it.
fn frame(b: Bounds<Pixels>, thick: f32, colour: Rgba, window: &mut Window) {
    let (x, y) = (b.origin.x, b.origin.y);
    let (w, h) = (b.size.width, b.size.height);
    let t = px(thick);
    for r in [
        Bounds::new(point(x, y), size(w, t)),
        Bounds::new(point(x, y + h - t), size(w, t)),
        Bounds::new(point(x, y), size(t, h)),
        Bounds::new(point(x + w - t, y), size(t, h)),
    ] {
        window.paint_quad(fill(r, colour));
    }
}

/// The heatmap (tokens.md: Heatmap). Empty cells are `ink` at 4%. Cells with
/// runs use 16%, 30% and 62% steps: of `fill-hl` while nothing is selected,
/// of `ink` once something is, with selected cells in full `fill-hl`.
pub fn paint_heatmap(
    p: &HeatPaint,
    t: &Tokens,
    b: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let o = b.origin;
    let g = &p.geom;
    let map = &g.map;
    let any = p.selected.iter().any(|s| *s);
    let cell = g.side - CELL_GAP;
    for row in 0..map.rows() {
        for col in 0..map.cols {
            let runs = map.cell(row, col);
            let (x, y) = g.cell_box(row, col);
            let n = runs.len();
            let sel = runs
                .iter()
                .any(|&i| p.selected.get(i).copied().unwrap_or(false));
            let step = match n {
                0 => 0.04,
                1 => 0.16,
                2 => 0.30,
                _ => 0.62,
            };
            let (bg, strong) = if n == 0 {
                (alpha(t.ink, 0.04), false)
            } else if sel {
                (t.fill_hl, true)
            } else if any {
                (alpha(t.ink, step), n >= 3)
            } else {
                (alpha(t.fill_hl, step), n >= 3)
            };
            window.paint_quad(fill(rect(o, x, y, cell, cell), t.board));
            window.paint_quad(fill(rect(o, x, y, cell, cell), bg));
            if n > 0 && cell >= 14.0 {
                let colour = if strong { t.board } else { t.ink };
                label(
                    &n.to_string(),
                    o,
                    x + cell / 2.0,
                    y + cell / 2.0,
                    Anchor::Centre,
                    colour,
                    window,
                    cx,
                );
            }
        }
    }
    // Row edges: a label on each, thinned out when rows are short.
    let every = if g.side < 15.0 { 2 } else { 1 };
    for (i, text) in p.edge_labels.iter().enumerate() {
        if i % every != 0 && i + 1 != p.edge_labels.len() {
            continue;
        }
        let y = TOP + (map.rows() - i) as f32 * g.side - CELL_GAP / 2.0;
        label(
            text,
            o,
            Y_LABELS - 8.0,
            y,
            Anchor::Right,
            t.ink_muted,
            window,
            cx,
        );
    }
    let base = TOP + map.rows() as f32 * g.side + X_LABELS / 2.0;
    for (col, text) in &p.col_labels {
        let x = Y_LABELS + *col as f32 * g.side;
        label(text, o, x, base, Anchor::Left, t.ink_muted, window, cx);
    }
    for &(a, z) in p.outlines.iter().chain(p.live.iter()) {
        let (x, y, w, h) = g.rect(a, z);
        frame(
            rect(o, x - 2.0, y - 2.0, w + 4.0, h + 4.0),
            2.0,
            t.ink,
            window,
        );
    }
}

pub(crate) fn stroke(
    points: &[Point<Pixels>],
    width: f32,
    dash: bool,
    colour: Rgba,
    window: &mut Window,
) {
    if points.len() < 2 {
        return;
    }
    let mut b = PathBuilder::stroke(px(width));
    if dash {
        b = b.dash_array(&[px(6.0), px(4.0)]);
    }
    b.move_to(points[0]);
    for p in &points[1..] {
        b.line_to(*p);
    }
    if let Ok(path) = b.build() {
        window.paint_path(path, colour);
    }
}

/// The trend chart (widgets.md: Trend chart).
pub fn paint_trend(
    p: &TrendPaint,
    t: &Tokens,
    b: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let o = b.origin;
    let g = p.geom;
    let right = Y_LABELS + g.w;
    for (v, text) in &p.value_labels {
        let y = g.y(*v);
        window.paint_quad(fill(rect(o, Y_LABELS, y, g.w, 1.0), t.rule));
        label(
            text,
            o,
            Y_LABELS - 8.0,
            y,
            Anchor::Right,
            t.ink_muted,
            window,
            cx,
        );
    }
    let base = TOP + g.h + X_LABELS / 2.0;
    for (ts, text) in &p.time_labels {
        let x = g.x(*ts);
        if x + 40.0 > right + Y_LABELS {
            continue;
        }
        label(text, o, x, base, Anchor::Left, t.ink_muted, window, cx);
    }
    for (ts, hash) in &p.marks {
        let x = g.x(*ts);
        if !(Y_LABELS..=right).contains(&x) {
            continue;
        }
        stroke(
            &[at(o, x, TOP), at(o, x, TOP + g.h)],
            1.0,
            true,
            t.ink_muted,
            window,
        );
        label(
            hash,
            o,
            x + 5.0,
            TOP + 8.0,
            Anchor::Left,
            t.ink_muted,
            window,
            cx,
        );
    }
    for run in week_runs(&p.weeks) {
        for (p90, width) in [(false, 2.5), (true, 2.0)] {
            let pts: Vec<Point<Pixels>> = run
                .iter()
                .map(|w| {
                    let v = if p90 { w.stats.p90 } else { w.stats.median };
                    at(o, g.x(week_mid(w)), g.y(v))
                })
                .collect();
            if pts.len() == 1 {
                // A week on its own: a short dash, so it is not lost.
                let q = pts[0];
                stroke(
                    &[point(q.x - px(5.0), q.y), point(q.x + px(5.0), q.y)],
                    width,
                    false,
                    t.fill_tool,
                    window,
                );
            } else {
                stroke(&pts, width, p90, t.fill_tool, window);
            }
        }
    }
    let square = |ts: Ts, v: f64, s: f32| rect(o, g.x(ts) - s / 2.0, g.y(v) - s / 2.0, s, s);
    for &(ts, v, _) in p.dots.iter().filter(|d| !d.2) {
        window.paint_quad(fill(square(ts, v, 6.0), t.ink_muted));
    }
    for &(ts, v, _) in p.dots.iter().filter(|d| d.2) {
        window.paint_quad(fill(square(ts, v, 9.0), t.fill_hl));
    }
    if let Some((a, z)) = p.live {
        let (x0, x1) = (a.x.min(z.x), a.x.max(z.x));
        let (y0, y1) = (a.y.min(z.y), a.y.max(z.y));
        let r = rect(o, x0, y0, x1 - x0, y1 - y0);
        window.paint_quad(fill(r, alpha(t.fill_hl, 0.12)));
        window.paint_quad(outline(r, t.ink, BorderStyle::Solid));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geom(rows_edges: usize, cols: usize, side: f32) -> HeatGeom {
        HeatGeom {
            map: Heatmap {
                metric: Metric::WallMs,
                start: 0,
                bucket_ms: DAY,
                cols,
                edges: (0..rows_edges).map(|i| i as f64).collect(),
                cells: vec![Vec::new(); (rows_edges - 1) * cols],
            },
            side,
        }
    }

    #[test]
    fn cells_are_square_and_fit_the_plot() {
        // 11 rows in 330 px allow 30 px cells; 900 px then fits 37 columns
        // of 24 px.
        assert_eq!(max_cols(900.0, 330.0, 11), 37);
        assert_eq!(side(900.0, 330.0, 11, 28), 30.0);
        // A short plot shrinks the cells and allows more columns.
        assert_eq!(max_cols(900.0, 176.0, 11), 56);
        // Never more than 40 px.
        assert_eq!(side(2000.0, 1000.0, 11, 10), 40.0);
    }

    #[test]
    fn cell_hit_testing_counts_rows_from_the_bottom() {
        let g = geom(12, 10, 30.0);
        let top_left = (Y_LABELS + 1.0, TOP + 1.0);
        assert_eq!(g.cell_at(top_left, false), Some((10, 0)));
        let bottom = (Y_LABELS + 95.0, TOP + 11.0 * 30.0 - 1.0);
        assert_eq!(g.cell_at(bottom, false), Some((0, 3)));
        assert_eq!(g.cell_at((0.0, 0.0), false), None);
        assert_eq!(g.cell_at((0.0, 10_000.0), true), Some((0, 0)));
        assert_eq!(g.cell_box(10, 0), (Y_LABELS, TOP));
        assert_eq!(
            g.rect((0, 3), (1, 2)),
            (Y_LABELS + 60.0, TOP + 270.0, 58.0, 58.0)
        );
    }

    #[test]
    fn value_steps_are_round() {
        assert_eq!(value_step(Metric::WallMs, 53.0 * MINUTE), 15.0 * MINUTE);
        assert_eq!(value_step(Metric::WallMs, 3.0 * MINUTE), MINUTE);
        assert_eq!(value_step(Metric::TotalTokens, 517_980.0), 200_000.0);
        assert_eq!(value_step(Metric::TotalTokens, 0.0), 1.0);
        assert_eq!(count_step(617_365.0), 200_000.0);
        let g = TrendGeom::new(0, 40 * HOUR, 517_980.0, Metric::TotalTokens, 800.0, 300.0);
        assert_eq!(g.vmax, 600_000.0);
        assert_eq!(g.y(0.0), TOP + 300.0);
        assert_eq!(g.y(600_000.0), TOP);
        assert_eq!(g.x(g.t0), Y_LABELS);
    }

    #[test]
    fn weeks_without_runs_break_the_line() {
        let w = |n: i64| WeekPoint {
            week_start: n * WEEK,
            stats: micromanage_core::history::Stats {
                n: 1,
                median: 1.0,
                p90: 1.0,
                min: 1.0,
                max: 1.0,
            },
        };
        let weeks = [w(0), w(1), w(3), w(5), w(6)];
        let lens: Vec<usize> = week_runs(&weeks).iter().map(|r| r.len()).collect();
        assert_eq!(lens, [2, 1, 2]);
        assert!(week_runs(&[]).is_empty());
    }

    #[test]
    fn time_ticks_keep_their_distance() {
        let g = TrendGeom::new(0, 60 * DAY, 1.0, Metric::WallMs, 900.0, 300.0);
        let (step, ticks) = g.ticks(70.0);
        assert!(step as f64 / (g.t1 - g.t0) as f64 * 900.0 >= 70.0);
        assert!(ticks.windows(2).all(|p| p[1] - p[0] == step));
        assert!(ticks.iter().all(|&t| t >= g.t0 && t <= g.t1));
    }
}
