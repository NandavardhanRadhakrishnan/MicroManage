//! Source view (screen 07): where every number lands. The number and its
//! files on the left, the transcript on the right with the counted lines
//! highlighted. Back or Esc returns to the screen it came from.
//!
//! Clicking a line, or Enter, opens it in the line detail pane on the right
//! (T-27). J and K move through the lines and the pane follows. Esc closes
//! the pane before it goes back.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use gpui::{
    AppContext, ClipboardItem, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollStrategy, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, Window, div, px, uniform_list,
};
use micromanage_core::findings::{Occurrence, Rule};
use micromanage_core::source::{LineKind, LineRef, SourceRole, by_file, line_kind, read_lines};
use rust_i18n::t;

use crate::detail_pane::{DetailEvent, DetailPane};
use crate::format;
use crate::nav::{self, SourceRequest};
use crate::pane::{SOURCE_DETAIL, SOURCE_PARTS};
use crate::store::home_dir;
use crate::theme::{Text, TextStyle, panel, space, tokens};
use crate::widgets::{ButtonKind, around_marks, button, checkbox, code, json_text};

/// Characters of a line drawn before it is cut. Lines can be megabytes long.
const LINE_CHARS: usize = 600;

pub struct SourceView {
    req: SourceRequest,
    occurrence: usize,
    files: Vec<(Arc<str>, BTreeMap<u32, SourceRole>)>,
    file: usize,
    /// Lines of the selected file. `None` when it could not be read.
    lines: Option<Arc<Vec<String>>>,
    only_counted: bool,
    /// The selected line: clicked, stepped to with J and K, or jumped to with
    /// "Next match".
    cursor: Option<u32>,
    scroll: UniformListScrollHandle,
    detail: Entity<DetailPane>,
    /// The detail pane is on screen, showing the selected line.
    detail_open: bool,
    _sub: Subscription,
}

fn explanation(event: &Occurrence) -> String {
    rule_text(event.rule, event.tokens)
}
pub fn rule_text(rule: Rule, tokens: u64) -> String {
    match rule {
        Rule::SiblingCall => t!("why.sibling_call"),
        Rule::SiblingFile => t!("why.sibling_file"),
        Rule::ParentLookup => t!("why.lookup"),
        Rule::AfterHandback => t!("why.handback"),
        Rule::AfterResult => t!("why.result"),
        Rule::SamePrompt => t!("why.prompt"),
        Rule::SameDescription => t!("why.description"),
        Rule::Permission => t!("why.permission"),
        Rule::Error { shared: true } => t!("why.shared"),
        Rule::Error { shared: false } => t!("why.error"),
        Rule::Cache { ttl_ms, gap_ms } => {
            t!("why.cache", ttl = ttl_ms, gap = gap_ms, size = tokens)
        }
    }
    .to_string()
}

fn cost(event: &Occurrence) -> String {
    match event.rule {
        Rule::Permission => t!("why.wait_cost", ms = event.ms),
        Rule::Error { .. } => t!("why.error_cost", ms = event.ms, tokens = event.tokens),
        Rule::Cache { .. } => t!("why.cache_cost", tokens = event.tokens),
        _ if event.end.is_none() => t!("why.missing"),
        _ => t!("why.duplicate_cost", ms = event.ms),
    }
    .to_string()
}

fn home() -> Option<String> {
    home_dir().and_then(|h| h.to_str().map(str::to_string))
}

impl SourceView {
    pub fn new(req: SourceRequest, cx: &mut Context<Self>) -> Self {
        let files = by_file(&req.sources);
        let detail = cx.new(|_| DetailPane::new());
        let sub = cx.subscribe(&detail, |v, _, e: &DetailEvent, cx| match e {
            DetailEvent::Close => {
                v.close_detail(cx);
            }
            DetailEvent::Opened(at) => {
                if v.files.get(v.file).is_some_and(|(f, _)| *f == at.file) {
                    v.cursor = Some(at.line);
                    v.scroll_to(at.line, ScrollStrategy::Center);
                    cx.notify();
                }
            }
        });
        let mut v = SourceView {
            occurrence: 0,
            req,
            files,
            file: 0,
            lines: None,
            only_counted: false,
            cursor: None,
            scroll: UniformListScrollHandle::new(),
            detail,
            detail_open: false,
            _sub: sub,
        };
        v.load(cx);
        v
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let file = self.files.get(self.file).map(|(f, _)| f.clone());
        self.lines = file
            .as_ref()
            .and_then(|f| read_lines(Path::new(&**f)).ok())
            .map(Arc::new);
        if let (Some(f), Some(lines)) = (file, self.lines.clone()) {
            self.detail.update(cx, |d, _| d.set_lines(f, lines));
        }
        self.cursor = None;
        self.jump(1);
        self.follow(cx);
    }

    fn select_file(&mut self, i: usize, cx: &mut Context<Self>) {
        if i != self.file && i < self.files.len() {
            self.file = i;
            self.load(cx);
            cx.notify();
        }
    }

    fn scroll_to(&self, line: u32, strategy: ScrollStrategy) {
        if let Some(ix) = self.shown().iter().position(|x| *x == line) {
            self.scroll.scroll_to_item(ix, strategy);
        }
    }

    /// Shows the selected line in the detail pane, when the pane is open.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let (Some(line), Some((file, _))) = (self.cursor, self.files.get(self.file)) else {
            return;
        };
        if !self.detail_open {
            return;
        }
        let at = LineRef {
            file: file.clone(),
            line,
        };
        if self.detail.read(cx).shown() != Some(&at) {
            self.detail.update(cx, |d, cx| d.open(&at, cx));
        }
    }

    /// Selects a line. `open` also opens the detail pane.
    fn select_line(&mut self, line: u32, open: bool, cx: &mut Context<Self>) {
        self.cursor = Some(line);
        self.detail_open |= open;
        self.scroll_to(line, ScrollStrategy::Nearest);
        self.follow(cx);
        cx.notify();
    }

    /// Enter: opens the selected line, or the first line shown.
    pub fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(line) = self.cursor.or_else(|| self.shown().first().copied()) {
            self.select_line(line, true, cx);
        }
    }

    /// J and K: the next or previous line shown.
    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let shown = self.shown();
        if shown.is_empty() {
            return;
        }
        let at = self.cursor.and_then(|c| shown.iter().position(|x| *x == c));
        let ix = match at {
            Some(i) => i.saturating_add_signed(by).min(shown.len() - 1),
            None => 0,
        };
        self.select_line(shown[ix], false, cx);
    }

    /// Esc closes the pane first. Returns whether it was open.
    pub fn close_detail(&mut self, cx: &mut Context<Self>) -> bool {
        let was = std::mem::take(&mut self.detail_open);
        cx.notify();
        was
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
            self.scroll_to(l, ScrollStrategy::Center);
        }
    }

    pub fn next_match(&mut self, cx: &mut Context<Self>) {
        self.jump(1);
        self.follow(cx);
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

    /// Both separators follow their drags. Each one keeps room for the pane
    /// beyond its neighbour, so the lines never go below their minimum.
    fn track(&self, panes: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        let gap = f32::from(space::GAP);
        let parts = if self.detail_open {
            SOURCE_PARTS.beside(SOURCE_DETAIL.stored(cx) + gap)
        } else {
            SOURCE_PARTS
        };
        let detail = SOURCE_DETAIL.beside(SOURCE_PARTS.stored(cx) + gap);
        detail.track(parts.track(panes, px(0.)), px(0.))
    }

    fn show_evidence(&mut self, at: &LineRef, cx: &mut Context<Self>) {
        if let Some(i) = self.files.iter().position(|(file, _)| *file == at.file) {
            self.select_file(i, cx);
            self.select_line(at.line, false, cx);
        }
    }

    fn evidence_link(
        &self,
        i: usize,
        label: String,
        at: &micromanage_core::transcript::At,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let t = tokens(cx);
        let line = at.line.clone();
        let time = chrono::DateTime::from_timestamp_millis(at.ts)
            .map(|dt| dt.format("%H:%M:%S%.3f UTC").to_string())
            .unwrap_or_else(|| at.ts.to_string());
        div()
            .id(("evidence", i))
            .cursor_pointer()
            .text(Text::Data)
            .text_color(t.label)
            .hover(|r| r.bg(t.soft_hl))
            .child(t!("why.line", label = label, time = time, line = line.line).to_string())
            .on_click(cx.listener(move |v, _, _, cx| v.show_evidence(&line, cx)))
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
                    .text(if self.req.occurrences.is_empty() {
                        Text::Hero
                    } else {
                        Text::Data
                    })
                    .text_color(t.readout)
                    .child(self.req.value.clone()),
            )
            .child(
                div()
                    .text(Text::Data)
                    .text_color(t.ink_muted)
                    .child(self.req.subject.clone()),
            );
        if let Some(event) = self.req.occurrences.get(self.occurrence) {
            let n = self.req.occurrences.len();
            col = col.child(
                div()
                    .text(Text::Caption)
                    .text_color(t.label)
                    .child(t!("why.title").to_string()),
            );
            if n > 1 {
                let this = cx.entity();
                col = col.child(crate::widgets::stepper(
                    "occurrence",
                    t!("why.index", current = self.occurrence + 1, total = n).to_string(),
                    t,
                    move |delta, _, cx| {
                        this.update(cx, |v, cx| {
                            v.occurrence =
                                (v.occurrence as isize + delta).rem_euclid(n as isize) as usize;
                            if let Some(p) = v.req.occurrences[v.occurrence].points.first() {
                                v.show_evidence(&p.at.line.clone(), cx);
                            }
                            cx.notify();
                        });
                    },
                ));
            }
            col = col
                .child(div().text(Text::Body).child(explanation(event)))
                .child(
                    div()
                        .text(Text::Caption)
                        .text_color(t.ink_muted)
                        .child(event.session.clone()),
                );
            for (i, link) in event.delegations.iter().enumerate() {
                let session = event.session.clone();
                let agent = link.agent;
                let pair = (link.call_id.clone(), link.other_id.clone());
                let mut label = t!("delegation.open").to_string();
                if event.delegations.len() > 1 {
                    label.push_str(&format!(" - {}", event.points[i].agent));
                }
                col = col.child(button(
                    ("inspect", i),
                    label,
                    ButtonKind::Outline,
                    true,
                    t,
                    move |_, _, cx| {
                        nav::go(
                            nav::Page::Lifetime {
                                session_id: session.clone(),
                                title: String::new(),
                                agent,
                                step: None,
                                flag: Some(pair.clone()),
                                item: None,
                            },
                            cx,
                        )
                    },
                ));
            }
            for (i, p) in event.points.iter().enumerate() {
                let label = if matches!(event.rule, Rule::Cache { .. }) {
                    t!("why.write", agent = &p.agent).to_string()
                } else {
                    t!("why.call", agent = &p.agent, tool = &p.tool).to_string()
                };
                col = col.child(self.evidence_link(i, label, &p.at, cx));
            }
            if let Some(end) = &event.end {
                col = col.child(self.evidence_link(
                    event.points.len(),
                    t!("why.returned").to_string(),
                    end,
                    cx,
                ));
            }
            col = col.child(div().text(Text::Body).child(cost(event)));
        }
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
            .child(
                div()
                    .id("source-parts-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .child(col.child(div().pt(px(12.)).child(header).children(rows))),
            )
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
        let view = cx.entity().downgrade();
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
                            .child(t!("source.end_of_file").to_string())
                            .into_any_element();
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
                    let view = view.clone();
                    let row = code(&t)
                        .id(("line", n as usize))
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
                        .child(body.flex_1().min_w_0().overflow_hidden())
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            view.update(cx, |v, cx| v.select_line(n, true, cx)).ok();
                        });
                    let counted = role == Some(SourceRole::Counted);
                    let row = if counted {
                        row.bg(t.soft_hl)
                    } else {
                        row.hover(|s| s.bg(t.ground))
                    };
                    let row = if cursor == Some(n) {
                        let row = row.border_l_2().border_color(t.fill_hl);
                        if counted { row } else { row.bg(t.ground) }
                    } else {
                        row
                    };
                    row.into_any_element()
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
        let detail = self.detail_open.then(|| {
            SOURCE_DETAIL
                .sized(panel(t), cx)
                .h_full()
                .child(self.detail.clone())
        });
        let panes = div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(self.render_parts(cx))
            .child(SOURCE_PARTS.gap())
            .child(self.render_lines(cx))
            .children(detail.is_some().then(|| SOURCE_DETAIL.gap()))
            .children(detail);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space::GAP)
            .child(header)
            .child(self.track(panes, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_rules_explain_their_classification_and_cost() {
        let mut messages = std::collections::BTreeSet::new();
        for rule in [
            Rule::SiblingCall,
            Rule::SiblingFile,
            Rule::ParentLookup,
            Rule::AfterHandback,
            Rule::AfterResult,
            Rule::SamePrompt,
            Rule::SameDescription,
            Rule::Permission,
            Rule::Error { shared: false },
            Rule::Error { shared: true },
            Rule::Cache {
                ttl_ms: 300000,
                gap_ms: 42,
            },
        ] {
            let event = Occurrence {
                session: "test".into(),
                delegations: vec![],
                rule,
                points: vec![],
                ms: 15,
                tokens: 100,
                end: None,
            };
            let reason = explanation(&event);
            assert!(!reason.contains("%{") && !reason.starts_with("why."));
            assert!(messages.insert(reason));
            let value = cost(&event);
            assert!(!value.contains("%{") && !value.starts_with("why."));
        }
    }
}
