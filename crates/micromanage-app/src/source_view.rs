//! Source view (screen 07): where every number lands. The number and its
//! files on the left, the transcript on the right with the counted lines
//! highlighted. Back or Esc returns to the screen it came from.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use gpui::{
    ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement, Render, ScrollStrategy,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, px, uniform_list,
};
use micromanage_core::source::{LineKind, SourceRole, by_file, line_kind, read_lines};
use rust_i18n::t;

use crate::format;
use crate::nav::{self, SourceRequest};
use crate::pane::SOURCE_PARTS;
use crate::store::home_dir;
use crate::theme::{Text, TextStyle, panel, space, tokens};
use crate::widgets::{ButtonKind, around_marks, button, checkbox, code, json_text};

/// Characters of a line drawn before it is cut. Lines can be megabytes long.
const LINE_CHARS: usize = 600;

pub struct SourceView {
    req: SourceRequest,
    files: Vec<(Arc<str>, BTreeMap<u32, SourceRole>)>,
    file: usize,
    /// Lines of the selected file. `None` when it could not be read.
    lines: Option<Arc<Vec<String>>>,
    only_counted: bool,
    /// The line last jumped to with "Next match".
    cursor: Option<u32>,
    scroll: UniformListScrollHandle,
}

fn home() -> Option<String> {
    home_dir().and_then(|h| h.to_str().map(str::to_string))
}

impl SourceView {
    pub fn new(req: SourceRequest) -> Self {
        let files = by_file(&req.sources);
        let mut v = SourceView {
            req,
            files,
            file: 0,
            lines: None,
            only_counted: false,
            cursor: None,
            scroll: UniformListScrollHandle::new(),
        };
        v.load();
        v
    }

    fn load(&mut self) {
        self.lines = self
            .files
            .get(self.file)
            .and_then(|(f, _)| read_lines(Path::new(&**f)).ok())
            .map(Arc::new);
        self.cursor = None;
        self.jump(1);
    }

    fn select_file(&mut self, i: usize, cx: &mut Context<Self>) {
        if i != self.file && i < self.files.len() {
            self.file = i;
            self.load();
            cx.notify();
        }
    }

    /// Line numbers shown, in order.
    fn shown(&self) -> Vec<u32> {
        let Some(lines) = &self.lines else {
            return Vec::new();
        };
        let roles = &self.files[self.file].1;
        if self.only_counted {
            roles
                .keys()
                .copied()
                .filter(|l| (*l as usize) <= lines.len())
                .collect()
        } else {
            (1..=lines.len() as u32).collect()
        }
    }

    /// Scrolls to the next (or first) counted line.
    fn jump(&mut self, from_next: u32) {
        let Some((_, roles)) = self.files.get(self.file) else {
            return;
        };
        let start = self.cursor.map_or(from_next, |c| c + 1);
        let next = roles
            .iter()
            .filter(|(_, r)| **r == SourceRole::Counted)
            .map(|(l, _)| *l)
            .find(|l| *l >= start)
            .or_else(|| {
                roles
                    .iter()
                    .find(|(_, r)| **r == SourceRole::Counted)
                    .map(|(l, _)| *l)
            });
        if let Some(l) = next {
            self.cursor = Some(l);
            if let Some(ix) = self.shown().iter().position(|x| *x == l) {
                self.scroll.scroll_to_item(ix, ScrollStrategy::Center);
            }
        }
    }

    pub fn next_match(&mut self, cx: &mut Context<Self>) {
        self.jump(1);
        cx.notify();
    }

    pub fn copy_path(&self, cx: &mut Context<Self>) {
        if let Some((f, roles)) = self.files.get(self.file) {
            let lines: Vec<String> = roles.keys().map(u32::to_string).collect();
            cx.write_to_clipboard(ClipboardItem::new_string(format!(
                "{f}:{}",
                lines.join(",")
            )));
        }
    }

    fn render_parts(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let total: usize = self.files.iter().map(|(_, r)| r.len()).sum();
        let counted = self
            .files
            .iter()
            .flat_map(|(_, r)| r.values())
            .filter(|r| **r == SourceRole::Counted)
            .count();
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text(Text::Hero)
                    .text_color(t.readout)
                    .child(self.req.value.clone()),
            )
            .child(
                div()
                    .text(Text::Data)
                    .text_color(t.ink_muted)
                    .child(self.req.subject.clone()),
            );
        if counted < total {
            col = col.child(
                div().text(Text::Data).child(
                    t!(
                        "source.rule",
                        counted = format::count(counted as u64),
                        lines = format::count(total as u64)
                    )
                    .to_string(),
                ),
            );
        }
        let header = div()
            .h(px(31.))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(t.rule)
            .text(Text::Caption)
            .text_color(t.ink_muted)
            .child(div().flex_1().child(t!("source.lines").to_string()))
            .child(t!("source.counted").to_string());
        let home = home();
        let rows = self.files.iter().enumerate().map(|(i, (f, roles))| {
            let n = roles
                .values()
                .filter(|r| **r == SourceRole::Counted)
                .count();
            let name = format::short_path(f, home.as_deref());
            let name = name.rsplit('/').next().unwrap_or(&name).to_string();
            let row = div()
                .id(("part", i))
                .h(px(31.))
                .px(px(10.))
                .flex()
                .items_center()
                .border_b_1()
                .border_color(t.rule)
                .cursor_pointer()
                .text(Text::Data)
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_family(crate::theme::CODE_FONT)
                        .child(name),
                )
                .child(format::count(n as u64))
                .on_click(cx.listener(move |v, _, _, cx| v.select_file(i, cx)));
            if i == self.file {
                row.bg(t.soft_hl).border_l_2().border_color(t.fill_hl)
            } else {
                row.hover(|s| s.bg(t.ground))
            }
        });
        SOURCE_PARTS
            .sized(panel(t), cx)
            .h_full()
            .p(space::PANEL_PAD)
            .child(col.child(div().pt(px(12.)).child(header).children(rows)))
    }

    fn render_lines(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *tokens(cx);
        let shown = Arc::new(self.shown());
        let lines = self.lines.clone();
        let roles = Arc::new(
            self.files
                .get(self.file)
                .map(|f| f.1.clone())
                .unwrap_or_default(),
        );
        let cursor = self.cursor;
        let keys = self.req.marks;
        // One more row after the last line says "End of file".
        let count = shown.len() + 1;
        let list = uniform_list("source-lines", count, move |range, _, _| {
            let Some(lines) = &lines else {
                return Vec::new();
            };
            range
                .map(|ix| {
                    let Some(&n) = shown.get(ix) else {
                        return code(&t)
                            .h(px(24.))
                            .pl(px(186.))
                            .flex()
                            .items_center()
                            .text_color(t.ink_muted)
                            .child(t!("source.end_of_file").to_string());
                    };
                    let full = lines.get(n as usize - 1).map_or("", String::as_str);
                    let role = roles.get(&n).copied();
                    let (text, marks) = if role == Some(SourceRole::Counted) {
                        around_marks(full, keys, LINE_CHARS)
                    } else {
                        (
                            crate::widgets::clip(full, LINE_CHARS).to_string(),
                            Vec::new(),
                        )
                    };
                    let text = text.as_str();
                    let label = match role {
                        Some(SourceRole::Counted) => t!("source.counted").to_string(),
                        Some(SourceRole::SameMessage) => t!("source.repeated").to_string(),
                        None => match line_kind(text) {
                            LineKind::Message => t!("source.kind_message").to_string(),
                            LineKind::ToolResult => t!("source.kind_result").to_string(),
                            _ => String::new(),
                        },
                    };
                    let body = if role == Some(SourceRole::Counted) {
                        div().child(json_text(text, &marks, &t))
                    } else {
                        div().text_color(t.ink_muted).child(text.to_string())
                    };
                    let row = code(&t)
                        .h(px(24.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .whitespace_nowrap()
                        .child(
                            div()
                                .w(px(44.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .text_color(t.ink_muted)
                                .child(n.to_string()),
                        )
                        .child(
                            div()
                                .w(px(110.))
                                .flex_none()
                                .text_color(t.ink_muted)
                                .child(label),
                        )
                        .child(body.flex_1().min_w_0().overflow_hidden());
                    match role {
                        Some(SourceRole::Counted) if cursor == Some(n) => {
                            row.bg(t.soft_hl).border_l_2().border_color(t.fill_hl)
                        }
                        Some(SourceRole::Counted) => row.bg(t.soft_hl),
                        _ => row,
                    }
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .size_full();
        SOURCE_PARTS
            .other(panel(&t))
            .h_full()
            .py(px(10.))
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(list))
    }
}

impl Render for SourceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let home = home();
        let path = self
            .files
            .get(self.file)
            .map(|(f, _)| format::short_path(f, home.as_deref()))
            .unwrap_or_default();
        let this = cx.entity();
        let only = self.only_counted;
        let toggle = div()
            .id("only-counted")
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .text(Text::Data)
            .child(checkbox(only, t))
            .child(t!("source.only_counted").to_uppercase())
            .on_click(cx.listener(|v, _, _, cx| {
                v.only_counted = !v.only_counted;
                v.cursor = None;
                v.jump(1);
                cx.notify();
            }));
        let (a, b) = (this.clone(), this.clone());
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text(Text::Title)
                            .truncate()
                            .child(self.req.what.clone()),
                    )
                    .child(
                        div()
                            .font_family(crate::theme::CODE_FONT)
                            .text(Text::Data)
                            .text_color(t.ink_muted)
                            .truncate()
                            .child(path),
                    ),
            )
            .child(toggle)
            .child(button(
                "copy-path",
                t!("source.copy_path"),
                ButtonKind::Outline,
                true,
                t,
                move |_, _, cx| a.update(cx, |v, cx| v.copy_path(cx)),
            ))
            .child(button(
                "next-match",
                t!("source.next_match"),
                ButtonKind::Outline,
                true,
                t,
                move |_, _, cx| b.update(cx, |v, cx| v.next_match(cx)),
            ))
            .child(button(
                "back",
                t!("source.back"),
                ButtonKind::Primary,
                true,
                t,
                |_, _, cx| nav::back(cx),
            ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space::GAP)
            .child(header)
            .child(
                SOURCE_PARTS.track(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(self.render_parts(cx))
                        .child(SOURCE_PARTS.gap())
                        .child(self.render_lines(cx)),
                    px(0.),
                ),
            )
    }
}
