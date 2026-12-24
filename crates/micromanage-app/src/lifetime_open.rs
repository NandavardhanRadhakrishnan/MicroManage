//! A tool's result or a handback, opened beside the items: its text with the
//! values the agent wrote again later marked, and where it wrote them.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, HighlightStyle, InteractiveElement, IntoElement, ListAlignment,
    ListOffset, ListState, ParentElement, StatefulInteractiveElement, Styled, StyledText,
    UnderlineStyle, div, prelude::FluentBuilder, px, relative, uniform_list,
};
use gpui_component::tooltip::Tooltip;
use micromanage_core::item_text::{ItemText, TextLine, is_changed, item_text};
use micromanage_core::lifetime_page::{Kind, Name};
use micromanage_core::references::{Match, Place, Trace, Written};
use micromanage_core::source::{LineRef, Source};
use rust_i18n::t;

use crate::format;
use crate::lifetime_items::row_name;
use crate::lifetime_marks::{at_least, diamond_icon, reference_lines};
use crate::lifetime_step::{call_name, counted, step_no};
use crate::lifetime_view::{Data, LifetimeView, Side};
use crate::nav::{self, Page};
use crate::theme::{Text, TextStyle, Tokens, space, tokens};
use crate::widgets::{ButtonKind, ROW_GROUP, button, clip, code, heading, number};

/// Characters of one line shown before it is cut.
const LINE_CHARS: usize = 2_000;
/// Lines shown above the first marked one when an item opens.
const ABOVE: usize = 3;
/// Steps named in a line's tooltip.
const STEPS_NAMED: usize = 20;
const LATER_H: f32 = 24.;

/// What `Side::Item` shows.
pub(crate) struct Opened {
    row: usize,
    /// Or why it could not be read.
    text: Result<ItemText, String>,
    later: Arc<Vec<Later>>,
    /// The item's lines and every line that referenced it, for the share.
    share_sources: Vec<Source>,
    list: ListState,
}

/// One line under "Referenced later".
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Later {
    pub step: usize,
    /// The call, or that it was the agent's text.
    pub what: String,
    pub at: LineRef,
}

/// Where the agent wrote any of the item's new values, once per call or text.
pub(crate) fn later(d: &Data, row: usize) -> Vec<Later> {
    let mut all: Vec<&Match> = matches(d, row).collect();
    let place = |m: &Match| match m.written {
        Written::Text => 0,
        Written::Call(i) => i + 1,
    };
    all.sort_by_key(|m| (m.step, place(m), m.at.line));
    all.dedup_by_key(|m| (m.step, place(m), m.at.line));
    let what = |m: &Match| match m.written {
        Written::Text => t!("life.own_text").to_string(),
        Written::Call(i) => call_name(&d.page.steps[m.step].calls[i]),
    };
    all.into_iter()
        .map(|m| Later {
            step: m.step,
            what: what(m),
            at: m.at.clone(),
        })
        .collect()
}

fn matches(d: &Data, row: usize) -> impl Iterator<Item = &Match> {
    let values = d.page.trace(row).into_iter().flat_map(|t| &t.values);
    values.flat_map(|v| &v.matches)
}

/// The steps that wrote a value marked in this line.
fn line_steps(trace: &Trace, line: &TextLine) -> Vec<usize> {
    let marks = line.marks.iter();
    let mut steps: Vec<usize> = marks
        .flat_map(|m| &trace.values[m.value].matches)
        .map(|m| m.step)
        .collect();
    steps.sort_unstable();
    steps.dedup();
    steps
}

/// The part of a line that is shown, and whether it was cut.
fn cut(line: &TextLine) -> (&str, Vec<Range<usize>>, bool) {
    let text = clip(&line.text, LINE_CHARS);
    // A mark that crosses the cut is underlined up to it. `clip` cuts on a
    // character, so the end stays on one.
    let marks = line
        .marks
        .iter()
        .map(|m| m.range.start..m.range.end.min(text.len()));
    let marks = marks.filter(|r| !r.is_empty()).collect();
    (text, marks, text.len() < line.text.len())
}

/// How many of its lines or fields are referenced, of those with a new value.
/// `None` when nothing in it is new.
fn share(d: &Data, row: usize) -> Option<String> {
    let trace = d.page.trace(row)?;
    let first = trace.parts.first()?;
    let count = |n: usize| format::count(n as u64);
    let (k, n) = (count(trace.parts_referenced()), count(trace.parts.len()));
    let share = match first.place {
        Place::Line(_) => t!("life.ref_lines", k = k, n = n),
        Place::Field(_) => t!("life.ref_fields", k = k, n = n),
    };
    Some(at_least(trace, share.to_string()))
}

/// The item's lines, then each line under "Referenced later" once, in order.
fn share_sources(own: &[Source], later: &[Later]) -> Vec<Source> {
    let mut seen: HashSet<&LineRef> = own.iter().map(|s| &s.at).collect();
    let mut out = own.to_vec();
    for l in later {
        if seen.insert(&l.at) {
            out.push(counted(&l.at));
        }
    }
    out
}

/// What the pane says when an item cannot be read.
fn read_failed(e: &std::io::Error) -> String {
    if is_changed(e) {
        t!("life.item_changed").to_string()
    } else {
        t!("life.read_failed", detail = e.to_string()).to_string()
    }
}

/// Whether an item of this kind opens here. The others open their line.
pub(crate) fn opens_here(kind: Kind) -> bool {
    matches!(kind, Kind::Result | Kind::Started | Kind::Handback)
}

/// What Close and Esc go back to.
pub(crate) fn after_close(side: Side) -> Side {
    match side {
        Side::ItemLine => Side::Item,
        _ => Side::Card,
    }
}

/// One line of the item. A line with a mark says at which steps.
fn text_line(d: &Data, row: usize, ix: usize, line: &TextLine, t: &Tokens) -> AnyElement {
    let (text, marks, was_cut) = cut(line);
    let style = HighlightStyle {
        underline: Some(UnderlineStyle {
            thickness: px(1.5),
            color: Some(t.hint.into()),
            wavy: false,
        }),
        ..Default::default()
    };
    let text =
        StyledText::new(text.to_string()).with_highlights(marks.into_iter().map(|r| (r, style)));
    let steps = match d.page.trace(row) {
        Some(trace) if !line.marks.is_empty() => line_steps(trace, line),
        _ => Vec::new(),
    };
    let note = was_cut.then(|| {
        let total = format::count(line.text.chars().count() as u64);
        let shown = format::count(LINE_CHARS as u64);
        div()
            .text(Text::Caption)
            .text_color(t.ink_muted)
            .child(t!("detail.cut", shown = shown, total = total).to_string())
    });
    let sign = (!steps.is_empty()).then(|| {
        let label = match steps[..] {
            [one] => t!("life.at_step", step = step_no(one)),
            _ => t!("life.ref_steps", count = format::count(steps.len() as u64)),
        };
        let mut names: Vec<String> = steps
            .iter()
            .take(STEPS_NAMED)
            .map(|&s| step_no(s))
            .collect();
        if steps.len() > STEPS_NAMED {
            names.push("…".into());
        }
        let tip = t!("life.ref_step_list", steps = names.join(", ")).to_string();
        div()
            .id(("life-line-steps", ix))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(20.))
            .text(Text::Data)
            .text_color(t.hint)
            .child(diamond_icon(t))
            .child(label.to_string())
            .when(steps.len() > 1, |el| {
                el.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
    });
    div()
        .w_full()
        .flex()
        .gap(px(10.))
        .px(px(8.))
        .when(sign.is_some(), |el| el.bg(t.soft_hint))
        .child(
            div()
                .w(px(44.))
                .flex_none()
                .text(Text::Data)
                .text_color(t.ink_muted)
                .flex()
                .justify_end()
                .child((ix + 1).to_string()),
        )
        .child(code(t).flex_1().min_w_0().child(text).children(note))
        .children(sign)
        .into_any_element()
}

impl LifetimeView {
    /// Opens a tool's result or a handback. False when it is not one text, or
    /// its line no longer holds it.
    pub(crate) fn open_here(&mut self, d: &Data, row: usize, cx: &mut Context<Self>) -> bool {
        if !opens_here(d.page.rows[row].kind) {
            return false;
        }
        let text = match item_text(&d.page, row) {
            Ok(None) => return false,
            Ok(Some(text)) => Ok(text),
            Err(e) => Err(read_failed(&e)),
        };
        let lines = text.as_ref().map_or(&[][..], |t| &t.lines);
        let list = ListState::new(lines.len(), ListAlignment::Top, px(200.));
        if let Some(first) = lines.iter().position(|l| !l.marks.is_empty()) {
            list.scroll_to(ListOffset {
                item_ix: first.saturating_sub(ABOVE),
                offset_in_item: px(0.),
            });
        }
        let later = later(d, row);
        self.opened = Some(Rc::new(Opened {
            row,
            text,
            share_sources: share_sources(&d.page.rows[row].sources, &later),
            later: Arc::new(later),
            list,
        }));
        self.show(Side::Item, cx);
        true
    }

    fn open_later(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(at) = self.opened.as_ref().and_then(|o| o.later.get(n)) else {
            return;
        };
        let at = at.at.clone();
        self.detail.update(cx, |p, cx| p.open_alone(&at, cx));
        self.show(Side::ItemLine, cx);
    }

    pub(crate) fn render_item(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let Some(o) = self.opened.clone() else {
            return div().into_any_element();
        };
        let row = o.row;
        let r = &d.page.rows[row];
        let name = row_name(&r.name, d);
        let close = button(
            "life-item-close",
            t!("detail.close"),
            ButtonKind::Outline,
            true,
            &t,
            cx.listener(|v, _, _, cx| v.show(Side::Card, cx)),
        );
        let size = t!(
            "life.in_line",
            chars = format::count(r.chars),
            step = step_no(r.first)
        )
        .to_string();
        let req = self.request(d, name.clone(), size.clone(), r.sources.clone(), &[]);
        let share = share(d, row).map(|text| {
            let sources = o.share_sources.clone();
            let req = self.request(d, name.clone(), text.clone(), sources, &[]);
            div()
                .text_color(t.hint)
                .child(number("life-item-share", text, Some(req), false, &t))
        });
        // The result of a call that started a subagent opens that subagent.
        let open_agent = match r.name {
            Name::Started { agent } => {
                let page = Page::Lifetime {
                    session_id: d.session.session_id.clone(),
                    title: self.title_of(),
                    agent,
                    step: None,
                    flag: None,
                };
                Some(button(
                    "life-item-agent",
                    t!("life.open_agent", agent = d.agent_name(agent)),
                    ButtonKind::Outline,
                    true,
                    &t,
                    move |_, _, cx| nav::go(page.clone(), cx),
                ))
            }
            _ => None,
        };
        let header = div()
            .flex_none()
            .px(space::PANEL_PAD)
            .pt(px(10.))
            .pb(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_b_1()
            .border_color(t.frame)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text(Text::Title).truncate().child(name))
                    .child(
                        div()
                            .group(ROW_GROUP)
                            .flex()
                            .flex_wrap()
                            .gap_x(px(16.))
                            .text(Text::Data)
                            .text_color(t.ink_muted)
                            .child(number("life-item-size", size, Some(req), false, &t))
                            .children(share),
                    ),
            )
            .children(open_agent)
            .child(close);
        let body = match &o.text {
            Err(e) => div()
                .flex_1()
                .p(space::PANEL_PAD)
                .text(Text::Body)
                .child(e.clone()),
            Ok(_) => {
                let (d, shown) = (d.clone(), o.clone());
                let lines = gpui::list(o.list.clone(), move |ix, _, _| {
                    let line = shown.text.as_ref().ok().and_then(|t| t.lines.get(ix));
                    line.map_or_else(
                        || div().into_any_element(),
                        |line| text_line(&d, row, ix, line, &t),
                    )
                });
                div()
                    .flex_1()
                    .min_h_0()
                    .mx(space::PANEL_PAD)
                    .mt(px(12.))
                    .border_1()
                    .border_color(t.rule)
                    .child(lines.size_full())
            }
        };
        let title = match r.kind {
            Kind::Handback => t!("life.did_with", agent = d.agent_name(d.agent)),
            _ => t!("life.refs_h"),
        };
        let refs = if o.later.is_empty() {
            let lines = reference_lines(&d.page, row).unwrap_or_default();
            div().text_color(t.ink_muted).children(lines)
        } else {
            let (view, later) = (cx.entity(), o.later.clone());
            let count = later.len();
            let list = uniform_list("life-later", count, move |range, _, _| {
                range
                    .map(|n| {
                        let l = &later[n];
                        let view = view.clone();
                        div()
                            .id(("life-later", n))
                            .w_full()
                            .h(px(LATER_H))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(t.ground))
                            .on_click(move |_, _, cx| view.update(cx, |v, cx| v.open_later(n, cx)))
                            .child(diamond_icon(&t))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(t.hint)
                                    .child(t!("life.at_step", step = step_no(l.step)).to_string()),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(l.what.clone()))
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            });
            div()
                .min_h_0()
                .h(px(LATER_H * count as f32))
                .child(list.size_full())
        };
        let refs = div()
            .flex_none()
            .max_h(relative(0.4))
            .px(space::PANEL_PAD)
            .py(px(10.))
            .flex()
            .flex_col()
            .text(Text::Data)
            .child(heading(title, &t).flex_none().pb(px(4.)))
            .child(refs);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .child(refs)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifetime_view::tests::data;
    use micromanage_core::lifetime_page::Name;

    fn call(d: &Data, name: &str) -> usize {
        let is = |n: &Name| matches!(n, Name::Call { tool, .. } if tool == name);
        d.page.rows.iter().position(|r| is(&r.name)).unwrap()
    }

    #[test]
    fn later_lists_each_call_once() {
        let d = data("l-refs", 0);
        let got = later(&d, call(&d, "Read"));
        let short: Vec<_> = got.iter().map(|l| (l.step, l.what.as_str())).collect();
        // Two values are in the same text.
        assert_eq!(short, [(1, "Text"), (2, "Edit src/limits.rs")]);
        let steps = &d.page.life.steps;
        assert_eq!(got[1].at, steps[2].tool_uses[0].at.line);
        assert!(later(&d, call(&d, "Edit")).is_empty());
        assert!(later(&data("s-solo", 0), 0).is_empty());
    }

    #[test]
    fn the_share_counts_lines_or_fields() {
        let d = data("l-refs", 0);
        let of = |name| share(&d, call(&d, name));
        assert_eq!(
            of("Read").unwrap(),
            "2 of 3 lines with new values referenced"
        );
        assert_eq!(
            of("mcp__ci__report").unwrap(),
            "1 of 3 fields with new values referenced"
        );
        assert_eq!(of("Edit"), None);
        assert_eq!(share(&data("s-solo", 0), 0), None);
    }

    #[test]
    fn only_results_and_handbacks_open_here() {
        for kind in Kind::STACK {
            let here = matches!(kind, Kind::Result | Kind::Started | Kind::Handback);
            assert_eq!(opens_here(kind), here, "{kind:?}");
        }
    }

    #[test]
    fn a_closed_line_goes_back_to_the_item() {
        assert_eq!(after_close(Side::ItemLine), Side::Item);
        for side in [
            Side::Item,
            Side::Detail,
            Side::Output,
            Side::Prompt,
            Side::Card,
        ] {
            assert_eq!(after_close(side), Side::Card);
        }
    }

    #[test]
    fn a_mark_across_the_cut_is_underlined_up_to_it() {
        use micromanage_core::item_text::TextMark;
        let line = TextLine {
            text: format!("{}b_11 and more", "é".repeat(LINE_CHARS - 2)),
            marks: vec![TextMark {
                range: 3_996..4_000,
                value: 0,
            }],
        };
        let (text, marks, was_cut) = cut(&line);
        assert!(was_cut);
        assert_eq!(&text[marks[0].clone()], "b_");
    }

    #[test]
    fn share_sources_name_each_line_once() {
        let at = |line| LineRef {
            file: "a.jsonl".into(),
            line,
        };
        let own = vec![counted(&at(1))];
        let later: Vec<Later> = [1, 4, 4, 2, 4]
            .into_iter()
            .map(|line| Later {
                step: 0,
                what: String::new(),
                at: at(line),
            })
            .collect();
        let lines: Vec<u32> = share_sources(&own, &later)
            .iter()
            .map(|s| s.at.line)
            .collect();
        assert_eq!(lines, [1, 4, 2]);
    }

    #[test]
    fn a_changed_transcript_says_so() {
        use micromanage_core::item_text::Changed;
        use std::io::{Error, ErrorKind};
        let changed = read_failed(&Error::new(ErrorKind::InvalidData, Changed));
        assert_eq!(changed, t!("life.item_changed"));
        let other = read_failed(&Error::from(ErrorKind::NotFound));
        assert!(other.starts_with("The transcript could not be read"));
    }

    #[test]
    fn a_long_line_is_cut_and_keeps_its_steps() {
        use micromanage_core::item_text::TextMark;
        let line = TextLine {
            text: format!("b_11{}b_11", "é".repeat(3_000)),
            marks: vec![
                TextMark {
                    range: 0..4,
                    value: 0,
                },
                TextMark {
                    range: 6_004..6_008,
                    value: 0,
                },
            ],
        };
        let (text, marks, was_cut) = cut(&line);
        assert_eq!((text.chars().count(), was_cut), (LINE_CHARS, true));
        assert_eq!(marks, std::slice::from_ref(&(0..4)));
        let d = data("l-refs", 0);
        let trace = d.page.trace(call(&d, "Read")).unwrap();
        assert_eq!(line_steps(trace, &line), [1]);
    }
}
