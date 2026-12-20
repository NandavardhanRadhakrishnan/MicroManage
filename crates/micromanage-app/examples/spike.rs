//! GPUI performance check, first written for T-22 (decision D-10: stay on GPUI).
//! Not part of the app. Kept to rerun after GPUI or gpui-component upgrades.
//!
//! Top: a canvas-painted waterfall of 3,000 bars (Ctrl+scroll zooms around the
//! pointer, Shift+scroll pans, hover shows the bar). Bottom: a gpui-component
//! DataTable with 10,000 virtualised rows.
//!
//! `--bench` zooms and pans through 300 frames, prints paint timings and quits.

use std::{cell::RefCell, rc::Rc, time::Instant};

use gpui::{
    App, AppContext, BorderStyle, Bounds, Context, Entity, InteractiveElement, IntoElement,
    MouseMoveEvent, ParentElement, Pixels, Render, ScrollEvent, Styled, Window, WindowBounds,
    WindowOptions, canvas, div, fill, outline, pattern_slash, point, px, rgb, size,
};
use gpui_component::{
    ActiveTheme, Root, StyledExt,
    table::{Column, DataTable, TableDelegate, TableState},
};

const BARS: usize = 3_000;
const ROWS: usize = 10_000;
const ROW_H: f32 = 22.0;

#[derive(Clone, Copy)]
struct Bar {
    row: usize,
    start: f64,
    len: f64,
    kind: u8, // 0 model, 1 tool, 2 waiting, 3 other
}

/// Deterministic bars from a fixed-seed LCG, so every run paints the same thing.
fn bars() -> Vec<Bar> {
    let mut s: u64 = 0x5eed;
    let mut next = || {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (s >> 33) as f64 / (1u64 << 31) as f64
    };
    let mut t = 0.0;
    (0..BARS)
        .map(|i| {
            let len = 50.0 + next() * 4_000.0;
            let b = Bar {
                row: i % 18,
                start: t,
                len,
                kind: (next() * 4.0) as u8,
            };
            t += len * 0.35;
            b
        })
        .collect()
}

struct Waterfall {
    bars: Rc<Vec<Bar>>,
    total: f64,
    view_start: f64,
    view_len: f64,
    hover: Option<usize>,
    bounds: Rc<RefCell<Bounds<Pixels>>>,
    paint_ms: Rc<RefCell<Vec<f64>>>,
    bench_frames: usize,
}

impl Waterfall {
    fn new(bench: bool) -> Self {
        let bars = bars();
        let total = bars.iter().map(|b| b.start + b.len).fold(0.0, f64::max);
        Self {
            bars: Rc::new(bars),
            total,
            view_start: 0.0,
            view_len: total / 30.0,
            hover: None,
            bounds: Rc::new(RefCell::new(Bounds::default())),
            paint_ms: Rc::new(RefCell::new(Vec::new())),
            bench_frames: if bench { 300 } else { 0 },
        }
    }

    fn x_to_time(&self, x: f32) -> f64 {
        let b = *self.bounds.borrow();
        let w = f32::from(b.size.width).max(1.0) as f64;
        self.view_start + ((x - f32::from(b.origin.x)) as f64 / w) * self.view_len
    }

    fn zoom_at(&mut self, t: f64, factor: f64) {
        let new_len = (self.view_len * factor).clamp(5_000.0, self.total);
        let frac = (t - self.view_start) / self.view_len;
        self.view_start = (t - frac * new_len).clamp(0.0, self.total - new_len);
        self.view_len = new_len;
    }
}

impl Render for Waterfall {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.bench_frames > 0 {
            self.bench_frames -= 1;
            let f = self.bench_frames;
            if f > 150 {
                let mid = self.view_start + self.view_len / 2.0;
                self.zoom_at(mid, 0.97);
            } else {
                self.view_start =
                    (self.view_start + self.view_len * 0.02).min(self.total - self.view_len);
            }
            if f == 0 {
                let mut v = self.paint_ms.borrow().clone();
                v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let n = v.len();
                println!(
                    "bench: {n} frames, paint median {:.3} ms, p90 {:.3} ms, max {:.3} ms",
                    v[n / 2],
                    v[n * 9 / 10],
                    v[n - 1]
                );
                cx.quit();
            }
            window.request_animation_frame();
        }

        let bars = self.bars.clone();
        let (vs, vl, hover) = (self.view_start, self.view_len, self.hover);
        let bounds_cell = self.bounds.clone();
        let paint_ms = self.paint_ms.clone();
        let fg = cx.theme().foreground;

        div()
            .id("waterfall")
            .size_full()
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let d = e.delta.pixel_delta(px(16.));
                let t = this.x_to_time(f32::from(e.position.x));
                if e.modifiers.control {
                    this.zoom_at(t, if f32::from(d.y) > 0.0 { 1.0 / 1.5 } else { 1.5 });
                } else if e.modifiers.shift {
                    let shift = -(f32::from(d.y) + f32::from(d.x)) as f64 / 800.0 * this.view_len;
                    this.view_start =
                        (this.view_start + shift).clamp(0.0, this.total - this.view_len);
                }
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let b = *this.bounds.borrow();
                let row = ((f32::from(e.position.y) - f32::from(b.origin.y)) / ROW_H) as usize;
                let t = this.x_to_time(f32::from(e.position.x));
                let hit = this
                    .bars
                    .iter()
                    .position(|bar| bar.row == row && t >= bar.start && t <= bar.start + bar.len);
                if hit != this.hover {
                    this.hover = hit;
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    move |bounds, _, _| *bounds_cell.borrow_mut() = bounds,
                    move |bounds, _, window, _| {
                        let started = Instant::now();
                        let w = f32::from(bounds.size.width) as f64;
                        for (i, b) in bars.iter().enumerate() {
                            let x0 = (b.start - vs) / vl * w;
                            let x1 = (b.start + b.len - vs) / vl * w;
                            if x1 < 0.0 || x0 > w {
                                continue;
                            }
                            let x0 = x0.max(0.0) as f32;
                            let width = ((x1.min(w) as f32) - x0).max(2.0);
                            let y = f32::from(bounds.origin.y) + b.row as f32 * ROW_H;
                            let (h, dy) = match b.kind {
                                0 => (10.0, 6.0),
                                _ => (18.0, 2.0),
                            };
                            let r = Bounds::new(
                                point(bounds.origin.x + px(x0), px(y + dy)),
                                size(px(width), px(h)),
                            );
                            match b.kind {
                                0 => window.paint_quad(fill(r, rgb(0xdc4a2a))),
                                1 => window.paint_quad(fill(r, rgb(0x0b6b7d))),
                                2 => {
                                    window.paint_quad(fill(
                                        r,
                                        pattern_slash(rgb(0xc765be), 2.0, 7.0),
                                    ));
                                    window.paint_quad(outline(
                                        r,
                                        rgb(0xc765be),
                                        BorderStyle::Solid,
                                    ));
                                }
                                _ => {
                                    window.paint_quad(outline(r, rgb(0x57534c), BorderStyle::Solid))
                                }
                            }
                            if hover == Some(i) {
                                window.paint_quad(outline(r, fg, BorderStyle::Solid));
                            }
                        }
                        paint_ms
                            .borrow_mut()
                            .push(started.elapsed().as_secs_f64() * 1000.0);
                    },
                )
                .size_full(),
            )
    }
}

struct Rows;

impl TableDelegate for Rows {
    fn columns_count(&self, _: &App) -> usize {
        6
    }
    fn rows_count(&self, _: &App) -> usize {
        ROWS
    }
    fn column(&self, col_ix: usize, _: &App) -> Column {
        let name = ["run", "agent", "wall", "tokens", "tools", "model"][col_ix];
        Column::new(name, name).width(px(140.))
    }
    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        match col_ix {
            0 => format!("run-{row_ix:05}"),
            1 => ["code-reviewer", "test-writer", "orchestrator"][row_ix % 3].to_string(),
            2 => format!("{}:{:02}", row_ix % 60, (row_ix * 7) % 60),
            3 => format!("{}", 10_000 + row_ix * 37),
            4 => format!("{}", row_ix % 41),
            _ => "claude-model".to_string(),
        }
    }
}

struct Spike {
    waterfall: Entity<Waterfall>,
    table: Entity<TableState<Rows>>,
}

impl Render for Spike {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(
                div()
                    .h(px(18. * ROW_H))
                    .w_full()
                    .child(self.waterfall.clone()),
            )
            .child(div().flex_1().w_full().child(DataTable::new(&self.table)))
    }
}

fn main() {
    let bench = std::env::args().any(|a| a == "--bench");
    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |window, cx| {
                    let waterfall = cx.new(|_| Waterfall::new(bench));
                    let table = cx.new(|cx| TableState::new(Rows, window, cx));
                    let view = cx.new(|_| Spike { waterfall, table });
                    cx.new(|cx| Root::new(view, window, cx))
                },
            )
            .detach();
        });
}
