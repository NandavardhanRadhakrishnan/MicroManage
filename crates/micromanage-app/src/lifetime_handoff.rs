//! The handoff view: the sender's context when it sent a brief, a follow-up or
//! a handback, the receiver's lifetime, and the links between them. Core finds
//! every link (`handoff`); this file draws them.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    AnyElement, Bounds, Context, HighlightStyle, InteractiveElement, InteractiveText, IntoElement,
    ParentElement, PathBuilder, Pixels, Rgba, ScrollHandle, StatefulInteractiveElement, Styled,
    StyledText, Task, UnderlineStyle, canvas, div, point, prelude::FluentBuilder, px,
};
use gpui_component::tooltip::Tooltip;
use micromanage_core::handoff::{
    Handoff, HandoffView, LINKED_HOLDERS, SenderRow, Shared, Where, Which, handoffs, load,
};
use micromanage_core::lifetime_page::{Kind, LifetimePage};
use micromanage_core::run::Session;
use rust_i18n::t;

use crate::format;
use crate::lifetime_flags::{flag_colour, flag_label};
use crate::lifetime_items::{LONG, ROW_H, kind_colour, kind_swatch, row_name};
use crate::lifetime_marks::diamond_icon;
use crate::lifetime_step::step_no;
use crate::lifetime_view::{Data, LifetimeView};
use crate::nav::{self, Page};
use crate::theme::{Text, TextStyle, Tokens, panel, space, tokens};
use crate::widgets::{ROW_GROUP, heading, number, segmented};

/// Widths of a side's name and size columns.
const NAME_W: f32 = 230.;
const SIZE_W: f32 = 64.;
/// Room for the lines between the two sides.
const GAP_W: f32 = 64.;
const PANEL_W: f32 = 320.;
const BAR_H: f32 = 10.;

enum Load {
    Reading,
    Failed(String),
    Ready(Arc<HandoffView>),
}

/// What the handoff view holds while it is open.
pub(crate) struct Handoffs {
    /// The child's messages, the tabs.
    list: Vec<Handoff>,
    tab: usize,
    load: Load,
    all: bool,
    by_size: bool,
    hover_row: Option<usize>,
    hover_value: Option<usize>,
    hover_again: Option<usize>,
    sender: ScrollHandle,
    receiver: ScrollHandle,
    _task: Task<()>,
}

/// A tab's name.
pub(crate) fn tab_label(list: &[Handoff], h: &Handoff) -> String {
    match h.which {
        Which::Brief => t!("life.ho_tab_brief").to_string(),
        Which::FollowUp(n) => {
            let follow_ups = list
                .iter()
                .filter(|h| matches!(h.which, Which::FollowUp(_)));
            if follow_ups.count() > 1 {
                t!("life.ho_tab_follow_n", n = n + 1).to_string()
            } else {
                t!("life.ho_tab_follow").to_string()
            }
        }
        Which::Handback(n) => t!("life.ho_tab_hb", n = n + 1).to_string(),
    }
}

/// The message as a sentence names it: "the brief", "handback 2".
fn message_name(h: &Handoff) -> String {
    match h.which {
        Which::Brief => t!("life.ho_l_brief").to_string(),
        Which::FollowUp(_) => t!("life.ho_l_follow").to_string(),
        Which::Handback(n) => t!("life.ho_l_hb", n = n + 1).to_string(),
    }
}

/// A link in a step card that opens the handoff view.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CardLink {
    pub child: usize,
    pub which: Which,
    pub text: String,
}

/// Every message `agent` took part in: its own brief, follow-ups and
/// handbacks when it is a subagent, then its children's.
pub(crate) fn agent_handoffs(s: &Session, agent: usize) -> Vec<Handoff> {
    let a = &s.agents[agent];
    let own = a.parent.is_some().then_some(agent);
    own.into_iter()
        .chain(a.children.iter().copied())
        .flat_map(|child| handoffs(s, child))
        .collect()
}

/// The messages that reached the agent at `step`, or that it sent then as a
/// handback.
pub(crate) fn card_links(d: &Data, step: usize) -> Vec<CardLink> {
    let agent = d.agent;
    let sent = |s: Option<usize>| s.map_or("?".into(), step_no);
    let link = |h: &Handoff| match h.which {
        Which::Brief if h.receiver == agent && h.arrived == Some(step) => Some(t!(
            "life.ev_brief",
            agent = d.agent_name(h.sender),
            step = sent(h.sent)
        )),
        Which::FollowUp(_) if h.receiver == agent && h.arrived == Some(step) => Some(t!(
            "life.ev_follow",
            agent = d.agent_name(h.sender),
            step = sent(h.sent)
        )),
        Which::Handback(i) if h.sender == agent && h.sent == Some(step) && h.arrived.is_none() => {
            Some(t!(
                "life.ev_hb_lost",
                n = i + 1,
                agent = d.agent_name(h.receiver)
            ))
        }
        Which::Handback(i) if h.sender == agent && h.sent == Some(step) => Some(t!(
            "life.ev_handback",
            n = i + 1,
            agent = d.agent_name(h.receiver),
            step = sent(h.arrived)
        )),
        Which::Handback(i) if h.receiver == agent && h.arrived == Some(step) => Some(t!(
            "life.ev_hb_in",
            n = i + 1,
            agent = d.agent_name(h.sender)
        )),
        _ => None,
    };
    let links = d.handoffs.iter().filter_map(|h| {
        Some(CardLink {
            child: h.child,
            which: h.which,
            text: link(h)?.to_string(),
        })
    });
    links.collect()
}

/// Whether the sender's side starts with linked items only.
pub(crate) fn starts_linked(h: &Handoff) -> bool {
    h.sent.is_some_and(|s| s + 1 > LONG)
}

/// How many steps a side shows: the sender's up to the one that sent.
fn shown_steps(page: &LifetimePage, upto: Option<usize>) -> usize {
    let n = page.life.steps.len();
    upto.map_or(n, |s| (s + 1).min(n)).max(1)
}

/// Where the sender's rows are listed.
fn positions(rows: &[SenderRow]) -> HashMap<usize, usize> {
    let items = rows.iter().enumerate();
    items
        .filter_map(|(i, r)| match r {
            SenderRow::Item(row) => Some((*row, i)),
            SenderRow::Fold { .. } => None,
        })
        .collect()
}

/// The middle of row `ix` of a scrolled list, kept inside the list.
fn row_y(list: Bounds<Pixels>, scroll_y: f32, ix: usize) -> f32 {
    let top = f32::from(list.origin.y);
    let y = top + scroll_y + ix as f32 * ROW_H + ROW_H / 2.;
    y.clamp(top, top + f32::from(list.size.height))
}

fn dim(c: Rgba) -> Rgba {
    Rgba { a: 0.25, ..c }
}

impl LifetimeView {
    /// B: the brief of this agent, or of its first child.
    pub fn open_brief(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        let a = &d.session.agents[d.agent];
        let child = if a.parent.is_some() {
            Some(d.agent)
        } else {
            a.children.first().copied()
        };
        if let Some(child) = child {
            self.open_handoff(child, Which::Brief, cx);
        }
    }

    pub(crate) fn open_handoff(&mut self, child: usize, which: Which, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        let list: Vec<Handoff> = d
            .handoffs
            .iter()
            .filter(|h| h.child == child)
            .cloned()
            .collect();
        let Some(tab) = list.iter().position(|h| h.which == which) else {
            return;
        };
        self.handoff = Some(self.handoff_state(&d, list, tab, cx));
        cx.notify();
    }

    fn handoff_state(
        &self,
        d: &Arc<Data>,
        list: Vec<Handoff>,
        tab: usize,
        cx: &mut Context<Self>,
    ) -> Handoffs {
        let (session, h): (Session, Handoff) = (d.session.clone(), list[tab].clone());
        let all = !starts_linked(&h);
        let read = cx.background_executor().spawn(async move {
            load(&session, &h)
                .map_err(|e| t!("life.read_failed", detail = e.to_string()).to_string())
        });
        let task = cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |v, cx| {
                if let Some(s) = v.handoff.as_mut().filter(|s| s.tab == tab) {
                    s.load = match result {
                        Ok(view) => Load::Ready(Arc::new(view)),
                        Err(e) => Load::Failed(e),
                    };
                }
                cx.notify();
            })
            .ok();
        });
        Handoffs {
            list,
            tab,
            load: Load::Reading,
            all,
            by_size: false,
            hover_row: None,
            hover_value: None,
            hover_again: None,
            sender: ScrollHandle::new(),
            receiver: ScrollHandle::new(),
            _task: task,
        }
    }

    fn pick_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        let Some(s) = self.handoff.take() else { return };
        if tab >= s.list.len() {
            self.handoff = Some(s);
            return;
        }
        self.handoff = Some(self.handoff_state(&d, s.list, tab, cx));
        cx.notify();
    }

    /// Esc: closes the handoff view. False when it is not open.
    pub(crate) fn close_handoff(&mut self, cx: &mut Context<Self>) -> bool {
        let had = self.handoff.take().is_some();
        if had {
            cx.notify();
        }
        had
    }

    fn with_handoff(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Handoffs)) {
        if let Some(s) = self.handoff.as_mut() {
            f(s);
            cx.notify();
        }
    }

    pub(crate) fn render_handoff(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> AnyElement {
        let t = *tokens(cx);
        let Some(s) = &self.handoff else {
            return div().into_any_element();
        };
        let h = &s.list[s.tab];
        let labels = s.list.iter().map(|x| tab_label(&s.list, x)).collect();
        let view = cx.entity();
        let tabs = segmented("life-ho-tab", labels, s.tab, &t, move |i, _, cx| {
            view.update(cx, |v, cx| v.pick_tab(i, cx))
        });
        let in_msg = match h.which {
            Which::Brief => Some(t!("life.col_inbrief").to_string()),
            Which::Handback(_) => None,
            Which::FollowUp(_) => Some(t!("life.col_inbrief_m", msg = message_name(h)).to_string()),
        };
        let legend = div()
            .ml_auto()
            .flex()
            .items_center()
            .gap(px(16.))
            .text(Text::Data)
            .children(in_msg.map(|m| legend_line(&m, true, t.hint, &t)))
            .child(legend_line(&t!("life.col_used"), false, t.hint, &t))
            .child(legend_line(&t!("life.col_again"), false, t.fill_hl, &t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(t.hint)
                    .child(diamond_icon(&t))
                    .child(t!("life.legend_hint").to_string()),
            );
        let top = div()
            .flex_none()
            .px(space::PANEL_PAD)
            .py(px(8.))
            .flex()
            .items_center()
            .gap(px(16.))
            .border_b_1()
            .border_color(t.frame)
            .child(heading(t!("life.railway"), &t))
            .child(tabs)
            .child(legend);
        let body = match &s.load {
            Load::Reading => div()
                .p(space::PANEL_PAD)
                .text(Text::Body)
                .child(t!("run.loading").to_string())
                .into_any_element(),
            Load::Failed(e) => div()
                .p(space::PANEL_PAD)
                .text(Text::Body)
                .child(e.clone())
                .into_any_element(),
            Load::Ready(v) => self.render_handoff_body(d, s, v, cx),
        };
        panel(&t)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(top)
            .child(div().flex_1().min_h_0().flex().child(body))
            .into_any_element()
    }

    fn render_handoff_body(
        &self,
        d: &Arc<Data>,
        s: &Handoffs,
        v: &Arc<HandoffView>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *tokens(cx);
        let rows = v.sender_rows(s.all, s.by_size);
        let sender = self.render_sender(d, s, v, &rows, cx);
        let receiver = self.render_receiver(d, s, v, cx);
        let lines = connectors(s, v, &rows, &t);
        let panel = self.render_message(d, s, v, cx);
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .child(sender)
                    .child(div().w(px(GAP_W)).flex_none())
                    .child(receiver)
                    .child(lines),
            )
            .child(panel)
            .into_any_element()
    }

    /// A side's title and the link that opens its agent at the step.
    fn side_title(
        &self,
        d: &Data,
        id: &'static str,
        agent: usize,
        steps: usize,
        open_at: Option<usize>,
        t: &Tokens,
    ) -> gpui::Div {
        let name = d.agent_name(agent);
        let head = heading(
            t!(
                "life.rail_parent",
                agent = name.clone(),
                step = format::count(steps as u64)
            ),
            t,
        );
        // A handback the parent never got has no step to open.
        let line = match open_at {
            None => div()
                .id(id)
                .text(Text::Data)
                .text_color(t.ink_muted)
                .child(t!("life.ho_not_arrived", agent = name).to_string()),
            Some(at) => {
                let page = Page::Lifetime {
                    session_id: d.session.session_id.clone(),
                    title: self.title_of(),
                    agent,
                    step: Some(at),
                    flag: None,
                };
                let open = t!("life.back_parent", agent = name, step = step_no(at)).to_string();
                let label = t.label;
                div()
                    .id(id)
                    .text(Text::Data)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(label))
                    .child(open)
                    .on_click(move |_, _, cx| nav::go(page.clone(), cx))
            }
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(head)
            .child(line)
    }

    fn render_sender(
        &self,
        d: &Arc<Data>,
        s: &Handoffs,
        v: &Arc<HandoffView>,
        rows: &[SenderRow],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *tokens(cx);
        let h = &v.handoff;
        let steps = shown_steps(&v.sender, h.sent);
        let mut col = div()
            .w(relative_w(0.5))
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(space::PANEL_PAD)
            .child(self.side_title(
                d,
                "life-ho-open-sender",
                h.sender,
                steps,
                Some(h.sent.unwrap_or(0)),
                &t,
            ));
        let msg = message_name(h);
        let notice = match (&v.context, h.sent) {
            (_, None) => Some(t!(
                "life.ho_not_sent",
                agent = d.agent_name(h.sender),
                msg = msg
            )),
            (None, Some(step)) => Some(t!(
                "life.ho_nr",
                agent = d.agent_name(h.sender),
                step = step_no(step),
                msg = msg
            )),
            _ => None,
        };
        if let Some(n) = notice {
            col = col.child(
                div()
                    .flex_none()
                    .p(px(8.))
                    .bg(t.soft_hl)
                    .border_1()
                    .border_dashed()
                    .border_color(t.fill_hl)
                    .text(Text::Data)
                    .child(n.to_string()),
            );
        }
        let total = v.sender_rows(true, false).len();
        if starts_linked(h) {
            let view = cx.entity();
            let show = segmented(
                "life-ho-show",
                vec![
                    t!(
                        "life.show_linked",
                        count = format::count(v.linked_count() as u64)
                    )
                    .to_string(),
                    t!("life.show_all", count = format::count(total as u64)).to_string(),
                ],
                usize::from(s.all),
                &t,
                move |i, _, cx| view.update(cx, |v, cx| v.with_handoff(cx, |s| s.all = i == 1)),
            );
            let view = cx.entity();
            let sort = segmented(
                "life-ho-sort",
                vec![
                    t!("life.sort_arrival").to_string(),
                    t!("life.sort_size").to_string(),
                ],
                usize::from(s.by_size),
                &t,
                move |i, _, cx| view.update(cx, |v, cx| v.with_handoff(cx, |s| s.by_size = i == 1)),
            );
            col = col.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(show)
                    .child(div().text(Text::Data).child(t!("life.sort_by").to_string()))
                    .child(sort),
            );
        }
        let view = cx.entity();
        let list = rows.iter().enumerate().map(|(i, r)| match r {
            SenderRow::Item(row) => {
                let row = *row;
                let values = v.values_of(row);
                let tag = match values.len() {
                    0 => None,
                    1 => Some(t!("life.inbrief_1").to_string()),
                    n => Some(t!("life.inbrief_n", count = n).to_string()),
                };
                let tip = sender_tip(d, v, row);
                let lit = s.hover_row == Some(row)
                    || s.hover_value.is_some_and(|x| values.contains(&x))
                    || s.hover_again
                        .is_some_and(|a| v.again[a].sender_row == Some(row));
                let view = view.clone();
                self.side_row(
                    d,
                    &v.sender,
                    (["life-ho-s", "life-ho-s-size"], i),
                    row,
                    steps,
                    tag,
                    false,
                    lit,
                    &t,
                )
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_hover(move |on, _, cx| {
                    view.update(cx, |v, cx| {
                        v.with_handoff(cx, |s| {
                            s.hover_row = if *on {
                                Some(row)
                            } else {
                                s.hover_row.filter(|r| *r != row)
                            }
                        })
                    })
                })
                .into_any_element()
            }
            SenderRow::Fold { count, chars } => {
                let label = match count {
                    1 => t!("life.gap_item_one").to_string(),
                    n => t!("life.gap_items", count = format::count(*n as u64)).to_string(),
                };
                let size = format::count(chars.value);
                let req = self.request(d, label.clone(), size.clone(), chars.sources.clone(), &[]);
                div()
                    .group(ROW_GROUP)
                    .h(px(ROW_H))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text(Text::Data)
                    .text_color(t.ink_muted)
                    .child(div().w(px(NAME_W)).flex_none().pl(px(20.)).child(label))
                    .child(
                        div()
                            .w(px(SIZE_W))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .child(number(("life-ho-fold", i), size, Some(req), false, &t)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(px(1.))
                            .border_t_1()
                            .border_dashed()
                            .border_color(t.rule),
                    )
                    .into_any_element()
            }
        });
        col.child(column_head(steps, &t))
            .child(
                div()
                    .id("life-ho-sender-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&s.sender)
                    .children(list),
            )
            .into_any_element()
    }

    fn render_receiver(
        &self,
        d: &Arc<Data>,
        s: &Handoffs,
        v: &Arc<HandoffView>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *tokens(cx);
        let h = &v.handoff;
        let steps = shown_steps(&v.receiver, None);
        let list = (0..v.receiver.rows.len()).map(|row| {
            let values = v.used_values_of(row);
            let tag = match values.len() {
                0 => None,
                1 => Some(t!("life.inbrief_1").to_string()),
                n => Some(t!("life.inbrief_n", count = n).to_string()),
            };
            let lit = s
                .hover_again
                .is_some_and(|a| v.again[a].receiver_row == Some(row))
                || s.hover_value.is_some_and(|x| values.contains(&x));
            let message = v.message_row == Some(row);
            self.side_row(
                d,
                &v.receiver,
                (["life-ho-r", "life-ho-r-size"], row),
                row,
                steps,
                tag,
                message,
                lit,
                &t,
            )
            .into_any_element()
        });
        div()
            .w(relative_w(0.5))
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(space::PANEL_PAD)
            .child(self.side_title(d, "life-ho-open-receiver", h.receiver, steps, h.arrived, &t))
            .child(column_head(steps, &t))
            .child(
                div()
                    .id("life-ho-receiver-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&s.receiver)
                    .children(list),
            )
            .into_any_element()
    }

    /// One item: swatch, name, an optional tag, size and its bar over the
    /// steps shown.
    #[allow(clippy::too_many_arguments)]
    fn side_row(
        &self,
        d: &Data,
        page: &LifetimePage,
        (ids, ix): ([&'static str; 2], usize),
        row: usize,
        steps: usize,
        tag: Option<String>,
        message: bool,
        lit: bool,
        t: &Tokens,
    ) -> gpui::Stateful<gpui::Div> {
        let r = &page.rows[row];
        let name = row_name(&r.name, d);
        let size = format::count(r.chars);
        let req = self.request(d, name.clone(), size.clone(), r.sources.clone(), &[]);
        let spans: Vec<(std::ops::Range<usize>, bool)> = r
            .spans
            .iter()
            .filter(|sp| sp.steps.start < steps)
            .map(|sp| (sp.steps.start..sp.steps.end.min(steps), sp.recorded))
            .collect();
        let (kind, t2) = (r.kind, *t);
        let bar = canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let w = f32::from(b.size.width);
                let x = |s: usize| f32::from(b.origin.x) + w * s as f32 / steps as f32;
                let y = f32::from(b.origin.y) + (ROW_H - BAR_H) / 2.;
                for (range, recorded) in &spans {
                    let bounds = Bounds::new(
                        point(px(x(range.start)), px(y)),
                        gpui::size(px((x(range.end) - x(range.start)).max(1.)), px(BAR_H)),
                    );
                    let c = if *recorded {
                        kind_colour(kind, &t2)
                    } else {
                        t2.soft_hl
                    };
                    if kind == Kind::Note && *recorded {
                        window.paint_quad(gpui::outline(bounds, c, gpui::BorderStyle::Solid));
                    } else {
                        window.paint_quad(gpui::fill(bounds, c));
                    }
                }
                if message && let Some((range, _)) = spans.first() {
                    let mark = Bounds::new(
                        point(px(x(range.start) - 3.), px(y - 3.)),
                        gpui::size(px(3.), px(BAR_H + 6.)),
                    );
                    window.paint_quad(gpui::fill(mark, t2.ink));
                }
            },
        )
        .flex_1()
        .h_full();
        let hint = t.hint;
        div()
            .id((ids[0], ix))
            .group(ROW_GROUP)
            .h(px(ROW_H))
            .flex()
            .items_center()
            .gap(px(8.))
            .text(Text::Data)
            .when(lit || message, |el| el.bg(t.soft_hint))
            .child(
                div()
                    .w(px(NAME_W))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(kind_swatch(r.kind, t))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .children(tag.map(|tag| div().flex_none().text_color(hint).child(tag))),
            )
            .child(
                div()
                    .w(px(SIZE_W))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(number((ids[1], ix), size, Some(req), false, t)),
            )
            .child(bar)
    }

    fn render_message(
        &self,
        d: &Arc<Data>,
        s: &Handoffs,
        v: &Arc<HandoffView>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *tokens(cx);
        let h = &v.handoff;
        let tab = tab_label(&s.list, h);
        let chars = format::count(v.chars.value);
        let title = t!("life.panel_msg", msg = tab.clone(), chars = chars.clone()).to_string();
        let title_req = self.request(d, tab.clone(), chars, v.chars.sources.clone(), &[]);
        let sender = d.agent_name(h.sender);
        let receiver = d.agent_name(h.receiver);
        let used = v.shared.iter().filter(|x| !x.used.is_empty()).count();
        // A handback's values come from its sender's own items, which says
        // little, so its hint is where the receiver used them.
        let hint = match (h.which, v.held_count(), used) {
            (Which::Handback(_), _, 0) => t!("life.panel_used_none", agent = receiver).to_string(),
            (Which::Handback(_), _, 1) => t!("life.panel_used_one", agent = receiver).to_string(),
            (Which::Handback(_), _, n) => {
                t!("life.panel_used", count = n, agent = receiver).to_string()
            }
            (_, 0, _) => t!("life.ho_none").to_string(),
            (_, 1, _) => t!("life.panel_hint_one", agent = sender.clone()).to_string(),
            (_, n, _) => t!("life.panel_hint", count = n, agent = sender.clone()).to_string(),
        };
        let mut ranges: Vec<(std::ops::Range<usize>, usize)> = v
            .shared
            .iter()
            .enumerate()
            .flat_map(|(i, x)| x.ranges.iter().map(move |r| (r.clone(), i)))
            .collect();
        ranges.sort_by_key(|(r, _)| r.start);
        let underline = HighlightStyle {
            underline: Some(UnderlineStyle {
                thickness: px(1.5),
                color: Some(t.hint.into()),
                wavy: false,
            }),
            color: Some(t.hint.into()),
            ..Default::default()
        };
        let lit = HighlightStyle {
            background_color: Some(t.soft_hint.into()),
            ..underline
        };
        let highlights = ranges.iter().map(|(r, i)| {
            (
                r.clone(),
                if s.hover_value == Some(*i) {
                    lit
                } else {
                    underline
                },
            )
        });
        let styled =
            StyledText::new(v.text.clone()).with_highlights(highlights.collect::<Vec<_>>());
        let view = cx.entity();
        let at: Vec<_> = ranges.clone();
        let text = InteractiveText::new("life-ho-text", styled).on_hover(move |ix, _, _, cx| {
            let value = ix.and_then(|ix| at.iter().find(|(r, _)| r.contains(&ix)).map(|(_, i)| *i));
            view.update(cx, |v, cx| {
                if v.handoff.as_ref().is_some_and(|s| s.hover_value != value) {
                    v.with_handoff(cx, |s| s.hover_value = value)
                }
            })
        });
        let values = self.render_values(d, s, v, cx);
        let again = self.render_again(d, s, v, cx);
        div()
            .id("life-ho-panel")
            .w(px(PANEL_W))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(t.frame)
            .p(space::PANEL_PAD)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                // A flex row, so the hovered number fits its text rather than
                // the panel's width.
                div()
                    .group(ROW_GROUP)
                    .flex()
                    .text(Text::Data)
                    .text_color(t.label)
                    .child(number(
                        "life-ho-msg",
                        title.to_uppercase(),
                        Some(title_req),
                        false,
                        &t,
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .text(Text::Data)
                    .text_color(t.hint)
                    .child(div().pt(px(3.)).child(diamond_icon(&t)))
                    .child(div().flex_1().min_w_0().child(hint)),
            )
            .child(
                div()
                    .p(px(10.))
                    .border_1()
                    .border_color(t.rule)
                    .text(Text::Data)
                    .child(text),
            )
            .children(values)
            .child(again)
            .into_any_element()
    }

    fn render_values(
        &self,
        d: &Arc<Data>,
        s: &Handoffs,
        v: &Arc<HandoffView>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let t = *tokens(cx);
        if v.shared.is_empty() {
            return None;
        }
        let view = cx.entity();
        let rows = v.shared.iter().enumerate().map(|(i, x)| {
            let count = match x.holders.len() {
                0 => None,
                1 => Some(t!("life.in_item_one").to_string()),
                n => Some(t!("life.in_items", count = format::count(n as u64)).to_string()),
            };
            let count = count.map(|count| {
                let req = self.request(d, x.value.clone(), count.clone(), x.sources.clone(), &[]);
                number(("life-ho-value-n", i), count, Some(req), false, &t)
            });
            let used = (!x.used.is_empty()).then(|| {
                let steps: Vec<String> = x.used.iter().map(|&s| step_no(s)).collect();
                let text = t!("life.used_at", steps = steps.join(", ")).to_string();
                let req = self.request(
                    d,
                    x.value.clone(),
                    text.clone(),
                    x.used_sources.clone(),
                    &[],
                );
                number(("life-ho-value-u", i), text, Some(req), false, &t)
            });
            let view = view.clone();
            div()
                .id(("life-ho-value", i))
                .group(ROW_GROUP)
                .min_h(px(22.))
                .flex()
                .items_center()
                .gap(px(8.))
                .when(s.hover_value == Some(i), |el| el.bg(t.soft_hint))
                .on_hover(move |on, _, cx| {
                    view.update(cx, |v, cx| {
                        v.with_handoff(cx, |s| {
                            s.hover_value = if *on {
                                Some(i)
                            } else {
                                s.hover_value.filter(|x| *x != i)
                            }
                        })
                    })
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.hint)
                        .child(x.value.clone()),
                )
                .children(count)
                .children(used)
                .into_any_element()
        });
        Some(
            div()
                .flex()
                .flex_col()
                .text(Text::Data)
                .child(heading(t!("life.panel_vals"), &t).pb(px(4.)))
                .children(rows)
                .into_any_element(),
        )
    }

    fn render_again(
        &self,
        d: &Arc<Data>,
        s: &Handoffs,
        v: &Arc<HandoffView>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *tokens(cx);
        let h = &v.handoff;
        let total = v.again_chars();
        let title = if v.again.is_empty() {
            t!("life.panel_again_none").to_string()
        } else {
            t!(
                "life.panel_again",
                count = format::count(v.again.len() as u64),
                chars = format::count(total.value)
            )
            .to_string()
        };
        let title_req = self.request(d, title.clone(), "", total.sources.clone(), &[]);
        let view = cx.entity();
        let rows = v.again.iter().enumerate().map(|(i, a)| {
            let (label, bg) = match a.flag {
                Some(kind) => (flag_label(kind), flag_colour(kind, &t)),
                None => (t!("life.ho_same").to_string(), t.board),
            };
            let steps = t!(
                "life.ho_steps",
                pstep = step_no(a.sender_step),
                cstep = step_no(a.receiver_step)
            )
            .to_string();
            let call = format!(
                "{} {}",
                a.key.tool,
                format::one_line(&a.key.target.replace('\u{1f}', " "))
            )
            .trim_end()
            .to_string();
            let req = self.request(d, call.clone(), steps.clone(), a.sources.clone(), &[]);
            let times = (a.times.value > 1).then(|| {
                t!(
                    "life.ho_again_times",
                    agent = d.agent_name(h.sender),
                    count = format::count(a.times.value as u64),
                    msg = message_name(h)
                )
                .to_string()
            });
            let tip = [
                t!("life.ho_again_t", call = call.clone()).to_string(),
                t!(
                    "life.ho_again",
                    src = d.agent_name(h.sender),
                    sstep = step_no(a.sender_step),
                    dst = d.agent_name(h.receiver),
                    dstep = step_no(a.receiver_step)
                )
                .to_string(),
                t!("life.ho_again_sz", chars = format::count(a.chars.value)).to_string(),
            ]
            .join("\n");
            let view = view.clone();
            div()
                .id(("life-ho-again", i))
                .group(ROW_GROUP)
                .py(px(6.))
                .border_b_1()
                .border_color(t.rule)
                .flex()
                .flex_col()
                .gap(px(2.))
                .when(s.hover_again == Some(i), |el| el.bg(t.ground))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_hover(move |on, _, cx| {
                    view.update(cx, |v, cx| {
                        v.with_handoff(cx, |s| {
                            s.hover_again = if *on {
                                Some(i)
                            } else {
                                s.hover_again.filter(|x| *x != i)
                            }
                        })
                    })
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .px(px(6.))
                                .bg(bg)
                                .border_1()
                                .border_color(if a.flag.is_some() { bg } else { t.rule })
                                .text(Text::Caption)
                                .child(label.to_string()),
                        )
                        .child(number(("life-ho-again-n", i), steps, Some(req), false, &t)),
                )
                .child(div().truncate().child(call))
                .children(times.map(|x| div().text_color(t.ink_muted).child(x)))
                .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .text(Text::Data)
            .child(
                div()
                    .group(ROW_GROUP)
                    .text_color(t.label)
                    .pb(px(4.))
                    .child(number(
                        "life-ho-again-h",
                        title.to_uppercase(),
                        Some(title_req),
                        false,
                        &t,
                    )),
            )
            .children(rows)
            .into_any_element()
    }
}

fn relative_w(share: f32) -> gpui::DefiniteLength {
    gpui::relative(share)
}

fn column_head(steps: usize, t: &Tokens) -> gpui::Div {
    div()
        .flex_none()
        .flex()
        .items_end()
        .gap(px(8.))
        .text(Text::Caption)
        .text_color(t.ink_muted)
        .border_b_1()
        .border_color(t.rule)
        .child(
            div()
                .w(px(NAME_W))
                .flex_none()
                .child(t!("life.col_item").to_string()),
        )
        .child(
            div()
                .w(px(SIZE_W))
                .flex_none()
                .flex()
                .justify_end()
                .child(t!("life.col_size").to_string()),
        )
        .child(step_axis(steps, t))
}

/// Step numbers over the bars: every step up to 40, and above that the first
/// step, every tenth and the last, each at its place on the axis.
fn step_axis(steps: usize, t: &Tokens) -> gpui::Div {
    let tick = |s: usize| {
        div()
            .border_l_1()
            .border_color(t.rule)
            .pl(px(3.))
            .child(step_no(s))
    };
    if steps <= LONG {
        let cells = (0..steps).map(|s| div().flex_1().min_w_0().overflow_hidden().child(tick(s)));
        return div().flex_1().min_w_0().flex().children(cells);
    }
    // The last number sits against the right edge, where its bar ends.
    let ticks = long_ticks(steps).into_iter().map(|s| {
        let at = tick(s).absolute().bottom_0();
        if s + 1 == steps {
            at.right_0()
        } else {
            at.left(gpui::relative(s as f32 / steps as f32))
        }
    });
    div()
        .flex_1()
        .min_w_0()
        .h(px(16.))
        .relative()
        .overflow_hidden()
        .children(ticks)
}

/// The labelled steps of a long axis. A tenth step close to the last one is
/// left out, so their numbers do not overlap.
fn long_ticks(steps: usize) -> Vec<usize> {
    let last = steps - 1;
    let tenths = (9..last).step_by(10).filter(|s| last - s >= 4);
    std::iter::once(0).chain(tenths).chain([last]).collect()
}

/// A short stretch of line and its name, for the legend.
fn legend_line(label: &str, dashed: bool, c: Rgba, t: &Tokens) -> gpui::Div {
    let line = div().w(px(22.)).h(px(0.)).border_t_2().border_color(c);
    let line = if dashed { line.border_dashed() } else { line };
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_color(t.ink)
        .child(line)
        .child(label.to_string())
}

/// What hovering a sender's row tells: each value it shares, where it is in
/// the item and in the message, and whether the receiver used it.
fn sender_tip(d: &Data, v: &HandoffView, row: usize) -> String {
    let h = &v.handoff;
    let sender = d.agent_name(h.sender);
    let msg = message_name(h);
    let mut lines = vec![row_name(&v.sender.rows[row].name, d)];
    let values = v.values_of(row);
    for &i in &values {
        let s: &Shared = &v.shared[i];
        let Some(x) = s.holders.iter().find(|x| x.row == row) else {
            continue;
        };
        lines.push(String::new());
        lines.push(s.value.clone());
        lines.push(match &x.place {
            Where::Call { step } => t!(
                "life.ho_from_call",
                agent = sender.clone(),
                step = step_no(*step)
            )
            .to_string(),
            Where::Line(n) => t!("life.ho_from_line", agent = sender.clone(), line = n).to_string(),
            Where::Field(f) => t!(
                "life.ho_from_field",
                agent = sender.clone(),
                field = f.clone()
            )
            .to_string(),
            Where::Item => t!("life.ho_from_item", agent = sender.clone()).to_string(),
        });
        if s.holders.len() > LINKED_HOLDERS {
            let first = s.holders.iter().map(|x| v.sender.rows[x.row].first).min();
            lines.push(
                t!(
                    "life.ho_more_src",
                    count = format::count(s.holders.len() as u64),
                    first = first.map_or("?".into(), step_no)
                )
                .to_string(),
            );
        }
        let on = s
            .lines
            .iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(
            t!(
                "life.ho_msg_line",
                msg = tab_label(std::slice::from_ref(h), h),
                line = on
            )
            .to_string(),
        );
        let receiver = d.agent_name(h.receiver);
        lines.push(if s.used.is_empty() {
            t!("life.ho_unused", agent = receiver).to_string()
        } else {
            let steps: Vec<String> = s.used.iter().map(|&s| step_no(s)).collect();
            format!(
                "◇ {}",
                t!("life.ho_used", agent = receiver, steps = steps.join(", "))
            )
        });
    }
    if !values.is_empty() {
        lines.push(String::new());
        lines.push(t!("life.ho_foot_two", msg = msg).to_string());
    }
    lines.join("\n")
}

/// The lines between the two sides, painted over them. Rows that are
/// scrolled out of view meet the edge of their list.
fn connectors(s: &Handoffs, v: &Arc<HandoffView>, rows: &[SenderRow], t: &Tokens) -> AnyElement {
    let at = positions(rows);
    let (sender, receiver) = (s.sender.clone(), s.receiver.clone());
    // A handback's values are in its sender's own items, so lines to them
    // would say nothing. Its lines go to where the receiver used them.
    let hints: Vec<(usize, usize)> = match v.handoff.which {
        Which::Handback(_) => Vec::new(),
        _ => v
            .hint_links()
            .into_iter()
            .filter_map(|(row, value)| Some((*at.get(&row)?, value)))
            .collect(),
    };
    let uses = v.use_links();
    let message = v.message_row;
    let again: Vec<(usize, usize, usize)> = v
        .again
        .iter()
        .enumerate()
        .filter_map(|(i, a)| Some((i, *at.get(&a.sender_row?)?, a.receiver_row?)))
        .collect();
    let lit_row = s.hover_row.and_then(|r| at.get(&r).copied());
    let (lit_value, lit_again) = (s.hover_value, s.hover_again);
    let any = lit_row.is_some() || lit_value.is_some() || lit_again.is_some();
    let t = *t;
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let (sb, rb) = (sender.bounds(), receiver.bounds());
            if sb.size.width <= px(0.) || rb.size.width <= px(0.) {
                return;
            }
            let (sy, ry) = (f32::from(sender.offset().y), f32::from(receiver.offset().y));
            let x0 = f32::from(sb.origin.x + sb.size.width);
            let x1 = f32::from(rb.origin.x) + 4.;
            let mut curve = |y0: f32, y1: f32, c: Rgba, dashed: bool, wide: bool| {
                let mut b = PathBuilder::stroke(px(if wide { 2. } else { 1.5 }));
                if dashed {
                    b = b.dash_array(&[px(4.), px(3.)]);
                }
                let dx = (x1 - x0) / 2.;
                b.move_to(point(px(x0), px(y0)));
                b.cubic_bezier_to(
                    point(px(x1), px(y1)),
                    point(px(x0 + dx), px(y0)),
                    point(px(x1 - dx), px(y1)),
                );
                if let Ok(path) = b.build() {
                    window.paint_path(path, c);
                }
            };
            if let Some(m) = message {
                let y1 = row_y(rb, ry, m);
                for &(ix, value) in &hints {
                    let lit = lit_row == Some(ix) || lit_value == Some(value);
                    let c = if any && !lit { dim(t.hint) } else { t.hint };
                    curve(row_y(sb, sy, ix), y1, c, true, lit);
                }
            }
            for &(i, from, to) in &again {
                let lit = lit_row == Some(from) || lit_again == Some(i);
                let c = if any && !lit {
                    dim(t.fill_hl)
                } else {
                    t.fill_hl
                };
                curve(row_y(sb, sy, from), row_y(rb, ry, to), c, false, lit);
            }
            if let Some(m) = message {
                let y1 = row_y(rb, ry, m);
                // From the message down to each later use, out into the gap
                // and back.
                for &(row, value) in &uses {
                    let lit = lit_value == Some(value);
                    let c = if any && !lit { dim(t.hint) } else { t.hint };
                    let y2 = row_y(rb, ry, row);
                    let bulge = (16. + (y2 - y1).abs() * 0.25).min(x1 - x0 - 6.);
                    let mut b = PathBuilder::stroke(px(if lit { 2. } else { 1.5 }));
                    b.move_to(point(px(x1), px(y1)));
                    b.cubic_bezier_to(
                        point(px(x1), px(y2)),
                        point(px(x1 - bulge), px(y1)),
                        point(px(x1 - bulge), px(y2)),
                    );
                    if let Ok(path) = b.build() {
                        window.paint_path(path, c);
                    }
                }
            }
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifetime_view::tests::data;

    #[test]
    fn tabs_name_each_message() {
        let d = data("l-handoff", 1);
        let list = handoffs(&d.session, 1);
        let names: Vec<_> = list.iter().map(|h| tab_label(&list, h)).collect();
        assert_eq!(names, ["Brief", "Follow-up", "Handback 1", "Handback 2"]);
    }

    #[test]
    fn step_cards_link_to_their_messages() {
        let child = data("l-handoff", 1);
        let at = |d: &Data, step| -> Vec<String> {
            card_links(d, step).into_iter().map(|l| l.text).collect()
        };
        assert_eq!(at(&child, 0), ["Brief from orchestrator step 3"]);
        assert_eq!(at(&child, 2), ["Handback 1 to orchestrator step 5"]);
        assert_eq!(at(&child, 4), ["Follow-up from orchestrator step 5"]);
        assert!(at(&child, 1).is_empty());
        let parent = data("l-handoff", 0);
        let name = parent.agent_name(1);
        assert_eq!(at(&parent, 4), [format!("Handback 1 from {name}")]);
        assert_eq!(at(&parent, 6), [format!("Handback 2 from {name}")]);
    }

    #[test]
    fn a_long_axis_labels_every_tenth_step() {
        assert_eq!(long_ticks(51), [0, 9, 19, 29, 39, 50]);
        assert_eq!(long_ticks(53), [0, 9, 19, 29, 39, 52]);
        assert_eq!(long_ticks(55), [0, 9, 19, 29, 39, 49, 54]);
    }

    #[test]
    fn a_short_sender_shows_every_item() {
        let d = data("l-handoff", 1);
        let list = handoffs(&d.session, 1);
        assert!(!starts_linked(&list[0]));
        let mut long = list[0].clone();
        long.sent = Some(LONG);
        assert!(starts_linked(&long));
    }

    #[test]
    fn rows_out_of_view_meet_the_edge() {
        let list = Bounds::new(point(px(0.), px(100.)), gpui::size(px(50.), px(110.)));
        assert_eq!(row_y(list, 0., 0), 100. + ROW_H / 2.);
        assert_eq!(row_y(list, 0., 40), 210.);
        assert_eq!(row_y(list, -10. * ROW_H, 0), 100.);
    }

    #[test]
    fn only_items_have_a_place() {
        let rows = [
            SenderRow::Item(4),
            SenderRow::Fold {
                count: 2,
                chars: micromanage_core::source::Traced::new(10, Vec::new()),
            },
            SenderRow::Item(9),
        ];
        let at = positions(&rows);
        assert_eq!((at[&4], at[&9], at.len()), (0, 2, 2));
    }

    #[test]
    fn a_row_tip_says_where_each_value_is() {
        let d = data("l-handoff", 1);
        let list = handoffs(&d.session, 1);
        let v = load(&d.session, &list[0]).unwrap();
        let read = (0..v.sender.rows.len())
            .find(|&r| row_name(&v.sender.rows[r].name, &d) == "Read src/limits.rs")
            .unwrap();
        let tip = sender_tip(&d, &v, read);
        assert!(tip.contains("orchestrator: in the call at step 1"), "{tip}");
        assert!(tip.contains("orchestrator: line 2 of this item"), "{tip}");
        assert!(tip.contains("Brief: line 1"), "{tip}");
        assert!(tip.contains("in its calls at step 1, 3"), "{tip}");
        assert!(tip.contains("two newest items"), "{tip}");
    }
}
