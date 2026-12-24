//! Visible references on the Lifetime page: the pale part of a bar, the marks
//! on it and what a tooltip says about them. Core finds the references.

use std::ops::Range;

use gpui::{Div, IntoElement, ParentElement, PathBuilder, Rgba, Styled, canvas, div, point, px};
use micromanage_core::lifetime_page::{Kind, LifetimePage};
use micromanage_core::references::{Outcome, Trace};
use rust_i18n::t;

use crate::format;
use crate::lifetime_items::{Cols, kind_colour};
use crate::lifetime_stack::Paint;
use crate::theme::{Tokens, blend};

/// From the middle of a ◇ to its corners.
const HALF: f32 = 5.;

/// The colour of a kind after the item's last visible reference.
pub fn pale(kind: Kind, t: &Tokens) -> Rgba {
    let share = match kind {
        Kind::System | Kind::Tools => 0.4,
        Kind::Output | Kind::Handback | Kind::Note => 0.34,
        Kind::Message | Kind::Result | Kind::Started => 0.3,
    };
    blend(kind_colour(kind, t), share, t)
}

/// The square beside a kind's pale part. Notes are an outline.
pub fn pale_swatch(kind: Kind, t: &Tokens) -> Div {
    let s = div().size(px(12.)).flex_none();
    let c = pale(kind, t);
    match kind {
        Kind::Note => s.border_1().border_color(c),
        _ => s.bg(c),
    }
}

/// The text of `reference_lines` for a box: blue, with a ◇, when there is a
/// reference.
pub fn reference_note(page: &LifetimePage, row: usize, t: &Tokens) -> Option<Div> {
    let lines = reference_lines(page, row)?;
    if page.rows[row].marks.is_empty() {
        return Some(div().children(lines));
    }
    let text = div().flex_1().min_w_0().children(lines);
    let sign = div().pt(px(3.)).child(diamond_icon(t));
    let note = div().flex().gap(px(6.)).text_color(t.hint);
    Some(note.child(sign).child(text))
}

/// A span cut where it turns pale. The `bool` is whether the piece is pale.
pub fn split(steps: &Range<usize>, pale_from: Option<usize>) -> Vec<(Range<usize>, bool)> {
    let cut = pale_from.map_or(steps.end, |from| from.clamp(steps.start, steps.end));
    let mut out = vec![(steps.start..cut, false), (cut..steps.end, true)];
    out.retain(|(steps, _)| !steps.is_empty());
    out
}

/// Ticks closer than this to the one before do not cross the bar, which they
/// would hide.
const APART: f32 = 4.;

/// The x of each tick, once per pixel, over the steps on screen. The `bool` is
/// whether it crosses the bar.
pub fn ticks(cols: &Cols, marks: &[usize]) -> Vec<(f32, bool)> {
    let shown = cols.visible();
    let marks = marks.iter().filter(|s| shown.contains(s));
    let mut xs: Vec<f32> = marks.map(|&s| cols.mid(s).floor()).collect();
    xs.dedup();
    let apart = |i: usize| i == 0 || xs[i] - xs[i - 1] >= APART;
    (0..xs.len()).map(|i| (xs[i], apart(i))).collect()
}

/// A ◇ round each point. They share one path, because a path costs more to
/// draw than what is in it.
pub fn diamonds(p: &mut Paint, at: &[(f32, f32)], t: &Tokens) {
    if at.is_empty() {
        return;
    }
    for (mut b, c) in [
        (PathBuilder::fill(), t.board),
        (PathBuilder::stroke(px(1.5)), t.hint),
    ] {
        for (x, y) in at {
            let corner = |dx: f32, dy: f32| point(p.at.x + px(x + dx), p.at.y + px(y + dy));
            b.move_to(corner(0., -HALF));
            b.line_to(corner(HALF, 0.));
            b.line_to(corner(0., HALF));
            b.line_to(corner(-HALF, 0.));
            b.close();
        }
        if let Ok(path) = b.build() {
            p.window.paint_path(path, c);
        }
    }
}

/// One ◇, for a legend or a line of text.
pub fn diamond_icon(t: &Tokens) -> impl IntoElement + use<> {
    let t = *t;
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let mut p = Paint {
                at: b.origin,
                window,
            };
            let mid = |s: gpui::Pixels| f32::from(s) / 2.;
            diamonds(&mut p, &[(mid(b.size.width), mid(b.size.height))], &t);
        },
    )
    .size(px(12.))
    .flex_none()
}

/// Says that a share is a minimum, when not every step was searched.
pub fn at_least(trace: &Trace, share: String) -> String {
    if trace.late {
        t!("life.ref_at_least", share = share).to_string()
    } else {
        share
    }
}

/// The last visible reference and the share of values, or why there is none.
/// `None` when no step is recorded.
pub fn reference_lines(page: &LifetimePage, row: usize) -> Option<Vec<String>> {
    let trace = page.trace(row)?;
    let count = |n: usize| format::count(n as u64);
    let last = match trace.outcome() {
        Outcome::NothingNew => return Some(vec![t!("life.nothing_new").to_string()]),
        Outcome::NoReference => return Some(vec![t!("life.tt_no_ref").to_string()]),
        Outcome::NotKnown => return Some(vec![t!("life.ref_not_known").to_string()]),
        Outcome::Referenced { last } => last,
    };
    let (k, n) = (count(trace.referenced()), count(trace.values.len()));
    let share = t!("life.ref_values", k = k, n = n).to_string();
    Some(vec![
        t!("life.tt_last", step = count(last + 1)).to_string(),
        at_least(trace, share),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifetime_view::tests::data;
    use crate::theme::{DARK, LIGHT};
    use micromanage_core::lifetime_page::Name;
    use rust_i18n::t;

    #[test]
    fn a_span_is_cut_where_it_turns_pale() {
        assert_eq!(split(&(1..4), Some(3)), [(1..3, false), (3..4, true)]);
        for from in [0, 1] {
            assert_eq!(split(&(1..4), Some(from)), [(1..4, true)]);
        }
        for from in [Some(4), Some(9), None] {
            assert_eq!(split(&(1..4), from), [(1..4, false)]);
        }
    }

    #[test]
    fn ticks_share_a_pixel() {
        let cols = Cols::new(500., 1_000, 0.);
        let all: Vec<usize> = (0..1_000).collect();
        let xs = ticks(&cols, &all);
        assert!((490..=500).contains(&xs.len()), "{}", xs.len());
        assert!(xs.windows(2).all(|w| w[0].0 < w[1].0));
        // The bar stays in view under them.
        assert_eq!(xs.iter().filter(|x| x.1).count(), 1);
    }

    #[test]
    fn marks_off_screen_are_left_out() {
        let cols = Cols::new(640., 40, 640.);
        assert_eq!(ticks(&cols, &[2, 10, 12, 39]), [(32., true), (160., true)]);
    }

    #[test]
    fn a_pale_colour_is_between_the_kind_and_the_board() {
        for t in [&LIGHT, &DARK] {
            for kind in Kind::STACK {
                assert_ne!(pale(kind, t), t.board);
                assert_ne!(pale(kind, t), crate::lifetime_items::kind_colour(kind, t));
            }
        }
    }

    #[test]
    fn every_outcome_has_its_text() {
        let d = data("l-refs", 0);
        let of = |is: &dyn Fn(&Name) -> bool| {
            let row = d.page.rows.iter().position(|r| is(&r.name)).unwrap();
            reference_lines(&d.page, row).unwrap()
        };
        let call = |want: &'static str| move |n: &Name| matches!(n, Name::Call { tool, .. } if tool == want);
        assert_eq!(
            of(&call("Read")),
            [
                "Last visible reference at step 3".to_string(),
                "3 of 4 values referenced".to_string()
            ]
        );
        let none = t!("life.tt_no_ref").to_string();
        assert_eq!(of(&|n| *n == Name::Output { step: Some(2) }), [none]);
        assert_eq!(of(&call("Edit")), [t!("life.nothing_new").to_string()]);
        assert_eq!(reference_lines(&data("s-solo", 0).page, 0), None);
    }

    #[test]
    fn a_share_can_be_a_minimum() {
        let share = |late| {
            let trace = Trace {
                late,
                ..Default::default()
            };
            at_least(&trace, "3 of 4".into())
        };
        assert_eq!(
            (share(false), share(true)),
            ("3 of 4".into(), "At least 3 of 4".into())
        );
    }

    #[test]
    fn the_help_states_the_minimum() {
        assert!(t!("life.hint_help").contains("4 characters"));
    }
}
