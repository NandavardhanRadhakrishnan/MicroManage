//! Runs (screen 09): every signed-off run, newest first, with its time split.
//! Unparsed runs are listed with their reason and count nothing.

use std::path::Path;
use std::sync::Arc;

use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, Stateful, StatefulInteractiveElement, Styled, Subscription, Window, div,
    px,
};
use gpui_component::table::{Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState};
use micromanage_core::overview::RunSummary;
use micromanage_core::parse::Unparsed;
use micromanage_core::source::{LineRef, Source, SourceRole, read_lines};
use rust_i18n::t;

use crate::format;
use crate::nav::{self, MARK_TIME, MARK_TOKENS, Page, SourceRequest};
use crate::store::{Changed, Store};
use crate::theme::{Text, TextStyle, panel, space, tokens};
use crate::widgets::{
    ButtonKind, ROW_GROUP, button, code, json_text, legend, number, split_bar, unknown_tag,
};

const COLS: [(&str, f32, bool); 7] = [
    ("signoff.first_prompt", 430., false),
    ("common.project", 120., false),
    ("common.started", 140., false),
    ("time.wall", 100., true),
    ("runs.where_time_went", 330., false),
    ("tokens.total", 130., true),
    ("tokens.estimate", 80., true),
];

pub struct Rows {
    /// The rows in core's order: newest start first.
    base: Vec<RunSummary>,
    /// The rows as shown, after the user's sort.
    rows: Vec<RunSummary>,
    /// The longest wall time shown, so every bar uses one scale.
    scale_ms: i64,
    /// The unparsed run whose reason is open, by session id.
    reason: Option<String>,
    /// The selected run, by session id.
    selected: Option<String>,
    sort: Option<(usize, ColumnSort)>,
}

impl Rows {
    fn set_rows(&mut self, rows: Vec<RunSummary>) {
        self.base = rows;
        self.apply_sort();
    }

    fn apply_sort(&mut self) {
        let mut rows = self.base.clone();
        if let Some((col, dir)) = self.sort {
            let wall = |r: &RunSummary| r.split.as_ref().map(|s| s.value.wall_ms);
            let tokens = |r: &RunSummary| r.tokens.as_ref().map(|t| t.value.total());
            let dollars =
                |r: &RunSummary| r.estimate.filter(|e| e.unpriced == 0).map(|e| e.dollars);
            rows.sort_by(|a, b| {
                let o = match col {
                    0 => prompt(a).to_lowercase().cmp(&prompt(b).to_lowercase()),
                    1 => a.session.project_name.cmp(&b.session.project_name),
                    2 => started(a).cmp(&started(b)),
                    3 | 4 => wall(a).cmp(&wall(b)),
                    5 => tokens(a).cmp(&tokens(b)),
                    _ => dollars(a)
                        .partial_cmp(&dollars(b))
                        .unwrap_or(std::cmp::Ordering::Equal),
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

    fn index_of(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|r| r.session.session_id == id)
    }

    fn reason_row(&self) -> Option<&RunSummary> {
        let id = self.reason.as_deref()?;
        self.rows.iter().find(|r| r.session.session_id == id)
    }
}

fn started(r: &RunSummary) -> Option<i64> {
    r.session.started.as_ref().map(|t| t.value)
}

fn prompt(r: &RunSummary) -> String {
    r.session
        .first_prompt
        .as_ref()
        .map(|p| format::one_line(&p.value).to_string())
        .unwrap_or_else(|| r.session.session_id.clone())
}

impl TableDelegate for Rows {
    fn columns_count(&self, _: &App) -> usize {
        COLS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let (key, w, right) = COLS[col_ix];
        let c = Column::new(col_ix.to_string(), t!(key).to_string()).width(px(w));
        // Core lists the newest start first.
        let c = if col_ix == 2 {
            c.descending()
        } else {
            c.sortable()
        };
        if right { c.text_right() } else { c }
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
        let row = div().id(("runs-row", row_ix)).group(ROW_GROUP);
        let id = self.rows.get(row_ix).map(|r| r.session.session_id.as_str());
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
        let right = |e: gpui::AnyElement| div().w_full().flex().justify_end().child(e);
        let req = |what: &str, value: String, sources: &[Source]| SourceRequest {
            what: t!(what).to_string(),
            subject: subject.clone(),
            value,
            sources: sources.to_vec(),
            marks: if what == "tokens.total" {
                MARK_TOKENS
            } else {
                MARK_TIME
            },
        };
        match col_ix {
            0 => div()
                .truncate()
                .text(Text::Body)
                .child(subject.clone())
                .into_any_element(),
            1 => div()
                .truncate()
                .text_color(t.ink_muted)
                .child(r.session.project_name.clone())
                .into_any_element(),
            2 => match &r.session.started {
                Some(s) => {
                    let v = format::day_time(s.value);
                    number(
                        ("runs-start", row_ix),
                        v.clone(),
                        Some(req("common.started", v, &s.sources)),
                        false,
                        t,
                    )
                }
                None => div().into_any_element(),
            },
            3 => match &r.split {
                Some(s) => {
                    let v = format::duration(s.value.wall_ms);
                    right(number(
                        ("runs-wall", row_ix),
                        v.clone(),
                        Some(req("time.wall", v, &s.sources)),
                        false,
                        t,
                    ))
                    .into_any_element()
                }
                None => div().into_any_element(),
            },
            4 => match &r.split {
                Some(s) => div()
                    .id(("runs-bar", row_ix))
                    .w_full()
                    .cursor_pointer()
                    .child(split_bar(&s.value, self.scale_ms, 12., t))
                    .on_click({
                        let r = req(
                            "runs.where_time_went",
                            format::duration(s.value.wall_ms),
                            &s.sources,
                        );
                        move |_, _, cx| nav::open_source(r.clone(), cx)
                    })
                    .into_any_element(),
                None => {
                    let v = r.session.unparsed_version().unwrap_or("?").to_string();
                    let id = r.session.session_id.clone();
                    div()
                        .id(("runs-unparsed", row_ix))
                        .flex()
                        .cursor_pointer()
                        .child(unknown_tag(
                            t!("common.unparsed_version", version = v).to_string(),
                            t,
                        ))
                        .on_click(cx.listener(move |state, _, _, cx| {
                            let d = state.delegate_mut();
                            d.reason = if d.reason.as_ref() == Some(&id) {
                                None
                            } else {
                                Some(id.clone())
                            };
                            cx.emit(TableEvent::SelectRow(row_ix));
                            cx.notify();
                        }))
                        .into_any_element()
                }
            },
            5 => match &r.tokens {
                Some(tk) => {
                    let v = format::count(tk.value.total());
                    right(number(
                        ("runs-tokens", row_ix),
                        v.clone(),
                        Some(req("tokens.total", v, &tk.sources)),
                        false,
                        t,
                    ))
                    .into_any_element()
                }
                None => right(
                    div()
                        .text_color(t.ink_muted)
                        .child(t!("common.not_counted").to_string())
                        .into_any_element(),
                )
                .into_any_element(),
            },
            _ => match r.estimate {
                // A partial estimate is not shown: some responses had no price.
                Some(e) if e.unpriced == 0 => right(
                    div()
                        .text_color(t.ink_muted)
                        .child(format::dollars(e.dollars))
                        .into_any_element(),
                )
                .into_any_element(),
                _ => div().into_any_element(),
            },
        }
    }
}

pub struct RunsView {
    store: Entity<Store>,
    table: Entity<TableState<Rows>>,
    /// `None` shows every project.
    project: Option<String>,
    _subs: Vec<Subscription>,
}

impl RunsView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rows = Rows {
            base: Vec::new(),
            rows: Vec::new(),
            scale_ms: 1,
            reason: None,
            selected: None,
            sort: Some((2, ColumnSort::Descending)),
        };
        let table = cx.new(|cx| {
            TableState::new(rows, window, cx)
                .col_movable(false)
                .col_selectable(false)
        });
        let subs = vec![
            cx.subscribe(&store, |this, _, _: &Changed, cx| this.reload(cx)),
            cx.subscribe(&table, |_, table, e: &TableEvent, cx| {
                if let TableEvent::SelectRow(ix) = e {
                    let ix = *ix;
                    table.update(cx, |s, cx| {
                        let d = s.delegate_mut();
                        d.selected = d.rows.get(ix).map(|r| r.session.session_id.clone());
                        cx.notify();
                    });
                }
                if let TableEvent::DoubleClickedRow(ix) = e
                    && let Some(r) = table.read(cx).delegate().rows.get(*ix).cloned()
                    && r.split.is_some()
                {
                    open_run(&r, cx);
                }
            }),
            // A sort moves rows; keep the table's selected row on the same run.
            cx.observe(&table, |_, table, cx| {
                let (now, want) = {
                    let s = table.read(cx);
                    let d = s.delegate();
                    let want = d.selected.as_deref().and_then(|id| d.index_of(id));
                    (s.selected_row(), want)
                };
                if let Some(want) = want
                    && now != Some(want)
                {
                    table.update(cx, |s, cx| s.set_selected_row(want, cx));
                }
                cx.notify();
            }),
        ];
        let mut v = RunsView {
            store,
            table,
            project: None,
            _subs: subs,
        };
        v.reload(cx);
        v
    }

    fn projects(&self, cx: &App) -> Vec<String> {
        let mut p: Vec<String> = self
            .store
            .read(cx)
            .snapshot
            .runs
            .iter()
            .map(|r| r.session.project_name.clone())
            .collect();
        p.sort();
        p.dedup();
        p
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<RunSummary> = self
            .store
            .read(cx)
            .snapshot
            .runs
            .iter()
            .filter(|r| {
                self.project
                    .as_ref()
                    .is_none_or(|p| &r.session.project_name == p)
            })
            .cloned()
            .collect();
        let scale_ms = rows
            .iter()
            .filter_map(|r| r.split.as_ref().map(|s| s.value.wall_ms))
            .max()
            .unwrap_or(1);
        self.table.update(cx, |state, cx| {
            let d = state.delegate_mut();
            d.set_rows(rows);
            d.scale_ms = scale_ms;
            state.refresh(cx);
        });
        cx.notify();
    }

    /// Steps the project filter: all, then each project in name order.
    fn step_project(&mut self, by: isize, cx: &mut Context<Self>) {
        let p = self.projects(cx);
        let n = p.len() as isize + 1;
        let cur = self
            .project
            .as_ref()
            .and_then(|x| p.iter().position(|y| y == x))
            .map_or(0, |i| i as isize + 1);
        let next = (cur + by).rem_euclid(n);
        self.project = (next > 0).then(|| p[(next - 1) as usize].clone());
        self.reload(cx);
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
        let state = self.table.read(cx);
        if let Some(r) = state
            .selected_row()
            .and_then(|ix| state.delegate().rows.get(ix))
            && r.split.is_some()
        {
            let r = r.clone();
            open_run(&r, cx);
        }
    }

    fn render_reason(&self, u: Unparsed, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let line_text = read_lines(Path::new(&*u.file))
            .ok()
            .and_then(|l| l.get(u.line.saturating_sub(1) as usize).cloned());
        let file: Arc<str> = u.file.clone();
        let src = Source {
            at: LineRef {
                file: file.clone(),
                line: u.line.max(1),
            },
            role: SourceRole::Counted,
        };
        let reason = u.reason.clone();
        let view = SourceRequest {
            what: t!("runs.unparsed_title").to_string(),
            subject: format::short_path(
                &file,
                crate::store::home_dir().as_deref().and_then(|h| h.to_str()),
            ),
            value: t!("runs.unparsed_line", line = u.line).to_string(),
            sources: vec![src],
            marks: &[],
        };
        panel(t)
            .border_dashed()
            .border_color(t.fill_hl)
            .p(space::PANEL_PAD)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text(Text::Heading)
                    .child(t!("runs.unparsed_title").to_string()),
            )
            .child(div().text(Text::Body).child(reason.clone()))
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(button(
                        "view-transcript",
                        t!("common.view_transcript"),
                        ButtonKind::Outline,
                        true,
                        t,
                        move |_, _, cx| nav::open_source(view.clone(), cx),
                    ))
                    .child(button(
                        "copy-reason",
                        t!("runs.copy_reason"),
                        ButtonKind::Outline,
                        true,
                        t,
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(reason.clone()))
                        },
                    )),
            )
            .children(line_text.map(|l| {
                code(t)
                    .flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .text_color(t.ink_muted)
                            .child(t!("runs.unparsed_line", line = u.line).to_string()),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(json_text(
                        crate::widgets::clip(&l, 600),
                        &[],
                        t,
                    )))
            }))
    }
}

fn open_run(r: &RunSummary, cx: &mut App) {
    nav::go(
        Page::Run {
            session_id: r.session.session_id.clone(),
            title: prompt(r),
        },
        cx,
    );
}

impl Render for RunsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let all = &self.store.read(cx).snapshot.runs;
        let unparsed = all.iter().filter(|r| r.split.is_none()).count();
        let parsed = all.len() - unparsed;
        let label = self
            .project
            .clone()
            .unwrap_or_else(|| t!("common.all_projects").to_string());
        let this = cx.entity();
        let step = |id: &'static str, glyph: &'static str, by: isize| {
            let this = this.clone();
            div()
                .id(id)
                .w(px(28.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(t.trace)
                .child(glyph)
                .on_click(move |_, _, cx| this.update(cx, |v, cx| v.step_project(by, cx)))
        };
        let filter = div()
            .h(px(32.))
            .flex()
            .border_1()
            .border_color(t.ink)
            .bg(t.board)
            .child(step("proj-prev", "◂", -1))
            .child(
                div()
                    .px(px(12.))
                    .border_l_1()
                    .border_r_1()
                    .border_color(t.ink)
                    .flex()
                    .items_center()
                    .text(Text::Body)
                    .child(label),
            )
            .child(step("proj-next", "▸", 1));
        let reason = {
            let state = self.table.read(cx);
            let d = state.delegate();
            d.reason_row()
                .and_then(|r| r.session.unparsed.first().cloned())
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space::GAP)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().text(Text::Title).child(t!("runs.title").to_string()))
                            .child(
                                div().text(Text::Data).text_color(t.ink_muted).child(
                                    t!("runs.summary", parsed = parsed, unparsed = unparsed)
                                        .to_string(),
                                ),
                            ),
                    )
                    .child(legend(t))
                    .child(filter),
            )
            .child(
                panel(t)
                    .flex_1()
                    .min_h_0()
                    .child(DataTable::new(&self.table).bordered(false)),
            )
            .children(reason.map(|u| self.render_reason(u, cx)))
    }
}
