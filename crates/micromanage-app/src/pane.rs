//! Separators the user can drag (T-28). Each one gives one pane a size in
//! pixels and lets the pane beside it take the rest. A size is kept per
//! screen in the settings file, and a double-click puts the default back.
//!
//! The drag handle is gpui-component's `resize_handle`. Its panel groups
//! (`h_resizable`, `v_resizable`) are not used: they rescale every pane when
//! the window changes size and give no way to reset one separator.

use std::rc::Rc;

use gpui::{
    App, AppContext, Axis, Context, Div, DragMoveEvent, Global, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Render, SharedString, Styled, Window, div, px,
};
use gpui_base::{InteractiveElementExt, ResizeHandleRenderer, ResizeHandleState};

use crate::settings::Settings;
use crate::theme::{space, tokens};

/// The pane that holds the size: the one before the separator or after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    First,
    Last,
}

/// One separator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    /// Where the size is kept in the settings: `<screen>.<pane>`.
    pub key: &'static str,
    /// `Horizontal` for panes side by side, `Vertical` for panes stacked.
    pub axis: Axis,
    pub sized: Side,
    pub default: f32,
    /// The smallest the sized pane gets.
    pub min: f32,
    /// The smallest the other pane gets.
    pub min_other: f32,
    /// The panes have the gap between panels between them, drawn by
    /// [`Split::gap`]. Otherwise they touch and the handle sits on the edge.
    pub gapped: bool,
}

/// Run breakdown: the token tables under the timeline.
pub const RUN_TOKENS: Split = Split {
    key: "run_breakdown.tokens",
    axis: Axis::Vertical,
    sized: Side::Last,
    default: 250.,
    min: 120.,
    min_other: 180.,
    gapped: true,
};

/// Run breakdown: the name column beside the plot. Deep runs start wider.
pub const fn run_names(deep: bool) -> Split {
    Split {
        key: "run_breakdown.names",
        axis: Axis::Horizontal,
        sized: Side::First,
        default: if deep { 290. } else { 250. },
        min: 140.,
        min_other: 240.,
        gapped: false,
    }
}

/// Source view: the number and its parts beside the lines.
pub const SOURCE_PARTS: Split = Split {
    key: "source.parts",
    axis: Axis::Horizontal,
    sized: Side::First,
    default: 410.,
    min: 240.,
    // The line number and label take 186 px before the text starts.
    min_other: 420.,
    gapped: true,
};

/// Run breakdown: the detail pane for the selected bar (T-29), beside the
/// timeline and tokens.
pub const RUN_DETAIL: Split = Split {
    key: "run_breakdown.detail",
    axis: Axis::Horizontal,
    sized: Side::Last,
    default: 440.,
    min: 320.,
    // The name column's and the plot's minimums, and the panel padding.
    min_other: 560.,
    gapped: true,
};

/// Inspector columns, individual details, paired calls and evidence bar.
pub mod delegation {
    use super::{Axis, RUN_DETAIL, Side, Split};
    pub const BRIEF: Split = Split {
        key: "delegation.brief",
        sized: Side::First,
        default: 310.,
        min: 160.,
        min_other: 370.,
        ..RUN_DETAIL
    };
    pub const RETURN: Split = Split {
        key: "delegation.handback",
        default: 310.,
        min: 160.,
        min_other: 190.,
        ..RUN_DETAIL
    };
    pub const DETAIL: Split = Split {
        key: "delegation.detail",
        min_other: 550.,
        ..RUN_DETAIL
    };
    pub const BOTH: Split = Split {
        key: "delegation.calls",
        sized: Side::First,
        default: 520.,
        min_other: 320.,
        ..RUN_DETAIL
    };
    pub const FLAGS: Split = Split {
        key: "delegation.flags",
        axis: Axis::Vertical,
        default: 122.,
        min: 82.,
        min_other: 140.,
        ..RUN_DETAIL
    };
}

/// Source view: the line detail pane beside the lines (T-27).
pub const SOURCE_DETAIL: Split = Split {
    key: "source.detail",
    axis: Axis::Horizontal,
    sized: Side::Last,
    default: 520.,
    min: 320.,
    min_other: 420.,
    gapped: true,
};

/// Agent history: the selection panel beside the heatmap and trend.
pub const AGENTS_PANEL: Split = Split {
    key: "agents.panel",
    axis: Axis::Horizontal,
    sized: Side::Last,
    default: 430.,
    min: 320.,
    // The axis labels and a dozen columns of the smallest cells.
    min_other: 480.,
    gapped: true,
};

/// Agent history: the runs table under the charts.
pub const AGENTS_RUNS: Split = Split {
    key: "agents.runs",
    axis: Axis::Vertical,
    sized: Side::Last,
    default: 300.,
    min: 120.,
    min_other: 260.,
    gapped: true,
};

/// Lifetime: the step card beside the items.
pub const LIFETIME_STEP: Split = Split {
    key: "lifetime.step",
    axis: Axis::Horizontal,
    sized: Side::Last,
    default: 340.,
    min: 260.,
    // The item names and a few columns.
    min_other: 560.,
    gapped: true,
};

/// Lifetime: the prompt, output or a line, in the step card's place.
pub const LIFETIME_PANE: Split = Split {
    key: "lifetime.pane",
    default: 520.,
    min: 320.,
    min_other: 460.,
    ..LIFETIME_STEP
};

/// What a separator's handle carries while it is dragged.
#[derive(Debug, Clone, Copy)]
pub struct PaneDrag(&'static str);

impl Render for PaneDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

/// A drag has changed a size that is not saved yet.
#[derive(Default)]
struct Unsaved(bool);

impl Global for Unsaved {}

impl Split {
    /// The size the user gave, or the default.
    pub fn stored(&self, cx: &App) -> f32 {
        Settings::get(cx)
            .panes
            .get(self.key)
            .copied()
            .filter(|s| s.is_finite())
            .unwrap_or(self.default)
    }

    /// This separator with `extra` more pixels kept for the other side, for
    /// panes beyond the one it styles with [`Split::other`]. The key is the
    /// same, so the size is shared.
    pub fn beside(self, extra: f32) -> Split {
        Split {
            min_other: self.min_other + extra,
            ..self
        }
    }

    /// `size` kept within the minimums of both panes in `len`. The sized
    /// pane's minimum wins when `len` is too short for both.
    pub fn fit(&self, size: f32, len: f32) -> f32 {
        size.min(len - self.min_other).max(self.min)
    }

    /// The sized pane's size with the pointer `at` pixels from the start of
    /// a container `len` long, whose panes have `gap` pixels between them.
    pub fn size_at(&self, at: f32, len: f32, gap: f32) -> f32 {
        let size = match self.sized {
            Side::First => at - gap / 2.,
            Side::Last => len - at - gap / 2.,
        };
        self.fit(size, len - gap)
    }

    fn along(&self, p: gpui::Point<Pixels>) -> f32 {
        f32::from(match self.axis {
            Axis::Horizontal => p.x,
            Axis::Vertical => p.y,
        })
    }

    fn length(&self, s: gpui::Size<Pixels>) -> f32 {
        f32::from(match self.axis {
            Axis::Horizontal => s.width,
            Axis::Vertical => s.height,
        })
    }

    /// Styles the pane that holds the size. When the window is too small for
    /// both panes, flex shrinks it towards its minimum.
    pub fn sized<E: Styled>(&self, el: E, cx: &App) -> E {
        let el = el
            .flex_grow_0()
            .flex_shrink_1()
            .flex_basis(px(self.stored(cx)));
        match self.axis {
            Axis::Horizontal => el.min_w(px(self.min)),
            Axis::Vertical => el.min_h(px(self.min)),
        }
    }

    /// Styles the pane that takes the rest.
    pub fn other<E: Styled>(&self, el: E) -> E {
        let el = el.flex_1();
        match self.axis {
            Axis::Horizontal => el.min_w(px(self.min_other)),
            Axis::Vertical => el.min_h(px(self.min_other)),
        }
    }

    /// The separator between two panes: the usual gap between panels, with
    /// the handle along its middle.
    pub fn gap(&self) -> Div {
        let half = space::GAP / 2.;
        let (band, anchor) = match self.axis {
            Axis::Horizontal => (
                div().w(space::GAP).h_full(),
                div().absolute().top_0().bottom_0().left(half).w(px(0.)),
            ),
            Axis::Vertical => (
                div().h(space::GAP).w_full(),
                div().absolute().left_0().right_0().top(half).h(px(0.)),
            ),
        };
        band.flex_none()
            .relative()
            .child(anchor.child(self.handle()))
    }

    /// The drag handle on its own, centred on its parent's leading edge.
    /// Dragging it moves the separator, and a double-click resets it.
    pub fn handle(&self) -> impl IntoElement {
        let key = self.key;
        gpui_base::resize_handle::<PaneDrag, PaneDrag>(SharedString::from(key), self.axis)
            .with_appearance(appearance())
            .on_drag(PaneDrag(key), |d, _, _, cx| cx.new(|_| *d))
            .on_double_click(move |_, window, cx| {
                Settings::update(cx, |s| {
                    s.panes.remove(key);
                });
                window.refresh();
            })
    }

    /// Makes `el`, the element holding both panes, follow this separator's
    /// drags. `inset` is its padding along the axis, on each side.
    pub fn track<E: InteractiveElement>(&self, el: E, inset: Pixels) -> E {
        let split = *self;
        let inset = f32::from(inset);
        el.on_drag_move(move |e: &DragMoveEvent<PaneDrag>, window, cx| {
            if e.drag(cx).0 != split.key {
                return;
            }
            let at = split.along(e.event.position) - split.along(e.bounds.origin) - inset;
            let len = split.length(e.bounds.size) - 2. * inset;
            let gap = if split.gapped {
                f32::from(space::GAP)
            } else {
                0.
            };
            let size = split.size_at(at, len, gap).round();
            if Settings::get(cx).panes.get(split.key) != Some(&size) {
                Settings::change(cx, |s| {
                    s.panes.insert(split.key.to_string(), size);
                });
                cx.set_global(Unsaved(true));
                window.refresh();
            }
        })
        .on_mouse_up(MouseButton::Left, |_, _, cx| save(cx))
        .on_mouse_up_out(MouseButton::Left, |_, _, cx| save(cx))
    }
}

/// Saves the sizes once a drag ends.
fn save(cx: &mut App) {
    if cx.try_global::<Unsaved>().is_some_and(|u| u.0) {
        cx.set_global(Unsaved(false));
        Settings::persist(cx);
    }
}

/// Nothing at rest: the gap is the separator. A short bar on hover, and a
/// longer one in `readout` while held.
fn appearance() -> ResizeHandleRenderer {
    Rc::new(|h, _, cx| {
        let t = tokens(cx);
        let (len, colour) = match h.state() {
            ResizeHandleState::Idle => (0., t.frame),
            ResizeHandleState::Hovered => (24., t.frame),
            ResizeHandleState::Pressed | ResizeHandleState::Dragging => (44., t.readout),
        };
        let line = div().flex_none().flex();
        let (line, bar) = match h.axis() {
            Axis::Horizontal => (
                line.w(px(1.)).h_full().items_center(),
                div().w(px(3.)).h(px(len)).ml(px(-1.)),
            ),
            Axis::Vertical => (
                line.h(px(1.)).w_full().justify_center(),
                div().h(px(3.)).w(px(len)).mt(px(-1.)),
            ),
        };
        let bar = (len > 0.).then(|| bar.flex_none().bg(colour));
        Some(line.children(bar).into_any_element())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_follows_the_pointer_from_either_end() {
        let s = SOURCE_PARTS;
        // A pointer in the middle of the gap leaves the pane its own width.
        assert_eq!(s.size_at(506., 1200., 12.), 500.);
        let t = RUN_TOKENS;
        assert_eq!(t.size_at(1200. - 306., 1200., 12.), 300.);
    }

    #[test]
    fn neither_pane_goes_below_its_minimum() {
        let s = SOURCE_PARTS;
        assert_eq!(s.size_at(10., 1200., 12.), s.min);
        assert_eq!(s.size_at(1190., 1200., 12.), 1200. - 12. - s.min_other);
        // Too short for both: the sized pane keeps its minimum.
        assert_eq!(s.fit(400., 300.), s.min);
    }

    #[test]
    fn panes_beyond_the_other_side_are_kept() {
        // The source view's detail pane cannot push the lines below their
        // minimum while the parts pane is 410 px.
        let d = SOURCE_DETAIL.beside(410. + 12.);
        assert_eq!(d.size_at(100., 1400., 12.), 1400. - 12. - 420. - 422.);
        assert_eq!(d.key, SOURCE_DETAIL.key);
    }

    #[test]
    fn the_name_column_has_no_gap() {
        let n = run_names(true);
        assert_eq!(n.default, 290.);
        assert_eq!(n.size_at(300., 1000., 0.), 300.);
        assert_eq!(n.size_at(900., 1000., 0.), 1000. - n.min_other);
    }

    #[test]
    fn every_key_is_unique_and_names_its_screen() {
        let keys = [
            RUN_TOKENS.key,
            RUN_DETAIL.key,
            run_names(false).key,
            SOURCE_PARTS.key,
            SOURCE_DETAIL.key,
            AGENTS_PANEL.key,
            AGENTS_RUNS.key,
            LIFETIME_STEP.key,
            LIFETIME_PANE.key,
        ];
        for (i, k) in keys.iter().enumerate() {
            assert!(k.contains('.'), "{k}");
            assert!(!keys[..i].contains(k), "{k}");
        }
    }
}
