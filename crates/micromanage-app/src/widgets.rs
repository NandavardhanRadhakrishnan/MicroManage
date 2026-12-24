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

/// Buttons side by side, one of them on.
pub fn segmented(
    id: &'static str,
    labels: Vec<String>,
    on: usize,
    t: &Tokens,
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    segmented_some(id, labels, on, |_| true, t, on_pick)
}

/// [`segmented`], where some choices may not be available.
pub fn segmented_some(
    id: &'static str,
    labels: Vec<String>,
    on: usize,
    enabled: impl Fn(usize) -> bool,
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
            .child(label.to_uppercase());
        let cell = if enabled(i) {
            cell.cursor_pointer()
                .on_click(move |_, w, cx| pick(i, w, cx))
        } else {
            cell.opacity(0.45)
        };
        row = row.child(if i == on {
            cell.bg(t.ink).text_color(t.board)
        } else {
            cell.bg(t.board).text_color(t.ink_muted)
        });
    }
    row
}

/// A choice with a previous and a next arrow around its label, such as the
/// project filter. `on_step` gets -1 or 1.
pub fn stepper(
    id: &'static str,
    label: impl Into<SharedString>,
    t: &Tokens,
    on_step: impl Fn(isize, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    with_arrows(
        id,
        div()
            .px(px(12.))
            .flex()
            .items_center()
            .text(Text::Body)
            .whitespace_nowrap()
            .child(label.into()),
        t,
        on_step,
    )
}

/// Big Board selector frame shared by plain steppers and searchable selectors.
pub fn with_arrows(
    id: &'static str,
    center: impl IntoElement,
    t: &Tokens,
    on_step: impl Fn(isize, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let arrow = |i: usize, glyph: &'static str, by: isize| {
        let step = on_step.clone();
        div()
            .id((id, i))
            .w(px(28.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(t.trace)
            .child(glyph)
            .on_click(move |_, w, cx| step(by, w, cx))
    };
    div()
        .h(px(32.))
        .flex()
        .border_1()
        .border_color(t.ink)
        .bg(t.board)
        .child(arrow(0, "◂", -1))
        .child(
            div()
                .border_l_1()
                .border_r_1()
                .border_color(t.ink)
                .flex()
                .items_center()
                .child(center),
        )
        .child(arrow(1, "▸", 1))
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

/// A key name in a box, such as "Ctrl K".
pub fn kbd(text: impl Into<SharedString>, t: &Tokens) -> Div {
    div()
        .px(px(4.))
        .border_1()
        .border_color(t.ink_muted)
        .text_color(t.ink)
        .text(Text::Caption)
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
    let tip = match lines {
        1 => t!("runs.details_line").to_string(),
        n => t!("runs.details_lines", count = crate::format::count(n as u64)).to_string(),
    };
    let id = id.into();
    let ring = t.readout;
    let on_enter = req.clone();
    let inner = div()
        .id(id.clone())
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
        .child(text);
    // Tab reaches every number. The 2 px ring sits 2 px outside it and shows
    // only for keyboard focus; the negative margin keeps the layout still.
    div()
        .id((SharedString::from("focus"), id_hash(&id)))
        .key_context(NUMBER_CONTEXT)
        .tab_index(0)
        .m(px(-4.))
        .p(px(2.))
        .border_2()
        .border_color(gpui::transparent_black())
        .focus_visible(move |s| s.border_color(ring))
        .on_action(move |_: &OpenNumber, _, cx| nav::open_source(on_enter.clone(), cx))
        .child(inner)
        .into_any_element()
}

/// The key context of a number, where Enter opens its lines.
pub const NUMBER_CONTEXT: &str = "MicroManageNumber";

gpui::actions!(micromanage, [OpenNumber]);

fn id_hash(id: &ElementId) -> usize {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    h.finish() as usize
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

pub fn paint_part(i: usize, r: Bounds<Pixels>, t: &Tokens, window: &mut Window) {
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

/// The 12 px square for time category `i`: model, tools, waiting, other.
pub fn swatch(i: usize, t: &Tokens) -> impl IntoElement {
    let t = *t;
    canvas(|_, _, _| (), move |b, _, w, _| paint_part(i, b, &t, w)).size(px(12.))
}

/// The legend for the four time categories.
pub fn legend(t: &Tokens) -> impl IntoElement {
    let swatch = |i: usize| swatch(i, t);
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

/// The values that follow any of `keys`, such as the `output_tokens` count.
pub fn marked_values(text: &str, keys: &[&str]) -> Vec<Range<usize>> {
    let parts = json_parts(text);
    let mut out = Vec::new();
    for (i, (r, p)) in parts.iter().enumerate() {
        if *p != JsonPart::Key || !keys.iter().any(|k| text[r.clone()].trim_matches('"') == *k) {
            continue;
        }
        // The key, ":" and then the value.
        if let Some((v, vp)) = parts.get(i + 2)
            && *vp != JsonPart::Punct
        {
            out.push(v.clone());
        }
    }
    out
}

/// A marked value this many characters in is shown without cutting the start:
/// about what the source view fits on one line.
const SHOW_FROM_START: usize = 80;

/// The part of a long line worth showing: from a couple of keys before the
/// first marked value, after an ellipsis, cut to `max` characters. Starts on
/// a key so the JSON colours stay right. Returns the text and its marks.
pub fn around_marks(text: &str, keys: &[&str], max: usize) -> (String, Vec<Range<usize>>) {
    let marks = marked_values(text, keys);
    let start = marks.first().map_or(0, |first| {
        let keys_before: Vec<usize> = json_parts(text)
            .into_iter()
            .filter(|(r, p)| *p == JsonPart::Key && r.start < first.start)
            .map(|(r, _)| r.start)
            .collect();
        let at = keys_before
            .get(keys_before.len().saturating_sub(3))
            .copied()
            .unwrap_or(0);
        // Short lines are shown from the start.
        if text[..first.start].chars().count() < SHOW_FROM_START {
            0
        } else {
            at
        }
    });
    let prefix = if start > 0 { "…" } else { "" };
    let body = clip(&text[start..], max);
    let end = start + body.len();
    let shift = prefix.len() as isize - start as isize;
    let moved = marks
        .into_iter()
        .filter(|r| r.start >= start && r.end <= end)
        .map(|r| {
            let s = (r.start as isize + shift) as usize;
            let e = (r.end as isize + shift) as usize;
            s..e
        })
        .collect();
    (format!("{prefix}{body}"), moved)
}

/// A transcript line in the code font with JSON colours. `marks` are ranges
/// filled with `fill_hl`: the values that were counted.
pub fn json_text(text: &str, marks: &[Range<usize>], t: &Tokens) -> StyledText {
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
            let marked = marks.contains(&r);
            let style = HighlightStyle {
                color: Some(if marked { t.board } else { color(p) }.into()),
                background_color: marked.then(|| t.fill_hl.into()),
                font_weight: Some(FontWeight::NORMAL),
                ..Default::default()
            };
            (r, style)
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
    fn marks_the_values_of_the_given_keys() {
        let s = r#"{"usage":{"input_tokens":6,"cache_read_input_tokens":18,"output_tokens":611},"timestamp":"2026-11-02T09:00:03.000Z"}"#;
        let got: Vec<&str> = marked_values(s, &["input_tokens", "output_tokens"])
            .into_iter()
            .map(|r| &s[r])
            .collect();
        assert_eq!(got, vec!["6", "611"]);
        let t: Vec<&str> = marked_values(s, &["timestamp"])
            .into_iter()
            .map(|r| &s[r])
            .collect();
        assert_eq!(t, vec![r#""2026-11-02T09:00:03.000Z""#]);
        // A key whose value is an object marks nothing.
        assert!(marked_values(s, &["usage"]).is_empty());
    }

    #[test]
    fn long_lines_start_near_their_first_mark() {
        let pad = "x".repeat(500);
        let s = format!(r#"{{"pad":"{pad}","a":1,"b":2,"usage":{{"output_tokens":611}}}}"#);
        let (shown, marks) = around_marks(&s, &["output_tokens"], 200);
        // Two keys before the marked one.
        assert!(shown.starts_with("…\"b\""), "{shown}");
        assert_eq!(marks.len(), 1);
        assert_eq!(&shown[marks[0].clone()], "611");
        // The marks line up with the parts of the text that is shown.
        assert!(json_parts(&shown).iter().any(|(r, _)| *r == marks[0]));
        let short = r#"{"output_tokens":5}"#;
        let (same, m) = around_marks(short, &["output_tokens"], 200);
        assert_eq!(same, short);
        assert_eq!(&same[m[0].clone()], "5");
    }

    #[test]
    fn clip_cuts_on_characters() {
        assert_eq!(clip("héllo", 2), "hé");
        assert_eq!(clip("hi", 10), "hi");
    }
}
