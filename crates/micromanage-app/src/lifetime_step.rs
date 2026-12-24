//! The Lifetime page's step card, and what opens in its place: the step's
//! prompt, its output, or a line.

use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, InteractiveElement, IntoElement, ParentElement,
    ScrollStrategy, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
    uniform_list,
};
use micromanage_core::breakdown::Call;
use micromanage_core::context::NotRecorded;
use micromanage_core::handoff::Which;
use micromanage_core::lifetime::{CacheReach, Reach};
use micromanage_core::lifetime_page::{Kind, Recorded};
use micromanage_core::source::{Source, SourceRole};
use micromanage_core::time::Ts;
use rust_i18n::t;

use crate::detail_pane::{SpanSection, SpanView};
use crate::format;
use crate::lifetime_handoff::{CardLink, card_links};
use crate::lifetime_items::{kind_swatch, row_name};
use crate::lifetime_marks::reference_note;
use crate::lifetime_open::opens_here;
use crate::lifetime_view::{Data, LifetimeView, Side, notice};
use crate::nav::{MARK_TIME, MARK_TOKENS, SourceRequest};
use crate::run_view::{call_facts, call_lines, call_title};
use crate::theme::{Text, TextStyle, Tokens, space, tokens};
use crate::widgets::{ButtonKind, ROW_GROUP, button, clip, heading, number, unknown_tag};

/// A card of the prompt list: a name, two lines of text and what is left.
const CARD_H: f32 = 92.;
/// Characters of a step's own text shown in the output pane before it is cut.
const TEXT_CHARS: usize = 20_000;

/// What the cached count says about position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachText {
    Nothing,
    UpTo { step: usize, row: usize },
    NotKnown,
}

/// A count that matches a step whose marker item is not recorded gives no
/// position either.
pub fn reach_text(c: &CacheReach) -> ReachText {
    match c.reach {
        Reach::Nothing => ReachText::Nothing,
        Reach::Through {
            step,
            item: Some(row),
        } => ReachText::UpTo { step, row },
        Reach::Through { item: None, .. } | Reach::Unknown => ReachText::NotKnown,
    }
}

/// Why a step's prompt cannot be shown.
fn reason_text(reason: &NotRecorded) -> String {
    match reason {
        NotRecorded::NoReference => t!("life.nr_no_reference"),
        NotRecorded::NoRequest => t!("life.nr_no_request"),
        NotRecorded::NoMessage { .. } => t!("life.nr_no_message"),
        NotRecorded::NoShape => t!("life.nr_no_shape"),
        NotRecorded::UnknownFormat { line, reason } => t!(
            "life.nr_format",
            line = format::count(line.line as u64),
            reason = reason
        ),
    }
    .to_string()
}

/// How much left the context.
fn left_text(items: usize, chars: u64) -> String {
    let chars = format::count(chars);
    match items {
        1 => t!("life.left_body_one", chars = chars),
        _ => t!(
            "life.left_body",
            count = format::count(items as u64),
            chars = chars
        ),
    }
    .to_string()
}

fn when(start: Ts, end: Ts) -> Vec<(String, String)> {
    vec![
        (t!("detail.start").to_string(), format::clock_secs(start)),
        (t!("detail.end").to_string(), format::clock_secs(end)),
        (
            t!("detail.duration").to_string(),
            format::duration(end - start),
        ),
    ]
}

/// Steps count from 0 in code and from 1 on screen.
pub(crate) fn step_no(step: usize) -> String {
    format::count(step as u64 + 1)
}

/// The step's own text and lines, then each of its calls.
fn output_view(d: &Data, step: usize, subject: String) -> SpanView {
    let s = &d.page.life.steps[step];
    let title = t!("life.k_output", step = step_no(step)).to_string();
    let mut facts = when(s.start.ts, s.end.ts);
    if !s.text.is_empty() {
        let shown = clip(&s.text, TEXT_CHARS);
        let mut text = shown.to_string();
        if shown.len() < s.text.len() {
            let cut = t!(
                "detail.cut",
                shown = format::count(TEXT_CHARS as u64),
                total = format::count(s.text.chars().count() as u64)
            );
            text = format!("{text}\n\n{cut}");
        }
        facts.push((t!("detail.block_text").to_string(), text));
    }
    let lines = s
        .usage
        .sources
        .iter()
        .map(|src| {
            let label = match src.role {
                SourceRole::Counted => t!("detail.usage_counted"),
                SourceRole::SameMessage => t!("detail.same_message"),
            };
            (label.to_string(), src.at.clone())
        })
        .collect();
    let calls = &d.page.steps[step].calls;
    let mut sections = vec![SpanSection {
        heading: None,
        facts,
        lines,
    }];
    sections.extend(calls.iter().map(|c| SpanSection {
        heading: Some(call_name(c)),
        facts: call_facts(c, &when),
        lines: call_lines(c),
    }));
    let sources = s
        .usage
        .sources
        .iter()
        .chain(calls.iter().flat_map(|c| &c.sources))
        .cloned()
        .collect();
    SpanView {
        source: SourceRequest {
            occurrences: Default::default(),
            what: title.clone(),
            subject,
            value: String::new(),
            sources,
            marks: MARK_TOKENS,
        },
        title,
        sections,
    }
}

pub(crate) fn call_view(c: &Call, agent: String, subject: String) -> SpanView {
    let mut facts = vec![
        (t!("detail.tool").to_string(), c.name.clone()),
        (t!("detail.agent").to_string(), agent),
    ];
    facts.extend(call_facts(c, &when));
    SpanView {
        title: call_title(c),
        sections: vec![SpanSection {
            heading: None,
            facts,
            lines: call_lines(c),
        }],
        source: SourceRequest {
            occurrences: Default::default(),
            what: call_title(c),
            subject,
            value: format::duration(c.ms()),
            sources: c.sources.clone().into(),
            marks: MARK_TIME,
        },
    }
}

/// The tool and what it worked on. A call without a target is titled by its
/// tool, which is not said twice.
pub(crate) fn call_name(c: &Call) -> String {
    let title = call_title(c);
    if title == c.name {
        title
    } else {
        format!("{} {title}", c.name)
    }
}

pub(crate) fn counted(at: &micromanage_core::source::LineRef) -> Source {
    Source {
        at: at.clone(),
        role: SourceRole::Counted,
    }
}

/// The time from the run's start to the step's, and the line it is on.
fn started(d: &Data, step: usize) -> (String, Vec<Source>) {
    let start = &d.page.life.steps[step].start;
    let text = format::duration(start.ts - d.run.start);
    (text, vec![counted(&start.line)])
}

/// The lines of every new item, behind their count.
fn new_sources(d: &Data, new: &[usize]) -> Vec<Source> {
    new.iter()
        .flat_map(|&row| d.page.rows[row].sources.iter().cloned())
        .collect()
}

/// A clickable line of the card.
fn entry(
    id: &'static str,
    i: usize,
    swatch: Div,
    name: String,
    t: &Tokens,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    let ground = t.ground;
    div()
        .id((id, i))
        .min_h(px(20.))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(ground))
        .on_click(on_click)
        .child(swatch)
        .child(div().flex_1().min_w_0().truncate().child(name))
}

/// A part of the card: a heading and what is under it.
fn section(title: String, t: &Tokens) -> Div {
    titled(heading(title, t))
}

fn titled(title: Div) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .text(Text::Data)
        .child(title.pb(px(4.)))
}

impl LifetimeView {
    /// O: the selected item. A tool's result or a handback opens with its
    /// references, and any other item opens its first line.
    pub fn open_item(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.item {
            self.open_row(row, cx);
        }
    }

    fn open_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        if d.page.rows.get(row).is_some() && self.open_here(&d, row, cx) {
            return;
        }
        let Some(source) = d.page.rows.get(row).and_then(|r| r.sources.first()) else {
            return;
        };
        self.detail.update(cx, |p, cx| p.open_alone(&source.at, cx));
        self.show(Side::Detail, cx);
    }

    pub fn open_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        if d.page.life.steps[self.step].context.is_ok() {
            self.prompt.scroll_to_item(0, ScrollStrategy::Top);
            self.show(Side::Prompt, cx);
        }
    }

    pub fn open_output(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        let view = output_view(&d, self.step, self.subject(&d));
        self.detail.update(cx, |p, cx| p.show_span(view, cx));
        self.show(Side::Output, cx);
    }

    fn open_call(&mut self, call: usize, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        let Some(c) = d.page.steps[self.step].calls.get(call) else {
            return;
        };
        // A SubagentHandback call opens the handoff it sent.
        let handback = d.session.agents[d.agent]
            .handbacks
            .iter()
            .position(|u| u.id == c.id)
            .map(micromanage_core::handoff::Which::Handback)
            .filter(|w| {
                d.handoffs
                    .iter()
                    .any(|h| h.child == d.agent && h.which == *w)
            });
        if let Some(which) = handback {
            self.open_handoff(d.agent, which, cx);
            return;
        }
        let view = call_view(c, d.agent_name(d.agent), self.subject(&d));
        self.detail.update(cx, |p, cx| p.show_span(view, cx));
        self.show(Side::Detail, cx);
    }

    /// The prompt and the output follow the step. An item or a call closes.
    pub(crate) fn follow_step(&mut self, cx: &mut Context<Self>) {
        match self.side {
            Side::Card => {}
            Side::Detail | Side::Both | Side::Item | Side::ItemLine => self.show(Side::Card, cx),
            Side::Output => self.open_output(cx),
            Side::Prompt => {
                self.show(Side::Card, cx);
                self.open_prompt(cx);
            }
        }
    }

    pub(crate) fn render_side(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement {
        match self.side {
            Side::Card => self.render_card(d, cx),
            Side::Prompt => self.render_prompt(d, cx),
            Side::Output | Side::Detail | Side::ItemLine => self.detail.clone().into_any_element(),
            Side::Item => self.render_item(d, cx),
            Side::Both => self.render_both(cx),
        }
    }

    /// Text that opens the lines behind the numbers in it.
    fn traced(
        &self,
        d: &Data,
        id: &'static str,
        text: String,
        sources: Vec<Source>,
        marks: &'static [&'static str],
        t: &Tokens,
    ) -> AnyElement {
        let req = self.request(d, text.clone(), "", sources, marks);
        number(id, text, Some(req), false, t)
    }

    /// Compacted or items left, then the cache cut, then not recorded.
    fn step_notices(&self, d: &Data, t: &Tokens) -> Vec<Div> {
        let i = self.step;
        let s = &d.page.life.steps[i];
        let left = d.page.steps[i].left.as_ref().map(|l| {
            let text = left_text(l.items, l.chars.value);
            let sources = l.chars.sources.clone();
            self.traced(d, "life-left", text, sources, &[], t)
        });
        let mut out = Vec::new();
        if !s.compactions.is_empty() {
            // Step 1 has no step before it to name.
            let title = match i {
                0 => t!("life.ev_compact"),
                _ => t!("life.compact_title", step = format::count(i as u64)),
            };
            let at = s.compactions.iter().map(|c| counted(&c.line)).collect();
            let title = self.traced(d, "life-compacted", title.to_string(), at, &[], t);
            out.push(notice(None, title, left.into_iter().collect(), t));
        } else if let Some(left) = left {
            let title = t!("life.left_title", step = step_no(i)).to_string();
            out.push(notice(None, title, vec![left], t));
        }
        if s.cache.cut && i > 0 {
            let before = &d.page.life.steps[i - 1];
            let body = t!(
                "life.cut_body",
                read = format::count(s.cache.read),
                prompt = format::count(s.cache.prompt),
                prev = format::count(i as u64),
                prevread = format::count(before.cache.read)
            )
            .to_string();
            let sources = before.usage.sources.iter().chain(&s.usage.sources);
            let sources = sources.cloned().collect();
            let mut lines = vec![self.traced(d, "life-cut", body, sources, MARK_TOKENS, t)];
            if s.cache.shape_changed {
                lines.push(t!("life.cut_shape").to_string().into_any_element());
            }
            let title = t!("life.cut_title", step = step_no(i)).to_string();
            out.push(notice(None, title, lines, t));
        }
        if d.page.recorded == Recorded::Some
            && let Err(reason) = &s.context
        {
            let text = reason_text(reason);
            let line = match reason {
                NotRecorded::UnknownFormat { line, .. } => {
                    self.traced(d, "life-format", text, vec![counted(line)], &[], t)
                }
                _ => text.into_any_element(),
            };
            let title = t!("life.nr_step_title").to_string();
            out.push(notice(None, title, vec![line], t));
        }
        out
    }

    /// The selected item: its name, its references, and how to open it.
    fn render_selected(&self, d: &Data, cx: &mut Context<Self>) -> Option<Div> {
        let t = tokens(cx);
        let row = self.item?;
        let r = &d.page.rows[row];
        let name = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(kind_swatch(r.kind, t))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(row_name(&r.name, d)),
            );
        let open = opens_here(r.kind).then(|| {
            div().pt(px(8.)).flex().child(button(
                "life-open-item",
                t!("life.open_selected"),
                ButtonKind::Outline,
                true,
                t,
                cx.listener(|v, _, _, cx| v.open_item(cx)),
            ))
        });
        let note = reference_note(&d.page, row, t);
        Some(
            section(t!("life.sel_h").to_string(), t)
                .child(name)
                .children(note.map(|n| div().pt(px(4.)).text_color(t.ink_muted).child(n)))
                .children(open),
        )
    }

    /// The messages that reached the agent at this step, or that it handed
    /// back, each opening the handoff view.
    fn render_handoff_links(&self, d: &Data, cx: &mut Context<Self>) -> Option<Div> {
        let t = tokens(cx);
        let links = card_links(d, self.step);
        if links.is_empty() {
            return None;
        }
        let kind = |l: &CardLink| match l.which {
            Which::Handback(_) => Kind::Handback,
            _ => Kind::Message,
        };
        Some(section(t!("life.railway").to_string(), t).children(
            links.into_iter().enumerate().map(|(i, l)| {
                let (child, which) = (l.child, l.which);
                let open = cx.listener(move |v, _, _, cx| v.open_handoff(child, which, cx));
                entry("life-handoff", i, kind_swatch(kind(&l), t), l.text, t, open)
            }),
        ))
    }

    fn render_new(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let Some(new) = &d.page.steps[self.step].new else {
            return section(t!("life.col_new").to_string(), t).child(
                div()
                    .flex()
                    .child(unknown_tag(t!("life.nr").to_string(), t)),
            );
        };
        let title = t!("life.tab_new", count = format::count(new.len() as u64)).to_uppercase();
        let title = self.traced(d, "life-new-count", title, new_sources(d, new), &[], t);
        let title = div()
            .group(ROW_GROUP)
            .flex()
            .text_color(t.label)
            .child(title);
        titled(title).children(new.iter().map(|&row| {
            let r = &d.page.rows[row];
            let name = row_name(&r.name, d);
            let size = format::count(r.chars);
            let req = self.request(d, name.clone(), size.clone(), r.sources.clone(), &[]);
            let pick = cx.listener(move |v, _, _, cx| v.select_item(row, cx));
            div()
                .group(ROW_GROUP)
                .flex()
                .items_center()
                .gap(px(10.))
                .when(self.item == Some(row), |el| el.bg(t.soft_hl))
                .child(
                    entry("life-new", row, kind_swatch(r.kind, t), name, t, pick)
                        .flex_1()
                        .min_w_0(),
                )
                .child(number(("life-new-size", row), size, Some(req), false, t))
        }))
    }

    fn render_calls(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let calls = &d.page.steps[self.step].calls;
        let title = section(t!("life.col_calls").to_string(), t);
        if calls.is_empty() {
            return title.child(
                div()
                    .text_color(t.ink_muted)
                    .child(t!("run.no_calls").to_string()),
            );
        }
        let rows: Vec<_> = calls
            .iter()
            .enumerate()
            .map(|(n, c)| {
                let flags = self.call_flags(d, self.step, &c.id, cx);
                let t = tokens(cx);
                let open = cx.listener(move |v, _, _, cx| v.open_call(n, cx));
                let swatch = kind_swatch(Kind::Result, t);
                entry("life-call", n, swatch, call_name(c), t, open).children(flags)
            })
            .collect();
        title.children(rows)
    }

    fn render_tokens(&self, d: &Data, t: &Tokens) -> Div {
        let s = &d.page.life.steps[self.step];
        let u = &s.usage.value;
        let row = |id: &'static str, key: &str, value: u64| {
            let label = t!(key).to_string();
            let text = format::count(value);
            let sources = s.usage.sources.clone();
            let req = self.request(d, label.clone(), text.clone(), sources, MARK_TOKENS);
            div()
                .group(ROW_GROUP)
                .min_h(px(20.))
                .flex()
                .justify_between()
                .child(div().text_color(t.ink_muted).child(label))
                .child(number(id, text, Some(req), false, t))
        };
        let reach = match reach_text(&s.cache) {
            ReachText::Nothing => t!("life.reach_none").to_string(),
            ReachText::NotKnown => t!("life.reach_unknown").to_string(),
            ReachText::UpTo { step, row } => {
                let item = row_name(&d.page.rows[row].name, d);
                t!(
                    "life.reach_item",
                    step = step_no(step),
                    item = format::middle(&item, 60)
                )
                .to_string()
            }
        };
        section(t!("tokens.total").to_string(), t)
            .child(row("life-prompt", "life.col_prompt", s.cache.prompt))
            .child(row("life-cached", "life.col_cache", u.cache_read))
            .child(
                div()
                    .pb(px(4.))
                    .text(Text::Caption)
                    .text_color(t.ink_muted)
                    .child(reach),
            )
            .child(row("life-write", "tokens.cache_write", u.cache_write))
            .child(row("life-output", "life.col_output", u.output))
    }

    fn render_card(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let s = &d.page.life.steps[self.step];
        let (time, sources) = started(d, self.step);
        let time = self.traced(d, "life-step-time", time, sources, MARK_TIME, t);
        let buttons = div()
            .flex_none()
            .flex()
            .gap(px(8.))
            .child(button(
                "life-open-prompt",
                t!("life.tab_prompt"),
                ButtonKind::Outline,
                s.context.is_ok(),
                t,
                cx.listener(|v, _, _, cx| v.open_prompt(cx)),
            ))
            .child(button(
                "life-open-output",
                t!("life.tab_output"),
                ButtonKind::Outline,
                true,
                t,
                cx.listener(|v, _, _, cx| v.open_output(cx)),
            ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .group(ROW_GROUP)
                    .h(px(36.))
                    .flex_none()
                    .px(space::PANEL_PAD)
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .border_b_1()
                    .border_color(t.frame)
                    .child(heading(t!("life.step_title", step = step_no(self.step)), t))
                    .child(div().text(Text::Data).text_color(t.ink_muted).child(time)),
            )
            .child(
                div()
                    .id("life-card")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.card)
                    .p(space::PANEL_PAD)
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .children(self.step_notices(d, t))
                    .children(self.render_handoff_links(d, cx))
                    .children(self.render_selected(d, cx))
                    .child(self.render_new(d, cx))
                    .child(self.render_calls(d, cx))
                    .child(self.render_tokens(d, t))
                    .child(buttons),
            )
            .into_any_element()
    }

    /// Every item of the step's request, in prompt order.
    fn render_prompt(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let Ok(c) = &d.page.life.steps[self.step].context else {
            return div().into_any_element();
        };
        let title = format!(
            "{} · {}",
            t!("life.tab_prompt"),
            t!("life.step_title", step = step_no(self.step))
        );
        let items = t!("life.n_items", count = format::count(c.items.len() as u64)).to_string();
        let chars = t!("life.sel_size", chars = format::count(c.chars.value)).to_string();
        let at = c.chars.sources.clone();
        let sizes = div()
            .group(ROW_GROUP)
            .flex()
            .gap(px(16.))
            .text(Text::Data)
            .text_color(t.ink_muted)
            .child(self.traced(d, "life-prompt-items", items, at.clone(), &[], &t))
            .child(self.traced(d, "life-prompt-chars", chars, at, &[], &t));
        let (data, step, view) = (d.clone(), self.step, cx.entity());
        let list = uniform_list("life-prompt-list", c.items.len(), move |range, _, _| {
            let Ok(c) = &data.page.life.steps[step].context else {
                return Vec::new();
            };
            range
                .map(|n| {
                    let row = c.items[n];
                    let view = view.clone();
                    prompt_card(&data, row, c.new.contains(&row), n, &t)
                        .on_click(move |_, _, cx| view.update(cx, |v, cx| v.open_row(row, cx)))
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.prompt)
        .flex_1()
        .min_h_0();
        let close = button(
            "life-prompt-close",
            t!("detail.close"),
            ButtonKind::Outline,
            true,
            &t,
            cx.listener(|v, _, _, cx| v.show(Side::Card, cx)),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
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
                            .child(div().text(Text::Title).truncate().child(title))
                            .child(sizes),
                    )
                    .child(close),
            )
            .child(list)
            .into_any_element()
    }
}

fn prompt_card(d: &Data, row: usize, new: bool, n: usize, t: &Tokens) -> gpui::Stateful<Div> {
    let r = &d.page.rows[row];
    // The list needs rows of one height, so the text runs on in two lines.
    let text = r.preview.split_whitespace().collect::<Vec<_>>().join(" ");
    let more = r.chars.saturating_sub(r.preview.chars().count() as u64);
    let ground = t.ground;
    let tag = new.then(|| {
        div()
            .flex_none()
            .px(px(5.))
            .border_1()
            .border_color(t.ink_muted)
            .text(Text::Caption)
            .child(t!("life.tag_new").to_string())
    });
    let more = (more > 0).then(|| {
        div()
            .text(Text::Caption)
            .text_color(t.ink_muted)
            .child(t!("life.prompt_more", count = format::count(more)).to_string())
    });
    div()
        .id(("life-prompt-card", n))
        .w_full()
        .h(px(CARD_H))
        .px(space::PANEL_PAD)
        .py(px(7.))
        .border_b_1()
        .border_color(t.rule)
        .cursor_pointer()
        .hover(move |s| s.bg(ground))
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text(Text::Data)
                .child(kind_swatch(r.kind, t))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(row_name(&r.name, d)),
                )
                .children(tag)
                .child(div().flex_none().child(format::count(r.chars))),
        )
        .child(
            crate::widgets::code(t)
                .pt(px(2.))
                .line_clamp(2)
                .text_color(t.ink_muted)
                .child(text),
        )
        .children(more)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifetime_view::tests::data;
    use micromanage_core::source::LineRef;

    fn reach(d: &Data, step: usize) -> ReachText {
        reach_text(&d.page.life.steps[step].cache)
    }

    #[test]
    fn reach_follows_the_recorded_marker() {
        let d = data("l-cache", 0);
        assert!(matches!(reach(&d, 1), ReachText::UpTo { step: 0, .. }));
        assert_eq!(reach(&d, 3), ReachText::Nothing);
        assert_eq!(reach(&d, 4), ReachText::NotKnown);
    }

    #[test]
    fn older_runs_have_no_position() {
        assert_eq!(reach(&data("s-solo", 0), 1), ReachText::NotKnown);
    }

    #[test]
    fn every_reason_has_its_own_text() {
        let line = LineRef {
            file: "a.jsonl".into(),
            line: 7,
        };
        let texts: std::collections::BTreeSet<String> = [
            NotRecorded::NoReference,
            NotRecorded::NoRequest,
            NotRecorded::NoMessage { hash: "h".into() },
            NotRecorded::NoShape,
            NotRecorded::UnknownFormat {
                line,
                reason: "no tail".into(),
            },
        ]
        .iter()
        .map(reason_text)
        .collect();
        assert_eq!(texts.len(), 5);
        assert!(texts.iter().all(|t| !t.starts_with("life.")), "{texts:?}");
        assert!(
            texts
                .iter()
                .any(|t| t.contains('7') && t.contains("no tail"))
        );
    }

    #[test]
    fn one_item_left_is_not_plural() {
        assert!(left_text(1, 104).starts_with("1 item and 104"));
        assert!(left_text(2, 104).starts_with("2 items and 104"));
    }

    #[test]
    fn the_title_and_the_new_count_open_their_lines() {
        let d = data("l-short", 0);
        let start = &d.page.life.steps[1].start;
        let (text, sources) = started(&d, 1);
        assert_eq!(text, format::duration(start.ts - d.run.start));
        assert_eq!(sources, vec![counted(&start.line)]);

        let new = d.page.steps[1].new.as_ref().unwrap();
        let sources = new_sources(&d, new);
        assert!(!new.is_empty());
        for row in new {
            assert!(
                d.page.rows[*row]
                    .sources
                    .iter()
                    .all(|s| sources.contains(s))
            );
        }
    }

    #[test]
    fn output_lists_the_response_then_each_call() {
        let d = data("l-short", 0);
        let view = output_view(&d, 0, "subject".into());
        let step = &d.page.life.steps[0];
        assert_eq!(view.sections.len(), 1 + d.page.steps[0].calls.len());
        assert!(view.sections.len() > 1);
        assert_eq!(view.sections[0].lines.len(), step.usage.sources.len());
        assert!(view.sections[1..].iter().all(|s| !s.lines.is_empty()));
    }
}
