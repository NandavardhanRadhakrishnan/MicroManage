//! The window: top bar with the six tabs, the current page, and the bottom
//! bar with the unparsed and unknown-version counts on every screen.

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window,
    actions, div, px,
};
use rust_i18n::t;

use crate::format;
use crate::nav::{Nav, NavEvent, Page, Tab};
use crate::runs::RunsView;
use crate::signoff::SignoffView;
use crate::source_view::SourceView;
use crate::store::{Failure, Phase, Store};
use crate::theme::{Text, TextStyle, space, tokens};
use crate::widgets::{ButtonKind, button, unknown_tag};

actions!(
    micromanage,
    [
        Tab1,
        Tab2,
        Tab3,
        Tab4,
        Tab5,
        Tab6,
        Back,
        MarkFinished,
        OpenAnyway,
        ToggleCheck,
        NextMatch,
        CopyPath
    ]
);

const CONTEXT: &str = "MicroManage";

/// Ctrl+1 to Ctrl+6; Cmd on macOS (interactions.md).
const TAB_KEYS: [&str; 6] = if cfg!(target_os = "macos") {
    ["cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6"]
} else {
    ["ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6"]
};

pub fn bind_keys(cx: &mut App) {
    let c = Some(CONTEXT);
    let k = TAB_KEYS;
    cx.bind_keys([
        KeyBinding::new(k[0], Tab1, c),
        KeyBinding::new(k[1], Tab2, c),
        KeyBinding::new(k[2], Tab3, c),
        KeyBinding::new(k[3], Tab4, c),
        KeyBinding::new(k[4], Tab5, c),
        KeyBinding::new(k[5], Tab6, c),
        KeyBinding::new("escape", Back, c),
        KeyBinding::new("f", MarkFinished, c),
        KeyBinding::new("o", OpenAnyway, c),
        KeyBinding::new("space", ToggleCheck, c),
        KeyBinding::new("n", NextMatch, c),
        KeyBinding::new("c", CopyPath, c),
    ]);
}

enum Shown {
    Run { title: String },
    Source(Entity<SourceView>),
}

pub struct Shell {
    store: Entity<Store>,
    tab: Tab,
    /// Pages opened over the tab. Back pops one; a tab change clears them.
    stack: Vec<Shown>,
    signoff: Entity<SignoffView>,
    runs: Entity<RunsView>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl Shell {
    pub fn new(
        store: Entity<Store>,
        nav: Entity<Nav>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let signoff = cx.new(|cx| SignoffView::new(store.clone(), window, cx));
        let runs = cx.new(|cx| RunsView::new(store.clone(), window, cx));
        let subs = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.observe(&signoff, |_, _, cx| cx.notify()),
            cx.subscribe_in(&nav, window, |this, _, e: &NavEvent, window, cx| {
                match e {
                    NavEvent::Go(page) => this.go(page.clone(), cx),
                    NavEvent::Back => this.back(cx),
                }
                window.focus(&this.focus, cx);
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                crate::theme::apply(Some(window), cx);
                cx.notify();
            }),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Shell {
            store,
            tab: Tab::Signoff,
            stack: Vec::new(),
            signoff,
            runs,
            focus,
            _subs: subs,
        }
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        match page {
            Page::Tab(tab) => {
                self.tab = tab;
                self.stack.clear();
            }
            Page::Run { title, .. } => self.stack.push(Shown::Run { title }),
            Page::Source(req) => {
                let v = cx.new(|_| SourceView::new(*req));
                self.stack.push(Shown::Source(v));
            }
        }
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.stack.pop();
        cx.notify();
    }

    fn tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.go(Page::Tab(tab), cx);
    }

    fn on_signoff(&self) -> bool {
        self.stack.is_empty() && self.tab == Tab::Signoff
    }

    fn source(&self) -> Option<Entity<SourceView>> {
        match self.stack.last() {
            Some(Shown::Source(v)) => Some(v.clone()),
            _ => None,
        }
    }

    fn render_top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let badge = self.signoff.read(cx).badge(cx);
        let tabs = Tab::ALL.iter().enumerate().map(|(i, &tab)| {
            let on = tab == self.tab;
            let mut label = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(t!(tab.key()).to_string());
            if tab == Tab::Signoff && badge > 0 {
                label = label.child(
                    div()
                        .px(px(5.))
                        .bg(t.trace)
                        .text_color(t.on_trace)
                        .text(Text::Caption)
                        .child(format::count(badge as u64)),
                );
            }
            div()
                .id(("tab", i))
                .h_full()
                .px(px(14.))
                .flex()
                .items_center()
                .border_b_2()
                .border_color(if on {
                    t.trace
                } else {
                    gpui::transparent_black().into()
                })
                .text_color(if on { t.ink } else { t.ink_muted })
                .cursor_pointer()
                .hover(|s| s.text_color(t.ink))
                .child(label)
                .on_click(cx.listener(move |v, _, _, cx| v.tab(tab, cx)))
        });
        div()
            .h(space::TOP_BAR)
            .flex_none()
            .flex()
            .items_center()
            .px(space::SIDE)
            .bg(t.board)
            .border_b_1()
            .border_color(t.frame)
            .text(Text::Body)
            .child(
                div()
                    .pr(px(26.))
                    .text_color(t.ink)
                    .child(t!("app.name").to_string()),
            )
            .child(div().h_full().flex().children(tabs))
    }

    fn render_bottom(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let c = self.store.read(cx).snapshot.counts;
        let to_runs = cx.listener(|v, _, _, cx| v.tab(Tab::Runs, cx));
        div()
            .h(space::BOTTOM_BAR)
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(space::SIDE)
            .bg(t.board)
            .border_t_1()
            .border_color(t.frame)
            .child(
                div()
                    .id("status-unparsed")
                    .cursor_pointer()
                    .child(unknown_tag(
                        t!("status.unparsed", count = format::count(c.unparsed as u64)).to_string(),
                        t,
                    ))
                    .on_click(to_runs),
            )
            .child(unknown_tag(
                t!(
                    "status.unknown_version",
                    count = format::count(c.unknown_version as u64)
                )
                .to_string(),
                t,
            ))
    }

    fn render_state(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = tokens(cx);
        let store = self.store.read(cx);
        let column = || div().max_w(px(560.)).flex().flex_col().gap(px(10.));
        let el = match &store.phase {
            Phase::Ready => return None,
            Phase::Indexing { done, total } => {
                let frac = if *total == 0 {
                    0.0
                } else {
                    *done as f32 / *total as f32
                };
                let store = self.store.clone();
                column()
                    .child(
                        div()
                            .text(Text::Title)
                            .child(t!("indexing.title").to_string()),
                    )
                    .child(
                        div()
                            .text(Text::Body)
                            .text_color(t.ink_muted)
                            .child(t!("indexing.body").to_string()),
                    )
                    .child(
                        div()
                            .pt(px(16.))
                            .flex()
                            .justify_between()
                            .text(Text::Data)
                            .child(t!("indexing.files").to_uppercase())
                            .child(
                                t!(
                                    "indexing.progress",
                                    done = format::count(*done as u64),
                                    total = format::count(*total as u64)
                                )
                                .to_string(),
                            ),
                    )
                    .child(
                        div()
                            .h(px(12.))
                            .w_full()
                            .border_1()
                            .border_color(t.frame)
                            .child(div().h_full().w(gpui::relative(frac)).bg(t.fill_hl)),
                    )
                    .child(div().pt(px(12.)).child(button(
                        "stop",
                        t!("indexing.stop"),
                        ButtonKind::Outline,
                        true,
                        t,
                        move |_, _, cx| store.read(cx).stop(),
                    )))
                    .into_any_element()
            }
            Phase::Empty => {
                let folder = store
                    .folder
                    .as_ref()
                    .map(|f| f.display().to_string())
                    .unwrap_or_default();
                let s = self.store.clone();
                column()
                    .child(div().text(Text::Title).child(t!("empty.title").to_string()))
                    .child(
                        div()
                            .text(Text::Body)
                            .text_color(t.ink_muted)
                            .child(t!("empty.body").to_string()),
                    )
                    .child(
                        div()
                            .pt(px(16.))
                            .text(Text::Caption)
                            .text_color(t.ink_muted)
                            .child(t!("empty.searched").to_string()),
                    )
                    .child(crate::widgets::code(t).child(folder))
                    .child(div().pt(px(12.)).child(button(
                        "again",
                        t!("empty.again"),
                        ButtonKind::Primary,
                        true,
                        t,
                        move |_, _, cx| s.update(cx, |s, cx| s.refresh(true, cx)),
                    )))
                    .into_any_element()
            }
            Phase::Failed(f) => {
                let text = match f {
                    Failure::NoCacheDir => t!("error.no_cache").to_string(),
                    Failure::Index(d) => t!("error.index", detail = d).to_string(),
                    Failure::SignOff(d) => t!("error.signoff", detail = d).to_string(),
                };
                column()
                    .child(div().text(Text::Body).child(text))
                    .into_any_element()
            }
        };
        Some(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(el)
                .into_any_element(),
        )
    }

    fn render_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if let Some(state) = self.render_state(cx) {
            return state;
        }
        let t = tokens(cx);
        match self.stack.last() {
            Some(Shown::Source(v)) => return v.clone().into_any_element(),
            Some(Shown::Run { title }) => {
                // The run breakdown itself is drawn by T-16.
                return div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().text(Text::Title).child(t!("run.title").to_string()))
                            .child(
                                div()
                                    .text(Text::Data)
                                    .text_color(t.ink_muted)
                                    .child(title.clone()),
                            ),
                    )
                    .child(button(
                        "run-back",
                        t!("source.back"),
                        ButtonKind::Primary,
                        true,
                        t,
                        |_, _, cx| crate::nav::back(cx),
                    ))
                    .into_any_element();
            }
            None => {}
        }
        match self.tab {
            Tab::Signoff => self.signoff.clone().into_any_element(),
            Tab::Runs => self.runs.clone().into_any_element(),
            // Drawn by T-17 to T-20 and the settings screen.
            other => div()
                .text(Text::Title)
                .child(t!(other.title_key()).to_string())
                .into_any_element(),
        }
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .id("shell")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(t.ground)
            .text_color(t.ink)
            .font_family(crate::theme::UI_FONT)
            .text(Text::Body)
            .on_action(cx.listener(|v, _: &Tab1, _, cx| v.tab(Tab::ALL[0], cx)))
            .on_action(cx.listener(|v, _: &Tab2, _, cx| v.tab(Tab::ALL[1], cx)))
            .on_action(cx.listener(|v, _: &Tab3, _, cx| v.tab(Tab::ALL[2], cx)))
            .on_action(cx.listener(|v, _: &Tab4, _, cx| v.tab(Tab::ALL[3], cx)))
            .on_action(cx.listener(|v, _: &Tab5, _, cx| v.tab(Tab::ALL[4], cx)))
            .on_action(cx.listener(|v, _: &Tab6, _, cx| v.tab(Tab::ALL[5], cx)))
            .on_action(cx.listener(|v, _: &Back, _, cx| v.back(cx)))
            .on_action(cx.listener(|v, _: &MarkFinished, _, cx| {
                if v.on_signoff() {
                    v.signoff.update(cx, |s, cx| s.mark_finished(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &OpenAnyway, _, cx| {
                if v.on_signoff() {
                    v.signoff.update(cx, |s, cx| s.open_selected(cx));
                } else if v.stack.is_empty() && v.tab == Tab::Runs {
                    v.runs.update(cx, |s, cx| s.open_selected(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &ToggleCheck, _, cx| {
                if v.on_signoff() {
                    v.signoff.update(cx, |s, cx| s.toggle_selected(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &NextMatch, _, cx| {
                if let Some(s) = v.source() {
                    s.update(cx, |s, cx| s.next_match(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &CopyPath, _, cx| {
                if let Some(s) = v.source() {
                    s.update(cx, |s, cx| s.copy_path(cx));
                }
            }))
            .child(self.render_top(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(space::SIDE)
                    .py(space::GAP)
                    .child(self.render_page(cx)),
            )
            .child(self.render_bottom(cx))
    }
}
