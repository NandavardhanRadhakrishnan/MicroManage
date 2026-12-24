//! Delegation flags on the Lifetime page: the stepper in the header, the
//! flag bar under the items, the flags beside a step's calls and the two
//! calls side by side. Core finds the flags (`page_flags`).

use std::sync::Arc;

use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, Rgba,
    StatefulInteractiveElement, Styled, div, px,
};
use micromanage_core::detect::FlagKind;
use micromanage_core::findings::{Rule, matched_rule};
use micromanage_core::page_flags::PageFlag;
use rust_i18n::t;

use crate::format;
use crate::lifetime_step::{call_name, call_view, step_no};
use crate::lifetime_view::{Data, LifetimeView, Side};
use crate::run_view::call_title;
use crate::theme::{Text, TextStyle, Tokens, space};
use crate::widgets::{ButtonKind, button, stepper};

pub(crate) fn flag_label(kind: FlagKind) -> String {
    match kind {
        FlagKind::Rediscovery => t!("delegation.flag_rediscovery"),
        FlagKind::RepeatedWork => t!("delegation.flag_repeated"),
        FlagKind::SiblingOverlap => t!("delegation.flag_sibling"),
    }
    .to_string()
}

pub(crate) fn flag_colour(kind: FlagKind, t: &Tokens) -> Rgba {
    match kind {
        FlagKind::Rediscovery => t.soft_hl,
        FlagKind::RepeatedWork => t.soft_wait,
        FlagKind::SiblingOverlap => t.soft_tool,
    }
}

/// A flag's kind in its colour, framed when it is the selected flag.
pub(crate) fn flag_chip(kind: FlagKind, selected: bool, t: &Tokens) -> Div {
    let c = flag_colour(kind, t);
    div()
        .flex_none()
        .px(px(6.))
        .bg(c)
        .border_1()
        .border_color(if selected { t.trace } else { c })
        .text(Text::Caption)
        .text_color(t.ink)
        .child(flag_label(kind))
}

/// The flag `by` away from the selected one, going round. With none
/// selected, forward starts at the first and back at the last.
pub(crate) fn stepped(selected: Option<usize>, by: isize, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let n = count as isize;
    let at = match selected {
        Some(i) => i as isize + by,
        None if by < 0 => n + by,
        None => by - 1,
    };
    Some(at.rem_euclid(n) as usize)
}

/// The stepper's text: which flag is selected, or how many there are.
pub(crate) fn stepper_text(selected: Option<usize>, count: usize) -> String {
    match (selected, count) {
        (Some(i), n) => t!("delegation.flags", n = i + 1, total = n).to_string(),
        (None, 1) => t!("life.flag_one").to_string(),
        (None, n) => t!("life.flag_count", count = format::count(n as u64)).to_string(),
    }
}

/// What the flag means: the after-handback sentence for repeated work that
/// follows a handback, else the rule's own text.
fn why(d: &Data, f: &PageFlag) -> String {
    let [(first, a), (second, b)] = &f.calls;
    let rule = matched_rule(&f.flag, &d.session);
    let handback = d.session.agents[*first]
        .handbacks
        .iter()
        .min_by_key(|h| h.at.ts);
    match handback {
        Some(h) if rule == Rule::AfterHandback => t!(
            "delegation.evidence_repeated",
            child = d.agent_name(*first),
            child_time = format::clock_secs(a.start),
            parent = d.agent_name(*second),
            parent_time = format::clock_secs(b.start),
            gap = format::duration(b.start - h.at.ts)
        )
        .to_string(),
        _ => crate::source_view::rule_text(rule, 0),
    }
}

/// The two calls in one line: who made each, when, and what it was.
fn calls_line(d: &Data, f: &PageFlag) -> String {
    let side = |(agent, c): &(usize, micromanage_core::breakdown::Call)| {
        format!(
            "{}  {}  {}",
            d.agent_name(*agent),
            format::clock_secs(c.start),
            call_name(c)
        )
    };
    format!("{}   →   {}", side(&f.calls[0]), side(&f.calls[1]))
}

impl LifetimeView {
    /// [ and ]: the previous or next flag, at its step.
    pub fn step_flag(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        if let Some(i) = stepped(self.flag, by, d.flags.len()) {
            self.select_flag(i, cx);
        }
    }

    pub(crate) fn select_flag(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        let Some(f) = d.flags.get(i) else { return };
        self.close_handoff(cx);
        self.select_step(f.step, cx);
        self.flag = Some(i);
        cx.notify();
    }

    /// The selected flag's two calls, the earlier one on top.
    fn view_both(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.data() else { return };
        let Some(f) = self.flag.and_then(|i| d.flags.get(i)) else {
            return;
        };
        let subject = self.subject(&d);
        let [(first, a), (second, b)] = &f.calls;
        let top = call_view(a, d.agent_name(*first), subject.clone());
        let bottom = call_view(b, d.agent_name(*second), subject);
        self.detail_first.update(cx, |p, cx| p.show_span(top, cx));
        self.detail.update(cx, |p, cx| p.show_span(bottom, cx));
        self.show(Side::Both, cx);
    }

    pub(crate) fn render_both(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::theme::tokens(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .border_b_1()
                    .border_color(t.frame)
                    .child(self.detail_first.clone()),
            )
            .child(div().flex_1().min_h_0().child(self.detail.clone()))
            .into_any_element()
    }

    /// ◂ Flag 7 of 11 ▸ in the header, when the agent has flags.
    pub(crate) fn flag_stepper(&self, d: &Data, cx: &mut Context<Self>) -> Option<Div> {
        if d.flags.is_empty() {
            return None;
        }
        let t = crate::theme::tokens(cx);
        let view = cx.entity();
        let text = stepper_text(self.flag, d.flags.len());
        Some(
            stepper("life-flag", text, t, move |by, _, cx| {
                view.update(cx, |v, cx| v.step_flag(by, cx))
            })
            .h(px(32.)),
        )
    }

    /// The flags on one of the step's calls, each selecting its flag.
    pub(crate) fn call_flags(
        &self,
        d: &Data,
        step: usize,
        call: &str,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = *crate::theme::tokens(cx);
        let on_call = d.flags.iter().enumerate().filter(|(_, f)| {
            f.step == step && (f.flag.call.id == call || f.flag.other_call.id == call)
        });
        let chips: Vec<_> = on_call.map(|(i, f)| (i, f.flag.kind)).collect();
        chips
            .into_iter()
            .map(|(i, kind)| {
                flag_chip(kind, self.flag == Some(i), &t)
                    .id(("life-call-flag", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |v, _, _, cx| {
                        cx.stop_propagation();
                        v.select_flag(i, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }

    /// Under the items while a flag is selected: its kind, the call, what the
    /// flag means, the stepper keys and View both calls.
    pub(crate) fn flag_bar(&self, d: &Arc<Data>, cx: &mut Context<Self>) -> Option<Div> {
        let i = self.flag?;
        let f = d.flags.get(i)?;
        let t = *crate::theme::tokens(cx);
        let colour = flag_colour(f.flag.kind, &t);
        let [_, (_, flagged)] = &f.calls;
        let both = button(
            "life-flag-both",
            t!("delegation.view_both"),
            ButtonKind::Primary,
            true,
            &t,
            cx.listener(|v, _, _, cx| v.view_both(cx)),
        );
        let place = t!("life.flag_at", step = step_no(f.step)).to_string();
        Some(
            div()
                .flex_none()
                .px(space::PANEL_PAD)
                .py(px(10.))
                .flex()
                .items_center()
                .gap(px(16.))
                .bg(colour.alpha(0.45))
                .border_1()
                .border_color(colour)
                .child(flag_chip(f.flag.kind, false, &t).border_color(t.trace))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text(Text::Heading).truncate().child(format!(
                            "{} {}",
                            flagged.name,
                            call_title(flagged)
                        )))
                        .child(div().text(Text::Body).child(why(d, f)))
                        .child(
                            div()
                                .text(Text::Data)
                                .text_color(t.ink_muted)
                                .truncate()
                                .child(format!("{place}    {}", calls_line(d, f))),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text(Text::Data)
                        .whitespace_nowrap()
                        .child(format!(
                            "{}  {}",
                            t!("delegation.keys"),
                            stepper_text(self.flag, d.flags.len())
                        )),
                )
                .child(both),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifetime_view::tests::data;

    #[test]
    fn stepping_goes_round_and_starts_at_either_end() {
        assert_eq!(stepped(None, 1, 3), Some(0));
        assert_eq!(stepped(None, -1, 3), Some(2));
        assert_eq!(stepped(Some(2), 1, 3), Some(0));
        assert_eq!(stepped(Some(0), -1, 3), Some(2));
        assert_eq!(stepped(None, 1, 0), None);
    }

    #[test]
    fn the_stepper_counts_until_a_flag_is_chosen() {
        assert_eq!(stepper_text(None, 1), "1 flag");
        assert_eq!(stepper_text(None, 3), "3 flags");
        assert_eq!(stepper_text(Some(1), 3), "Flag 2 of 3");
    }

    #[test]
    fn the_bar_says_who_made_each_call() {
        let d = data("l-handoff", 1);
        let line = calls_line(&d, &d.flags[0]);
        assert!(line.starts_with("orchestrator  "), "{line}");
        assert!(line.contains("→   reviewer #1  "), "{line}");
        assert!(line.ends_with("Read src/limits.rs"), "{line}");
        assert!(!why(&d, &d.flags[0]).is_empty());
    }
}
