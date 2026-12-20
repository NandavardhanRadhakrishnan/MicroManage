//! Small parts shared by every screen: buttons, boxes, tags, the number that
//! opens its lines, the time split bar and coloured transcript text.

use std::ops::Range;

use gpui::{
    AnyElement, App, BorderStyle, Bounds, ClickEvent, Div, ElementId, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, ParentElement, Pixels, Rgba, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Window, canvas, div, fill, outline,
    pattern_slash, point, px, size,
};
use gpui_component::tooltip::Tooltip;
use micromanage_core::attribution::TimeSplit;
use micromanage_core::overview::counted_lines;
use rust_i18n::t;

use crate::nav::{self, SourceRequest};
use crate::theme::{CODE_FONT, Text, TextStyle, Tokens};

/// The group name every table row carries, so its numbers can underline
/// when the row is hovered.
pub const ROW_GROUP: &str = "mm-row";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Filled with `trace`. One per screen.
    Primary,
    Outline,
}

/// A button. Labels are uppercase, as the text style asks.
pub fn button(
    id: impl Into<ElementId>,
    label: impl AsRef<str>,
    kind: ButtonKind,
    enabled: bool,
    t: &Tokens,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let b = div()
        .id(id)
        .h(px(32.))
        .px(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .text(Text::Data)
        .child(label.as_ref().to_uppercase());
    let b = match kind {
        ButtonKind::Primary => b.bg(t.trace).text_color(t.on_trace),
        ButtonKind::Outline => b
            .bg(t.board)
            .border_1()
            .border_color(t.ink)
            .text_color(t.ink),
    };
    if enabled {
        let hover = t.label;
        b.cursor_pointer()
            .hover(move |s| s.border_color(hover))
            .on_click(on_click)
    } else {
        b.opacity(0.45)
    }
}

/// Two buttons side by side, one of them on.
pub fn segmented(
    id: &'static str,
    labels: [String; 2],
    on: usize,
    t: &Tokens,
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let mut row = div().flex().border_1().border_color(t.ink);
    for (i, label) in labels.into_iter().enumerate() {
        let pick = on_pick.clone();
        let cell = div()
            .id((id, i))
            .h(px(30.))
            .px(px(12.))
            .flex()
            .items_center()
            .text(Text::Data)
            .cursor_pointer()
            .child(label.to_uppercase())
            .on_click(move |_, w, cx| pick(i, w, cx));
        row = row.child(if i == on {
            cell.bg(t.ink).text_color(t.board)
        } else {
            cell.bg(t.board).text_color(t.ink_muted)
        });
    }
    row
}

/// A square check box. Checked is filled with `trace`.
pub fn checkbox(checked: bool, t: &Tokens) -> Div {
    let b = div().size(px(10.)).flex_none();
    if checked {
        b.bg(t.trace)
    } else {
        b.border_1().border_color(t.ink)
    }
}

/// The dashed amber tag for things the app does not know (design decision 6).
pub fn unknown_tag(text: impl Into<SharedString>, t: &Tokens) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .border_1()
        .border_dashed()
        .border_color(t.fill_hl)
        .bg(t.soft_hl)
        .text_color(t.readout)
        .text(Text::Caption)
        .whitespace_nowrap()
        .child(text.into())
}

/// A section heading inside a panel: uppercase `label`.
pub fn heading(text: impl AsRef<str>, t: &Tokens) -> Div {
    div()
        .text(Text::Data)
        .text_color(t.label)
        .child(text.as_ref().to_uppercase())
}

/// A number that opens its transcript lines (interactions.md). Plain at rest,
/// underlined when its row is hovered, filled when hovered itself. A number
/// with no lines behind it is never underlined. `big` numbers keep their
/// underline.
pub fn number(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    req: Option<SourceRequest>,
    big: bool,
    t: &Tokens,
) -> AnyElement {
    let text = text.into();
    let Some(req) = req.filter(|r| !r.sources.is_empty()) else {
        return div().child(text).into_any_element();
    };
    let lines = counted_lines(&req.sources);
    let (ink, label, board) = (t.ink, t.label, t.board);
    let tip = t!(
        "signoff.details_lines",
        count = crate::format::count(lines as u64)
    )
    .to_string();
    div()
        .id(id)
        .cursor_pointer()
        .border_b_1()
        .border_dashed()
        .border_color(if big {
            ink
        } else {
            gpui::transparent_black().into()
        })
        .group_hover(ROW_GROUP, move |s| s.border_color(ink))
        .hover(move |s| s.bg(label).text_color(board).border_color(label))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(move |_, _, cx| nav::open_source(req.clone(), cx))
        .child(text)
        .into_any_element()
}

/// The four parts of a time split, in the order they are drawn.
fn parts(s: &TimeSplit) -> [i64; 4] {
    [s.model_ms, s.tools_total(), s.waiting_total(), s.other_ms]
}

/// Model, tools, waiting (hatched) and other (outline), side by side. The bar
/// is `wall / scale_ms` of the cell wide, so bars in one table share a scale.
pub fn split_bar(split: &TimeSplit, scale_ms: i64, height: f32, t: &Tokens) -> impl IntoElement {
    let p = parts(split);
    let wall = split.wall_ms.max(1) as f32;
    let scale = scale_ms.max(1) as f32;
    let t = *t;
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let full = f32::from(bounds.size.width) * (wall / scale).min(1.0);
            let h = height.min(f32::from(bounds.size.height));
            let y = bounds.origin.y + (bounds.size.height - px(h)) / 2.0;
            let mut x = f32::from(bounds.origin.x);
            for (i, ms) in p.iter().enumerate() {
                if *ms <= 0 {
                    continue;
                }
                let min = if i == 3 { 4.0 } else { 2.0 };
                let w = (full * (*ms as f32 / wall)).max(min);
                let r = Bounds::new(point(px(x), y), size(px(w), px(h)));
                paint_part(i, r, &t, window);
                x += w;
            }
        },
    )
    .w_full()
    .h(px(height))
}

fn paint_part(i: usize, r: Bounds<Pixels>, t: &Tokens, window: &mut Window) {
    match i {
        0 => window.paint_quad(fill(r, t.fill_model)),
        1 => window.paint_quad(fill(r, t.fill_tool)),
        2 => {
            window.paint_quad(fill(r, t.soft_wait));
            window.paint_quad(fill(r, pattern_slash(t.fill_wait, 2.0, 7.0)));
            window.paint_quad(outline(r, t.fill_wait, BorderStyle::Solid));
        }
        _ => window.paint_quad(outline(r, t.ink_muted, BorderStyle::Solid)),
    }
}

/// The legend for the four time categories.
pub fn legend(t: &Tokens) -> impl IntoElement {
    let swatch = |i: usize| {
        let t = *t;
        canvas(|_, _, _| (), move |b, _, w, _| paint_part(i, b, &t, w)).size(px(12.))
    };
    let keys = ["time.model", "time.tools", "time.waiting", "time.other"];
    div()
        .flex()
        .gap(px(14.))
        .text(Text::Caption)
        .text_color(t.ink_muted)
        .children(keys.iter().enumerate().map(|(i, k)| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(swatch(i))
                .child(t!(*k).to_string())
        }))
}

/// Which part of a JSON line a stretch of text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonPart {
    Key,
    Str,
    Literal,
    Punct,
}

/// Splits a JSON line into coloured parts. Text that is not JSON is still
/// split as well as it can be, so nothing is lost.
pub fn json_parts(text: &str) -> Vec<(Range<usize>, JsonPart)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
            let mut j = i;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            let kind = if j < b.len() && b[j] == b':' {
                JsonPart::Key
            } else {
                JsonPart::Str
            };
            out.push((start..i, kind));
        } else if b"{}[]:,".contains(&c) {
            out.push((i..i + 1, JsonPart::Punct));
            i += 1;
        } else if c == b'-' || c.is_ascii_alphanumeric() {
            let start = i;
            while i < b.len()
                && (b[i] == b'-' || b[i] == b'.' || b[i] == b'+' || b[i].is_ascii_alphanumeric())
            {
                i += 1;
            }
            out.push((start..i, JsonPart::Literal));
        } else {
            // Spaces and anything else: step one whole character.
            i += text[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

/// At most `max` characters of a line, cut on a character boundary.
pub fn clip(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

/// A transcript line in the code font with JSON colours. `mark` is a range to
/// fill with `fill_hl`, such as the counted value.
pub fn json_text(text: &str, t: &Tokens) -> StyledText {
    let color = |p: JsonPart| -> Rgba {
        match p {
            JsonPart::Key => t.trace_cyan,
            JsonPart::Str => t.readout,
            JsonPart::Literal => t.trace_magenta,
            JsonPart::Punct => t.ink_muted,
        }
    };
    let highlights: Vec<(Range<usize>, HighlightStyle)> = json_parts(text)
        .into_iter()
        .map(|(r, p)| {
            (
                r,
                HighlightStyle {
                    color: Some(color(p).into()),
                    font_weight: Some(FontWeight::NORMAL),
                    ..Default::default()
                },
            )
        })
        .collect();
    StyledText::new(text.to_string()).with_highlights(highlights)
}

/// A div set in the code font.
pub fn code(t: &Tokens) -> Div {
    div()
        .font_family(CODE_FONT)
        .text(Text::Data)
        .text_color(t.ink)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(s: &str) -> Vec<(&str, JsonPart)> {
        json_parts(s).into_iter().map(|(r, k)| (&s[r], k)).collect()
    }

    #[test]
    fn json_keys_strings_literals() {
        use JsonPart::*;
        assert_eq!(
            kinds(r#"{"a": "x\"y", "n": 12, "t": true}"#),
            vec![
                ("{", Punct),
                (r#""a""#, Key),
                (":", Punct),
                (r#""x\"y""#, Str),
                (",", Punct),
                (r#""n""#, Key),
                (":", Punct),
                ("12", Literal),
                (",", Punct),
                (r#""t""#, Key),
                (":", Punct),
                ("true", Literal),
                ("}", Punct),
            ]
        );
    }

    #[test]
    fn json_parts_survive_broken_and_unicode_text() {
        let s = "{\"é\": \"half";
        let parts = json_parts(s);
        assert!(
            parts
                .iter()
                .all(|(r, _)| s.is_char_boundary(r.start) && s.is_char_boundary(r.end))
        );
        assert!(
            json_parts("→ plain")
                .iter()
                .all(|(r, _)| r.end <= "→ plain".len())
        );
    }

    #[test]
    fn clip_cuts_on_characters() {
        assert_eq!(clip("héllo", 2), "hé");
        assert_eq!(clip("hi", 10), "hi");
    }
}
