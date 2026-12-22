//! One delegation, opened from a timeline lane or a particular finding.
use std::sync::{Arc, Mutex};

use crate::{
    detail_pane::{DetailEvent, DetailPane, SpanSection, SpanView},
    format,
    nav::{self, MARK_TIME, Page, SourceRequest},
    pane::delegation::{BOTH, BRIEF, DETAIL, FLAGS, RETURN},
    run_view::{call_facts, call_lines, call_title, lane_name},
    theme::{Text, TextStyle, panel, space, tokens},
    widgets::{ButtonKind, button, heading, stepper},
};
use gpui::{AnyElement, Entity, Subscription, Task, Window, div, prelude::*, px};
use micromanage_core::{
    breakdown::{Call, RunBreakdown, breakdown},
    detect::{Flag, FlagKind, detect},
    findings::matched_rule,
    index::Index,
    prices::default_table,
    run::Session,
    source::LineRef,
    transcript::ToolUse,
};
use rust_i18n::t;

struct Data {
    session: Session,
    run: RunBreakdown,
    child: usize,
    flags: Vec<Flag>,
}

impl Data {
    fn new(session: Session, child: usize) -> Option<Self> {
        session.agents.get(child)?.agent_id.as_ref()?;
        let run = breakdown(&session, &default_table())?;
        let flags = detect(&session)
            .into_iter()
            .filter(|f| match f.kind {
                FlagKind::Rediscovery => f.agent == child,
                FlagKind::SiblingOverlap => f.agent == child || f.other_agent == child,
                FlagKind::RepeatedWork => {
                    f.other_agent == child && f.agent != child
                        || session.agents[child]
                            .spawn
                            .as_ref()
                            .is_some_and(|s| s.tool_use.id == f.call.id)
                }
            })
            .collect();
        Some(Self {
            session,
            run,
            child,
            flags,
        })
    }
    fn name(&self, i: usize) -> String {
        lane_name(&self.run.lanes[i])
    }
    fn pair(&self, f: &Flag) -> [(usize, Call); 2] {
        // Timeline lanes omit copied messages. Detector evidence still refers
        // to the actual transcript, so resolve the two uses there directly.
        let find = |i: usize, u: &ToolUse| {
            let result = self.session.agents[i]
                .transcript
                .tool_results()
                .find(|r| r.tool_use_id == u.id);
            (i, Call::from_use(u, result, self.run.lanes[i].span.1))
        };
        // Both spawns are calls in the parent transcript.
        let owner = if matches!(f.call.name.as_str(), "Agent" | "Task") {
            f.agent
        } else {
            f.other_agent
        };
        [find(owner, &f.other_call), find(f.agent, &f.call)]
    }
    fn selected(&self, pair: &(String, String)) -> Option<usize> {
        self.flags
            .iter()
            .position(|f| f.call.id == pair.0 && f.other_call.id == pair.1)
    }
}

enum Evidence {
    Line(LineRef),
    Call(usize, usize),
}
struct Pane {
    view: Entity<DetailPane>,
    _sub: Subscription,
}

pub struct Inspector {
    data: Option<Arc<Data>>,
    message: String,
    selected: usize,
    from_run: bool,
    panes: Vec<Pane>,
    _load: Task<()>,
}
impl Inspector {
    pub fn new(
        index: Option<Arc<Mutex<Index>>>,
        id: String,
        child: usize,
        pair: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let from_run = pair.is_none();
        let read = cx.background_executor().spawn(async move {
            let Some(index) = index else { return Ok(None) };
            let session = index
                .lock()
                .map_err(|e| e.to_string())?
                .session(&id)
                .map_err(|e| e.to_string())?;
            Ok::<_, String>(session.and_then(|s| Data::new(s, child)))
        });
        let load = cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |v, cx| {
                match result {
                    Ok(Some(data)) => {
                        if let Some(pair) = pair {
                            let Some(i) = data.selected(&pair) else {
                                v.message = t!("run.missing").to_string();
                                cx.notify();
                                return;
                            };
                            v.selected = i;
                        }
                        v.data = Some(Arc::new(data));
                    }
                    Ok(None) => v.message = t!("run.missing").to_string(),
                    Err(e) => v.message = t!("error.index", detail = e).to_string(),
                }
                cx.notify();
            })
            .ok();
        });
        Self {
            data: None,
            message: t!("run.loading").to_string(),
            selected: 0,
            from_run,
            panes: vec![],
            _load: load,
        }
    }
    pub fn close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.panes.is_empty() {
            return false;
        }
        self.panes.clear();
        cx.notify();
        true
    }
    pub fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(data) = &self.data
            && !data.flags.is_empty()
        {
            self.selected =
                (self.selected as isize + delta).rem_euclid(data.flags.len() as isize) as usize;
            self.close(cx);
            cx.notify();
        }
    }
    fn pane(&mut self, cx: &mut Context<Self>) -> Entity<DetailPane> {
        let view = cx.new(|_| DetailPane::new());
        let sub = cx.subscribe(&view, |v, _, e: &DetailEvent, cx| {
            if matches!(e, DetailEvent::Close) {
                v.close(cx);
            }
        });
        self.panes.push(Pane {
            view: view.clone(),
            _sub: sub,
        });
        cx.notify();
        view
    }
    fn show_call(&mut self, agent: String, c: &Call, cx: &mut Context<Self>) {
        let mut facts = vec![
            (t!("detail.agent").to_string(), agent.clone()),
            (t!("detail.tool").to_string(), c.name.clone()),
        ];
        facts.extend(call_facts(c, &|a, b| {
            vec![
                (t!("detail.start").to_string(), format::clock_secs(a)),
                (t!("detail.end").to_string(), format::clock_secs(b)),
                (t!("detail.duration").to_string(), format::duration(b - a)),
            ]
        }));
        let span = SpanView {
            title: call_title(c),
            sections: vec![SpanSection {
                heading: None,
                facts,
                lines: call_lines(c),
            }],
            source: SourceRequest {
                occurrences: Default::default(),
                what: call_title(c),
                subject: agent,
                value: format::duration(c.ms()),
                sources: c.sources.clone(),
                marks: MARK_TIME,
            },
        };
        self.pane(cx).update(cx, |p, cx| p.show_span(span, cx));
    }

    fn columns(&self, d: &Data, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let child = d.child;
        let a = &d.session.agents[child];
        let lane = &d.run.lanes[child];
        let card = |id: &'static str, i: usize, label: String, text: String, evidence: Evidence| {
            div()
                .id((id, i))
                .flex_none()
                .p(px(8.))
                .border_b_1()
                .border_color(t.rule)
                .hover(|s| s.bg(t.soft_hl))
                .cursor_pointer()
                .child(div().text(Text::Data).text_color(t.label).child(label))
                .child(div().text(Text::Body).child(text))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.close(cx);
                    match &evidence {
                        Evidence::Line(at) => v.pane(cx).update(cx, |p, cx| p.open(at, cx)),
                        Evidence::Call(agent, i) => {
                            let data = v.data.clone().unwrap();
                            v.show_call(data.name(*agent), &data.run.lanes[*agent].calls[*i], cx)
                        }
                    }
                }))
                .into_any_element()
        };
        let mut brief = vec![];
        if let Some(b) = &a.brief {
            brief.push(card(
                "brief",
                0,
                format::clock_secs(b.at.ts),
                b.text.clone(),
                Evidence::Line(b.at.line.clone()),
            ));
        } else if let Some(s) = &a.spawn {
            brief.push(card(
                "spawn",
                0,
                s.description.clone(),
                s.prompt.clone(),
                Evidence::Line(s.tool_use.at.line.clone()),
            ));
        }
        let mut actions = vec![];
        let mut returns = vec![];
        let mut events = vec![];
        for (i, m) in a.coordinator_messages.iter().enumerate() {
            if a.brief.as_ref() == Some(m) {
                continue;
            }
            brief.push(card(
                "follow",
                i,
                t!("delegation.follow_up", time = format::clock_secs(m.at.ts)).to_string(),
                m.text.clone(),
                Evidence::Line(m.at.line.clone()),
            ));
            events.push((
                m.at.ts,
                card(
                    "message",
                    i,
                    format::clock_secs(m.at.ts),
                    t!("delegation.event_message").to_string(),
                    Evidence::Line(m.at.line.clone()),
                ),
            ));
        }
        for (i, c) in lane.calls.iter().enumerate() {
            let time = format::clock_secs(c.start);
            if c.name == "SubagentHandback" {
                let label = if returns.len() == 1 {
                    t!("delegation.second_handback", time = &time).to_string()
                } else {
                    time.clone()
                };
                returns.push(card(
                    "handback",
                    i,
                    label,
                    c.target.clone(),
                    Evidence::Call(child, i),
                ));
                events.push((
                    c.start,
                    card(
                        "return",
                        i,
                        time,
                        t!("delegation.event_handback").to_string(),
                        Evidence::Call(child, i),
                    ),
                ));
            } else {
                events.push((
                    c.start,
                    card(
                        "action",
                        i,
                        format!("{time}   {}", c.name),
                        c.target.clone(),
                        Evidence::Call(child, i),
                    ),
                ));
            }
        }
        if returns.is_empty()
            && a.finished
            && let Some(r) = a.transcript.responses().last()
            && !r.text.is_empty()
            && let Some(at) = r.lines.last()
        {
            returns.push(card(
                "final",
                0,
                format::clock_secs(at.ts),
                r.text.clone(),
                Evidence::Line(at.line.clone()),
            ));
        }
        for (i, flag) in d.flags.iter().enumerate() {
            let (label, color) = match flag.kind {
                FlagKind::RepeatedWork => (t!("delegation.flag_repeated"), t.soft_wait),
                FlagKind::SiblingOverlap => (t!("delegation.flag_sibling"), t.soft_tool),
                FlagKind::Rediscovery => (t!("delegation.flag_rediscovery"), t.soft_hl),
            };
            let ts = if flag.agent == child {
                flag.call.at.ts
            } else if flag.call.name == "Agent" || flag.call.name == "Task" {
                lane.span.0
            } else {
                flag.other_call.at.ts
            };
            events.push((
                ts,
                div()
                    .id(("flag-chip", i))
                    .flex_none()
                    .cursor_pointer()
                    .p(px(6.))
                    .bg(color)
                    .border_1()
                    .border_color(if self.selected == i { t.trace } else { color })
                    .text(Text::Data)
                    .child(format!("{}  {}", label, format::clock_secs(ts)))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.close(cx);
                        v.selected = i;
                        cx.notify()
                    }))
                    .into_any_element(),
            ));
        }
        events.sort_by_key(|e| e.0);
        actions.extend(events.into_iter().map(|e| e.1));
        let column = |key: &'static str, items: Vec<AnyElement>| {
            let mut body = div()
                .id(key)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col();
            if items.is_empty() {
                body = body.child(
                    div()
                        .p(px(8.))
                        .text(Text::Body)
                        .text_color(t.ink_muted)
                        .child(t!("delegation.empty").to_string()),
                )
            }
            panel(t)
                .flex()
                .flex_col()
                .h_full()
                .child(heading(t!(key), t).p(px(10.)))
                .child(body.children(items))
        };
        BRIEF
            .track(
                DETAIL
                    .other(div())
                    .flex()
                    .h_full()
                    .child(BRIEF.sized(column("delegation.brief", brief), cx))
                    .child(BRIEF.gap())
                    .child(
                        RETURN.track(
                            BRIEF
                                .other(div())
                                .flex()
                                .h_full()
                                .child(RETURN.other(column("delegation.actions", actions)))
                                .child(RETURN.gap())
                                .child(RETURN.sized(column("delegation.handback", returns), cx)),
                            px(0.),
                        ),
                    ),
                px(0.),
            )
            .into_any_element()
    }

    fn flags(&self, d: &Data, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let bar = panel(t)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(10.));
        let Some(f) = d.flags.get(self.selected) else {
            return bar
                .child(t!("delegation.no_flags").to_string())
                .into_any_element();
        };
        let this = cx.entity();
        let [(first, a), (second, b)] = d.pair(f);
        let summary = format!(
            "{}  {}  {}   →   {}  {}  {}",
            d.name(first),
            format::clock_secs(a.start),
            format_args!("{} {}", a.name, call_title(&a)),
            d.name(second),
            format::clock_secs(b.start),
            format_args!("{} {}", b.name, call_title(&b))
        );
        let row = div()
            .id("flags")
            .flex()
            .items_center()
            .flex_none()
            .gap(px(6.))
            .overflow_x_scroll()
            .child(stepper(
                "flag",
                t!(
                    "delegation.flags",
                    n = self.selected + 1,
                    total = d.flags.len()
                )
                .to_string(),
                t,
                move |delta, _, cx| this.update(cx, |v, cx| v.step(delta, cx)),
            ))
            .child(button(
                "both",
                t!("delegation.view_both"),
                ButtonKind::Outline,
                true,
                t,
                cx.listener(|v, _, _, cx| {
                    let d = v.data.clone().unwrap();
                    v.close(cx);
                    for (owner, c) in d.pair(&d.flags[v.selected]) {
                        v.show_call(d.name(owner), &c, cx)
                    }
                }),
            ));
        let rule = matched_rule(f, &d.session);
        let why = if rule == micromanage_core::findings::Rule::AfterHandback
            && let Some(h) = d.session.agents[first]
                .handbacks
                .iter()
                .min_by_key(|h| h.at.ts)
        {
            t!(
                "delegation.evidence_repeated",
                child = d.name(first),
                child_time = format::clock_secs(a.start),
                parent = d.name(second),
                parent_time = format::clock_secs(b.start),
                gap = format::duration(b.start - h.at.ts)
            )
            .to_string()
        } else {
            crate::source_view::rule_text(rule, 0)
        };
        bar.child(row)
            .child(
                div()
                    .id(("flag-text", self.selected))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(div().text(Text::Body).child(why))
                    .child(div().text(Text::Data).child(summary)),
            )
            .into_any_element()
    }
}
impl Render for Inspector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let page = div().size_full().flex().flex_col().gap(space::GAP);
        let Some(d) = self.data.as_deref() else {
            return page.child(self.message.clone());
        };
        let id = d.session.session_id.clone();
        let agent = d.child;
        let title = d.session.agents[0]
            .transcript
            .user_messages()
            .next()
            .map(|m| format::one_line(&m.text).to_string())
            .unwrap_or_else(|| id.clone());
        let from_run = self.from_run;
        let lane = &d.run.lanes[agent];
        let wait = micromanage_core::attribution::time_split(&lane.bars)
            .value
            .waiting(micromanage_core::attribution::WaitKind::Coordinator);
        let meta = format!(
            "{} {}    {}    {}",
            t!("time.wall"),
            format::duration(lane.wall.value),
            t!("run.waiting_on_coordinator", time = format::duration(wait)),
            t!("run.calls", count = lane.calls.len())
        );
        let header = div()
            .flex()
            .items_center()
            .gap(space::GAP)
            .child(button(
                "back",
                t!("source.back"),
                ButtonKind::Outline,
                true,
                t,
                |_, _, cx| nav::back(cx),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text(Text::Title)
                    .child(format!("{}  ·  {}", t!("delegation.title"), d.name(agent))),
            )
            .child(div().min_w_0().truncate().text(Text::Data).child(meta))
            .child(button(
                "timeline",
                t!("delegation.show_in_timeline"),
                ButtonKind::Primary,
                true,
                t,
                cx.listener(move |v, _, _, cx| {
                    if from_run {
                        v.close(cx);
                        nav::back(cx)
                    } else {
                        nav::go(
                            Page::Run {
                                session_id: id.clone(),
                                title: title.clone(),
                                agent: Some(agent),
                            },
                            cx,
                        )
                    }
                }),
            ));
        let area = FLAGS.other(div()).flex().w_full();
        let content = match self.panes.as_slice() {
            [a, b] => BOTH.track(
                area.child(BOTH.sized(panel(t), cx).child(a.view.clone()))
                    .child(BOTH.gap())
                    .child(BOTH.other(panel(t)).child(b.view.clone())),
                px(0.),
            ),
            [p] => DETAIL.track(
                area.child(self.columns(d, cx))
                    .child(DETAIL.gap())
                    .child(DETAIL.sized(panel(t), cx).child(p.view.clone())),
                px(0.),
            ),
            _ => area.child(self.columns(d, cx)),
        };
        page.child(header).child(
            FLAGS.track(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(content)
                    .child(FLAGS.gap())
                    .child(
                        FLAGS
                            .sized(div(), cx)
                            .flex()
                            .flex_col()
                            .child(self.flags(d, cx)),
                    ),
                px(0.),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use micromanage_core::findings::analyze;

    fn fixture(id: &str) -> Session {
        let mut index = Index::open_in_memory().unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../micromanage-core/tests/fixtures/claude/projects");
        index.update(&root, &Default::default(), &|_| {}).unwrap();
        index.session(id).unwrap().unwrap()
    }

    #[test]
    fn findings_open_the_exact_pair_including_parent_respawns() {
        let mut kinds = std::collections::BTreeSet::new();
        for id in ["s-orchestrator", "s-respawn"] {
            let s = fixture(id);
            let report = analyze(std::slice::from_ref(&s), &Default::default());
            let mut count = 0;
            for (_, finding) in report.ranked(id) {
                for occurrence in &finding.occurrences {
                    for link in &occurrence.delegations {
                        let d = Data::new(s.clone(), link.agent).unwrap();
                        let i = d
                            .selected(&(link.call_id.clone(), link.other_id.clone()))
                            .unwrap();
                        let f = &d.flags[i];
                        let [(first, a), (second, b)] = d.pair(f);
                        assert_eq!(b.sources[0].at, occurrence.points.last().unwrap().at.line);
                        assert!(
                            occurrence
                                .points
                                .iter()
                                .any(|p| p.at.line == a.sources[0].at)
                        );
                        if id == "s-respawn" {
                            assert_eq!((first, second), (0, 0));
                        }
                        kinds.insert(f.kind);
                        count += 1;
                    }
                }
            }
            assert!(count > 0);
        }
        assert_eq!(kinds.len(), 3);
    }

    #[test]
    fn follow_up_falls_between_handbacks_without_a_detector_flag() {
        let s = fixture("s-background");
        assert!(Data::new(s.clone(), 0).is_none());
        let d = Data::new(s, 1).unwrap();
        assert!(d.flags.is_empty());
        let calls = &d.run.lanes[1].calls;
        let returns: Vec<_> = calls
            .iter()
            .filter(|c| c.name == "SubagentHandback")
            .collect();
        assert_eq!(returns.len(), 2);
        let msg = &d.session.agents[1].coordinator_messages[0];
        assert!(returns[0].start < msg.at.ts && msg.at.ts < returns[1].start);
        assert_eq!(returns[0].target, "README updated.");
    }
}
