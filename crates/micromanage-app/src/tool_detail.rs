//! The detail pane of the Tool outputs view (`tool-outputs.md`, Detail
//! pane): one tool, or all of them, with the weekly share and the list of
//! outputs or fields.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, div, px,
};
use micromanage_core::history::RunRow;
use micromanage_core::index::StoredOutput;
use micromanage_core::references::KeyKinds;
use micromanage_core::source::{LineRef, Source, SourceRole};
use micromanage_core::tool_output::OutputOutcome;
use micromanage_core::tool_rollup::{FieldRow, Share, ToolRow};
use rust_i18n::t;

use crate::format;
use crate::lifetime_items::hint_note;
use crate::lifetime_marks::diamond_icon;
use crate::nav::{self, Page, SourceRequest};
use crate::theme::{Text, TextStyle, Tokens, tokens};
use crate::tool_charts::{outcome_bar, outcome_counts, outcome_mark, share_bar, week_chart};
use crate::tool_outputs::{Shown, ToolOutputsView};
use crate::tool_table::share_text;
use crate::widgets::{ButtonKind, ROW_GROUP, button, heading, number, segmented, unknown_tag};

/// Outputs listed before "N more outputs".
pub(crate) const LISTED: usize = 100;
/// Below this many outputs the pane says what the share comes from.
const FEW: usize = 5;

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

/// What the pane has open, reset when the tool changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DetailState {
    pub tab: DetailTab,
    pub filter: FieldFilter,
    /// The selected output, as a place in the tool's list.
    pub output: Option<usize>,
}

/// Rows of the Fields tab for a filter.
pub fn fields_for(rows: &[FieldRow], filter: FieldFilter) -> Vec<&FieldRow> {
    (rows.iter())
        .filter(|r| match filter {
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

/// "3 of 44", cut around the referenced count, which is drawn as a hint.
fn of_parts(referenced: u64, new: u64) -> (String, String, String) {
    const AT: &str = "\u{1}";
    let text = t!("tools.of", "ref" => AT, "new" => format::count(new)).to_string();
    let (before, after) = text.split_once(AT).unwrap_or(("", &text));
    (
        before.to_string(),
        format::count(referenced),
        after.to_string(),
    )
}

/// The tool result's line.
fn line_of(o: &StoredOutput) -> Vec<Source> {
    vec![Source {
        at: LineRef {
            file: o.path.as_str().into(),
            line: o.summary.line,
        },
        role: SourceRole::Counted,
    }]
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

impl ToolOutputsView {
    /// The selected output's Lifetime page.
    pub(crate) fn output_page(&self, s: &Shown, row: &ToolRow) -> Option<Page> {
        let &i = row.outputs.get(self.detail.output?)?;
        let o = &s.read.outputs[i];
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
        s: &Shown,
        row: &ToolRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let name = row
            .tool
            .clone()
            .unwrap_or_else(|| t!("tools.all_tools").to_string());
        let subject = format!("{}, {}", self.scope.group, name);
        let sources = row.sources(&s.read.outputs);
        let req = |what: &str, value: String| SourceRequest {
            occurrences: Default::default(),
            what: t!(what).to_string(),
            subject: subject.clone(),
            value,
            sources: sources.clone(),
            marks: &[],
        };
        let json = row.json_outputs > 0;
        let kind = row.tool.as_ref().map(|_| {
            tag(
                t!(if json {
                    "tools.kind_json"
                } else {
                    "tools.kind_text"
                })
                .to_string(),
                t,
            )
        });
        let title = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().text(Text::Title).truncate().child(name.clone()))
            .children(kind);
        let n = row.outputs.len();
        let count = format::count(n as u64);
        let outputs = match n {
            1 => t!("tools.d_output_one").to_string(),
            _ => t!("tools.d_outputs", count = count.clone()).to_string(),
        };
        let facts = div()
            .flex()
            .gap(px(18.))
            .text(Text::Data)
            .text_color(t.ink_muted)
            .child(number(
                "tools-d-outputs",
                outputs,
                Some(req("tools.col_outputs", count)),
                false,
                t,
            ))
            .child(number(
                "tools-d-chars",
                t!("tools.d_chars", chars = format::count(row.chars)).to_string(),
                Some(req("tools.col_size", format::count(row.chars))),
                false,
                t,
            ))
            .child(t!("tools.d_median", chars = format::count(row.median_chars)).to_string());
        let share = row.share();
        let share_line = match share {
            Share::Known(v) => t!(
                "tools.d_share",
                "pct" => share_text(Share::Known(v)),
                "ref" => format::count(row.referenced),
                "new" => format::count(row.new_values)
            )
            .to_string(),
            Share::NotKnown => t!("tools.d_share_unknown").to_string(),
            Share::NothingNew => t!("tools.oc_nothing").to_string(),
        };
        let share_line = if share == Share::NotKnown {
            div().flex().child(unknown_tag(share_line, t))
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text(Text::Data)
                .text_color(t.hint)
                .child(diamond_icon(t))
                .child(share_line)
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
                    .child(format::count(counts[i] as u64))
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
            .child(week_chart(&row.weeks, &s.marks, known, t));
        let list = self.render_list(s, row, json, cx);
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

    fn render_list(
        &self,
        s: &Shown,
        row: &ToolRow,
        json: bool,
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
        if row.tool.is_none() {
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(head(heading(t!("tools.largest"), t).into_any_element()))
                .child(self.render_outputs(s, row, true, cx))
                .into_any_element();
        }
        if !json {
            let name = row.tool.clone().unwrap_or_default();
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(head(
                    heading(
                        t!("tools.d_tab_outputs", count = format::count(n as u64)),
                        t,
                    )
                    .into_any_element(),
                ))
                .child(self.render_outputs(s, row, false, cx))
                .child(
                    div()
                        .text(Text::Data)
                        .text_color(t.ink_muted)
                        .child(t!("tools.no_fields", tool = name).to_string()),
                )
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
            DetailTab::Fields => self.render_fields(row, cx),
            DetailTab::Outputs => self.render_outputs(s, row, false, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(head(tabs.into_any_element()))
            .child(body)
            .into_any_element()
    }

    fn render_outputs(
        &self,
        s: &Shown,
        row: &ToolRow,
        with_tool: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let cols = |a: AnyElement, b: AnyElement, c: AnyElement, d: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(div().flex_1().min_w_0().child(a))
                .child(div().w(px(70.)).flex_none().child(right(b)))
                .child(div().w(px(84.)).flex_none().child(right(c)))
                .child(div().w(px(150.)).flex_none().child(d))
        };
        let caption = |k: &str| {
            div()
                .text_color(t.ink_muted)
                .child(t!(k).to_string())
                .into_any_element()
        };
        let header = cols(
            caption("tools.o_run"),
            caption("tools.o_size"),
            caption("tools.o_values"),
            caption("tools.o_outcome"),
        )
        .py(px(6.))
        .border_b_1()
        .border_color(t.rule);
        let rows = row.outputs.iter().take(LISTED).enumerate().map(|(k, &i)| {
            let o = &s.read.outputs[i];
            let sum = &o.summary;
            let title = self
                .scope
                .titles
                .get(&o.session_id)
                .cloned()
                .unwrap_or_else(|| o.session_id.clone());
            let date = format::day_utc(sum.ts);
            let step = format::count(sum.step as u64 + 1);
            let sub = if with_tool {
                t!(
                    "tools.o_sub_tool",
                    date = date,
                    step = step,
                    tool = sum.tool.clone()
                )
            } else {
                t!("tools.o_sub", date = date, step = step)
            };
            let req = |what: &str, value: String| SourceRequest {
                occurrences: Default::default(),
                what: t!(what).to_string(),
                subject: title.clone(),
                value,
                sources: line_of(o),
                marks: &[],
            };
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
                Some(req("tools.o_size", chars)),
                false,
                t,
            );
            let (before, referenced, after) =
                of_parts(u64::from(sum.referenced), u64::from(sum.new_values));
            let unknown = sum.outcome == OutputOutcome::NotKnown;
            // Without the context before it, no value can be told new.
            let values = if unknown {
                div().child("–")
            } else {
                div()
                    .flex()
                    .whitespace_nowrap()
                    .child(before)
                    .child(div().text_color(t.hint).child(referenced))
                    .child(after)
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
            let selected = self.detail.output == Some(k);
            let line = cols(
                run.into_any_element(),
                size,
                values.into_any_element(),
                outcome.into_any_element(),
            )
            .id(("tools-o-row", k))
            .group(ROW_GROUP)
            .py(px(6.))
            .border_b_1()
            .border_color(t.rule)
            .px(px(8.))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    v.press_output(k, e.click_count >= 2, cx)
                }),
            );
            if selected { line.bg(t.soft_hl) } else { line }
        });
        let more = (row.outputs.len() > LISTED).then(|| {
            div()
                .text(Text::Data)
                .text_color(t.ink_muted)
                .py(px(6.))
                .child(
                    t!(
                        "tools.more_rows",
                        count = format::count((row.outputs.len() - LISTED) as u64)
                    )
                    .to_string(),
                )
        });
        div()
            .flex()
            .flex_col()
            .text(Text::Data)
            .child(header)
            .children(rows)
            .children(more)
            .into_any_element()
    }

    fn render_fields(&self, row: &ToolRow, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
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
        let bar = div()
            .flex()
            .items_center()
            .child(filter)
            .child(div().flex_1())
            .child(
                div().text(Text::Data).text_color(t.ink_muted).child(
                    match row.json_outputs {
                        1 => t!("tools.f_from_one"),
                        n => t!("tools.f_from", count = format::count(n as u64)),
                    }
                    .to_string(),
                ),
            );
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
        let rows = fields_for(all, self.detail.filter).into_iter().map(|f| {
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
                            .child(share_text(Share::Known(v))),
                    ),
                // Wraps within the column rather than running into the count.
                _ => div()
                    .w(px(150.))
                    .text_right()
                    .text_color(t.hint)
                    .child(t!("tools.oc_none").to_string()),
            };
            cols(
                name.into_any_element(),
                div()
                    .child(format::count(f.outputs as u64))
                    .into_any_element(),
                div().child(format::count(f.new_values)).into_any_element(),
                div()
                    .text_color(t.hint)
                    .child(format::count(f.referenced))
                    .into_any_element(),
                share.into_any_element(),
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(bar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .text(Text::Data)
                    .child(header)
                    .children(rows),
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
            outputs: 1,
            new_values: 4,
            referenced,
        }
    }

    #[test]
    fn of_is_cut_around_the_referenced_count() {
        assert_eq!(
            of_parts(3, 1_210),
            (String::new(), "3".into(), " of 1,210".into())
        );
        let share = t!("tools.d_share", "pct" => "7.0%", "ref" => "85", "new" => "1,210");
        assert_eq!(share, "7.0% of new values referenced: 85 of 1,210");
    }

    #[test]
    fn field_filters() {
        let rows = [field("a", 1), field("b", 0), field("c", 3)];
        let names = |f| {
            fields_for(&rows, f)
                .iter()
                .map(|r| r.field.clone())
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

    #[test]
    fn an_output_opens_its_run_at_its_step() {
        let o = StoredOutput {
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
        };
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
