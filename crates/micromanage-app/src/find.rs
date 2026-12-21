//! Ctrl+K: find a run or a session waiting for sign-off by its first prompt,
//! project or session id. Matching is plain, case-insensitive text search.

use gpui::{
    AppContext, Context, Entity, EventEmitter, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use rust_i18n::t;

use crate::format;
use crate::nav::{self, Page};
use crate::store::Store;
use crate::theme::{Text, TextStyle, panel, space, tokens};
use crate::widgets::unknown_tag;

/// Rows shown at most.
const SHOWN: usize = 12;

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub session_id: String,
    pub prompt: String,
    pub project: String,
    pub awaiting: bool,
}

/// Every session the screens list, runs first, then those awaiting sign-off.
fn candidates(store: &Store) -> Vec<Hit> {
    let snap = &store.snapshot;
    let prompt = |p: &Option<micromanage_core::source::Traced<String>>, id: &str| {
        p.as_ref()
            .map(|p| format::one_line(&p.value).to_string())
            .unwrap_or_else(|| id.to_string())
    };
    let runs = snap.runs.iter().map(|r| Hit {
        session_id: r.session.session_id.clone(),
        prompt: prompt(&r.session.first_prompt, &r.session.session_id),
        project: r.session.project_name.clone(),
        awaiting: false,
    });
    let waiting = snap.signoff.iter().map(|s| Hit {
        session_id: s.session_id.clone(),
        prompt: prompt(&s.first_prompt, &s.session_id),
        project: s.project_name.clone(),
        awaiting: true,
    });
    runs.chain(waiting).collect()
}

/// Hits whose prompt, project or session id holds every word of the query.
pub fn matches(all: &[Hit], query: &str) -> Vec<Hit> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    all.iter()
        .filter(|h| {
            let hay = format!("{} {} {}", h.prompt, h.project, h.session_id).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .cloned()
        .collect()
}

pub struct Closed;

pub struct FindView {
    store: Entity<Store>,
    input: Entity<InputState>,
    hits: Vec<Hit>,
    /// The highlighted hit, opened by Enter.
    current: usize,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Closed> for FindView {}

impl FindView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t!("find.placeholder").to_string()));
        let subs =
            vec![
                cx.subscribe_in(&input, window, |this, _, e: &InputEvent, _, cx| match e {
                    InputEvent::Change => this.search(cx),
                    InputEvent::PressEnter { .. } => this.open(this.current, cx),
                    _ => {}
                }),
            ];
        let mut v = FindView {
            store,
            input,
            hits: Vec::new(),
            current: 0,
            _subs: subs,
        };
        v.search(cx);
        v
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_string();
        let all = candidates(self.store.read(cx));
        self.hits = matches(&all, &query);
        self.current = 0;
        cx.notify();
    }

    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let n = self.hits.len().min(SHOWN) as isize;
        if n > 0 {
            self.current = (self.current as isize + by).rem_euclid(n) as usize;
            cx.notify();
        }
    }

    fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(h) = self.hits.get(i).cloned() else {
            return;
        };
        cx.emit(Closed);
        nav::go(
            Page::Run {
                session_id: h.session_id,
                title: h.prompt,
                agent: None,
            },
            cx,
        );
    }
}

impl Render for FindView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let rows = self.hits.iter().take(SHOWN).enumerate().map(|(i, h)| {
            let row = div()
                .id(("find-hit", i))
                .h(px(31.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(12.))
                .border_b_1()
                .border_color(t.rule)
                .cursor_pointer()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text(Text::Body)
                        .child(h.prompt.clone()),
                )
                .child(
                    div()
                        .text(Text::Data)
                        .text_color(t.ink_muted)
                        .child(h.project.clone()),
                )
                .children(
                    h.awaiting
                        .then(|| unknown_tag(t!("find.awaiting").to_string(), t)),
                )
                .on_click(cx.listener(move |v, _, _, cx| v.open(i, cx)));
            if i == self.current {
                row.bg(t.soft_hl).border_l_3().border_color(t.fill_hl)
            } else {
                row.hover(|s| s.bg(t.ground))
            }
        });
        let mut list = div().flex().flex_col().children(rows);
        if self.hits.is_empty() {
            list = list.child(
                div()
                    .p(px(10.))
                    .text(Text::Data)
                    .text_color(t.ink_muted)
                    .child(t!("find.none").to_string()),
            );
        }
        panel(t)
            .w(px(640.))
            .p(space::PANEL_PAD)
            .flex()
            .flex_col()
            .gap(px(10.))
            .key_context("MicroManageFind")
            // The text box keeps Esc to itself, so catch it before it does.
            .capture_key_down(cx.listener(|_, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    cx.emit(Closed);
                    cx.stop_propagation();
                }
            }))
            .child(Input::new(&self.input))
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: &str, prompt: &str, project: &str) -> Hit {
        Hit {
            session_id: id.into(),
            prompt: prompt.into(),
            project: project.into(),
            awaiting: false,
        }
    }

    #[test]
    fn every_word_must_match_any_field() {
        let all = vec![
            hit("s-1", "Review the parser", "alpha"),
            hit("s-2", "Write docs", "beta"),
        ];
        let ids = |q: &str| -> Vec<String> {
            matches(&all, q).into_iter().map(|h| h.session_id).collect()
        };
        assert_eq!(ids(""), vec!["s-1", "s-2"]);
        assert_eq!(ids("PARSER"), vec!["s-1"]);
        assert_eq!(ids("parser alpha"), vec!["s-1"]);
        assert_eq!(ids("parser beta"), Vec::<String>::new());
        assert_eq!(ids("s-2"), vec!["s-2"]);
    }
}
