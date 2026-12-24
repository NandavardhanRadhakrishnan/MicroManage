//! The tool table of the Tool outputs view: All tools, then one row per
//! tool, with the counts `tool_rollup` made. All tools stays first whatever
//! the sort.

use std::sync::Arc;

use gpui::{
    App, Context, InteractiveElement, IntoElement, ParentElement, Stateful, Styled, Window, div, px,
};
use gpui_component::table::{Column, ColumnSort, TableDelegate, TableState};
use micromanage_core::tool_rollup::{Share, ToolRow};
use rust_i18n::t;

use crate::format;
use crate::nav::SourceRequest;
use crate::theme::tokens;
use crate::tool_charts::{SparkScale, outcome_bar, share_bar, sparkline};
use crate::tool_detail::kind_tag;
use crate::tool_outputs::Shown;
use crate::widgets::{ROW_GROUP, number, unknown_tag};

/// The Referenced cell: a percentage, with one decimal under 10 %.
pub fn share_text(s: Share) -> String {
    match s {
        Share::Known(v) => {
            let pct = v * 100.;
            if pct == 0. || (pct * 10.).round() >= 100. {
                format!("{pct:.0}%")
            } else {
                format!("{pct:.1}%")
            }
        }
        Share::NothingNew => t!("tools.nothing_new").to_string(),
        Share::NotKnown => t!("tools.not_known").to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Tool,
    /// JSON or Text, when the summaries say.
    Format,
    Outputs,
    Size,
    Median,
    Share,
    Outcomes,
    Weeks,
}

/// Each column: its header, width and whether it is right-aligned.
fn spec(c: Col) -> (&'static str, f32, bool) {
    match c {
        Col::Tool => ("tools.col_tool", 150., false),
        Col::Format => ("tools.col_format", 60., false),
        Col::Outputs => ("tools.col_outputs", 80., true),
        Col::Size => ("tools.col_size", 110., true),
        Col::Median => ("tools.col_median", 70., true),
        Col::Share => ("tools.col_share", 120., true),
        Col::Outcomes => ("tools.col_outcomes", 116., false),
        Col::Weeks => ("tools.col_weeks", 74., false),
    }
}

const ALL: [Col; 8] = [
    Col::Tool,
    Col::Format,
    Col::Outputs,
    Col::Size,
    Col::Median,
    Col::Share,
    Col::Outcomes,
    Col::Weeks,
];

/// The width all eight columns take.
pub const ALL_WIDTH: f32 = 150. + 60. + 80. + 110. + 70. + 120. + 116. + 74.;

/// The width the six columns left below [`ALL_WIDTH`] take.
pub const FIVE_WIDTH: f32 = 150. + 60. + 80. + 110. + 120. + 116.;

/// Columns shown for a table this wide: Median and By week go first, then
/// Size and Outcomes.
pub fn columns(width: f32) -> Vec<Col> {
    let keep = |c: &Col| match c {
        Col::Median | Col::Weeks => width >= ALL_WIDTH,
        Col::Size | Col::Outcomes => width >= FIVE_WIDTH,
        Col::Tool | Col::Format | Col::Outputs | Col::Share => true,
    };
    ALL.into_iter().filter(keep).collect()
}

fn share_key(s: Share) -> f64 {
    match s {
        Share::Known(v) => v,
        Share::NothingNew => -1.,
        Share::NotKnown => -2.,
    }
}

pub struct ToolRows {
    shown: Option<Arc<Shown>>,
    /// All tools first, then the tools as sorted.
    pub rows: Vec<ToolRow>,
    cols: Vec<Col>,
    sort: Option<(Col, ColumnSort)>,
    /// The tool in the detail pane; `None` for All tools.
    pub selected: Option<String>,
    scale: Option<SparkScale>,
    /// What the agent group is called, for the source view's subject.
    label: String,
}

impl ToolRows {
    pub fn new() -> Self {
        ToolRows {
            shown: None,
            rows: Vec::new(),
            cols: columns(ALL_WIDTH),
            sort: None,
            selected: None,
            scale: None,
            label: String::new(),
        }
    }

    pub fn set(&mut self, shown: Arc<Shown>, label: String) {
        self.label = label;
        let r = &shown.rollup;
        self.scale = SparkScale::of(r.tools.iter().map(|t| t.weeks.as_slice()));
        if (self.selected.as_ref())
            .is_some_and(|s| !r.tools.iter().any(|t| t.tool.as_ref() == Some(s)))
        {
            self.selected = None;
        }
        self.shown = Some(shown);
        self.apply_sort();
    }

    /// True when the columns changed.
    pub fn set_cols(&mut self, cols: Vec<Col>) -> bool {
        if cols == self.cols {
            return false;
        }
        self.cols = cols;
        self.sort = None;
        self.apply_sort();
        true
    }

    fn apply_sort(&mut self) {
        let Some(shown) = &self.shown else { return };
        let r = &shown.rollup;
        let mut tools = r.tools.clone();
        if let Some((col, dir)) = self.sort {
            tools.sort_by(|a, b| {
                let o = match col {
                    Col::Tool => a.tool.cmp(&b.tool),
                    Col::Outputs => a.outputs.len().cmp(&b.outputs.len()),
                    Col::Size => a.chars.cmp(&b.chars),
                    Col::Median => a.median_chars.cmp(&b.median_chars),
                    Col::Share => share_key(a.share()).total_cmp(&share_key(b.share())),
                    Col::Outcomes => a.outcomes.referenced.cmp(&b.outcomes.referenced),
                    Col::Weeks | Col::Format => std::cmp::Ordering::Equal,
                };
                let o = o.then_with(|| a.tool.cmp(&b.tool));
                if dir == ColumnSort::Descending {
                    o.reverse()
                } else {
                    o
                }
            });
        }
        self.rows = std::iter::once(r.all.clone()).chain(tools).collect();
    }

    /// The row of the selected tool.
    pub fn selected_row(&self) -> usize {
        (self.rows.iter())
            .position(|r| r.tool == self.selected)
            .unwrap_or(0)
    }
}

impl TableDelegate for ToolRows {
    fn columns_count(&self, _: &App) -> usize {
        self.cols.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let c = self.cols[col_ix];
        let (key, w, right) = spec(c);
        let col = Column::new(col_ix.to_string(), t!(key).to_string()).width(px(w));
        let col = match c {
            Col::Outputs => col.descending(),
            Col::Weeks | Col::Format => col,
            _ => col.sortable(),
        };
        if right { col.text_right() } else { col }
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        self.sort = (sort != ColumnSort::Default).then_some((self.cols[col_ix], sort));
        self.apply_sort();
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<gpui::Div> {
        let t = tokens(cx);
        let row = div().id(("tools-row", row_ix)).group(ROW_GROUP);
        let row = if row_ix == 0 {
            row.border_b_2().border_color(t.ink)
        } else {
            row
        };
        if row_ix == self.selected_row() {
            row.border_l_3().border_color(t.fill_hl).bg(t.soft_hl)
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
        let (Some(r), Some(&col)) = (self.rows.get(row_ix), self.cols.get(col_ix)) else {
            return div().into_any_element();
        };
        let name = r
            .tool
            .clone()
            .unwrap_or_else(|| t!("tools.all_tools").to_string());
        let Some(shown) = &self.shown else {
            return div().into_any_element();
        };
        let lines = shown.lines_for(&r.tool);
        let req = |what: &str, value: String| SourceRequest {
            occurrences: Default::default(),
            what: t!(what).to_string(),
            subject: format!("{}, {}", self.label, name),
            value,
            sources: lines.all.clone(),
            marks: &[],
        };
        let right = |e: gpui::AnyElement| div().w_full().flex().justify_end().child(e);
        let counted = |id: &'static str, what: &str, v: String| {
            right(number(
                (id, row_ix),
                v.clone(),
                Some(req(what, v)),
                false,
                t,
            ))
            .into_any_element()
        };
        match col {
            Col::Tool if row_ix == 0 => div()
                .flex()
                .gap(px(8.))
                .child(div().font_weight(gpui::FontWeight::BOLD).child(name))
                .child(
                    div().text_color(t.ink_muted).child(
                        match self.rows.len() - 1 {
                            1 => t!("tools.n_tools_one"),
                            n => t!("tools.n_tools", count = format::count(n as u64)),
                        }
                        .to_string(),
                    ),
                )
                .into_any_element(),
            Col::Tool => div()
                .truncate()
                .child(format::middle(&name, 17))
                .into_any_element(),
            Col::Format => div().flex().children(kind_tag(r, t)).into_any_element(),
            Col::Outputs => counted(
                "tools-outputs",
                "tools.col_outputs",
                format::count(r.outputs.len() as u64),
            ),
            Col::Size => counted("tools-size", "tools.col_size", format::count(r.chars)),
            Col::Median => {
                let v = format::count(r.median_chars);
                // The median is one output's size, so it opens that line.
                let req = SourceRequest {
                    sources: lines.median.clone(),
                    ..req("tools.col_median", v.clone())
                };
                right(number(("tools-median", row_ix), v, Some(req), false, t)).into_any_element()
            }
            Col::Share => {
                let share = r.share();
                let text = share_text(share);
                let cell = match share {
                    // A fixed width keeps the bars in one column.
                    Share::Known(_) => div()
                        .w(px(44.))
                        .flex()
                        .justify_end()
                        .text_color(t.hint)
                        .child(number(
                            ("tools-share", row_ix),
                            text.clone(),
                            Some(req("tools.col_share", text)),
                            false,
                            t,
                        )),
                    Share::NotKnown => div().flex().child(unknown_tag(text, t)),
                    Share::NothingNew => div().text_color(t.ink_muted).child(text),
                };
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(share_bar(share, t))
                    .child(cell)
                    .into_any_element()
            }
            Col::Outcomes => outcome_bar(&r.outcomes, 100., t).into_any_element(),
            Col::Weeks => match (self.scale, &self.shown) {
                (Some(scale), Some(s)) => {
                    sparkline(&r.weeks, scale, &s.marks, t).into_any_element()
                }
                _ => div().into_any_element(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_cells() {
        assert_eq!(share_text(Share::Known(0.094)), "9.4%");
        assert_eq!(share_text(Share::Known(0.18)), "18%");
        assert_eq!(share_text(Share::Known(0.035)), "3.5%");
        assert_eq!(share_text(Share::Known(0.0)), "0%");
        assert_eq!(share_text(Share::Known(1.0)), "100%");
        assert_eq!(share_text(Share::NothingNew), "Nothing new");
        assert_eq!(share_text(Share::NotKnown), "Not known");
    }

    /// With a tool open, the mockups keep Tool, Outputs and Referenced, and
    /// Format stays beside the tool.
    #[test]
    fn the_narrowest_tables_keep_four_columns() {
        assert_eq!(
            columns(FIVE_WIDTH - 1.),
            [Col::Tool, Col::Format, Col::Outputs, Col::Share]
        );
        assert_eq!(columns(FIVE_WIDTH).len(), 6);
    }

    #[test]
    fn narrow_tables_hide_median_and_weeks() {
        // At 1280×800 the left pane is about 680 px wide, and the design
        // hides these two there.
        let narrow = columns(ALL_WIDTH - 1.);
        assert!(!narrow.contains(&Col::Median) && !narrow.contains(&Col::Weeks));
        assert_eq!(narrow.len(), 6);
        const { assert!(ALL_WIDTH > 690.) };
        // The new column takes no room from the others: all of them fit
        // where seven did, and six fit at 1280×800 (about 646 px).
        const { assert!(ALL_WIDTH <= 784.) };
        const { assert!(FIVE_WIDTH <= 640.) };
        // Format stays at every width, next to the tool.
        assert_eq!(columns(0.)[..2], [Col::Tool, Col::Format]);
        let wide = columns(ALL_WIDTH);
        assert_eq!(
            wide,
            [
                Col::Tool,
                Col::Format,
                Col::Outputs,
                Col::Size,
                Col::Median,
                Col::Share,
                Col::Outcomes,
                Col::Weeks
            ]
        );
    }
}
