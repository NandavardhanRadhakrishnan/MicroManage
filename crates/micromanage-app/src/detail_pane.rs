//! The line detail pane (T-27): one transcript line taken apart, beside the
//! view that showed it clipped. The parsing is `micromanage_core::line_detail`;
//! this file only draws it.
//!
//! The pane is an entity of its own so that any view can hold one. It reads
//! a file's lines when it opens a line of a file it has not been given.
//!
//! It also shows a span of the timeline (T-29): a call, calls drawn as one
//! bar, or a segment of an agent's time. The view that owns the span builds
//! its [`SpanView`] from core's data. Each line behind the span opens in the
//! pane, and Back returns to the span.

use std::path::Path;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, Div, EventEmitter, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use micromanage_core::line_detail::{Block, LineDetail, LineFacts, LineParse, line_detail};
use micromanage_core::source::{LineRef, read_lines};
use rust_i18n::t;

use crate::format;
use crate::nav::{self, SourceRequest};
use crate::store::home_dir;
use crate::theme::{CODE_FONT, Text, TextStyle, Tokens, space, tokens};
use crate::widgets::{ButtonKind, button, clip, heading, json_text, unknown_tag};

/// Characters of one content block drawn before it is cut.
const BLOCK_CHARS: usize = 20_000;
/// Characters of the raw JSON drawn before it is cut.
const RAW_CHARS: usize = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Parsed,
    Raw,
}

pub enum DetailEvent {
    /// The close button was pressed.
    Close,
    /// The pane opened another line by itself, from its "same message" list.
    Opened(LineRef),
}

/// A span of the timeline as the pane shows it. Text only, already formatted
/// from core's numbers by the view that owns the span.
#[derive(Debug, Clone)]
pub struct SpanView {
    pub title: String,
    pub sections: Vec<SpanSection>,
    /// The same lines, for "Open lines" in the source view.
    pub source: SourceRequest,
}

/// One call, or the span as a whole: names and values, then its lines.
#[derive(Debug, Clone, Default)]
pub struct SpanSection {
    pub heading: Option<String>,
    pub facts: Vec<(String, String)>,
    /// What each line is, such as `tool_use`, and where it is.
    pub lines: Vec<(String, LineRef)>,
}

pub struct DetailPane {
    /// The span shown, and what Back returns to from one of its lines.
    span: Option<SpanView>,
    /// The line shown. `None` shows the span, if any.
    detail: Option<LineDetail>,
    tab: Tab,
    /// The lines of the last file read, so that moving through one file
    /// does not read it again.
    lines: Option<(Arc<str>, Arc<Vec<String>>)>,
    scroll: ScrollHandle,
}

impl EventEmitter<DetailEvent> for DetailPane {}

impl DetailPane {
    pub fn new() -> Self {
        DetailPane {
            span: None,
            detail: None,
            tab: Tab::Parsed,
            lines: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// Gives the pane the lines of `file`, already read by its host.
    pub fn set_lines(&mut self, file: Arc<str>, lines: Arc<Vec<String>>) {
        self.lines = Some((file, lines));
    }

    /// The line on show.
    pub fn shown(&self) -> Option<&LineRef> {
        self.detail.as_ref().map(|d| &d.at)
    }

    /// Shows line `at`, reading its file when it is not the one held.
    pub fn open(&mut self, at: &LineRef, cx: &mut Context<Self>) {
        if self.lines.as_ref().is_none_or(|(f, _)| *f != at.file) {
            self.lines = read_lines(Path::new(&*at.file))
                .ok()
                .map(|l| (at.file.clone(), Arc::new(l)));
        }
        self.detail = self
            .lines
            .as_ref()
            .and_then(|(f, lines)| line_detail(f.clone(), lines, at.line));
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    /// Shows line `at` on its own, with no span to go back to.
    pub fn open_alone(&mut self, at: &LineRef, cx: &mut Context<Self>) {
        self.span = None;
        self.open(at, cx);
    }

    /// Shows a span of the timeline, in place of any line.
    pub fn show_span(&mut self, span: SpanView, cx: &mut Context<Self>) {
        self.span = Some(span);
        self.detail = None;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    /// From a line of the span back to the span.
    fn back(&mut self, cx: &mut Context<Self>) {
        self.detail = None;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    fn open_from_list(&mut self, at: LineRef, cx: &mut Context<Self>) {
        self.open(&at, cx);
        cx.emit(DetailEvent::Opened(at));
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let tab = |id: &'static str, key: &str, which: Tab| {
            let on = self.tab == which;
            div()
                .id(id)
                .h_full()
                .flex()
                .items_center()
                .border_b_2()
                .border_color(if on {
                    t.trace
                } else {
                    gpui::transparent_black().into()
                })
                .text(Text::Data)
                .text_color(if on { t.trace } else { t.ink_muted })
                .cursor_pointer()
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.tab = which;
                    cx.notify();
                }))
                .child(t!(key).to_string().to_uppercase())
        };
        div()
            .h(px(36.))
            .flex_none()
            .px(space::PANEL_PAD)
            .flex()
            .gap(px(24.))
            .border_b_1()
            .border_color(t.frame)
            .child(tab("detail-tab-parsed", "detail.tab_parsed", Tab::Parsed))
            .child(tab("detail-tab-raw", "detail.tab_raw", Tab::Raw))
    }

    fn render_facts(
        &self,
        d: &LineDetail,
        f: &LineFacts,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = *tokens(cx);
        let home = home_dir().and_then(|h| h.to_str().map(str::to_string));
        let none = || t!("detail.absent").to_string();
        let opt = |v: &Option<String>| v.clone().unwrap_or_else(none);
        let mut out = vec![
            section(t!("detail.line"), &t),
            field(t!("detail.type"), f.line_type.clone(), &t),
            field(t!("detail.timestamp"), opt(&f.timestamp), &t),
            field(
                t!("detail.agent"),
                f.agent_id
                    .clone()
                    .unwrap_or_else(|| t!("detail.main_agent").to_string()),
                &t,
            ),
            field(
                t!("detail.file"),
                format::short_path(&d.at.file, home.as_deref()),
                &t,
            ),
            field(t!("detail.line_number"), d.at.line.to_string(), &t),
            field(t!("detail.uuid"), opt(&f.uuid), &t),
            field(t!("detail.parent_uuid"), opt(&f.parent_uuid), &t),
            field(t!("detail.message_id"), opt(&f.message_id), &t),
        ];
        if let Some(m) = &f.model {
            out.push(section(t!("detail.model"), &t));
            out.push(code_box(&t).child(m.clone()).into_any_element());
        }

        out.push(section(t!("detail.content"), &t));
        if f.blocks.is_empty() {
            out.push(note(t!("detail.no_content"), &t));
        }
        for b in &f.blocks {
            out.push(render_block(b, &t));
        }

        if let Some(u) = &f.usage {
            out.push(section(t!("detail.usage"), &t));
            let n = |v: u64| format::count(v);
            out.push(field(t!("detail.input"), n(u.input), &t));
            out.push(field(t!("detail.output"), n(u.output), &t));
            out.push(field(t!("detail.cache_read"), n(u.cache_read), &t));
            match (u.cache_write_5m, u.cache_write_1h) {
                (None, None) => out.push(field(t!("detail.cache_write"), n(u.cache_write), &t)),
                (m5, h1) => {
                    let o = |v: Option<u64>| v.map_or_else(none, n);
                    out.push(field(t!("detail.cache_write_5m"), o(m5), &t));
                    out.push(field(t!("detail.cache_write_1h"), o(h1), &t));
                }
            }
        }

        if f.message_id.is_some() {
            out.push(section(t!("detail.same_message"), &t));
            out.push(note(t!("detail.same_message_help"), &t));
            let counted = f.counted_line();
            for &line in &f.message_lines {
                let here = line == d.at.line;
                let mut row = div()
                    .id(("same-message", line as usize))
                    .h(px(27.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(t.rule)
                    .text(Text::Data)
                    .child(
                        div()
                            .flex_1()
                            .child(t!("detail.message_line", line = line).to_string()),
                    );
                if counted == Some(line) {
                    row = row.child(
                        div()
                            .text(Text::Caption)
                            .text_color(t.readout)
                            .child(t!("detail.usage_counted").to_string()),
                    );
                }
                if here {
                    row = row
                        .bg(t.soft_hl)
                        .border_l_2()
                        .border_color(t.fill_hl)
                        .child(
                            div()
                                .text(Text::Caption)
                                .text_color(t.ink_muted)
                                .child(t!("detail.this_line").to_string()),
                        );
                } else {
                    let at = LineRef {
                        file: d.at.file.clone(),
                        line,
                    };
                    row = row
                        .cursor_pointer()
                        .text_color(t.label)
                        .hover(|s| s.bg(t.ground))
                        .on_click(cx.listener(move |v, _, _, cx| v.open_from_list(at.clone(), cx)));
                }
                out.push(row.into_any_element());
            }
        }
        out
    }
}

impl DetailPane {
    /// The title row: the title, Back when a span's line is shown, Close.
    fn header(&self, title: String, cx: &mut Context<Self>) -> Div {
        let t = *tokens(cx);
        let this = cx.entity();
        let back = (self.span.is_some() && self.detail.is_some()).then(|| {
            let this = this.clone();
            button(
                "detail-back",
                t!("detail.back"),
                ButtonKind::Outline,
                true,
                &t,
                move |_, _, cx| this.update(cx, |v, cx| v.back(cx)),
            )
        });
        div()
            .flex_none()
            .px(space::PANEL_PAD)
            .pt(px(10.))
            .pb(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text(Text::Title)
                    .truncate()
                    .child(title),
            )
            .children(back)
            .child(button(
                "detail-close",
                t!("detail.close"),
                ButtonKind::Outline,
                true,
                &t,
                move |_, _, cx| this.update(cx, |_, cx| cx.emit(DetailEvent::Close)),
            ))
    }

    /// The header, any tabs, and the body, which scrolls on its own.
    fn frame(&self, header: Div, tabs: Option<AnyElement>, col: Div) -> AnyElement {
        let body = div()
            .id("detail-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(space::PANEL_PAD)
            .child(col);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(tabs)
            .child(body)
            .into_any_element()
    }

    fn render_span(&self, sp: &SpanView, cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let mut col = div().flex().flex_col().gap(px(6.));
        for (si, sec) in sp.sections.iter().enumerate() {
            if let Some(h) = &sec.heading {
                col = col.child(section(h, &t));
            }
            for (name, value) in &sec.facts {
                col = col.child(field(name, value.clone(), &t));
            }
            if sec.lines.is_empty() {
                continue;
            }
            col = col.child(
                div()
                    .pt(px(6.))
                    .text(Text::Caption)
                    .text_color(t.ink_muted)
                    .child(t!("detail.lines").to_uppercase()),
            );
            for (li, (label, at)) in sec.lines.iter().enumerate() {
                let file = at.file.replace('\\', "/");
                let file = file.rsplit('/').next().unwrap_or(&file).to_string();
                let open = at.clone();
                col = col.child(
                    div()
                        .id(("span-line", (si << 16) | li))
                        .h(px(27.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .border_b_1()
                        .border_color(t.rule)
                        .text(Text::Data)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.ground))
                        .child(
                            div()
                                .w(px(190.))
                                .flex_none()
                                .truncate()
                                .font_family(CODE_FONT)
                                .text_color(t.ink_muted)
                                .child(label.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_color(t.label)
                                .child(t!("detail.message_line", line = at.line).to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(CODE_FONT)
                                .text_color(t.ink_muted)
                                .child(file),
                        )
                        .on_click(cx.listener(move |v, _, _, cx| v.open(&open, cx))),
                );
            }
        }
        let req = sp.source.clone();
        col = col.child(div().pt(px(12.)).flex().child(button(
            "detail-open-lines",
            t!("common.open_lines"),
            ButtonKind::Outline,
            true,
            &t,
            move |_, _, cx| nav::open_source(req.clone(), cx),
        )));
        let header = self.header(sp.title.clone(), cx);
        self.frame(header, None, col)
    }
}

impl Render for DetailPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let Some(d) = self.detail.clone() else {
            return match self.span.clone() {
                Some(sp) => self.render_span(&sp, cx),
                None => div().size_full().into_any_element(),
            };
        };
        let header = self.header(t!("detail.title", line = d.at.line).to_string(), cx);
        let mut col = div().flex().flex_col().gap(px(6.));
        let tabs = match &d.parse {
            LineParse::Unparsed { version, reason } => {
                let v = version.clone().unwrap_or_else(|| "?".into());
                col = col
                    .child(div().flex().child(unknown_tag(
                        t!("common.unparsed_version", version = v).to_string(),
                        &t,
                    )))
                    .child(note(t!("detail.unparsed_help", reason = reason), &t))
                    .child(raw_json(&d.raw, &t));
                None
            }
            LineParse::Parsed(f) => {
                col = match self.tab {
                    Tab::Parsed => col.children(self.render_facts(&d, f, cx)),
                    Tab::Raw => col.child(raw_json(&d.raw, &t)),
                };
                Some(self.render_tabs(cx).into_any_element())
            }
        };
        self.frame(header, tabs, col)
    }
}

fn section(text: impl AsRef<str>, t: &Tokens) -> AnyElement {
    div().pt(px(10.)).child(heading(text, t)).into_any_element()
}

/// A name and its value on one row. The value wraps when it is long.
fn field(name: impl AsRef<str>, value: String, t: &Tokens) -> AnyElement {
    div()
        .flex()
        .gap(px(12.))
        .py(px(4.))
        .border_b_1()
        .border_color(t.rule)
        .text(Text::Data)
        .child(
            div()
                .w(px(110.))
                .flex_none()
                .text_color(t.ink_muted)
                .child(name.as_ref().to_string()),
        )
        .child(div().flex_1().min_w_0().font_family(CODE_FONT).child(value))
        .into_any_element()
}

fn note(text: impl AsRef<str>, t: &Tokens) -> AnyElement {
    div()
        .text(Text::Data)
        .text_color(t.ink_muted)
        .child(text.as_ref().to_string())
        .into_any_element()
}

/// A box in the code font on `ground`, for text taken from the line.
fn code_box(t: &Tokens) -> Div {
    div()
        .p(px(8.))
        .bg(t.ground)
        .border_1()
        .border_color(t.rule)
        .font_family(CODE_FONT)
        .text(Text::Data)
        .text_color(t.ink)
}

/// `text` cut to `max` characters, and the note saying so when it was cut.
fn cut(text: &str, max: usize, t: &Tokens) -> (String, Option<AnyElement>) {
    let shown = clip(text, max);
    if shown.len() == text.len() {
        return (text.to_string(), None);
    }
    let total = text.chars().count();
    let n = note(
        t!(
            "detail.cut",
            shown = format::count(max as u64),
            total = format::count(total as u64)
        ),
        t,
    );
    (shown.to_string(), Some(n))
}

fn raw_json(raw: &str, t: &Tokens) -> AnyElement {
    let (text, note) = cut(raw, RAW_CHARS, t);
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(note)
        .child(code_box(t).child(json_text(&text, &[], t)))
        .into_any_element()
}

fn render_block(b: &Block, t: &Tokens) -> AnyElement {
    let caption = |text: String| {
        div()
            .text(Text::Caption)
            .text_color(t.label)
            .child(text.to_uppercase())
    };
    let extra = |text: String| {
        div()
            .text(Text::Caption)
            .text_color(t.ink_muted)
            .font_family(CODE_FONT)
            .child(text)
    };
    let plain = |text: &str| {
        let (text, note) = cut(text, BLOCK_CHARS, t);
        let body = if text.is_empty() {
            code_box(t)
                .text_color(t.ink_muted)
                .child(t!("detail.empty_block").to_string())
        } else {
            code_box(t).child(text)
        };
        (body, note)
    };
    let mut head = div().flex().items_center().gap(px(10.));
    let (body, note) = match b {
        Block::Text(s) => {
            head = head.child(caption(t!("detail.block_text").to_string()));
            plain(s)
        }
        Block::Thinking(s) => {
            head = head.child(caption(t!("detail.block_thinking").to_string()));
            plain(s)
        }
        Block::ToolUse { id, name, input } => {
            head = head
                .child(caption(t!("detail.block_tool_use").to_string()))
                .child(div().text(Text::Data).text_color(t.ink).child(name.clone()))
                .child(extra(t!("detail.block_id", id = id).to_string()));
            let (text, note) = cut(input, BLOCK_CHARS, t);
            (code_box(t).child(json_text(&text, &[], t)), note)
        }
        Block::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => {
            head = head
                .child(caption(t!("detail.block_tool_result").to_string()))
                .child(extra(t!("detail.block_for", id = tool_use_id).to_string()));
            if *is_error {
                head = head.child(
                    div()
                        .px(px(6.))
                        .border_1()
                        .border_color(t.trace)
                        .text_color(t.trace)
                        .text(Text::Caption)
                        .child(t!("detail.block_error").to_string()),
                );
            }
            plain(content)
        }
        Block::Other { kind, json } => {
            head = head.child(caption(kind.clone()));
            let (text, note) = cut(json, BLOCK_CHARS, t);
            (code_box(t).child(json_text(&text, &[], t)), note)
        }
    };
    div()
        .pt(px(4.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(head)
        .child(body)
        .children(note)
        .into_any_element()
}
