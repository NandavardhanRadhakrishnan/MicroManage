//! The Tool outputs tab of the Agents page (T-60, `tool-outputs.md`): for
//! the agent group in view, per tool, how many outputs it returned, their
//! size and the share of their new values referenced later.
//!
//! Every number comes from core: the index stores one summary per output and
//! `tool_rollup` adds them up. This file reads them off the UI thread, keeps
//! the last result on screen until the next is in, and places it.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollStrategy, StatefulInteractiveElement, Styled, Subscription, Task,
    UniformListScrollHandle, Window, canvas, div, px, relative,
};
use gpui_component::table::{DataTable, TableEvent, TableState};
use micromanage_core::history::{RunRow, version_marks};
use micromanage_core::index::{OutputStatus, StoredOutput};
use micromanage_core::source::Source;
use micromanage_core::time::Ts;
use micromanage_core::tool_rollup::{
    Progress, Rollup, ToolRow, covered, lines_of, output_lines, progress, rollup,
};
use rust_i18n::t;

use crate::format;
use crate::lifetime_items::hint_note;
use crate::nav;
use crate::pane::TOOLS_DETAIL;
use crate::store::{Store, home_dir};
use crate::theme::{Text, TextStyle, Tokens, tokens};
use crate::tool_charts::outcome_mark;
use crate::tool_detail::{DetailState, DetailTab, OutputKey};
use crate::tool_table::{ALL_WIDTH, ToolRows, columns};
use crate::widgets::{segmented, unknown_tag};

/// How often the counts are read again while transcripts are summarised.
const POLL: Duration = Duration::from_secs(2);

/// What the Agents page has in view.
#[derive(Debug, Clone, Default)]
pub struct ToolScope {
    /// The agent picker's label, for texts.
    pub group: String,
    pub project: Option<String>,
    /// The rows in view.
    pub runs: Vec<RunRow>,
    /// Some while runs are selected on the heatmap.
    pub selected: Option<Vec<RunRow>>,
    /// Each session's title, its first prompt, by session id.
    pub titles: Arc<HashMap<String, String>>,
}

impl ToolScope {
    /// The runs the view counts.
    fn counted(&self, use_selected: bool) -> &[RunRow] {
        match &self.selected {
            Some(s) if use_selected => s,
            _ => &self.runs,
        }
    }
}

/// Which files the view counts: those of the runs in scope, or of the
/// selected ones.
fn files_in(scope: &ToolScope, use_selected: bool) -> HashSet<String> {
    (scope.counted(use_selected).iter())
        .map(|r| r.file.clone())
        .collect()
}

/// The status line's text, and the failed count when any file failed.
fn status_text(p: &Progress) -> (String, Option<String>) {
    let line = if p.done == p.total {
        t!("tools.done", count = format::count(p.total as u64))
    } else {
        t!(
            "tools.progress",
            done = format::count(p.done as u64),
            total = format::count(p.total as u64)
        )
    };
    let failed = match p.failed.len() {
        0 => None,
        1 => Some(t!("tools.failed_one").to_string()),
        n => Some(t!("tools.failed", count = format::count(n as u64)).to_string()),
    };
    (line.to_string(), failed)
}

/// The index as last read.
pub(crate) struct Read {
    pub outputs: Vec<StoredOutput>,
    pub status: Vec<OutputStatus>,
}

/// What to do next: read the index, count a read, or nothing yet.
pub(crate) enum Next {
    Read,
    Count(Arc<Read>),
    Wait,
}

/// The order of reads and counts. A read and a count run as two tasks, so
/// counting for a new scope never stops a read under way, and a read is
/// counted for the scope in view when it lands.
#[derive(Default)]
pub(crate) struct Loads {
    /// The last read, which a new scope is counted from.
    pub read: Option<Arc<Read>>,
    /// A read is under way.
    pub reading: bool,
}

impl Loads {
    /// The tab came on, the index changed while it is on, or a poll fired.
    pub fn want_read(&mut self) -> Next {
        self.reading = true;
        Next::Read
    }

    /// The index changed while the tab is off: the last read is old.
    pub fn forget(&mut self) {
        self.read = None;
    }

    /// The scope changed: count the last read, else wait for the read under
    /// way, else start one when the tab is on.
    pub fn recount(&mut self, on: bool) -> Next {
        match &self.read {
            Some(r) => Next::Count(r.clone()),
            None if self.reading || !on => Next::Wait,
            None => self.want_read(),
        }
    }

    pub fn landed(&mut self, read: Arc<Read>) -> Next {
        self.reading = false;
        self.read = Some(read.clone());
        Next::Count(read)
    }

    pub fn failed(&mut self) {
        self.reading = false;
    }
}

/// The lines behind every number of one tool row. They are made once per
/// count, off the UI thread, so a frame only clones pointers.
#[derive(Default)]
pub(crate) struct RowLines {
    pub all: Arc<[Source]>,
    /// In the order of [`ToolRow::by_outcome`].
    pub outcome: [Arc<[Source]>; 4],
    pub json: Arc<[Source]>,
    pub median: Arc<[Source]>,
    pub weeks: Vec<Arc<[Source]>>,
    /// In the order of the row's fields.
    pub fields: Vec<Arc<[Source]>>,
}

impl RowLines {
    fn of(row: &ToolRow, lines: &[Source]) -> Self {
        let of = |ids: &[usize]| Arc::from(lines_of(ids, lines));
        RowLines {
            all: of(&row.outputs),
            outcome: row.by_outcome.each_ref().map(|ids| of(ids)),
            json: of(&row.json_outputs),
            median: of(row.median_output.as_slice()),
            weeks: row.weeks.iter().map(|w| of(&w.outputs)).collect(),
            fields: row.fields.iter().map(|f| of(&f.outputs)).collect(),
        }
    }
}

/// What the view shows for its scope.
pub(crate) struct Shown {
    pub read: Arc<Read>,
    pub rollup: Rollup,
    pub progress: Progress,
    /// Runs counted whose transcript is summarised, of all of them.
    pub covered: (usize, usize),
    /// Some run counted made a tool call.
    pub any_calls: bool,
    /// The Claude Code version of the newest run counted, if it says.
    pub newest_version: Option<String>,
    /// Definition changes of the runs counted, for the weekly charts.
    pub marks: Vec<(Ts, String)>,
    /// Each output's line, in the order of the read's outputs.
    pub lines: Vec<Source>,
    /// The lines behind each row's numbers, by tool; `None` is All tools.
    pub row_lines: HashMap<Option<String>, RowLines>,
}

impl Shown {
    pub fn lines_for(&self, tool: &Option<String>) -> &RowLines {
        static NONE: std::sync::OnceLock<RowLines> = std::sync::OnceLock::new();
        (self.row_lines.get(tool)).unwrap_or_else(|| NONE.get_or_init(RowLines::default))
    }

    /// One output's line.
    pub fn line_of(&self, i: usize) -> Arc<[Source]> {
        Arc::from([self.lines[i].clone()])
    }
}

fn compute(read: Arc<Read>, scope: &ToolScope, use_selected: bool) -> Shown {
    let files = files_in(scope, use_selected);
    let counted = scope.counted(use_selected);
    let runs: Vec<&RunRow> = counted.iter().collect();
    let newest = counted.iter().filter(|r| r.claude_code.is_some());
    let rollup = rollup(&read.outputs, |o| files.contains(&o.path));
    let lines = output_lines(&read.outputs);
    let row_lines = (std::iter::once(&rollup.all).chain(&rollup.tools))
        .map(|r| (r.tool.clone(), RowLines::of(r, &lines)))
        .collect();
    Shown {
        rollup,
        lines,
        row_lines,
        progress: progress(&read.status, scope.project.as_deref()),
        covered: covered(&read.status, &runs),
        any_calls: counted.iter().any(|r| !r.tool_counts.is_empty()),
        newest_version: newest
            .max_by_key(|r| (r.start, &r.session_id, r.agent))
            .and_then(|r| r.claude_code.clone()),
        marks: version_marks(&runs),
        read,
    }
}

pub struct ToolOutputsView {
    store: Entity<Store>,
    pub(crate) scope: Arc<ToolScope>,
    /// What the detail pane has open.
    pub(crate) detail: DetailState,
    /// Runs: Selected is on.
    use_selected: bool,
    /// The tab is on screen; only then is the index read.
    on: bool,
    loads: Loads,
    shown: Option<Arc<Shown>>,
    error: Option<String>,
    failed_open: bool,
    table: Entity<TableState<ToolRows>>,
    /// The table's width in the last frame, for its columns.
    table_width: Rc<Cell<f32>>,
    /// The weekly chart's width in the last frame, for its counts.
    pub(crate) week_width: Rc<Cell<f32>>,
    pub(crate) outputs_scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
    /// The read under way. Apart from `_count`, so a count never stops it.
    _read: Option<Task<()>>,
    _count: Option<Task<()>>,
    _poll: Option<Task<()>>,
}

impl ToolOutputsView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let table = cx.new(|cx| {
            TableState::new(ToolRows::new(), window, cx)
                .col_movable(false)
                .col_selectable(false)
        });
        let subs = vec![cx.subscribe(&table, |this, table, e: &TableEvent, cx| {
            if let TableEvent::SelectRow(ix) = e {
                let ix = *ix;
                table.update(cx, |s, _| {
                    let d = s.delegate_mut();
                    if let Some(r) = d.rows.get(ix) {
                        d.selected = r.tool.clone();
                    }
                });
                this.tool_changed(cx);
            }
        })];
        ToolOutputsView {
            store,
            scope: Arc::new(ToolScope::default()),
            detail: DetailState::default(),
            use_selected: false,
            on: false,
            loads: Loads::default(),
            shown: None,
            error: None,
            failed_open: false,
            table,
            table_width: Rc::new(Cell::new(ALL_WIDTH)),
            week_width: Rc::new(Cell::new(400.)),
            outputs_scroll: UniformListScrollHandle::new(),
            _subs: subs,
            _read: None,
            _count: None,
            _poll: None,
        }
    }

    /// New counts are in.
    fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        let shown = Arc::new(shown);
        self.shown = Some(shown.clone());
        let label = self.scope.group.clone();
        self.table.update(cx, |s, cx| {
            s.delegate_mut().set(shown, label);
            s.refresh(cx);
        });
        cx.notify();
    }

    /// The tool in the detail pane changed.
    fn tool_changed(&mut self, cx: &mut Context<Self>) {
        self.detail = DetailState::default();
        cx.notify();
    }

    /// The tool in the detail pane, or All tools.
    fn selected_tool<'a>(&self, s: &'a Shown, cx: &Context<Self>) -> &'a ToolRow {
        let sel = &self.table.read(cx).delegate().selected;
        (s.rollup.tools.iter())
            .find(|t| t.tool.as_ref() == sel.as_ref())
            .unwrap_or(&s.rollup.all)
    }

    /// A click on an output selects it; a double click opens it in Lifetime.
    pub(crate) fn press_output(&mut self, key: OutputKey, double: bool, cx: &mut Context<Self>) {
        self.detail.output = Some(key);
        if double {
            self.open(cx);
        }
        cx.notify();
    }

    /// The list under the detail pane's tabs is shown: Outputs, or a list
    /// with no tabs.
    fn outputs_listed(&self, row: &ToolRow) -> bool {
        row.tool.is_none() || row.json_outputs.is_empty() || self.detail.tab == DetailTab::Outputs
    }

    /// `[` and `]`: Fields or Outputs.
    pub fn switch_tab(&mut self, cx: &mut Context<Self>) {
        self.detail.tab = match self.detail.tab {
            DetailTab::Fields => DetailTab::Outputs,
            DetailTab::Outputs => DetailTab::Fields,
        };
        self.detail.output = None;
        cx.notify();
    }

    /// J and K: the next or previous output once one is selected, else the
    /// next or previous tool.
    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if let (Some(key), Some(s)) = (self.detail.output.clone(), self.shown.clone()) {
            let row = self.selected_tool(&s, cx);
            let at = key.position(&row.outputs, &s.read.outputs);
            if let (true, Some(k)) = (self.outputs_listed(row), at) {
                let last = row.outputs.len() as isize - 1;
                let next = (k as isize + by).clamp(0, last) as usize;
                self.detail.output = Some(OutputKey::of(&s.read.outputs[row.outputs[next]]));
                self.outputs_scroll
                    .scroll_to_item(next, ScrollStrategy::Nearest);
                cx.notify();
                return;
            }
        }
        self.table.update(cx, |s, cx| {
            let d = s.delegate_mut();
            let n = d.rows.len() as isize;
            if n == 0 {
                return;
            }
            let next = (d.selected_row() as isize + by).clamp(0, n - 1) as usize;
            d.selected = d.rows[next].tool.clone();
            s.set_selected_row(next, cx);
            s.scroll_to_row(next, cx);
        });
        self.tool_changed(cx);
    }

    /// Enter: the selected output opens in Lifetime. A selected tool is
    /// already in the detail pane.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.shown.clone() else { return };
        let row = self.selected_tool(&s, cx);
        if let Some(page) = self.output_page(&s, row) {
            nav::go(page, cx);
        }
    }

    /// Esc: clears the selected output, then goes back to All tools. False
    /// when there was neither.
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.detail.output.take().is_some() {
            cx.notify();
            return true;
        }
        let was = self.table.read(cx).delegate().selected.is_some();
        if was {
            self.table.update(cx, |s, cx| {
                s.delegate_mut().selected = None;
                s.set_selected_row(0, cx);
                s.scroll_to_row(0, cx);
            });
            self.tool_changed(cx);
        }
        was
    }

    /// The Agents page's rows or selection changed. The counts are made
    /// again from what was last read.
    pub fn set_scope(&mut self, scope: ToolScope, cx: &mut Context<Self>) {
        if scope.selected.is_none() {
            self.use_selected = false;
        }
        self.scope = Arc::new(scope);
        self.recompute(cx);
    }

    /// The tab was shown or hidden.
    pub fn set_on(&mut self, on: bool, cx: &mut Context<Self>) {
        self.on = on;
        if on {
            let next = self.loads.want_read();
            self.next(next, cx);
        } else {
            self._poll = None;
        }
    }

    /// The index changed: read it again when the tab is on, else on show.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.on {
            let next = self.loads.want_read();
            self.next(next, cx);
        } else {
            self.loads.forget();
        }
    }

    fn recompute(&mut self, cx: &mut Context<Self>) {
        let next = self.loads.recount(self.on);
        self.next(next, cx);
    }

    fn next(&mut self, next: Next, cx: &mut Context<Self>) {
        match next {
            Next::Read => self.read(cx),
            Next::Count(read) => self.count(read, cx),
            Next::Wait => {}
        }
    }

    /// Counts a read for the scope in view.
    fn count(&mut self, read: Arc<Read>, cx: &mut Context<Self>) {
        let (scope, sel) = (self.scope.clone(), self.use_selected);
        let work = cx
            .background_executor()
            .spawn(async move { compute(read, &scope, sel) });
        self._count = Some(cx.spawn(async move |this, cx| {
            let shown = work.await;
            this.update(cx, |v, cx| v.show(shown, cx)).ok();
        }));
    }

    /// Reads the summaries and the files' status. When the read lands it is
    /// counted, and read again later while the pass is under way.
    fn read(&mut self, cx: &mut Context<Self>) {
        let index = self.store.read(cx).index();
        let work = cx.background_executor().spawn(async move {
            let failed = |e: String| t!("error.index", detail = e).to_string();
            let index = index.ok_or_else(|| t!("run.missing").to_string())?;
            // The lock is held only while the tables are read.
            let idx = index.lock().map_err(|e| failed(e.to_string()))?;
            Ok::<_, String>(Read {
                outputs: idx.tool_outputs().map_err(|e| failed(e.to_string()))?,
                status: idx.output_status().map_err(|e| failed(e.to_string()))?,
            })
        });
        self._read = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |v, cx| {
                match result {
                    Ok(read) => {
                        let p = progress(&read.status, v.scope.project.as_deref());
                        v.error = None;
                        let next = v.loads.landed(Arc::new(read));
                        v.next(next, cx);
                        if p.done < p.total && v.on {
                            v.poll(cx);
                        }
                    }
                    Err(e) => {
                        v.loads.failed();
                        v.error = Some(e);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(POLL);
        self._poll = Some(cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |v, cx| {
                if v.on {
                    let next = v.loads.want_read();
                    v.next(next, cx);
                }
            })
            .ok();
        }));
    }

    fn pick_runs(&mut self, selected: bool, cx: &mut Context<Self>) {
        if self.use_selected != selected {
            self.use_selected = selected;
            self.recompute(cx);
        }
    }

    // ---- rendering ----------------------------------------------------------

    fn render_status(&self, s: &Shown, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let mut labels = vec![
            t!(
                "tools.scope_all",
                count = format::count(self.scope.runs.len() as u64)
            )
            .to_string(),
        ];
        if let Some(sel) = &self.scope.selected {
            labels.push(t!("tools.scope_sel", count = format::count(sel.len() as u64)).to_string());
        }
        let this = cx.entity().downgrade();
        let runs = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .text(Text::Data)
            .child(t!("tools.runs").to_string())
            .child(segmented(
                "tools-runs",
                labels,
                usize::from(self.use_selected),
                t,
                move |i, _, cx| {
                    this.update(cx, |v, cx| v.pick_runs(i == 1, cx)).ok();
                },
            ));
        let p = &s.progress;
        let (line, failed) = status_text(p);
        let bar = (p.done < p.total).then(|| progress_bar(p, t));
        let failed = failed.map(|f| {
            unknown_tag(f, t)
                .id("tools-failed")
                .cursor_pointer()
                .on_click(cx.listener(|v, _, _, cx| {
                    v.failed_open = !v.failed_open;
                    cx.notify();
                }))
        });
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(runs)
            .child(div().flex_1())
            .children(bar)
            .child(div().text(Text::Data).child(line))
            .children(failed)
            .child(hint_note(t))
            .into_any_element()
    }

    /// The notices under the status line: what is not summarised yet, the
    /// files that failed, and runs that did not record the prompt.
    fn render_notices(&self, s: &Shown, t: &Tokens) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let p = &s.progress;
        if p.done < p.total {
            let text = t!(
                "tools.partial",
                runs = format::count(s.covered.0 as u64),
                total = format::count(s.covered.1 as u64),
                agent = self.scope.group.clone()
            );
            out.push(notice(t).child(text.to_string()).into_any_element());
        }
        if self.failed_open && !p.failed.is_empty() {
            let home = home_dir().and_then(|h| h.to_str().map(str::to_string));
            let line = |(path, error): &(String, String)| {
                div()
                    .flex()
                    .gap(px(10.))
                    .text(Text::Data)
                    .child(
                        div()
                            .flex_none()
                            .child(format::short_path(path, home.as_deref())),
                    )
                    .child(div().min_w_0().text_color(t.ink_muted).child(error.clone()))
            };
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .p(px(10.))
                    .border_1()
                    .border_dashed()
                    .border_color(t.fill_hl)
                    .child(
                        div()
                            .text(Text::Caption)
                            .text_color(t.readout)
                            .child(t!("tools.failed_h").to_string().to_uppercase()),
                    )
                    .children(p.failed.iter().map(line))
                    .into_any_element(),
            );
        }
        let all = &s.rollup.all;
        if !all.outputs.is_empty() && all.outcomes.not_known == all.outputs.len() {
            let version = s.newest_version.clone().unwrap_or_default();
            out.push(
                notice(t)
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text(Text::Heading)
                            .child(t!("tools.old_title").to_string()),
                    )
                    .child(t!("tools.old_body", version = version).to_string())
                    .into_any_element(),
            );
        }
        out
    }

    fn render_empty(&self, t: &Tokens) -> AnyElement {
        let body = t!(
            "tools.empty_body",
            agent = self.scope.group.clone(),
            count = format::count(self.scope.counted(self.use_selected).len() as u64)
        );
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .max_w(px(560.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text(Text::Title)
                            .child(t!("tools.empty_title").to_string()),
                    )
                    .child(
                        div()
                            .text(Text::Body)
                            .text_color(t.ink_muted)
                            .child(body.to_string()),
                    ),
            )
            .into_any_element()
    }

    /// The tool table and the detail pane.
    fn render_body(&self, s: &Arc<Shown>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let cols = columns(self.table_width.get());
        self.table.update(cx, |s, cx| {
            if s.delegate_mut().set_cols(cols) {
                // The table's refresh rebuilds its columns but does not
                // mark it for drawing, so it would draw the old ones.
                s.refresh(cx);
                cx.notify();
            }
        });
        let width = self.table_width.clone();
        let view = cx.entity_id();
        let measure = canvas(
            move |b, window, _| {
                let w = f32::from(b.size.width);
                if (width.get() - w).abs() > 0.5 {
                    width.set(w);
                    // Mid-draw, a notify or a refresh is dropped; redraw the
                    // view on the next frame.
                    window.on_next_frame(move |_, cx| cx.notify(view));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let left = TOOLS_DETAIL
            .other(div())
            .h_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(measure)
                    .child(DataTable::new(&self.table).bordered(false)),
            )
            .child(outcome_legend(t))
            .child(
                div()
                    .max_w(px(640.))
                    .text(Text::Caption)
                    .text_color(t.ink_muted)
                    .child(t!("tools.rule").to_string()),
            );
        let row = self.selected_tool(s, cx);
        let detail = self.render_detail(s, row, cx);
        let right = TOOLS_DETAIL
            .sized(div(), cx)
            .h_full()
            .min_h_0()
            .child(detail);
        TOOLS_DETAIL
            .track(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(left)
                    .child(TOOLS_DETAIL.gap())
                    .child(right),
                px(0.),
            )
            .into_any_element()
    }
}

/// The four outcomes, with their looks.
fn outcome_legend(t: &Tokens) -> impl IntoElement {
    let keys = [
        "tools.oc_ref",
        "tools.oc_none",
        "tools.oc_nothing",
        "tools.oc_unknown",
    ];
    div()
        .flex()
        .flex_wrap()
        .gap(px(18.))
        .text(Text::Caption)
        .children(keys.into_iter().enumerate().map(|(i, k)| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(outcome_mark(i, t).size(px(10.)))
                .child(t!(k).to_string())
        }))
}

/// A filled amber box with a line of text.
fn notice(t: &Tokens) -> gpui::Div {
    div()
        .px(px(10.))
        .py(px(8.))
        .border_1()
        .border_color(t.fill_hl)
        .bg(t.soft_hl)
        .text(Text::Data)
}

/// How many transcripts are summarised, of all, as a bar.
fn progress_bar(p: &Progress, t: &Tokens) -> impl IntoElement {
    let share = p.done as f32 / p.total.max(1) as f32;
    div()
        .w(px(150.))
        .h(px(5.))
        .flex_none()
        .bg(t.rule)
        .child(div().h_full().w(relative(share)).bg(t.ink))
}

impl Render for ToolOutputsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let page = div()
            .id("tool-outputs")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.));
        if let Some(e) = &self.error {
            return page
                .child(
                    div()
                        .text(Text::Body)
                        .text_color(t.ink_muted)
                        .child(e.clone()),
                )
                .into_any_element();
        }
        let Some(s) = self.shown.clone() else {
            return page.into_any_element();
        };
        let status = self.render_status(&s, cx);
        let notices = self.render_notices(&s, t);
        let body = if s.rollup.all.outputs.is_empty() && !s.any_calls {
            self.render_empty(t)
        } else {
            self.render_body(&s, cx)
        };
        page.child(status)
            .children(notices)
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(file: &str) -> RunRow {
        let mut r = crate::agents::tests::row(&[]);
        r.file = file.into();
        r
    }

    #[test]
    fn status_says_done_or_how_far() {
        let done = Progress {
            done: 214,
            total: 214,
            failed: Vec::new(),
        };
        assert_eq!(
            status_text(&done),
            ("All 214 transcripts summarised".into(), None)
        );
        let failed = vec![("a".to_string(), "x".to_string()), ("b".into(), "y".into())];
        let busy = Progress {
            done: 41,
            total: 124,
            failed,
        };
        let (line, failed) = status_text(&busy);
        assert_eq!(line, "41 of 124 transcripts summarised");
        assert_eq!(failed.as_deref(), Some("2 failed"));
        let one = Progress {
            failed: vec![("a".into(), "x".into())],
            ..busy
        };
        assert_eq!(status_text(&one).1.as_deref(), Some("1 failed"));
    }

    fn read() -> Arc<Read> {
        Arc::new(Read {
            outputs: Vec::new(),
            status: Vec::new(),
        })
    }

    #[test]
    fn a_recount_never_stops_a_read() {
        let mut l = Loads::default();
        assert!(matches!(l.want_read(), Next::Read));
        // Nothing read yet: a new scope waits for the read under way.
        assert!(matches!(l.recount(true), Next::Wait));
        let old = read();
        assert!(matches!(l.landed(old.clone()), Next::Count(r) if Arc::ptr_eq(&r, &old)));
        assert!(!l.reading);
        // The index changed: while the new read runs, a new scope is counted
        // from the old read, and the new read goes on.
        assert!(matches!(l.want_read(), Next::Read));
        assert!(matches!(l.recount(true), Next::Count(r) if Arc::ptr_eq(&r, &old)));
        assert!(l.reading);
        let new = read();
        assert!(matches!(l.landed(new.clone()), Next::Count(r) if Arc::ptr_eq(&r, &new)));
    }

    #[test]
    fn off_the_tab_an_old_read_is_dropped() {
        let mut l = Loads::default();
        l.landed(read());
        l.forget();
        assert!(matches!(l.recount(false), Next::Wait));
        assert!(matches!(l.recount(true), Next::Read));
        l.failed();
        assert!(!l.reading);
    }

    #[test]
    fn selection_narrows_files() {
        let scope = ToolScope {
            group: "g".into(),
            project: None,
            runs: vec![row("a"), row("b"), row("c")],
            selected: Some(vec![row("b")]),
            titles: Default::default(),
        };
        let all: HashSet<String> = ["a", "b", "c"].map(String::from).into();
        assert_eq!(files_in(&scope, false), all);
        assert_eq!(files_in(&scope, true), HashSet::from(["b".to_string()]));
        let none = ToolScope {
            selected: None,
            ..scope
        };
        assert_eq!(files_in(&none, true), all);
    }
}
