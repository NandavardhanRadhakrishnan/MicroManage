//! Discover searches indexed events, including those with no finding.
use crate::{
    detail_pane::{DetailEvent, DetailPane},
    format,
    nav::{self, Page},
    pane::{self, Side, Split},
    store::{Changed, Store},
    theme::{Text, TextStyle, panel, space, tokens},
    widgets::{ButtonKind, button, heading, segmented},
};
use gpui::{
    App, Context, Entity, Focusable, ListState, MouseButton, Subscription, Task, Window, div,
    prelude::*, px, relative,
};
use gpui_base::{Scrollbar, ScrollbarMode};
use gpui_component::input::{Input, InputEvent, InputState};
use micromanage_core::{
    index::Index,
    search::{FacetValue, Field, SearchResult, Term, parse_key, parse_query},
    source::LineRef,
};
use rust_i18n::t;

const FIELDS: Split = Split {
    key: "search.fields",
    default: 230.,
    min: 155.,
    min_other: 300.,
    ..pane::SOURCE_PARTS
};
const DETAIL: Split = Split {
    key: "search.detail",
    default: 395.,
    min_other: 290.,
    ..pane::SOURCE_DETAIL
};
const CHART: Split = Split {
    key: "search.chart",
    sized: Side::First,
    default: 150.,
    min: 100.,
    min_other: 138.,
    ..pane::AGENTS_RUNS
};
const BATCH: usize = 50;
// Collapsed event height, including its bottom rule. GPUI measures expanded rows.
const ROW_HEIGHT: f32 = 33.;
const SCROLLBAR_SPACE: f32 = 14.;
const FACETS: [Field; 13] = [
    Field::AgentType,
    Field::Tool,
    Field::Model,
    Field::Kind,
    Field::Project,
    Field::Origin,
    Field::Session,
    Field::Target,
    Field::IsError,
    Field::Permission,
    Field::StopReason,
    Field::Branch,
    Field::Version,
];
/// Values shown per field before "Show all".
const TOP: usize = 6;
/// Most values "Show all" lists.
const ALL_CAP: usize = 1000;
/// Comparison operators suggested after a number field's colon.
const COMPARISONS: [&str; 4] = [">", ">=", "<", "<="];
type Span = (i64, i64);
struct Results {
    page: SearchResult,
    bars: Vec<(i64, u64)>,
    /// Up to TOP + 1 values per facet; one more than TOP means there are more.
    counts: Vec<Vec<FacetValue>>,
    all: Option<AllValues>,
}
/// Every value of one facet, up to ALL_CAP, and how many there are.
struct AllValues {
    facet: usize,
    values: Vec<FacetValue>,
    distinct: u64,
}
fn slice(bars: &[(i64, u64)], a: usize, b: usize) -> Span {
    let width = bars[1].0 - bars[0].0;
    (bars[a.min(b)].0, bars[a.max(b)].0 + width - 1)
}
/// A clause for `key`. `literal` adds `=`, matching the whole value with no
/// wildcards. Values that would read as operators or split are quoted.
fn clause(key: &str, value: &str, literal: bool, exclude: bool) -> String {
    let not = if exclude { "NOT " } else { "" };
    let eq = if literal { "=" } else { "" };
    if value.is_empty() || value.contains(char::is_whitespace) || value.starts_with(['>', '<', '='])
    {
        format!("{not}{key}:{eq}\"{value}\"")
    } else {
        format!("{not}{key}:{eq}{value}")
    }
}
/// A clause matching exactly the rows a facet value counts.
fn filter(field: Field, value: &str, exclude: bool) -> String {
    clause(
        field.name(),
        value,
        field.is_substring() || value.contains('*'),
        exclude,
    )
}

fn all_values(
    idx: &Index,
    q: &micromanage_core::search::Query,
    range: Option<Span>,
    facet: usize,
) -> micromanage_core::index::Result<AllValues> {
    let field = FACETS[facet];
    Ok(AllValues {
        facet,
        values: idx.facet(q, range, field, Some(ALL_CAP))?,
        distinct: idx.distinct_values(q, range, field)?,
    })
}

// Spliced items start with no size. Give the thumb the full loaded
// extent before those rows enter the viewport, preserving the scroll anchor.
fn append_rows(scroll: &ListState, count: usize) {
    let n = scroll.item_count();
    scroll.splice(n..n, count);
    scroll.clone().with_uniform_item_height(px(ROW_HEIGHT));
}

#[derive(Default)]
struct Suggestions {
    cursor: usize,
    items: Vec<String>,
    selected: Option<usize>,
    pending: Option<Task<()>>,
}

impl Suggestions {
    fn stale(&self, input: &InputState) -> bool {
        input.cursor() != self.cursor || !input.selected_range().is_empty()
    }
}

/// Accepting the item leaves a clause to finish: a key, an input path or an operator.
fn continues(item: &str) -> bool {
    item.ends_with([':', '.', '>', '<', '='])
}

fn completion_edit(text: &str, cursor: usize, item: &str) -> (std::ops::Range<usize>, String) {
    let mut span = token_at(text, cursor);
    if !matches!(item, "AND" | "OR") && !text[span.start..cursor].contains(':') {
        if item.ends_with('.') {
            span.end = cursor;
        } else if let Some(colon) = text[span.clone()].find(':') {
            // Completing a key in an existing clause must leave its value intact.
            span.end = span.start + colon + 1;
        }
    } else if span.end == text.len() && !continues(item) {
        return (span, format!("{item} "));
    }
    (span, item.to_owned())
}

// Like query::tokens, but tolerate an open quote and retain byte offsets.
fn token_at(text: &str, cursor: usize) -> std::ops::Range<usize> {
    let mut start = 0;
    let mut quoted = false;
    for (i, ch) in text.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        }
        if !quoted && ch.is_whitespace() {
            if i >= cursor {
                return start..i;
            }
            start = i + ch.len_utf8();
        }
    }
    start..text.len()
}

fn field_names(prefix: &str) -> Vec<String> {
    let prefix = prefix.to_ascii_lowercase();
    Field::ALL
        .into_iter()
        .filter(|f| f.name().starts_with(&prefix))
        .map(|f| match f {
            Field::Input => "input.".to_owned(),
            f => format!("{}:", f.name()),
        })
        .collect()
}

/// The tool a query names with a plain `tool:` clause, if any.
fn named_tool(text: &str) -> Option<String> {
    parse_query(text)
        .ok()?
        .clauses
        .into_iter()
        .find_map(|c| match c.term {
            Term::Text(v) | Term::Exact(v) if c.field == Some(Field::Tool) && !c.negate => Some(v),
            _ => None,
        })
}

/// `input.a.b` typed as a key: the parent path (`.a`) and the part being typed (`b`).
fn input_key_parts(typed: &str) -> Option<(&str, &str)> {
    let rest = typed.strip_prefix("input")?;
    if !rest.starts_with(['.', '[']) {
        return None;
    }
    let dot = rest.rfind('.')?;
    Some((&rest[..dot], &rest[dot + 1..]))
}

fn clause_suggestions(before: &str, typed: &str) -> Vec<String> {
    let mut items = Vec::new();
    if parse_query(before).is_ok_and(|q| !q.clauses.is_empty()) {
        let prefix = typed.to_ascii_uppercase();
        for op in ["AND", "OR"] {
            if op.starts_with(&prefix) {
                items.push(op.to_owned());
            }
        }
    }
    if !typed.is_empty() {
        items.extend(field_names(typed));
    }
    items
}

pub struct Discover {
    focus: gpui::FocusHandle,
    store: Entity<Store>,
    input: Entity<InputState>,
    suggestions: Suggestions,
    detail: Entity<DetailPane>,
    _subs: Vec<Subscription>,
    active: bool,
    query: String,
    preset: usize,
    range: Option<Span>,
    more_error: Option<String>,
    selected: usize,
    expanded: bool,
    fields: Vec<bool>,
    /// The facet listing every value.
    show_all: Option<usize>,
    all_request: Option<Task<()>>,
    hover: Option<usize>,
    drag: Option<(usize, usize)>,
    scroll: ListState,
    field_scroll: gpui::ScrollHandle,
    request: Option<Task<()>>,
    results: Option<Results>,
    message: String,
}

impl Discover {
    pub fn new(store: Entity<Store>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(w, cx).placeholder(t!("search.hint").to_string()));
        let detail = cx.new(|_| DetailPane::new());
        let subs = vec![
            cx.observe(&input, |s, input, cx| {
                let menu = &s.suggestions;
                if (menu.pending.is_some() || !menu.items.is_empty()) && menu.stale(input.read(cx))
                {
                    s.dismiss(cx);
                }
            }),
            cx.subscribe_in(&input, w, |s, _, e: &InputEvent, w, cx| match e {
                // Handle Enter only here. The input action can fire even when
                // a raw key-down listener stops propagation.
                InputEvent::PressEnter { .. } => match s.suggestions.selected {
                    Some(i) => s.accept(i, w, cx),
                    None => s.submit(w, cx),
                },
                InputEvent::Change => s.suggest(cx),
                InputEvent::Blur => s.dismiss(cx),
                InputEvent::Focus => {}
            }),
            cx.subscribe(&detail, |s, _, e: &DetailEvent, cx| {
                if matches!(e, DetailEvent::Close) {
                    s.close(cx)
                }
            }),
            cx.subscribe(&store, |s, _, _: &Changed, cx| {
                if s.active {
                    s.load(cx)
                }
            }),
        ];
        Self {
            focus: cx.focus_handle(),
            store,
            input,
            suggestions: Suggestions::default(),
            detail,
            _subs: subs,
            active: false,
            query: String::new(),
            preset: 2,
            range: None,
            more_error: None,
            selected: 0,
            expanded: false,
            fields: (0..FACETS.len()).map(|i| i < 3).collect(),
            show_all: None,
            all_request: None,
            hover: None,
            drag: None,
            field_scroll: gpui::ScrollHandle::new(),
            scroll: ListState::new(0, gpui::ListAlignment::Top, px(180.)),
            request: None,
            results: None,
            message: String::new(),
        }
    }
    pub fn activate(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            self.active = true;
            self.load(cx)
        }
    }
    pub fn focus(&self, w: &mut Window, cx: &mut App) {
        w.focus(&self.input.read(cx).focus_handle(cx), cx)
    }
    fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.suggestions = Suggestions::default();
        cx.notify();
    }

    fn suggest(&mut self, cx: &mut Context<Self>) {
        self.dismiss(cx);
        let input = self.input.read(cx);
        let text = input.value();
        let cursor = input.cursor();
        let span = token_at(&text, cursor);
        let typed = text[span.start..cursor].to_owned();
        if typed.starts_with('"') || !input.selected_range().is_empty() {
            return;
        }
        self.suggestions.cursor = cursor;
        let Some((key, raw)) = typed.split_once(':') else {
            if let Some((parent, prefix)) = input_key_parts(&typed) {
                let Ok((_, Some(path))) = parse_key(&format!("input{parent}")) else {
                    return;
                };
                let tool = named_tool(&format!("{}{}", &text[..span.start], &text[span.end..]));
                let (parent, prefix) = (parent.to_owned(), prefix.to_owned());
                let range = self.range;
                self.fetch(cx, move |idx| {
                    let keys = idx
                        .suggest_input_keys(tool.as_deref(), &path, &prefix, range)
                        .ok()?;
                    Some(
                        keys.into_iter()
                            .map(|k| format!("input{parent}.{k}:"))
                            .collect(),
                    )
                });
                return;
            }
            self.suggestions.items = if text[span.clone()].contains(':') {
                field_names(&typed)
            } else {
                clause_suggestions(&text[..span.start], &typed)
            };
            return;
        };
        let Ok((field, path)) = parse_key(key) else {
            return;
        };
        if field.is_numeric() {
            if raw.is_empty() {
                self.suggestions.items =
                    COMPARISONS.iter().map(|op| format!("{key}:{op}")).collect();
            }
            return;
        }
        let prefix = raw
            .trim_start_matches('=')
            .trim_start_matches('"')
            .to_owned();
        let key = key.to_owned();
        let range = self.range;
        self.fetch(cx, move |idx| {
            let values = idx
                .suggest_values(field, path.as_deref(), &prefix, range)
                .ok()?;
            Some(
                values
                    .iter()
                    // A substring field's excerpt cannot be matched literally.
                    .filter(|v| !(field.is_substring() && v.contains('*')))
                    .map(|v| clause(&key, v, !field.is_substring() && v.contains('*'), false))
                    .collect(),
            )
        });
    }

    /// Fills the suggestions from the index after a short pause.
    fn fetch(
        &mut self,
        cx: &mut Context<Self>,
        query: impl FnOnce(&Index) -> Option<Vec<String>> + Send + 'static,
    ) {
        let Some(index) = self.store.read(cx).index() else {
            return;
        };
        self.suggestions.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            let items = cx
                .background_executor()
                .spawn(async move { query(&*index.lock().ok()?) })
                .await;
            this.update(cx, |s, cx| {
                s.suggestions.pending = None;
                s.suggestions.items = items.unwrap_or_default();
                cx.notify()
            })
            .ok();
        }));
    }

    fn accept(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let menu = std::mem::take(&mut self.suggestions);
        let Some(item) = menu.items.get(i) else {
            return;
        };
        let input = self.input.read(cx);
        if menu.stale(input) {
            return;
        }
        let (span, replacement) = completion_edit(&input.value(), menu.cursor, item);
        let continue_typing = continues(item) || replacement.ends_with(' ');
        self.input.update(cx, |input, cx| {
            input.set_selected_range(span, cx);
            input.replace(replacement, w, cx);
        });
        // Silent replacements need an explicit refresh for values or operators.
        if continue_typing {
            self.suggest(cx);
        }
        cx.notify();
    }

    fn search_input(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let menu = &self.suggestions;
        let mut container = div()
            .relative()
            .flex_1()
            .min_w_0()
            .child(Input::new(&self.input))
            .capture_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, w, cx| {
                let n = s.suggestions.items.len();
                if e.keystroke.key == "escape" && s.suggestions.pending.is_some() {
                    s.dismiss(cx);
                    cx.stop_propagation();
                    w.prevent_default();
                    return;
                }
                if n == 0 || e.keystroke.modifiers != Default::default() {
                    return;
                }
                let current = s.suggestions.selected;
                match e.keystroke.key.as_str() {
                    "down" => s.suggestions.selected = Some(current.map_or(0, |i| (i + 1) % n)),
                    "up" => {
                        s.suggestions.selected = Some(current.map_or(n - 1, |i| (i + n - 1) % n))
                    }
                    "tab" => s.accept(current.unwrap_or(0), w, cx),
                    "enter" => return,
                    "escape" => s.dismiss(cx),
                    _ => {
                        s.dismiss(cx);
                        return;
                    }
                }
                cx.stop_propagation();
                w.prevent_default();
                cx.notify()
            }));
        if !menu.items.is_empty() {
            let rows = menu.items.iter().enumerate().map(|(i, item)| {
                div()
                    .id(("suggest", i))
                    .px(px(10.))
                    .py(px(5.))
                    .truncate()
                    .cursor_pointer()
                    .when(menu.selected == Some(i), |d| d.bg(t.soft_hl))
                    .hover(|d| d.bg(t.ground))
                    .child(item.clone())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, w, cx| {
                            w.prevent_default();
                            cx.stop_propagation();
                            s.accept(i, w, cx)
                        }),
                    )
            });
            container = container.child(div().absolute().top_full().left_0().w_full().child(
                gpui::deferred(panel(t).w_full().flex().flex_col().occlude().children(rows)),
            ));
        }
        container
    }

    fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(cx);
        self.query = self.input.read(cx).value().trim().to_string();
        self.focus(w, cx);
        self.load(cx)
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        self.dismiss(cx);
        // Dropping the previous task prevents a late response replacing newer results.
        self.request = None;
        self.all_request = None;
        self.results = None;
        self.hover = None;
        self.drag = None;
        self.more_error = None;
        self.selected = 0;
        self.expanded = false;
        self.scroll.reset(0);
        cx.notify();
        let Ok(q) = parse_query(&self.query) else {
            self.message = t!("search.invalid").to_string();
            return;
        };
        let Some(index) = self.store.read(cx).index() else {
            self.message = t!("run.missing").to_string();
            return;
        };
        let range = self.range;
        let show_all = self.show_all;
        self.message = t!("search.loading").to_string();
        self.request = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let idx = index.lock().map_err(|e| e.to_string())?;
                    let page = idx.search(&q, range, BATCH, 0).map_err(|e| e.to_string())?;
                    let bars = idx.histogram(&q, range, 48).map_err(|e| e.to_string())?;
                    let counts = FACETS
                        .into_iter()
                        .map(|field| idx.facet(&q, range, field, Some(TOP + 1)))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|e| e.to_string())?;
                    let all = match show_all {
                        Some(i) => Some(all_values(&idx, &q, range, i).map_err(|e| e.to_string())?),
                        None => None,
                    };
                    Ok::<_, String>(Results {
                        page,
                        bars,
                        counts,
                        all,
                    })
                })
                .await;
            this.update(cx, |s, cx| {
                s.request = None;
                match result {
                    Ok(r) => {
                        s.scroll
                            .reset_with_uniform_height(r.page.rows.len(), px(ROW_HEIGHT));
                        s.results = Some(r)
                    }
                    Err(e) => s.message = t!("error.index", detail = e).to_string(),
                }
                cx.notify()
            })
            .ok();
        }));
    }
    /// Lists every value of facet `i`, or goes back to the top values.
    fn toggle_all(&mut self, i: usize, cx: &mut Context<Self>) {
        self.all_request = None;
        if let Some(r) = &mut self.results {
            r.all = None;
        }
        if self.show_all == Some(i) {
            self.show_all = None;
            cx.notify();
            return;
        }
        self.show_all = Some(i);
        self.fields[i] = true;
        cx.notify();
        let (Ok(q), Some(index)) = (parse_query(&self.query), self.store.read(cx).index()) else {
            return;
        };
        let range = self.range;
        self.all_request = Some(cx.spawn(async move |this, cx| {
            let all = cx
                .background_executor()
                .spawn(async move {
                    let idx = index.lock().map_err(|e| e.to_string())?;
                    all_values(&idx, &q, range, i).map_err(|e| e.to_string())
                })
                .await;
            this.update(cx, |s, cx| {
                s.all_request = None;
                match (all, &mut s.results) {
                    (Ok(all), Some(r)) => r.all = Some(all),
                    (Err(e), _) => s.message = t!("error.index", detail = e).to_string(),
                    _ => {}
                }
                cx.notify()
            })
            .ok();
        }));
    }
    // The virtual list asks for rows just beyond the viewport. Start a single
    // read ahead of the boundary, keeping the existing rows and scroll anchor.
    fn more(&mut self, cx: &mut Context<Self>) {
        if self.request.is_some() || self.more_error.is_some() {
            return;
        }
        let Some(r) = &self.results else { return };
        if r.page.rows.len() as u64 >= r.page.total {
            return;
        }
        let Some(last) = r.page.rows.last() else {
            return;
        };
        let after = (last.ts, last.id);
        let range = self.range;
        let Ok(q) = parse_query(&self.query) else {
            return;
        };
        let Some(index) = self.store.read(cx).index() else {
            return;
        };
        self.request = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    index
                        .lock()
                        .map_err(|e| e.to_string())?
                        .search_after(&q, range, after, BATCH)
                        .map_err(|e| e.to_string())
                })
                .await;
            this.update(cx, |s, cx| {
                s.request = None;
                let Some(r) = &mut s.results else { return };
                match result {
                    Ok(rows) if rows.is_empty() => s.load(cx),
                    Ok(rows) => {
                        append_rows(&s.scroll, rows.len());
                        r.page.rows.extend(rows);
                    }
                    Err(e) => s.more_error = Some(t!("error.index", detail = e).to_string()),
                }
                cx.notify()
            })
            .ok();
        }));
    }
    fn select(&mut self, index: usize) {
        if self.expanded && self.selected != index {
            self.scroll
                .remeasure_items(self.selected..self.selected + 1);
        }
        self.selected = index;
    }
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.expanded {
            return;
        }
        self.expanded = false;
        self.scroll
            .remeasure_items(self.selected..self.selected + 1);
        cx.notify()
    }
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.expanded {
            self.close(cx)
        } else {
            self.show(cx)
        }
    }
    fn show(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self
            .results
            .as_ref()
            .and_then(|r| r.page.rows.get(self.selected))
        else {
            return;
        };
        let at = LineRef {
            file: row.file.as_str().into(),
            line: row.line,
        };
        self.detail.update(cx, |d, cx| d.open(&at, cx));
        self.expanded = true;
        self.scroll
            .remeasure_items(self.selected..self.selected + 1);
        self.scroll.scroll_to_reveal_item(self.selected);
        cx.notify()
    }
    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(r) = &self.results else { return };
        let next = self
            .selected
            .saturating_add_signed(by)
            .min(r.page.rows.len().saturating_sub(1));
        self.select(next);
        self.scroll.scroll_to_reveal_item(self.selected);
        if self.expanded {
            self.show(cx)
        }
        cx.notify()
    }
    pub fn open_run(&self, cx: &mut App) {
        if let Some(row) = self
            .results
            .as_ref()
            .and_then(|r| r.page.rows.get(self.selected))
        {
            nav::go(
                Page::Run {
                    session_id: row.session_id.clone(),
                    title: row.session_id.clone(),
                    agent: None,
                },
                cx,
            )
        }
    }
    fn sidebar(&self, r: &Results, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let mut col = div()
            .id("fields")
            .track_scroll(&self.field_scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0();
        for (i, top) in r.counts.iter().enumerate() {
            let field = FACETS[i];
            let name = field.name();
            let all = r.all.as_ref().filter(|a| a.facet == i);
            let values = match all {
                Some(a) => &a.values[..],
                None => &top[..top.len().min(TOP)],
            };
            col = col.child(
                div()
                    .id(("field", i))
                    .py(px(7.))
                    .text(Text::Data)
                    .cursor_pointer()
                    .child(format!("{} {name}", if self.fields[i] { "-" } else { "+" }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.fields[i] = !s.fields[i];
                        cx.notify()
                    })),
            );
            if self.fields[i] {
                for (j, v) in values.iter().enumerate() {
                    let (val, n) = (v.value.clone(), v.count);
                    // Shown beside the count; the list stays sorted by count.
                    let tokens = (v.output_tokens > 0).then(|| {
                        div().text(Text::Caption).text_color(t.ink_muted).child(
                            t!(
                                "search.output_tokens",
                                tokens = format::compact(v.output_tokens as f64)
                            )
                            .to_string(),
                        )
                    });
                    col = col.child(
                        div()
                            .id(("value", i * (ALL_CAP + 1) + j))
                            .relative()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .h(px(26.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(t.soft_hl))
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .bottom_0()
                                    .h(px(2.))
                                    .bg(t.trace)
                                    .w(relative(n as f32 / values[0].count as f32)),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(v.value.clone()))
                            .children(tokens)
                            .child(format::count(n))
                            .on_click(cx.listener(move |s, e: &gpui::ClickEvent, w, cx| {
                                let clause = filter(field, &val, e.modifiers().alt);
                                let text = format!("{} {clause}", s.input.read(cx).value().trim())
                                    .trim()
                                    .to_string();
                                s.input.update(cx, |input, cx| input.set_value(text, w, cx));
                                s.submit(w, cx)
                            })),
                    );
                }
                if let Some(a) = all
                    && a.distinct > a.values.len() as u64
                {
                    col = col.child(
                        div().text(Text::Caption).text_color(t.ink_muted).child(
                            t!(
                                "search.capped",
                                shown = format::count(a.values.len() as u64),
                                total = format::count(a.distinct)
                            )
                            .to_string(),
                        ),
                    );
                }
                let showing_all = self.show_all == Some(i);
                // Only when the field has more values than the top list shows.
                if top.len() > TOP {
                    let label = if showing_all {
                        t!("search.show_top", count = TOP).to_string()
                    } else {
                        t!("search.show_all").to_string()
                    };
                    col = col.child(
                        div()
                            .id(("show-all", i))
                            .py(px(4.))
                            .text(Text::Caption)
                            .text_color(t.ink_muted)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(t.ink))
                            .child(label)
                            .on_click(cx.listener(move |s, _, _, cx| s.toggle_all(i, cx))),
                    );
                }
            }
        }
        FIELDS
            .sized(panel(t), cx)
            .flex()
            .flex_col()
            .p(px(10.))
            .child(heading(t!("search.fields"), t))
            .child(
                div()
                    .text(Text::Caption)
                    .text_color(t.ink_muted)
                    .child(t!("search.filter_hint").to_string()),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .flex_1()
                    .pr(px(SCROLLBAR_SPACE))
                    .child(col)
                    .child(
                        Scrollbar::vertical(&self.field_scroll)
                            .mode(ScrollbarMode::Always)
                            .viewport_from_layout(),
                    ),
            )
    }
    fn chart(&self, r: &Results, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let max = r.bars.iter().map(|x| x.1).max().unwrap_or(1).max(1);
        let mut plot = div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(px(1.))
            .border_b_1()
            .border_color(t.rule);
        for (i, (_, n)) in r.bars.iter().enumerate() {
            let mark = self
                .drag
                .is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&i));
            plot = plot.child(
                div()
                    .id(("bin", i))
                    .on_hover(cx.listener(move |s, over: &bool, _, cx| {
                        if *over {
                            s.hover = Some(i)
                        } else if s.hover == Some(i) {
                            s.hover = None
                        }
                        cx.notify()
                    }))
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .cursor_pointer()
                    .bg(if mark { t.soft_hl } else { t.board })
                    .hover(move |s| s.bg(t.soft_tool))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, _, cx| {
                            s.drag = Some((i, i));
                            cx.notify()
                        }),
                    )
                    .on_mouse_move(cx.listener(move |s, _, _, cx| {
                        if let Some((_, b)) = &mut s.drag
                            && *b != i
                        {
                            *b = i;
                            cx.notify()
                        }
                    }))
                    .child(
                        div()
                            .bg(t.trace)
                            .h(relative(*n as f32 / max as f32))
                            .min_h(px(if *n > 0 { 2. } else { 0. })),
                    ),
            );
        }
        let (from, to) = self
            .drag
            .map(|(a, b)| slice(&r.bars, a, b))
            .or_else(|| self.hover.map(|i| slice(&r.bars, i, i)))
            .or(self.range)
            .unwrap_or_else(|| slice(&r.bars, 0, 47));
        let dates = if r.page.total == 0 && self.range.is_none() {
            String::new()
        } else {
            let span = format!("{} - {}", format::event_time(from), format::event_time(to));
            if let Some(i) = self.hover
                && self.drag.is_none()
            {
                format!("{span}   {}", format::count(r.bars[i].1))
            } else {
                span
            }
        };
        CHART
            .sized(panel(t), cx)
            .flex()
            .flex_col()
            .p(px(10.))
            .gap(px(5.))
            .child(heading(
                t!(
                    "search.matches",
                    events = format::count(r.page.total),
                    runs = format::count(r.page.runs)
                ),
                t,
            ))
            .child(
                plot.on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        if let Some((a, b)) = s.drag.take()
                            && let Some(r) = &s.results
                        {
                            s.range = Some(slice(&r.bars, a, b));
                            s.preset = 3;
                            s.load(cx)
                        }
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        if s.drag.take().is_some() {
                            cx.notify()
                        }
                    }),
                ),
            )
            .child(
                div()
                    .text(Text::Caption)
                    .text_color(t.ink_muted)
                    .child(dates),
            )
    }
    fn rows(&self, r: &Results, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let cells = |time: String, agent: String, event: String, duration: String| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(ROW_HEIGHT - 1.))
                .px(px(8.))
                .whitespace_nowrap()
                .child(div().w(px(178.)).truncate().child(time))
                .child(div().w(relative(0.22)).truncate().child(agent))
                .child(div().flex_1().min_w_0().truncate().child(event))
                .child(div().text_right().child(duration))
        };
        let view = cx.entity();
        let list = if r.page.total == 0 {
            div()
                .p(space::PANEL_PAD)
                .child(t!("search.empty").to_string())
                .into_any_element()
        } else {
            gpui::list(self.scroll.clone(), move |i, _, cx| {
                view.update(cx, |s, cx| {
                    if s.results
                        .as_ref()
                        .is_some_and(|r| i + 12 >= r.page.rows.len())
                    {
                        s.more(cx)
                    }
                    let Some(row) = s.results.as_ref().and_then(|r| r.page.rows.get(i)) else {
                        return div().into_any_element();
                    };
                    let current = i == s.selected;
                    let open = current && s.expanded;
                    let time = format!(
                        "{} {}",
                        if open { "-" } else { "+" },
                        format::event_time(row.ts)
                    );
                    let event = format!(
                        "{}  {} {}",
                        row.kind,
                        row.tool.as_deref().unwrap_or_default(),
                        format::one_line(
                            row.target
                                .as_deref()
                                .or(row.text.as_deref())
                                .unwrap_or_default()
                        )
                    );
                    let duration = row
                        .duration_ms
                        .map(format::duration)
                        .unwrap_or_else(|| "-".into());
                    let line = cells(time, row.agent_type.clone(), event, duration)
                        .id(("event", i))
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.soft_tool))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            w.focus(&s.focus, cx);
                            if s.selected == i {
                                s.toggle(cx)
                            } else {
                                s.select(i);
                                s.show(cx)
                            }
                        }));
                    let mut block = div()
                        .border_b_1()
                        .border_color(t.rule)
                        .bg(if current { t.soft_hl } else { t.board })
                        .child(line);
                    if open {
                        block = block.child(
                            div()
                                .px(px(10.))
                                .pb(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().flex_1().min_w_0().truncate().child(format!(
                                    "{}  {}  {}:{}",
                                    row.project,
                                    row.model.as_deref().unwrap_or_default(),
                                    row.file,
                                    row.line
                                )))
                                .child(button(
                                    "open-run",
                                    t!("common.open_run"),
                                    ButtonKind::Outline,
                                    true,
                                    t,
                                    cx.listener(|s, _, _, cx| s.open_run(cx)),
                                )),
                        );
                    }
                    block.into_any_element()
                })
            })
            .flex_1()
            .min_h_0()
            .into_any_element()
        };
        let mut table = panel(t)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                cells(
                    t!("search.time").to_string(),
                    t!("search.agent").to_string(),
                    t!("search.event").to_string(),
                    t!("search.duration").to_string(),
                )
                .text(Text::Heading)
                .pr(px(8. + SCROLLBAR_SPACE))
                .border_b_1()
                .border_color(t.frame),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .pr(px(SCROLLBAR_SPACE))
                    .child(list)
                    .child(
                        Scrollbar::vertical(&self.scroll)
                            .mode(ScrollbarMode::Always)
                            .viewport_from_layout(),
                    ),
            );
        if let Some(err) = &self.more_error {
            table = table.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(err.clone())
                    .child(button(
                        "retry",
                        t!("search.retry"),
                        ButtonKind::Outline,
                        true,
                        t,
                        cx.listener(|s, _, _, cx| {
                            s.more_error = None;
                            s.more(cx);
                            cx.notify()
                        }),
                    )),
            );
        } else if self.request.is_some() {
            table = table.child(t!("search.loading").to_string());
        }
        let mut body = div().flex().flex_1().min_h_0().child(table);
        if self.expanded {
            body = body
                .child(DETAIL.gap())
                .child(if self.detail.read(cx).shown().is_some() {
                    DETAIL.sized(panel(t), cx).child(self.detail.clone())
                } else {
                    DETAIL
                        .sized(panel(t), cx)
                        .p(space::PANEL_PAD)
                        .child(t!("search.missing").to_string())
                })
        }
        DETAIL.track(body, px(0.))
    }
}
impl Render for Discover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let view = cx.entity().downgrade();
        let bar = div()
            .flex()
            .items_center()
            .gap(space::GAP)
            .child(self.search_input(cx))
            .child(segmented(
                "range",
                vec![
                    t!("search.range_week").to_string(),
                    t!("search.range_8_weeks").to_string(),
                    t!("search.range_all").to_string(),
                ],
                self.preset,
                t,
                move |i, _, cx| {
                    view.update(cx, |s, cx| {
                        let now = chrono::Utc::now().timestamp_millis();
                        s.range = match i {
                            0 => Some((now - 7 * 86400000, now)),
                            1 => Some((now - 56 * 86400000, now)),
                            _ => None,
                        };
                        s.preset = i;
                        s.load(cx)
                    })
                    .ok();
                },
            ))
            .child(button(
                "search",
                t!("search.button"),
                ButtonKind::Primary,
                true,
                t,
                cx.listener(|s, _, w, cx| s.submit(w, cx)),
            ));
        let root = div()
            .size_full()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap(space::GAP)
            .p(space::SIDE)
            .text(Text::Body)
            .text_color(t.ink)
            .child(bar);
        let Some(r) = &self.results else {
            return root.child(self.message.clone());
        };
        let main = CHART.track(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(self.chart(r, cx))
                .child(CHART.gap())
                .child(self.rows(r, cx)),
            px(0.),
        );
        root.child(
            FIELDS.track(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(r, cx))
                    .child(FIELDS.gap())
                    .child(main),
                px(0.),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completes_only_the_key_or_value_at_the_caret() {
        for (query, item, expected) in [
            (
                "NOT to|ol:\"two words\" OR kind:x",
                "tool:",
                "NOT tool:\"two words\" OR kind:x",
            ),
            (
                "é tool:Re|ad AND model:x",
                "tool:Read",
                "é tool:Read AND model:x",
            ),
            (
                "project:\"my p|roject\" tool:x",
                "project:\"my path\"",
                "project:\"my path\" tool:x",
            ),
            (
                "project:\"my p|",
                "project:\"my path\"",
                "project:\"my path\" ",
            ),
            ("NOT se|", "session:", "NOT session:"),
        ] {
            let cursor = query.find('|').unwrap();
            let mut text = query.replace('|', "");
            let (span, replacement) = completion_edit(&text, cursor, item);
            text.replace_range(span, &replacement);
            assert_eq!(text, expected);
        }
    }

    #[test]
    fn field_suggestions_use_query_names() {
        assert_eq!(field_names("T"), ["tool:", "target:", "text:"]);
        assert_eq!(field_names("se"), ["session:"]);
        assert!(field_names("unknown").is_empty());
    }

    #[test]
    fn operators_follow_complete_clauses_and_share_prefixes_with_fields() {
        assert_eq!(clause_suggestions("tool:Read ", ""), ["AND", "OR"]);
        assert_eq!(clause_suggestions("text:\"two words\" ", "an"), ["AND"]);
        assert_eq!(clause_suggestions("x ", "o"), ["OR", "origin:"]);
        assert_eq!(clause_suggestions("x ", "A"), ["AND", "agent_type:"]);
        for before in ["", "NOT ", "x OR ", "x AND ", "tool: "] {
            assert!(clause_suggestions(before, "").is_empty());
            assert_eq!(clause_suggestions(before, "o"), ["origin:"]);
        }
        assert_eq!(completion_edit("x o", 3, "OR"), (2..3, "OR ".into()));
        assert_eq!(completion_edit("x an y", 4, "AND"), (2..4, "AND".into()));
    }
    #[test]
    fn scrollbar_extent_includes_unrendered_rows_after_drag() {
        let scroll = ListState::new(0, gpui::ListAlignment::Top, px(180.));
        scroll.reset_with_uniform_height(BATCH, px(ROW_HEIGHT));
        let initial = scroll.max_offset_for_scrollbar().y;
        assert_eq!(initial, px(ROW_HEIGHT * BATCH as f32));
        scroll.scrollbar_drag_started();
        append_rows(&scroll, BATCH);
        assert_eq!(scroll.max_offset_for_scrollbar().y, initial);
        scroll.scrollbar_drag_ended();
        assert_eq!(scroll.max_offset_for_scrollbar().y, initial * 2.);
    }
    #[test]
    fn sidebar_builds_parseable_clauses() {
        let query = parse_query(&filter(Field::Session, "two words", true)).unwrap();
        assert_eq!(query.clauses[0].field, Some(Field::Session));
        assert_eq!(query.clauses[0].term, Term::Text("two words".into()));
        assert!(query.clauses[0].negate);
        // Substring fields and values holding `*` match the whole value literally.
        for (field, value, expected) in [
            (Field::Target, "**/*.rs", "target:=**/*.rs"),
            (Field::Target, "a b", "target:=\"a b\""),
            (Field::Tool, "Read", "tool:Read"),
            (Field::Tool, "mcp*x", "tool:=mcp*x"),
            (Field::Kind, ">x", "kind:\">x\""),
        ] {
            let text = filter(field, value, false);
            assert_eq!(text, expected);
            let c = &parse_query(&text).unwrap().clauses[0];
            let term = if expected.contains(":=") {
                Term::Exact(value.into())
            } else {
                Term::Text(value.into())
            };
            assert_eq!(c.term, term, "{text}");
        }
    }
    #[test]
    fn number_fields_and_input_paths_complete() {
        assert_eq!(field_names("du"), ["duration:"]);
        assert_eq!(field_names("in"), ["input."]);
        assert_eq!(
            field_names("usage.c"),
            ["usage.cache_read:", "usage.cache_write:"]
        );
        assert_eq!(
            completion_edit("dur", 3, "duration:"),
            (0..3, "duration:".into())
        );
        assert_eq!(
            completion_edit("duration:", 9, "duration:>"),
            (0..9, "duration:>".into())
        );
        assert_eq!(completion_edit("in", 2, "input."), (0..2, "input.".into()));
        assert_eq!(
            completion_edit("tool:Bash input.co", 18, "input.command:"),
            (10..18, "input.command:".into())
        );
        assert_eq!(input_key_parts("input.co"), Some(("", "co")));
        assert_eq!(
            input_key_parts("input.edits[0].o"),
            Some((".edits[0]", "o"))
        );
        assert_eq!(input_key_parts("inputs.x"), None);
        assert_eq!(
            named_tool("kind:tool_use tool:Bash ").as_deref(),
            Some("Bash")
        );
        assert_eq!(named_tool("NOT tool:Bash"), None);
        assert!(continues("usage.output:<=") && !continues("tool:Read"));
    }
    #[test]
    fn dragging_either_way_includes_both_bins() {
        let bars = [(10, 1), (14, 0), (18, 2)];
        assert_eq!(slice(&bars, 2, 0), (10, 21));
        assert_eq!(slice(&bars, 0, 2), (10, 21));
        assert_eq!(slice(&bars, 2, 2), (18, 21));
    }
}
