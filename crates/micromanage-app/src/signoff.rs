//! Awaiting sign-off (screen 01). New sessions wait here until the user marks
//! them finished. The app never guesses.

use std::collections::HashSet;
use std::path::Path;

use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use gpui_component::table::{Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState};
use micromanage_core::overview::SessionSummary;
use micromanage_core::source::tail;
use rust_i18n::t;

use crate::format;
use crate::nav::{self, MARK_TIME, Page, SourceRequest};
use crate::pane::SIGNOFF_DETAIL;
use crate::store::{Changed, Store};
use crate::theme::{Text, TextStyle, panel, space, tokens};
use crate::widgets::{
    ButtonKind, ROW_GROUP, button, checkbox, code, heading, json_text, number, segmented,
    unknown_tag,
};

/// How many of the last lines the detail panel shows.
const LAST_LINES: usize = 3;
/// Characters of a last line shown before it is cut.
const LINE_CHARS: usize = 400;

pub struct Rows {
    /// The rows in core's order: newest last line first.
    base: Vec<SessionSummary>,
    /// The rows as shown, after the user's sort.
    pub rows: Vec<SessionSummary>,
    pub checked: HashSet<String>,
    /// The selected session, which gets the amber bar on its left.
    pub selected: Option<String>,
    sort: Option<(usize, ColumnSort)>,
}

impl Rows {
    fn set_rows(&mut self, rows: Vec<SessionSummary>) {
        self.base = rows;
        self.apply_sort();
    }

    fn apply_sort(&mut self) {
        let mut rows = self.base.clone();
        if let Some((col, dir)) = self.sort {
            rows.sort_by(|a, b| {
                let o = match col {
                    1 => prompt(a).to_lowercase().cmp(&prompt(b).to_lowercase()),
                    2 => a.project_name.cmp(&b.project_name),
                    3 => ts(a).cmp(&ts(b)),
                    _ => a.subagents.len().cmp(&b.subagents.len()),
                };
                if dir == ColumnSort::Descending {
                    o.reverse()
                } else {
                    o
                }
            });
        }
        self.rows = rows;
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|r| r.session_id == id)
    }

    fn toggle(&mut self, id: &str) {
        if !self.checked.remove(id) {
            self.checked.insert(id.to_string());
        }
    }
}

const COLS: [(&str, f32); 5] = [
    ("", 44.),
    ("signoff.first_prompt", 460.),
    ("common.project", 110.),
    ("signoff.last_line", 160.),
    ("signoff.subagents", 90.),
];

impl TableDelegate for Rows {
    fn columns_count(&self, _: &App) -> usize {
        COLS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let (key, w) = COLS[col_ix];
        let name = if key.is_empty() {
            String::new()
        } else {
            t!(key).to_string()
        };
        let c = Column::new(col_ix.to_string(), name).width(px(w));
        let c = match col_ix {
            0 => c,
            // Core lists the newest last line first.
            3 => c.descending(),
            _ => c.sortable(),
        };
        if col_ix == 4 { c.text_right() } else { c }
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        self.sort = (sort != ColumnSort::Default).then_some((col_ix, sort));
        self.apply_sort();
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<gpui::Div> {
        let row = div().id(("signoff-row", row_ix)).group(ROW_GROUP);
        let id = self.rows.get(row_ix).map(|r| r.session_id.as_str());
        if id.is_some() && self.selected.as_deref() == id {
            row.border_l_3().border_color(tokens(cx).fill_hl)
        } else {
            row.border_l_3().border_color(gpui::transparent_black())
        }
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let t = tokens(cx);
        let Some(r) = self.rows.get(row_ix) else {
            return div().into_any_element();
        };
        let subject = prompt(r);
        match col_ix {
            0 => {
                let id = r.session_id.clone();
                div()
                    .id(("check", row_ix))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(checkbox(self.checked.contains(&id), t))
                    .on_click(cx.listener(move |state, _, _, cx| {
                        state.delegate_mut().toggle(&id);
                        cx.notify();
                    }))
                    .into_any_element()
            }
            1 => div()
                .truncate()
                .text(Text::Body)
                .child(subject)
                .into_any_element(),
            2 => div()
                .truncate()
                .text_color(t.ink_muted)
                .child(r.project_name.clone())
                .into_any_element(),
            3 => match &r.last_line {
                Some(l) => number(
                    ("signoff-last", row_ix),
                    format::day_time(l.value),
                    Some(SourceRequest {
                        what: t!("signoff.last_line").to_string(),
                        subject,
                        value: format::day_time(l.value),
                        sources: l.sources.clone(),
                        marks: MARK_TIME,
                    }),
                    false,
                    t,
                ),
                None => div().into_any_element(),
            },
            _ => div()
                .w_full()
                .flex()
                .justify_end()
                .child(if r.subagents.is_empty() {
                    t!("signoff.no_subagents").to_string()
                } else {
                    r.subagents.len().to_string()
                })
                .into_any_element(),
        }
    }
}

fn ts(r: &SessionSummary) -> Option<i64> {
    r.last_line.as_ref().map(|t| t.value)
}

fn prompt(r: &SessionSummary) -> String {
    r.first_prompt
        .as_ref()
        .map(|p| format::one_line(&p.value).to_string())
        .unwrap_or_else(|| r.session_id.clone())
}

/// What the detail panel shows for the selected session.
struct Detail {
    total_lines: Option<u32>,
    last: Vec<(u32, String)>,
}

pub struct SignoffView {
    store: Entity<Store>,
    table: Entity<TableState<Rows>>,
    /// Sessions without subagents are hidden by default (brief, screen 1).
    show_solo: bool,
    selected: Option<String>,
    detail: Option<Detail>,
    _subs: Vec<Subscription>,
}

impl SignoffView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rows = Rows {
            base: Vec::new(),
            rows: Vec::new(),
            checked: HashSet::new(),
            selected: None,
            sort: Some((3, ColumnSort::Descending)),
        };
        let table = cx.new(|cx| {
            TableState::new(rows, window, cx)
                .col_movable(false)
                .col_selectable(false)
        });
        let subs = vec![
            cx.subscribe(&store, |this, _, _: &Changed, cx| this.reload(cx)),
            cx.subscribe(&table, |this, table, e: &TableEvent, cx| match e {
                TableEvent::SelectRow(ix) => {
                    let id = table
                        .read(cx)
                        .delegate()
                        .rows
                        .get(*ix)
                        .map(|r| r.session_id.clone());
                    this.select(id, cx);
                }
                TableEvent::DoubleClickedRow(ix) => {
                    if let Some(r) = table.read(cx).delegate().rows.get(*ix).cloned() {
                        open_anyway(&r, cx);
                    }
                }
                _ => {}
            }),
            // A sort moves rows; keep the table's selected row on the same session.
            cx.observe(&table, |this, table, cx| {
                let Some(id) = this.selected.clone() else {
                    return;
                };
                let (now, want) = {
                    let s = table.read(cx);
                    (s.selected_row(), s.delegate().index_of(&id))
                };
                if let Some(want) = want
                    && now != Some(want)
                {
                    table.update(cx, |s, cx| s.set_selected_row(want, cx));
                }
            }),
        ];
        let mut v = SignoffView {
            store,
            table,
            show_solo: false,
            selected: None,
            detail: None,
            _subs: subs,
        };
        v.reload(cx);
        v
    }

    /// The rows shown under the current toggle.
    fn visible(&self, cx: &App) -> Vec<SessionSummary> {
        self.store
            .read(cx)
            .snapshot
            .signoff
            .iter()
            .filter(|s| self.show_solo || !s.subagents.is_empty() || s.is_unparsed())
            .cloned()
            .collect()
    }

    /// How many sessions the tab badge counts: the rows shown.
    pub fn badge(&self, cx: &App) -> usize {
        self.visible(cx).len()
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let rows = self.visible(cx);
        let ids: HashSet<String> = rows.iter().map(|r| r.session_id.clone()).collect();
        let selected = self.selected.clone().filter(|s| ids.contains(s));
        let selected = selected.or_else(|| rows.first().map(|r| r.session_id.clone()));
        self.table.update(cx, |state, cx| {
            let d = state.delegate_mut();
            d.checked.retain(|c| ids.contains(c));
            d.set_rows(rows);
            let sel_ix = selected.as_deref().and_then(|s| d.index_of(s));
            if let Some(ix) = sel_ix {
                state.set_selected_row(ix, cx);
            }
            state.refresh(cx);
        });
        self.select(selected, cx);
    }

    fn select(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.selected == id && self.detail.is_some() {
            return;
        }
        self.selected = id;
        let id = self.selected.clone();
        self.table.update(cx, |state, cx| {
            state.delegate_mut().selected = id;
            cx.notify();
        });
        self.detail = self.selected_row(cx).map(|r| {
            let read = r.file.as_deref().map(|f| tail(Path::new(f), LAST_LINES));
            match read {
                Some(Ok((n, last))) => Detail {
                    total_lines: Some(n),
                    last,
                },
                _ => Detail {
                    total_lines: None,
                    last: Vec::new(),
                },
            }
        });
        cx.notify();
    }

    fn selected_row(&self, cx: &App) -> Option<SessionSummary> {
        let id = self.selected.as_ref()?;
        self.table
            .read(cx)
            .delegate()
            .rows
            .iter()
            .find(|r| &r.session_id == id)
            .cloned()
    }

    /// The checked sessions, or the selected one when none is checked.
    fn to_mark(&self, cx: &App) -> Vec<String> {
        let d = self.table.read(cx).delegate();
        let mut ids: Vec<String> = d
            .rows
            .iter()
            .filter(|r| d.checked.contains(&r.session_id))
            .map(|r| r.session_id.clone())
            .collect();
        if ids.is_empty()
            && let Some(s) = &self.selected
        {
            ids.push(s.clone());
        }
        ids
    }

    pub fn mark_finished(&mut self, cx: &mut Context<Self>) {
        let ids = self.to_mark(cx);
        self.store.update(cx, |s, cx| s.mark_finished(ids, cx));
    }

    pub fn toggle_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.table.update(cx, |s, cx| {
                s.delegate_mut().toggle(&id);
                cx.notify();
            });
        }
    }

    /// J and K: the next or previous row.
    pub fn step_row(&mut self, by: isize, cx: &mut Context<Self>) {
        self.table.update(cx, |s, cx| {
            let n = s.delegate().rows.len() as isize;
            if n == 0 {
                return;
            }
            let cur = s.selected_row().map_or(-1, |i| i as isize);
            let next = (cur + by).clamp(0, n - 1) as usize;
            s.set_selected_row(next, cx);
            s.scroll_to_row(next, cx);
        });
    }

    pub fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.selected_row(cx) {
            open_anyway(&r, cx);
        }
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let p = SIGNOFF_DETAIL
            .sized(panel(t), cx)
            .h_full()
            .p(space::PANEL_PAD);
        let Some(r) = self.selected_row(cx) else {
            return p;
        };
        let subject = prompt(&r);
        let mut meta = div()
            .flex()
            .gap(px(24.))
            .text(Text::Data)
            .text_color(t.ink_muted);
        if let Some(s) = &r.started {
            meta = meta.child(number(
                "detail-started",
                t!("signoff.details_started", time = format::clock(s.value)).to_string(),
                Some(SourceRequest {
                    what: t!("common.started").to_string(),
                    subject: subject.clone(),
                    value: format::clock(s.value),
                    sources: s.sources.clone(),
                    marks: MARK_TIME,
                }),
                false,
                t,
            ));
        }
        if let Some(n) = self.detail.as_ref().and_then(|d| d.total_lines) {
            meta = meta
                .child(t!("signoff.details_lines", count = format::count(n.into())).to_string());
        }
        let mut body = div()
            .v_flex_col()
            .gap(px(4.))
            .child(div().text(Text::Heading).child(subject.clone()))
            .child(meta);
        if r.is_unparsed() {
            let v = r.unparsed_version().unwrap_or("?").to_string();
            body = body.child(div().pt(px(12.)).child(unknown_tag(
                t!("common.unparsed_version", version = v).to_string(),
                t,
            )));
        }
        if r.subagents.is_empty() && !r.is_unparsed() {
            body = body.child(
                div()
                    .pt(px(20.))
                    .v_flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text(Text::Body)
                            .child(t!("signoff.nosub_title").to_string()),
                    )
                    .child(
                        div()
                            .text(Text::Data)
                            .text_color(t.ink_muted)
                            .child(t!("signoff.nosub_body").to_string()),
                    ),
            );
        } else {
            let list = div()
                .pt(px(20.))
                .v_flex_col()
                .children(r.subagents.iter().map(|a| {
                    let name = format!("{} #{}", a.agent_type, a.ordinal);
                    let status = if a.finished {
                        div()
                            .text_color(t.ink_muted)
                            .child(t!("signoff.finished").to_string())
                    } else {
                        unknown_tag(t!("signoff.not_finished").to_string(), t)
                    };
                    div()
                        .id(("sub", a.agent))
                        .group(ROW_GROUP)
                        .h(px(29.))
                        .flex()
                        .items_center()
                        .text(Text::Body)
                        .child(div().flex_1().truncate().child(name.clone()))
                        .child(div().w(px(80.)).flex().justify_end().child(number(
                            ("sub-wall", a.agent),
                            format::duration(a.wall_ms.value),
                            Some(SourceRequest {
                                what: t!("time.wall").to_string(),
                                subject: name,
                                value: format::duration(a.wall_ms.value),
                                sources: a.wall_ms.sources.clone(),
                                marks: MARK_TIME,
                            }),
                            false,
                            t,
                        )))
                        .child(div().w(px(110.)).flex().justify_end().child(status))
                }));
            body = body.child(list);
        }
        if let Some(d) = &self.detail
            && !d.last.is_empty()
        {
            body = body
                .child(
                    div()
                        .pt(px(24.))
                        .child(heading(t!("signoff.last_lines"), t)),
                )
                .child(
                    div()
                        .pt(px(8.))
                        .v_flex_col()
                        .gap(px(6.))
                        .children(d.last.iter().map(|(n, line)| {
                            code(t)
                                .flex()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .w(px(34.))
                                        .flex_none()
                                        .text_color(t.ink_muted)
                                        .child(n.to_string()),
                                )
                                .child(div().flex_1().min_w_0().child(json_text(
                                    crate::widgets::clip(line, LINE_CHARS),
                                    &[],
                                    t,
                                )))
                        })),
                );
        }
        let row = r.clone();
        body = body.child(div().pt(px(24.)).child(button(
            "open-anyway",
            t!("signoff.open_anyway"),
            ButtonKind::Outline,
            true,
            t,
            move |_, _, cx| open_anyway(&row, cx),
        )));
        p.child(
            div()
                .id("detail-scroll")
                .size_full()
                .overflow_y_scroll()
                .child(body),
        )
    }
}

fn open_anyway(r: &SessionSummary, cx: &mut App) {
    nav::go(
        Page::Run {
            session_id: r.session_id.clone(),
            title: prompt(r),
            agent: None,
        },
        cx,
    );
}

trait VFlex {
    fn v_flex_col(self) -> Self;
}

impl VFlex for gpui::Div {
    fn v_flex_col(self) -> Self {
        self.flex().flex_col()
    }
}

impl Render for SignoffView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let marking = self.to_mark(cx).len();
        let checked = self.table.read(cx).delegate().checked.len();
        let label: SharedString = if checked > 0 {
            t!("signoff.mark_finished", count = checked).into()
        } else {
            t!("signoff.mark_finished_one").into()
        };
        let this = cx.entity();
        let toggle = {
            let this = this.clone();
            segmented(
                "solo",
                vec![
                    t!("signoff.shown").to_string(),
                    t!("signoff.hidden").to_string(),
                ],
                if self.show_solo { 0 } else { 1 },
                t,
                move |i, _, cx| {
                    this.update(cx, |v, cx| {
                        v.show_solo = i == 0;
                        v.reload(cx);
                    })
                },
            )
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .v_flex_col()
                    .child(
                        div()
                            .text(Text::Title)
                            .child(t!("signoff.title").to_string()),
                    )
                    .child(
                        div()
                            .text(Text::Data)
                            .text_color(t.ink_muted)
                            .child(t!("signoff.help").to_string()),
                    ),
            )
            .child(
                div()
                    .text(Text::Data)
                    .text_color(t.ink_muted)
                    .child(t!("signoff.without_subagents").to_string()),
            )
            .child(toggle)
            .child(button(
                "mark",
                label,
                ButtonKind::Primary,
                marking > 0,
                t,
                move |_, _, cx| this.update(cx, |v, cx| v.mark_finished(cx)),
            ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space::GAP)
            .child(header)
            .child(
                SIGNOFF_DETAIL.track(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(
                            SIGNOFF_DETAIL
                                .other(panel(t))
                                .h_full()
                                .child(DataTable::new(&self.table).bordered(false)),
                        )
                        .child(SIGNOFF_DETAIL.gap())
                        .child(self.render_detail(cx)),
                    px(0.),
                ),
            )
    }
}
