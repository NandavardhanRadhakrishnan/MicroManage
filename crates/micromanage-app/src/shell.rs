//! The window: top bar with the six tabs, the current page, and the bottom
//! bar with the unparsed and unknown-version counts on every screen.

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window,
    actions, div, px,
};
use rust_i18n::t;

use crate::agents::AgentsView;
use crate::find::{Closed, FindView};
use crate::format;
use crate::lifetime_view::LifetimeView;
use crate::nav::{Nav, NavEvent, Page, Tab};
use crate::run_view::RunView;
use crate::runs::RunsView;
use crate::settings_view::SettingsView;
use crate::source_view::SourceView;
use crate::store::{Failure, Phase, Store};
use crate::theme::panel;
use crate::theme::{Text, TextStyle, space, tokens};
use crate::widgets::{ButtonKind, button, heading, unknown_tag};

actions!(
    micromanage,
    [
        EditQuery,
        ToggleEvent,
        Tab1,
        Tab2,
        Tab3,
        Tab4,
        Tab5,
        Tab6,
        Back,
        FitSelection,
        OpenRun,
        ToggleMode,
        OpenBrief,
        NextMatch,
        CopyPath,
        Find,
        Help,
        OpenRow,
        NextRow,
        PrevRow,
        FindUp,
        FindDown,
        FitRun,
        PrevFlag,
        NextFlag,
        ZoomIn,
        ZoomOut,
        Collapse,
        Expand,
        PopPage
    ]
);

const CONTEXT: &str = "MicroManage";

/// Single-letter keys do nothing while a text field has focus.
const NOT_TYPING: &str = "MicroManage && !Input";

const FIND_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-k"
} else {
    "ctrl-k"
};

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
        KeyBinding::new("/", EditQuery, Some(NOT_TYPING)),
        KeyBinding::new("space", ToggleEvent, Some(NOT_TYPING)),
        KeyBinding::new(k[0], Tab1, c),
        KeyBinding::new(k[1], Tab2, c),
        KeyBinding::new(k[2], Tab3, c),
        KeyBinding::new(k[3], Tab4, c),
        KeyBinding::new(k[4], Tab5, c),
        KeyBinding::new(k[5], Tab6, c),
        KeyBinding::new("escape", Back, c),
        KeyBinding::new("backspace", PopPage, Some(NOT_TYPING)),
        KeyBinding::new(FIND_KEY, Find, c),
        KeyBinding::new("f", FitSelection, Some(NOT_TYPING)),
        KeyBinding::new("o", OpenRun, Some(NOT_TYPING)),
        KeyBinding::new("s", ToggleMode, Some(NOT_TYPING)),
        KeyBinding::new("b", OpenBrief, Some(NOT_TYPING)),
        KeyBinding::new("n", NextMatch, Some(NOT_TYPING)),
        KeyBinding::new("c", CopyPath, Some(NOT_TYPING)),
        KeyBinding::new("?", Help, Some(NOT_TYPING)),
        KeyBinding::new("shift-/", Help, Some(NOT_TYPING)),
        KeyBinding::new("enter", OpenRow, Some(NOT_TYPING)),
        KeyBinding::new(
            "enter",
            crate::widgets::OpenNumber,
            Some(crate::widgets::NUMBER_CONTEXT),
        ),
        KeyBinding::new("j", NextRow, Some(NOT_TYPING)),
        KeyBinding::new("k", PrevRow, Some(NOT_TYPING)),
        KeyBinding::new("0", FitRun, Some(NOT_TYPING)),
        KeyBinding::new("[", PrevFlag, Some(NOT_TYPING)),
        KeyBinding::new("]", NextFlag, Some(NOT_TYPING)),
        KeyBinding::new("+", ZoomIn, Some(NOT_TYPING)),
        KeyBinding::new("=", ZoomIn, Some(NOT_TYPING)),
        KeyBinding::new("shift-=", ZoomIn, Some(NOT_TYPING)),
        KeyBinding::new("-", ZoomOut, Some(NOT_TYPING)),
        KeyBinding::new("left", Collapse, Some(NOT_TYPING)),
        KeyBinding::new("right", Expand, Some(NOT_TYPING)),
        KeyBinding::new("up", FindUp, Some("MicroManageFind")),
        KeyBinding::new("down", FindDown, Some("MicroManageFind")),
    ]);
}

enum Shown {
    Lifetime(Entity<LifetimeView>),
    Inspector(Entity<crate::inspector::Inspector>),
    Run(Entity<RunView>),
    Source(Entity<SourceView>),
}

/// The newest stacked run of this session. `runs[i]` is the session id of
/// stack entry `i` when it is a run.
fn open_run_at(runs: &[Option<&str>], session_id: &str) -> Option<usize> {
    runs.iter().rposition(|r| *r == Some(session_id))
}

pub struct Shell {
    store: Entity<Store>,
    tab: Tab,
    /// Pages opened over the tab. Back pops one; a tab change clears them.
    stack: Vec<Shown>,
    findings: Entity<crate::findings::Board>,
    runs: Entity<RunsView>,
    agents: Entity<AgentsView>,
    search: Entity<crate::discover::Discover>,
    compare: Entity<crate::compare::Compare>,
    settings: Entity<SettingsView>,
    focus: FocusHandle,
    /// The Ctrl+K popup, while open.
    find: Option<Entity<FindView>>,
    /// The shortcuts panel behind "?".
    help: bool,
    _subs: Vec<Subscription>,
}

impl Shell {
    pub fn new(
        store: Entity<Store>,
        nav: Entity<Nav>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let findings = cx.new(|cx| crate::findings::Board::new(store.clone(), window, cx));
        let runs = cx.new(|cx| RunsView::new(store.clone(), window, cx));
        let agents = cx.new(|cx| AgentsView::new(store.clone(), window, cx));
        let search = cx.new(|cx| crate::discover::Discover::new(store.clone(), window, cx));
        let compare = cx.new(|cx| crate::compare::Compare::new(store.clone(), window, cx));
        let settings = cx.new(|cx| SettingsView::new(store.clone(), cx));
        let subs = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe_in(&nav, window, |this, _, e: &NavEvent, window, cx| {
                match e {
                    NavEvent::Go(page) => this.go(page.clone(), cx),
                    NavEvent::Compare(id, i) => {
                        this.compare
                            .update(cx, |v, cx| v.focus_run(id, *i, window, cx));
                        this.go(Page::Tab(Tab::Compare), cx);
                    }
                    NavEvent::Timeline {
                        session_id,
                        title,
                        agent,
                    } => this.show_in_timeline(session_id, title, *agent, cx),
                    NavEvent::Back => this.back(window, cx),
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
            tab: Tab::Runs,
            findings,
            stack: Vec::new(),
            runs,
            agents,
            search,
            compare,
            settings,
            find: None,
            help: false,
            focus,
            _subs: subs,
        }
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        match page {
            Page::Tab(tab) => {
                if tab == Tab::Search {
                    self.search.update(cx, |s, cx| s.activate(cx));
                }
                self.tab = tab;
                self.stack.clear();
            }
            Page::Run {
                session_id,
                title,
                agent,
            } => {
                let store = self.store.clone();
                let v = cx.new(|cx| RunView::new(store, session_id, title, agent, cx));
                self.stack.push(Shown::Run(v));
            }
            Page::Inspector(id, agent, pair) => {
                let index = self.store.read(cx).index();
                let v = cx.new(|cx| crate::inspector::Inspector::new(index, id, agent, pair, cx));
                self.stack.push(Shown::Inspector(v));
            }
            Page::Lifetime {
                session_id,
                title,
                agent,
                step,
            } => {
                let index = self.store.read(cx).index();
                let v = cx.new(|cx| LifetimeView::new(index, session_id, title, agent, step, cx));
                self.stack.push(Shown::Lifetime(v));
            }
            Page::Source(req) => {
                let v = cx.new(|cx| SourceView::new(*req, cx));
                self.stack.push(Shown::Source(v));
            }
        }
        cx.notify();
    }

    /// Cuts the stack back to the session's open run, or opens the run.
    fn show_in_timeline(&mut self, id: &str, title: &str, agent: usize, cx: &mut Context<Self>) {
        let open = {
            let runs: Vec<Option<&str>> = self
                .stack
                .iter()
                .map(|s| match s {
                    Shown::Run(r) => Some(r.read(cx).session_id()),
                    _ => None,
                })
                .collect();
            open_run_at(&runs, id)
        };
        match open {
            Some(i) => {
                self.stack.truncate(i + 1);
                if let Some(r) = self.run() {
                    r.update(cx, |r, cx| r.select_agent(agent, cx));
                }
                cx.notify();
            }
            None => self.go(
                Page::Run {
                    session_id: id.to_string(),
                    title: title.to_string(),
                    agent: Some(agent),
                },
                cx,
            ),
        }
    }

    /// Esc: closes the find popup or the shortcuts first, then goes back.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() || std::mem::take(&mut self.help) {
            window.focus(&self.focus, cx);
        } else if let Some(Shown::Inspector(v)) = self.stack.last()
            && v.update(cx, |v, cx| v.close(cx))
        {
            // Keep the inspection open while dismissing evidence.
        } else if let Some(l) = self.lifetime()
            && l.update(cx, |l, cx| l.close(cx))
        {
            // Esc closes the pane, then clears the item, before it goes back.
        } else if let Some(r) = self.run()
            && r.update(cx, |r, cx| r.clear_selection(cx))
        {
            // Esc closes the detail pane, then clears the timeline's
            // selection, before it goes back.
        } else if let Some(s) = self.source()
            && s.update(cx, |s, cx| s.close_detail(cx))
        {
            // Esc closes the line detail pane before it goes back.
        } else if self.stack.is_empty() && self.tab == Tab::Search {
            window.focus(&self.focus, cx);
            self.search.update(cx, |s, cx| s.close(cx));
        } else if self.stack.is_empty()
            && self.tab == Tab::Agents
            && self.agents.update(cx, |a, cx| a.clear_selection(cx))
        {
            // Esc clears the agents' selection, then the listed runs.
        } else {
            self.stack.pop();
        }
        cx.notify();
    }

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let v = cx.new(|cx| FindView::new(store, window, cx));
        v.update(cx, |v, cx| v.focus(window, cx));
        let sub = cx.subscribe_in(&v, window, |this, _, _: &Closed, window, cx| {
            this.find = None;
            window.focus(&this.focus, cx);
            cx.notify();
        });
        self._subs.push(sub);
        self.find = Some(v);
        self.help = false;
        cx.notify();
    }

    /// Route J/K to the topmost view.
    fn step_row(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(s) = self.source() {
            s.update(cx, |s, cx| s.step(by, cx));
            return;
        }
        if let Some(run) = self.run() {
            run.update(cx, |v, cx| v.step_call(by, cx));
            return;
        }
        if let Some(l) = self.lifetime() {
            l.update(cx, |l, cx| l.step_by(by, cx));
            return;
        }
        if !self.stack.is_empty() {
            return;
        }
        match self.tab {
            Tab::Search => self.search.update(cx, |s, cx| s.step(by, cx)),
            Tab::Runs => self.runs.update(cx, |v, cx| v.step_row(by, cx)),
            Tab::Agents => self.agents.update(cx, |v, cx| v.step_row(by, cx)),
            _ => {}
        }
    }

    fn render_help(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let line = |keys: String, what: String| {
            div()
                .h(px(27.))
                .flex()
                .items_center()
                .gap(px(12.))
                .border_b_1()
                .border_color(t.rule)
                .child(
                    div()
                        .w(px(120.))
                        .flex_none()
                        .flex()
                        .child(crate::widgets::kbd(keys, t)),
                )
                .child(div().text(Text::Data).child(what))
        };
        let k = |key: &str| t!(key).to_string();
        let mut rows = vec![
            heading(t!("shortcuts.everywhere"), t).into_any_element(),
            line(k("shortcuts.tabs_keys"), k("shortcuts.tabs")).into_any_element(),
            line(k("keys.find"), k("shortcuts.find")).into_any_element(),
            line(k("keys.enter"), k("shortcuts.open")).into_any_element(),
            line(k("keys.esc"), k("shortcuts.back")).into_any_element(),
            line(k("keys.help"), k("shortcuts.show")).into_any_element(),
        ];
        let here = match (self.stack.last(), self.tab) {
            (Some(Shown::Inspector(_)), _) => vec![(k("delegation.keys"), k("delegation.step"))],
            (Some(Shown::Lifetime(_)), _) => vec![
                (k("keys.rows"), k("shortcuts.steps")),
                (k("keys.open"), k("shortcuts.open_item")),
                (k("keys.mode"), k("shortcuts.mode")),
                (k("keys.brief"), k("shortcuts.brief")),
                (k("keys.esc"), k("shortcuts.back")),
                (k("keys.page_back"), k("shortcuts.page_back")),
            ],
            (Some(Shown::Source(_)), _) => vec![
                (k("keys.rows"), k("shortcuts.lines")),
                (k("keys.enter"), k("shortcuts.line_detail")),
                (k("keys.next_match"), k("shortcuts.next_match")),
                (k("keys.copy"), k("shortcuts.copy")),
            ],
            (Some(Shown::Run(_)), _) => vec![
                (k("keys.rows"), k("shortcuts.calls")),
                (k("keys.enter"), k("shortcuts.call_detail")),
                (k("keys.fit"), k("shortcuts.fit")),
                (k("keys.zoom"), k("shortcuts.zoom")),
                (k("keys.expand"), k("shortcuts.expand")),
            ],
            (None, Tab::Search) => vec![
                (k("keys.rows"), k("shortcuts.rows")),
                (k("search.slash"), k("search.edit")),
                (k("search.toggle"), k("shortcuts.line_detail")),
                (k("keys.open"), k("shortcuts.open_run")),
            ],
            (None, Tab::Runs) => vec![
                (k("keys.rows"), k("shortcuts.rows")),
                (k("keys.open"), k("shortcuts.open_run")),
            ],
            (None, Tab::Agents) => vec![
                (k("keys.rows"), k("shortcuts.rows")),
                (k("keys.enter"), k("shortcuts.open_run")),
                (k("keys.drag"), k("shortcuts.drag_select")),
                (k("keys.shift_drag"), k("shortcuts.drag_add")),
                (k("keys.esc"), k("shortcuts.clear_selection")),
            ],
            _ => Vec::new(),
        };
        if !here.is_empty() {
            let title = match (self.stack.last(), self.tab) {
                (Some(Shown::Inspector(_)), _) => t!("delegation.title"),
                (Some(Shown::Lifetime(_)), _) => t!("life.title"),
                (Some(Shown::Source(_)), _) => t!("source.title"),
                (Some(Shown::Run(_)), _) => t!("run.title"),
                (_, tab) => t!(tab.title_key()),
            };
            rows.push(
                div()
                    .pt(px(10.))
                    .child(heading(title, t))
                    .into_any_element(),
            );
            rows.extend(here.into_iter().map(|(a, b)| line(a, b).into_any_element()));
        }
        panel(t)
            .w(px(380.))
            .p(space::PANEL_PAD)
            .flex()
            .flex_col()
            .children(rows)
    }

    fn tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.go(Page::Tab(tab), cx);
    }

    /// The run breakdown, when it is the page on screen.
    fn run(&self) -> Option<Entity<RunView>> {
        match self.stack.last() {
            Some(Shown::Run(v)) => Some(v.clone()),
            _ => None,
        }
    }

    fn lifetime(&self) -> Option<Entity<LifetimeView>> {
        match self.stack.last() {
            Some(Shown::Lifetime(v)) => Some(v.clone()),
            _ => None,
        }
    }

    fn source(&self) -> Option<Entity<SourceView>> {
        match self.stack.last() {
            Some(Shown::Source(v)) => Some(v.clone()),
            _ => None,
        }
    }

    fn render_top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let tabs = Tab::ALL.iter().enumerate().map(|(i, &tab)| {
            let on = tab == self.tab;
            let label = t!(tab.key()).to_string();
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
            .child(div().flex_1())
            .child(
                div()
                    .id("find")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .text(Text::Data)
                    .text_color(t.ink_muted)
                    .hover(|s| s.text_color(t.ink))
                    .child(t!("nav.find").to_string())
                    .child(crate::widgets::kbd(t!("keys.find").to_string(), t))
                    .on_click(cx.listener(|v, _, w, cx| v.open_find(w, cx))),
            )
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
            .child(div().flex_1())
            .child(
                div()
                    .id("status-shortcuts")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .text(Text::Caption)
                    .text_color(t.ink_muted)
                    .child(t!("status.shortcuts").to_string())
                    .child(crate::widgets::kbd(t!("keys.help").to_string(), t))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.help = !v.help;
                        cx.notify();
                    })),
            )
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
                let pick = self.store.clone();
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
                    .child(
                        div()
                            .pt(px(12.))
                            .flex()
                            .gap(px(12.))
                            .child(button(
                                "choose",
                                t!("empty.choose"),
                                ButtonKind::Primary,
                                true,
                                t,
                                move |_, _, cx| Store::choose_folder(pick.clone(), cx),
                            ))
                            .child(button(
                                "again",
                                t!("empty.again"),
                                ButtonKind::Outline,
                                true,
                                t,
                                move |_, _, cx| s.update(cx, |s, cx| s.refresh(true, cx)),
                            )),
                    )
                    .into_any_element()
            }
            Phase::Failed(f) => {
                let text = match f {
                    Failure::NoCacheDir => t!("error.no_cache").to_string(),
                    Failure::Index(d) => t!("error.index", detail = d).to_string(),
                    Failure::Groups(d) => t!("error.groups", detail = d).to_string(),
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
        match self.stack.last() {
            Some(Shown::Inspector(v)) => return v.clone().into_any_element(),
            Some(Shown::Lifetime(v)) => return v.clone().into_any_element(),
            Some(Shown::Source(v)) => return v.clone().into_any_element(),
            Some(Shown::Run(v)) => return v.clone().into_any_element(),
            None => {}
        }
        match self.tab {
            Tab::Findings => self.findings.clone().into_any_element(),
            Tab::Runs => self.runs.clone().into_any_element(),
            Tab::Agents => self.agents.clone().into_any_element(),
            Tab::Compare => self.compare.clone().into_any_element(),
            Tab::Settings => self.settings.clone().into_any_element(),
            Tab::Search => self.search.clone().into_any_element(),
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
            .relative()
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
            .on_action(cx.listener(|v, _: &Back, w, cx| v.back(w, cx)))
            .on_action(cx.listener(|v, _: &PopPage, _, cx| {
                v.stack.pop();
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &Find, w, cx| v.open_find(w, cx)))
            .on_action(cx.listener(|v, _: &Help, _, cx| {
                v.help = !v.help;
                cx.notify();
            }))
            .on_action(cx.listener(|v, _: &NextRow, _, cx| v.step_row(1, cx)))
            .on_action(cx.listener(|v, _: &PrevRow, _, cx| v.step_row(-1, cx)))
            .on_action(cx.listener(|v, _: &FindUp, _, cx| {
                if let Some(f) = v.find.clone() {
                    f.update(cx, |f, cx| f.step(-1, cx));
                }
            }))
            .on_action(cx.listener(|v, _: &FindDown, _, cx| {
                if let Some(f) = v.find.clone() {
                    f.update(cx, |f, cx| f.step(1, cx));
                }
            }))
            .on_action(cx.listener(|v, _: &EditQuery, w, cx| {
                if v.stack.is_empty() && v.tab == Tab::Search {
                    v.search.update(cx, |s, cx| s.focus(w, cx));
                }
            }))
            .on_action(cx.listener(|v, _: &ToggleEvent, _, cx| {
                if v.stack.is_empty() && v.tab == Tab::Search {
                    v.search.update(cx, |s, cx| s.toggle(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &OpenRow, _, cx| {
                if let Some(s) = v.source() {
                    s.update(cx, |s, cx| s.open_selected(cx));
                    return;
                }
                if let Some(r) = v.run() {
                    r.update(cx, |r, cx| r.open_detail(cx));
                    return;
                }
                if !v.stack.is_empty() {
                    return;
                }
                match v.tab {
                    Tab::Search => v.search.update(cx, |s, cx| s.toggle(cx)),
                    Tab::Runs => v.runs.update(cx, |s, cx| s.open_selected(cx)),
                    Tab::Agents => v.agents.update(cx, |s, cx| s.open_selected(cx)),
                    _ => {}
                }
            }))
            .on_action(cx.listener(|v, _: &FitSelection, _, cx| {
                // F fits the timeline's selection on a run breakdown.
                if let Some(r) = v.run() {
                    r.update(cx, |r, cx| r.fit_selection(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &OpenRun, _, cx| {
                if v.stack.is_empty() && v.tab == Tab::Search {
                    v.search.update(cx, |s, cx| s.open_run(cx));
                }
                if v.stack.is_empty() && v.tab == Tab::Runs {
                    v.runs.update(cx, |s, cx| s.open_selected(cx));
                }
                if let Some(l) = v.lifetime() {
                    l.update(cx, |l, cx| l.open_item(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &ToggleMode, _, cx| {
                if let Some(l) = v.lifetime() {
                    l.update(cx, |l, cx| l.toggle_mode(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &OpenBrief, _, cx| {
                if let Some(l) = v.lifetime() {
                    l.update(cx, |l, cx| l.open_brief(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &FitRun, _, cx| {
                if let Some(r) = v.run() {
                    r.update(cx, |r, cx| r.fit_run(cx));
                }
            }))
            .on_action(cx.listener(|v, _: &PrevFlag, _, cx| {
                if let Some(Shown::Inspector(i)) = v.stack.last() {
                    i.update(cx, |i, cx| i.step(-1, cx));
                }
            }))
            .on_action(cx.listener(|v, _: &NextFlag, _, cx| {
                if let Some(Shown::Inspector(i)) = v.stack.last() {
                    i.update(cx, |i, cx| i.step(1, cx));
                }
            }))
            .on_action(cx.listener(|v, _: &ZoomIn, _, cx| {
                if let Some(r) = v.run() {
                    r.update(cx, |r, cx| r.zoom_by(1.0 / crate::timeline::ZOOM_STEP, cx));
                }
            }))
            .on_action(cx.listener(|v, _: &ZoomOut, _, cx| {
                if let Some(r) = v.run() {
                    r.update(cx, |r, cx| r.zoom_by(crate::timeline::ZOOM_STEP, cx));
                }
            }))
            .on_action(cx.listener(|v, _: &Collapse, _, cx| {
                if let Some(r) = v.run() {
                    r.update(cx, |r, cx| r.set_open(false, cx));
                }
            }))
            .on_action(cx.listener(|v, _: &Expand, _, cx| {
                if let Some(r) = v.run() {
                    r.update(cx, |r, cx| r.set_open(true, cx));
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
            .when_some(self.find.clone(), |el, f| {
                el.child(
                    div()
                        .absolute()
                        .top(px(64.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(f),
                )
            })
            .when(self.help, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(38.))
                        .right(space::SIDE)
                        .child(self.render_help(cx)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_newest_open_run_of_the_session() {
        let runs = [Some("a"), None, Some("a"), None];
        assert_eq!(open_run_at(&runs, "a"), Some(2));
        assert_eq!(open_run_at(&runs, "b"), None);
    }
}
