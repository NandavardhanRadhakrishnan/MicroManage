//! Navigation. Any view can open a page; the shell listens and shows it.

use gpui::{App, AppContext, Entity, EventEmitter, Global};
use micromanage_core::source::Source;

/// The six tabs, in order. Ctrl+1 to Ctrl+6 open them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Findings,
    Runs,
    Agents,
    Compare,
    Search,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Findings,
        Tab::Runs,
        Tab::Agents,
        Tab::Compare,
        Tab::Search,
        Tab::Settings,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Tab::Findings => "nav.findings",
            Tab::Runs => "nav.runs",
            Tab::Agents => "nav.agents",
            Tab::Compare => "nav.compare",
            Tab::Search => "nav.search",
            Tab::Settings => "nav.settings",
        }
    }

    /// The title of the tab's screen.
    pub fn title_key(self) -> &'static str {
        match self {
            Tab::Findings => "nav.findings",
            Tab::Runs => "runs.title",
            Tab::Agents => "agents.title",
            Tab::Compare => "compare.title",
            Tab::Search => "search.title",
            Tab::Settings => "settings.title",
        }
    }
}

/// What the source view opens: a number and the lines behind it.
#[derive(Debug, Clone)]
pub struct SourceRequest {
    pub occurrences: std::sync::Arc<[std::sync::Arc<micromanage_core::findings::Occurrence>]>,
    /// What the number is, such as "Wall time".
    pub what: String,
    /// Whose number it is, such as a run's first prompt or an agent's name.
    pub subject: String,
    /// The number as it was shown.
    pub value: String,
    /// Shared, so a frame that builds a request clones a pointer.
    pub sources: std::sync::Arc<[Source]>,
    /// JSON keys whose values are marked inside each counted line.
    pub marks: &'static [&'static str],
}

/// Times come from each line's `timestamp`.
pub const MARK_TIME: &[&str] = &["timestamp"];
/// Tokens come from the usage fields of each counted line.
pub const MARK_TOKENS: &[&str] = &[
    "input_tokens",
    "cache_creation_input_tokens",
    "cache_read_input_tokens",
    "output_tokens",
];

#[derive(Debug, Clone)]
pub enum Page {
    Tab(Tab),
    /// A run breakdown, by session id. `agent`, an index into the session's
    /// agents, starts selected.
    Run {
        session_id: String,
        title: String,
        agent: Option<usize>,
    },
    /// One agent's context, step by step. `step` starts selected; `None`
    /// returns to where the agent was last left. `flag` names a flag's two
    /// calls, the flagged one first, and opens at its step. `item` names a
    /// call whose result starts selected, at its arrival step; a flag wins
    /// over it. An empty title is taken from the session.
    Lifetime {
        session_id: String,
        title: String,
        agent: usize,
        step: Option<usize>,
        flag: Option<(String, String)>,
        item: Option<String>,
    },
    Source(Box<SourceRequest>),
}

pub enum NavEvent {
    Compare(String, usize),
    Go(Page),
    Timeline {
        session_id: String,
        title: String,
        agent: usize,
    },
    Back,
}

pub struct Nav;

impl EventEmitter<NavEvent> for Nav {}

struct NavGlobal(Entity<Nav>);

impl Global for NavGlobal {}

pub fn init(cx: &mut App) -> Entity<Nav> {
    let nav = cx.new(|_| Nav);
    cx.set_global(NavGlobal(nav.clone()));
    nav
}

pub fn compare(id: String, agent: usize, cx: &mut App) {
    let nav = cx.global::<NavGlobal>().0.clone();
    nav.update(cx, |_, cx| cx.emit(NavEvent::Compare(id, agent)));
}

/// Back to the open run with this agent selected, or a new run page.
pub fn show_in_timeline(session_id: String, title: String, agent: usize, cx: &mut App) {
    let nav = cx.global::<NavGlobal>().0.clone();
    nav.update(cx, |_, cx| {
        cx.emit(NavEvent::Timeline {
            session_id,
            title,
            agent,
        })
    });
}

pub fn go(page: Page, cx: &mut App) {
    let nav = cx.global::<NavGlobal>().0.clone();
    nav.update(cx, |_, cx| cx.emit(NavEvent::Go(page)));
}

pub fn back(cx: &mut App) {
    let nav = cx.global::<NavGlobal>().0.clone();
    nav.update(cx, |_, cx| cx.emit(NavEvent::Back));
}

/// Opens the source view for a number.
pub fn open_source(req: SourceRequest, cx: &mut App) {
    go(Page::Source(Box::new(req)), cx);
}
