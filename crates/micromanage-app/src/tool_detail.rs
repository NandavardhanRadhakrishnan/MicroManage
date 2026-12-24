//! The detail pane of the Tool outputs view (`tool-outputs.md`, Detail
//! pane): one tool, or all of them, with the weekly share and the list of
//! outputs or fields.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, WeakEntity, div, px, uniform_list,
};
use micromanage_core::history::RunRow;
use micromanage_core::index::StoredOutput;
use micromanage_core::references::KeyKinds;
use micromanage_core::source::Source;
use micromanage_core::tool_output::OutputOutcome;
use micromanage_core::tool_rollup::{FieldRow, Share, ToolRow, outcome_counts};
use rust_i18n::t;

use crate::format;
use crate::lifetime_items::hint_note;
use crate::lifetime_marks::diamond_icon;
use crate::nav::{self, Page, SourceRequest};
use crate::theme::{Text, TextStyle, Tokens, tokens};
use crate::tool_charts::{Y_LABELS, outcome_bar, outcome_mark, share_bar, week_chart};
use crate::tool_outputs::{Shown, ToolOutputsView};
use crate::tool_table::share_text;
use crate::widgets::{ButtonKind, ROW_GROUP, button, heading, number, segmented, unknown_tag};

/// Below this many outputs the pane says what the share comes from.
const FEW: usize = 5;
/// One output in the list: two lines of text, or an outcome that wraps.
pub(crate) const OUTPUT_H: f32 = 48.;
/// Week counts stay this far apart; the others are left out.
const COUNT_GAP: f32 = 36.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldFilter {
    #[default]
    All,
    Referenced,
    NoReference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailTab {
    #[default]
    Fields,
    Outputs,
}

/// One output, by its file and call, so a selection stays on it while
/// outputs are added to the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputKey {
    path: String,
    id: String,
}

impl OutputKey {
    pub fn of(o: &StoredOutput) -> Self {
        OutputKey {
            path: o.path.clone(),
            id: o.summary.tool_use_id.clone(),
        }
    }

    fn is(&self, o: &StoredOutput) -> bool {
        o.summary.tool_use_id == self.id && o.path == self.path
    }

    /// Where the output is in a list of outputs.
    pub fn position(&self, ids: &[usize], outputs: &[StoredOutput]) -> Option<usize> {
        ids.iter().position(|&i| self.is(&outputs[i]))
    }
}

/// What the pane has open, reset when the tool changes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DetailState {
    pub tab: DetailTab,
    pub filter: FieldFilter,
    pub output: Option<OutputKey>,
}

/// What a tool returns, when the summaries say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Json,
    Text,
    /// Every output had nothing new or is Not known: it could be either.
    Unknown,
}

/// "JSON" or "Text" for a tool, when the summaries say which; the table
/// shows it beside the tool's name.
pub(crate) fn kind_tag(row: &ToolRow, t: &Tokens) -> Option<gpui::Div> {
    match (&row.tool, kind_of(row)) {
        (None, _) | (_, Kind::Unknown) => None,
        (_, Kind::Json) => Some(tag(t!("tools.kind_json").to_string(), t)),
        (_, Kind::Text) => Some(tag(t!("tools.kind_text").to_string(), t)),
    }
}

fn kind_of(row: &ToolRow) -> Kind {
    if !row.json_outputs.is_empty() {
        Kind::Json
    } else if row.text_outputs > 0 {
        Kind::Text
    } else {
        Kind::Unknown
    }
}

/// Rows of the Fields tab for a filter, with their place in the row's fields.
pub fn fields_for(rows: &[FieldRow], filter: FieldFilter) -> Vec<(usize, &FieldRow)> {
    (rows.iter().enumerate())
        .filter(|(_, r)| match filter {
            FieldFilter::All => true,
            FieldFilter::Referenced => r.referenced > 0,
            FieldFilter::NoReference => r.referenced == 0,
        })
        .collect()
}

/// The tags of a field whose keys were merged into `*`.
pub fn key_tags(k: KeyKinds) -> Vec<String> {
    let mut tags = Vec::new();
    if k.has(KeyKinds::NUMBERS) {
        tags.push(t!("tools.merged_digits").to_string());
    }
    if k.has(KeyKinds::PATHS) {
        tags.push(t!("tools.merged_paths").to_string());
    }
    tags
}

/// The Lifetime page an output opens: its run, at the step it arrived in,
/// with it selected. `None` when no run in view has its file.
pub fn lifetime_page(o: &StoredOutput, runs: &[RunRow], title: &str) -> Option<Page> {
    let r = runs.iter().find(|r| r.file == o.path)?;
    Some(Page::Lifetime {
        session_id: r.session_id.clone(),
        title: title.to_string(),
        agent: r.agent,
        step: Some(o.summary.step),
        flag: None,
        item: Some(o.summary.tool_use_id.clone()),
    })
}

fn outcome_text(o: OutputOutcome) -> String {
    match o {
        OutputOutcome::Referenced { last } => {
            t!("tools.oc_ref_last", step = format::count(last as u64 + 1)).to_string()
        }
        OutputOutcome::NoReference => t!("tools.oc_none").to_string(),
        OutputOutcome::NothingNew => t!("tools.oc_nothing").to_string(),
        OutputOutcome::NotKnown => t!("tools.oc_unknown").to_string(),
    }
}

fn outcome_index(o: OutputOutcome) -> usize {
    match o {
        OutputOutcome::Referenced { .. } => 0,
        OutputOutcome::NoReference => 1,
        OutputOutcome::NothingNew => 2,
        OutputOutcome::NotKnown => 3,
    }
}

/// A small dashed tag, such as "JSON" or "keys are paths".
fn tag(text: String, t: &Tokens) -> gpui::Div {
    div()
        .flex_none()
        .px(px(5.))
        .border_1()
        .border_dashed()
        .border_color(t.ink_muted)
        .text(Text::Caption)
        .whitespace_nowrap()
        .child(text)
}

fn right(e: impl IntoElement) -> gpui::Div {
    div().flex().justify_end().child(e)
}

/// A request for the source view.
fn request(what: &str, subject: &str, value: String, sources: &Arc<[Source]>) -> SourceRequest {
    SourceRequest {
        occurrences: Default::default(),
        what: t!(what).to_string(),
        subject: subject.to_string(),
        value,
        sources: sources.clone(),
        marks: &[],
    }
}

/// The columns of the output list: run, size, values, outcome.
fn output_cols(a: AnyElement, b: AnyElement, c: AnyElement, d: AnyElement) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(div().flex_1().min_w_0().child(a))
        .child(div().w(px(70.)).flex_none().child(right(b)))
        .child(div().w(px(84.)).flex_none().child(right(c)))
        .child(div().w(px(150.)).flex_none().child(d))
}

/// What the virtual output list draws its rows from. The list draws them
/// outside the view, so everything they need is here.
struct OutputRows {
    shown: Arc<Shown>,
    tool: Option<String>,
    with_tool: bool,
    selected: Option<OutputKey>,
    titles: Arc<HashMap<String, String>>,
    view: WeakEntity<ToolOutputsView>,
    t: Tokens,
}

impl OutputRows {
    fn ids(&self) -> &[usize] {
        let r = &self.shown.rollup;
        match &self.tool {
            None => &r.all.outputs,
            Some(_) => (r.tools.iter())
                .find(|x| x.tool == self.tool)
                .map_or(&[], |x| &x.outputs),
        }
    }

    fn row(&self, k: usize) -> AnyElement {
        let t = &self.t;
        let i = self.ids()[k];
        let o = &self.shown.read.outputs[i];
        let sum = &o.summary;
        let title = (self.titles.get(&o.session_id))
            .cloned()
            .unwrap_or_else(|| o.session_id.clone());
        let date = format::day_utc(sum.ts);
        let step = format::count(sum.step as u64 + 1);
        let sub = if self.with_tool {
            t!(
                "tools.o_sub_tool",
                date = date,
                step = step,
                tool = sum.tool.clone()
            )
        } else {
            t!("tools.o_sub", date = date, step = step)
        };
        let line = self.shown.line_of(i);
        let run = div()
            .flex()
            .flex_col()
            .child(div().truncate().child(title.clone()))
            .child(
                div()
                    .truncate()
                    .text(Text::Caption)
                    .text_color(t.ink_muted)
                    .child(sub.to_string()),
            );
        let chars = format::count(sum.chars);
        let size = number(
            ("tools-o-chars", k),
            chars.clone(),
            Some(request("tools.o_size", &title, chars, &line)),
            false,
            t,
        );
        let unknown = sum.outcome == OutputOutcome::NotKnown;
        // Without the context before it, no value can be told new.
        let values = if unknown {
            div().child("–").into_any_element()
        } else {
            // One number, as it opens one line; the referenced count is no
            // longer drawn apart in blue.
            let value = t!(
                "tools.of",
                "ref" => format::count(u64::from(sum.referenced)),
                "new" => format::count(u64::from(sum.new_values))
            )
            .to_string();
            let req = request("tools.o_values", &title, value.clone(), &line);
            div()
                .whitespace_nowrap()
                .child(number(("tools-o-values", k), value, Some(req), false, t))
                .into_any_element()
        };
        let mark = outcome_index(sum.outcome);
        let outcome = if unknown {
            div()
                .flex()
                .child(unknown_tag(outcome_text(sum.outcome), t))
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(if mark < 2 { t.hint } else { t.ink })
                .child(outcome_mark(mark, t).size(px(10.)).flex_none())
                .child(div().flex_1().min_w_0().child(outcome_text(sum.outcome)))
        };
        let key = OutputKey::of(o);
        let selected = self.selected.as_ref() == Some(&key);
        let view = self.view.clone();
        let line = output_cols(
            run.into_any_element(),
            size,
            values,
            outcome.into_any_element(),
        )
        .id(("tools-o-row", k))
        .w_full()
        .group(ROW_GROUP)
        .h(px(OUTPUT_H))
        .overflow_hidden()
        .border_b_1()
        .border_color(t.rule)
        .px(px(8.))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
            let double = e.click_count >= 2;
            view.update(cx, |v, cx| v.press_output(key.clone(), double, cx))
                .ok();
        });
        if selected { line.bg(t.soft_hl) } else { line }.into_any_element()
    }
}

impl ToolOutputsView {
    /// The selected output's Lifetime page.
    pub(crate) fn output_page(&self, s: &Shown, row: &ToolRow) -> Option<Page> {
        let key = self.detail.output.as_ref()?;
        let k = key.position(&row.outputs, &s.read.outputs)?;
        let o = &s.read.outputs[row.outputs[k]];
        let title = self
            .scope
            .titles
            .get(&o.session_id)
            .cloned()
            .unwrap_or_default();
        lifetime_page(o, &self.scope.runs, &title)
    }

    pub(crate) fn render_detail(
        &self,
        s: &Arc<Shown>,
        row: &ToolRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let name = row
            .tool
            .clone()
            .unwrap_or_else(|| t!("tools.all_tools").to_string());
        let subject = format!("{}, {}", self.scope.group, name);
        let lines = s.lines_for(&row.tool);
        let req = |what: &str, value: String, sources: &Arc<[Source]>| {
            Some(request(what, &subject, value, sources))
        };
        let kind = kind_of(row);
        let title = div().text(Text::Title).truncate().child(name.clone());
        let n = row.outputs.len();
        let count = format::count(n as u64);
        let outputs = match n {
            1 => t!("tools.d_output_one").to_string(),
            _ => t!("tools.d_outputs", count = count.clone()).to_string(),
        };
        let median = format::count(row.median_chars);
        let facts = div()
            .flex()
            .gap(px(18.))
            .text(Text::Data)
            .text_color(t.ink_muted)
            .child(number(
                "tools-d-outputs",
                outputs,
                req("tools.col_outputs", count, &lines.all),
                false,
                t,
            ))
            .child(number(
                "tools-d-chars",
                t!("tools.d_chars", chars = format::count(row.chars)).to_string(),
                req("tools.col_size", format::count(row.chars), &lines.all),
                false,
                t,
            ))
            .child(number(
                "tools-d-median",
                t!("tools.d_median", chars = median.clone()).to_string(),
                req("tools.col_median", median, &lines.median),
                false,
                t,
            ));
        let share = row.share();
        let hinted = || {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text(Text::Data)
                .text_color(t.hint)
                .child(diamond_icon(t))
        };
        let share_line = match share {
            Share::Known(v) => {
                let text = t!(
                    "tools.d_share",
                    "pct" => share_text(Share::Known(v)),
                    "ref" => format::count(row.referenced),
                    "new" => format::count(row.new_values)
                )
                .to_string();
                hinted().child(number(
                    "tools-d-share",
                    text,
                    req("tools.col_share", share_text(share), &lines.all),
                    false,
                    t,
                ))
            }
            Share::NotKnown => div()
                .flex()
                .child(unknown_tag(t!("tools.d_share_unknown").to_string(), t)),
            Share::NothingNew => hinted().child(t!("tools.oc_nothing").to_string()),
        };
        // Only a share that is known comes from somewhere.
        let small = (n > 0 && n < FEW && matches!(share, Share::Known(_))).then(|| {
            let values = format::count(row.new_values);
            let text = match n {
                1 => t!("tools.small_note_one", values = values),
                _ => t!(
                    "tools.small_note",
                    count = format::count(n as u64),
                    values = values
                ),
            };
            div().text(Text::Data).child(text.to_string())
        });
        let labels = [
            "tools.oc_ref",
            "tools.oc_none",
            "tools.oc_nothing",
            "tools.oc_unknown",
        ];
        let counts = outcome_counts(&row.outcomes);
        let outcome_grid = div()
            .flex()
            .flex_wrap()
            .gap_y(px(4.))
            .children((0..4).map(|i| {
                let c = format::count(counts[i] as u64);
                div()
                    .w(gpui::relative(0.5))
                    .pr(px(24.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text(Text::Data)
                    .child(outcome_mark(i, t).size(px(10.)).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .text_color(if i < 2 { t.hint } else { t.ink })
                            .child(t!(labels[i]).to_string()),
                    )
                    .child(number(
                        ("tools-d-oc", i),
                        c.clone(),
                        req(labels[i], c, &lines.outcome[i]),
                        false,
                        t,
                    ))
            }));
        let week_head = div()
            .flex()
            .items_center()
            .child(heading(t!("tools.week_h"), t))
            .child(hint_note(t));
        let known = !matches!(share, Share::NotKnown);
        let weeks = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(week_head)
            .child(week_chart(
                &row.weeks,
                &s.marks,
                known,
                self.week_width.clone(),
                cx.entity_id(),
                t,
            ))
            .child(self.week_counts(row, &subject, &lines.weeks, t));
        let list = self.render_list(s, row, kind, cx);
        div()
            .id("tools-detail")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(12.))
            .pr(px(6.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(title)
                    .child(facts)
                    .child(share_line)
                    .children(small),
            )
            .child(outcome_bar(&row.outcomes, 0., t).w_full().h(px(12.)))
            .child(outcome_grid)
            .child(weeks)
            .child(list)
            .into_any_element()
    }

    /// The outputs of each week, under its place in the chart. Counts that
    /// would touch are left out.
    fn week_counts(
        &self,
        row: &ToolRow,
        subject: &str,
        lines: &[Arc<[Source]>],
        t: &Tokens,
    ) -> gpui::Div {
        let n = row.weeks.len().max(1);
        let plot_w = (self.week_width.get() - Y_LABELS).max(1.);
        let every = ((COUNT_GAP * n as f32 / plot_w).ceil() as usize).max(1);
        let cells = row.weeks.iter().enumerate().map(|(i, wk)| {
            let c = format::count(wk.outputs.len() as u64);
            let week = format!("{subject}, {}", format::day_utc(wk.start));
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                .children((i % every == 0).then(|| {
                    let req = request("tools.week_outputs", &week, c.clone(), &lines[i]);
                    number(("tools-w-n", i), c, Some(req), false, t)
                }))
        });
        div()
            .flex()
            .text(Text::Data)
            .child(
                div()
                    .w(px(Y_LABELS))
                    .flex_none()
                    .text_color(t.ink_muted)
                    .child(t!("tools.week_outputs").to_string()),
            )
            .child(div().flex_1().flex().children(cells))
    }

    fn render_list(
        &self,
        s: &Arc<Shown>,
        row: &ToolRow,
        kind: Kind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let page = self.output_page(s, row);
        let open = button(
            "tools-open-lifetime",
            t!("tools.open_lifetime"),
            ButtonKind::Outline,
            page.is_some(),
            t,
            move |_, _, cx| {
                if let Some(p) = page.clone() {
                    nav::go(p, cx);
                }
            },
        );
        let n = row.outputs.len();
        let head = |left: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(left)
                .child(div().flex_1())
                .child(open)
        };
        // The list fills what is left of the pane; the pane scrolls when that
        // is less than a few rows.
        let column = || {
            div()
                .flex_1()
                .min_h(px(OUTPUT_H * 2. + 70.))
                .flex()
                .flex_col()
                .gap(px(8.))
        };
        if row.tool.is_none() {
            return column()
                .child(head(heading(t!("tools.largest"), t).into_any_element()))
                .child(self.render_outputs(s, row, true, cx))
                .into_any_element();
        }
        if kind != Kind::Json {
            let name = row.tool.clone().unwrap_or_default();
            let title = heading(
                t!("tools.d_tab_outputs", count = format::count(n as u64)),
                t,
            );
            return column()
                .child(head(title.into_any_element()))
                // Said only when an output is known to be text.
                .children((kind == Kind::Text).then(|| {
                    div()
                        .text(Text::Data)
                        .text_color(t.ink_muted)
                        .child(t!("tools.no_fields", tool = name).to_string())
                }))
                .child(self.render_outputs(s, row, false, cx))
                .into_any_element();
        }
        let this = cx.entity().downgrade();
        let tabs = segmented(
            "tools-d-tab",
            vec![
                t!(
                    "tools.d_tab_fields",
                    count = format::count(row.fields.len() as u64)
                )
                .to_string(),
                t!("tools.d_tab_outputs", count = format::count(n as u64)).to_string(),
            ],
            match self.detail.tab {
                DetailTab::Fields => 0,
                DetailTab::Outputs => 1,
            },
            t,
            move |i, _, cx| {
                this.update(cx, |v, cx| {
                    v.detail.tab = if i == 0 {
                        DetailTab::Fields
                    } else {
                        DetailTab::Outputs
                    };
                    cx.notify();
                })
                .ok();
            },
        );
        let body = match self.detail.tab {
            DetailTab::Fields => self.render_fields(s, row, cx),
            DetailTab::Outputs => self.render_outputs(s, row, false, cx),
        };
        column()
            .child(head(tabs.into_any_element()))
            .child(body)
            .into_any_element()
    }

    /// Every output of the row, in a virtual list.
    fn render_outputs(
        &self,
        s: &Arc<Shown>,
        row: &ToolRow,
        with_tool: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let caption = |k: &str| {
            div()
                .text_color(t.ink_muted)
                .child(t!(k).to_string())
                .into_any_element()
        };
        let header = output_cols(
            caption("tools.o_run"),
            caption("tools.o_size"),
            caption("tools.o_values"),
            caption("tools.o_outcome"),
        )
        .py(px(6.))
        .px(px(8.))
        .border_b_1()
        .border_color(t.rule);
        let rows = OutputRows {
            shown: s.clone(),
            tool: row.tool.clone(),
            with_tool,
            selected: self.detail.output.clone(),
            titles: self.scope.titles.clone(),
            view: cx.entity().downgrade(),
            t: *t,
        };
        let list = uniform_list("tools-o-list", row.outputs.len(), move |range, _, _| {
            range.map(|k| rows.row(k)).collect::<Vec<_>>()
        })
        .track_scroll(&self.outputs_scroll)
        .w_full()
        .flex_1()
        .min_h(px(OUTPUT_H * 2.));
        div()
            .flex_1()
            .flex()
            .flex_col()
            .text(Text::Data)
            .child(header)
            .child(list)
            .into_any_element()
    }

    fn render_fields(&self, s: &Arc<Shown>, row: &ToolRow, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let lines = s.lines_for(&row.tool);
        let tool = row.tool.clone().unwrap_or_default();
        let all = &row.fields;
        let n_ref = all.iter().filter(|f| f.referenced > 0).count();
        let this = cx.entity().downgrade();
        let filter = segmented(
            "tools-f-filter",
            vec![
                t!("tools.f_all", count = format::count(all.len() as u64)).to_string(),
                t!("tools.f_ref_n", count = format::count(n_ref as u64)).to_string(),
                t!(
                    "tools.f_none_n",
                    count = format::count((all.len() - n_ref) as u64)
                )
                .to_string(),
            ],
            match self.detail.filter {
                FieldFilter::All => 0,
                FieldFilter::Referenced => 1,
                FieldFilter::NoReference => 2,
            },
            t,
            move |i, _, cx| {
                this.update(cx, |v, cx| {
                    v.detail.filter = [
                        FieldFilter::All,
                        FieldFilter::Referenced,
                        FieldFilter::NoReference,
                    ][i];
                    cx.notify();
                })
                .ok();
            },
        );
        let json_n = row.json_outputs.len();
        let from = match json_n {
            1 => t!("tools.f_from_one"),
            n => t!("tools.f_from", count = format::count(n as u64)),
        };
        let from_req = request(
            "tools.f_in",
            &tool,
            format::count(json_n as u64),
            &lines.json,
        );
        let bar = div()
            .flex()
            .items_center()
            .child(filter)
            .child(div().flex_1())
            .child(div().text(Text::Data).text_color(t.ink_muted).child(number(
                "tools-f-from",
                from.to_string(),
                Some(from_req),
                false,
                t,
            )));
        let cols = |a: AnyElement, b: AnyElement, c: AnyElement, d: AnyElement, e: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .py(px(6.))
                .border_b_1()
                .border_color(t.rule)
                .child(div().flex_1().min_w_0().child(a))
                .child(div().w(px(80.)).flex_none().child(right(b)))
                .child(div().w(px(80.)).flex_none().child(right(c)))
                .child(div().w(px(80.)).flex_none().child(right(d)))
                .child(div().w(px(150.)).flex_none().child(right(e)))
        };
        let caption = |k: &str| {
            div()
                .text_color(t.ink_muted)
                .child(t!(k).to_string())
                .into_any_element()
        };
        let header = cols(
            caption("tools.f_field"),
            caption("tools.f_in"),
            caption("tools.f_new"),
            caption("tools.f_ref"),
            caption("tools.f_share"),
        );
        let rows = fields_for(all, self.detail.filter)
            .into_iter()
            .map(|(k, f)| {
                let subject = format!("{tool}, {}", f.field);
                let num = |id: &'static str, what: &str, v: String| {
                    let req = request(what, &subject, v.clone(), &lines.fields[k]);
                    number((id, k), v, Some(req), false, t)
                };
                // Tags go under the name, which needs the room.
                let tags = key_tags(f.keys);
                let name = div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().truncate().child(f.field.clone()))
                    .children((!tags.is_empty()).then(|| {
                        div()
                            .flex()
                            .gap(px(6.))
                            .children(tags.into_iter().map(|k| tag(k, t)))
                    }));
                let share = match f.share() {
                    Some(v) if f.referenced > 0 => div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(share_bar(Share::Known(v), t))
                        .child(
                            div()
                                .w(px(44.))
                                .flex()
                                .justify_end()
                                .text_color(t.hint)
                                .child(num(
                                    "tools-f-share",
                                    "tools.f_share",
                                    share_text(Share::Known(v)),
                                )),
                        ),
                    // Wraps within the column rather than running into the count.
                    _ => div()
                        .w(px(150.))
                        .text_right()
                        .text_color(t.hint)
                        .child(t!("tools.oc_none").to_string()),
                };
                let in_outputs = format::count(f.outputs.len() as u64);
                cols(
                    name.into_any_element(),
                    num("tools-f-in", "tools.f_in", in_outputs),
                    num("tools-f-new", "tools.f_new", format::count(f.new_values)),
                    div()
                        .text_color(t.hint)
                        .child(num(
                            "tools-f-ref",
                            "tools.f_ref",
                            format::count(f.referenced),
                        ))
                        .into_any_element(),
                    share.into_any_element(),
                )
            });
        // The rows scroll under their header: the pane's own scroll does not
        // reach what overflows the space the list is given.
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .text(Text::Data)
                    .child(header)
                    .child(
                        div()
                            .id("tools-f-rows")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .children(rows),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use micromanage_core::index::StoredOutput;
    use micromanage_core::references::KeyKinds;
    use micromanage_core::tool_output::{OutputOutcome, OutputSummary};
    use micromanage_core::tool_rollup::FieldRow;

    fn field(name: &str, referenced: u64) -> FieldRow {
        FieldRow {
            field: name.into(),
            keys: KeyKinds::default(),
            outputs: vec![0],
            new_values: 4,
            referenced,
        }
    }

    #[test]
    fn the_share_line_reads_as_designed() {
        let share = t!("tools.d_share", "pct" => "7.0%", "ref" => "85", "new" => "1,210");
        assert_eq!(share, "7.0% of new values referenced: 85 of 1,210");
    }

    #[test]
    fn field_filters() {
        let rows = [field("a", 1), field("b", 0), field("c", 3)];
        let names = |f| {
            fields_for(&rows, f)
                .iter()
                .map(|(_, r)| r.field.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(FieldFilter::All), ["a", "b", "c"]);
        assert_eq!(names(FieldFilter::Referenced), ["a", "c"]);
        assert_eq!(names(FieldFilter::NoReference), ["b"]);
    }

    #[test]
    fn key_tags_follow_the_kinds() {
        assert!(key_tags(KeyKinds::default()).is_empty());
        assert_eq!(key_tags(KeyKinds(KeyKinds::NUMBERS)), ["keys are numbers"]);
        assert_eq!(key_tags(KeyKinds(KeyKinds::PATHS)), ["keys are paths"]);
        assert_eq!(
            key_tags(KeyKinds(KeyKinds::NUMBERS | KeyKinds::PATHS)),
            ["keys are numbers", "keys are paths"]
        );
    }

    fn stored(path: &str, id: &str) -> StoredOutput {
        let mut o = output();
        o.path = path.into();
        o.summary.tool_use_id = id.into();
        o
    }

    #[test]
    fn a_selected_output_stays_itself_as_the_list_grows() {
        let outs = vec![stored("a", "t1"), stored("a", "t2")];
        let key = OutputKey::of(&outs[1]);
        assert_eq!(key.position(&[0, 1], &outs), Some(1));
        // A newer output is summarised and listed first.
        let mut more = outs.clone();
        more.push(stored("b", "t3"));
        assert_eq!(key.position(&[2, 0, 1], &more), Some(2));
        assert_eq!(key.position(&[2, 0], &more), None);
        // The same call id in another file is another output.
        assert_eq!(
            OutputKey::of(&stored("b", "t2")).position(&[0, 1], &outs),
            None
        );
    }

    fn output() -> StoredOutput {
        StoredOutput {
            path: "p/s.jsonl".into(),
            project: "p".into(),
            session_id: "s".into(),
            agent_id: Some("a1".into()),
            agent_type: "code-reviewer".into(),
            summary: OutputSummary {
                tool: "Read".into(),
                tool_use_id: "toolu_1".into(),
                step: 3,
                ts: 0,
                line: 9,
                chars: 10,
                new_values: 0,
                referenced: 0,
                outcome: OutputOutcome::NothingNew,
                fields: Vec::new(),
            },
        }
    }

    #[test]
    fn an_output_opens_its_run_at_its_step() {
        let o = output();
        let mut other = crate::agents::tests::row(&[]);
        other.file = "p/t.jsonl".into();
        let mut run = crate::agents::tests::row(&[]);
        run.file = "p/s.jsonl".into();
        run.session_id = "s".into();
        run.agent = 2;
        let page = lifetime_page(&o, &[other.clone(), run], "Review it");
        let Some(Page::Lifetime {
            session_id,
            title,
            agent,
            step,
            flag,
            item,
        }) = page
        else {
            panic!("no Lifetime page");
        };
        assert_eq!(
            (session_id.as_str(), title.as_str(), agent),
            ("s", "Review it", 2)
        );
        assert_eq!(
            (step, flag, item.as_deref()),
            (Some(3), None, Some("toolu_1"))
        );
        assert!(lifetime_page(&o, &[other], "x").is_none());
    }
}
