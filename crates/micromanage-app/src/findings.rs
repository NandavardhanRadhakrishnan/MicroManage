//! Cross-run findings and the user's corrections to the seeded agent groups.

use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, io};

use crate::scope::{Picker, Scoped};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, px,
    uniform_list,
};
use gpui_component::input::{Input, InputState};
use gpui_component::tooltip::Tooltip;
use micromanage_core::findings::Report;
use micromanage_core::findings::{Groups, Member};
use rust_i18n::t;

use crate::nav::{self, Page, SourceRequest};
use crate::store::{Failure, Store};
use crate::theme::{Text, TextStyle, panel, space, tokens};
use crate::widgets::{ButtonKind, ROW_GROUP, button, checkbox, number, segmented};

fn read(path: &Path) -> io::Result<Groups> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Groups::default()),
        Err(e) => Err(e),
    }
}

pub fn load() -> Result<Groups, Failure> {
    let Some(path) = crate::settings::path() else {
        return Ok(Groups::default());
    };
    read(&path.with_file_name("groups.toml")).map_err(|e| Failure::Groups(e.to_string()))
}

fn save(path: &Path, groups: &Groups) -> io::Result<()> {
    let text = toml::to_string(groups).map_err(io::Error::other)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, text)?;
    fs::rename(tmp, path)
}

fn agents<'a>(report: &'a Report, project: Option<&str>) -> impl Iterator<Item = &'a str> {
    project
        .and_then(|key| report.projects.get(key))
        .into_iter()
        .flat_map(|p| p.by_agent.keys().map(String::as_str))
}

pub struct Board {
    store: Entity<Store>,
    groups_scroll: UniformListScrollHandle,
    ranking_scroll: UniformListScrollHandle,
    editing: bool,
    project: Picker,
    agent: Picker,
    name: Entity<InputState>,
    selected: BTreeSet<String>,
    error: Option<String>,
}

fn toggle(set: &mut BTreeSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.to_owned());
    }
}

impl Board {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let project = Picker::new(window, cx, Self::change_project);
        let agent = Picker::new(window, cx, Self::change_agent);
        cx.subscribe_in(
            &store,
            window,
            |this, _, _: &crate::store::Changed, window, cx| {
                this.refresh_filters(window, cx);
            },
        )
        .detach();
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let mut board = Self {
            project,
            agent,
            store,
            groups_scroll: UniformListScrollHandle::new(),
            ranking_scroll: UniformListScrollHandle::new(),
            editing: false,

            name: cx
                .new(|cx| InputState::new(window, cx).placeholder(t!("rollup.name").to_string())),
            selected: BTreeSet::new(),
            error: None,
        };
        board.refresh_filters(window, cx);
        board
    }

    fn change(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Groups)) -> bool {
        let store = self.store.read(cx);
        if store.busy {
            return false;
        }
        let mut groups = store.snapshot.groups.clone();
        edit(&mut groups);
        self.error = match crate::settings::path() {
            Some(path) => save(&path.with_file_name("groups.toml"), &groups)
                .err()
                .map(|e| t!("rollup.save_failed", reason = e.to_string()).to_string()),
            None => Some(t!("rollup.no_config").to_string()),
        };
        cx.notify();
        if self.error.is_some() {
            return false;
        }
        self.store.update(cx, |s, cx| s.refresh(false, cx));
        true
    }

    fn select(&mut self, cx: &mut Context<Self>, matches: impl Fn(&Member) -> bool) {
        self.selected.extend(
            self.store
                .read(cx)
                .snapshot
                .findings
                .members
                .iter()
                .filter(|m| matches(m))
                .map(|m| m.id.clone()),
        );
        cx.notify();
    }

    fn member_row(
        this: &Entity<Self>,
        i: usize,
        snap: &crate::store::Snapshot,
        cx: &gpui::App,
    ) -> AnyElement {
        let t = tokens(cx);
        let busy = this.read(cx).store.read(cx).busy;
        let m = &snap.findings.members[i];
        let selected = this.read(cx).selected.contains(&m.id);
        let session_id = m.session.clone();
        let index = m.index;
        let title = m.agent.clone();
        let group = m.group.clone();
        let full_name = group.clone();
        let id = m.id.clone();
        let pick = this.clone();
        let all = this.clone();
        let mut row = div()
            .h(px(66.))
            .flex()
            .items_center()
            .gap(space::GAP)
            .border_b_1()
            .border_color(t.rule)
            .when(selected, |r| r.bg(t.soft_hl))
            .child(
                div()
                    .id(("pick", i))
                    .cursor_pointer()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .w(px(200.))
                    .flex_none()
                    .tooltip(move |window, cx| Tooltip::new(full_name.clone()).build(window, cx))
                    .child(checkbox(selected, t))
                    .child(div().truncate().child(group.clone()))
                    .on_click(move |_, _, cx| {
                        pick.update(cx, |v, cx| {
                            toggle(&mut v.selected, &id);
                            cx.notify();
                        })
                    }),
            )
            .child(
                div()
                    .id(("open", i))
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.label))
                    .child(
                        div().truncate().child(
                            t!(
                                "rollup.member",
                                agent = &m.agent,
                                index = index,
                                session = &m.session
                            )
                            .to_string(),
                        ),
                    )
                    .child(div().truncate().text_color(t.ink_muted).child(
                        crate::format::one_line(m.brief.as_deref().unwrap_or_default()).to_string(),
                    ))
                    .on_click(move |_, _, cx| {
                        nav::go(
                            Page::Run {
                                session_id: session_id.clone(),
                                title: title.clone(),
                                agent: Some(index),
                            },
                            cx,
                        )
                    }),
            )
            .child(button(
                ("all", i),
                t!("rollup.select_group"),
                ButtonKind::Outline,
                true,
                t,
                move |_, _, cx| all.update(cx, |v, cx| v.select(cx, |other| other.group == group)),
            ));
        if let Some(brief) = m.brief.clone().filter(|b| !b.trim().is_empty()) {
            let same = this.clone();
            row = row.child(button(
                ("brief", i),
                t!("rollup.brief"),
                ButtonKind::Outline,
                true,
                t,
                move |_, _, cx| {
                    same.update(cx, |v, cx| {
                        v.select(cx, |other| other.brief.as_ref() == Some(&brief))
                    })
                },
            ));
        }
        for (whole, key, excluded) in [
            (false, &m.id, snap.groups.excluded.contains(&m.id)),
            (
                true,
                &m.group,
                snap.groups.excluded_groups.contains(&m.group),
            ),
        ] {
            let label = match (whole, excluded) {
                (false, false) => t!("rollup.exclude_run"),
                (false, true) => t!("rollup.include_run"),
                (true, false) => t!("rollup.exclude_group"),
                (true, true) => t!("rollup.include_group"),
            };
            let key = key.clone();
            let board = this.clone();
            row = row.child(button(
                (if whole { "group" } else { "run" }, i),
                label,
                ButtonKind::Outline,
                !busy,
                t,
                move |_, _, cx| {
                    board.update(cx, |v, cx| {
                        v.change(cx, |g| {
                            toggle(
                                if whole {
                                    &mut g.excluded_groups
                                } else {
                                    &mut g.excluded
                                },
                                &key,
                            )
                        });
                    })
                },
            ));
        }
        row.into_any_element()
    }

    fn groups(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let snap = self.store.read(cx).snapshot.clone();
        let busy = self.store.read(cx).busy;
        let this = cx.entity();
        let list = uniform_list(
            "members",
            snap.findings.members.len(),
            move |range, _, cx| {
                range
                    .map(|i| Self::member_row(&this, i, &snap, cx))
                    .collect()
            },
        )
        .track_scroll(&self.groups_scroll)
        .size_full();
        let selected = !self.selected.is_empty();
        div()
            .flex()
            .flex_col()
            .gap(space::GAP)
            .size_full()
            .child(
                if busy {
                    t!("rollup.refreshing")
                } else {
                    t!("rollup.instructions")
                }
                .to_string(),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::GAP)
                    .child(t!("rollup.selected", count = self.selected.len()).to_string())
                    .child(button(
                        "clear",
                        t!("rollup.clear"),
                        ButtonKind::Outline,
                        selected,
                        t,
                        cx.listener(|v, _, _, cx| {
                            v.selected.clear();
                            cx.notify();
                        }),
                    ))
                    .child(div().flex_1().child(Input::new(&self.name)))
                    .child(button(
                        "assign",
                        t!("rollup.assign"),
                        ButtonKind::Primary,
                        selected && !busy,
                        t,
                        cx.listener(|v, _, _, cx| {
                            let name = v.name.read(cx).value().trim().to_owned();
                            if name.is_empty() {
                                v.error = Some(t!("rollup.empty_name").to_string());
                                cx.notify();
                                return;
                            }
                            let ids = v.selected.clone();
                            if v.change(cx, |g| {
                                g.names.extend(ids.into_iter().map(|id| (id, name.clone())))
                            }) {
                                v.selected.clear();
                            }
                        }),
                    )),
            )
            .children(
                self.error
                    .clone()
                    .map(|message| div().text_color(t.trace).child(message)),
            )
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element()
    }

    fn refresh_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snap = self.store.read(cx).snapshot.clone();
        let report = &snap.findings;
        if report.members.is_empty() {
            self.selected.clear();
            self.error = None;
        }
        self.project.projects(
            report
                .projects
                .iter()
                .map(|(k, p)| (k.as_str(), p.name.as_str())),
            window,
            cx,
        );
        self.agent
            .agents(agents(report, self.project.key.as_deref()), window, cx);
        cx.notify();
    }
}
impl Scoped for Board {
    fn project(&self) -> &Picker {
        &self.project
    }
    fn agent(&self) -> &Picker {
        &self.agent
    }
    fn change_project(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.key == key {
            return;
        }
        self.project.pick(key, window, cx);
        self.agent.key = None;
        let snapshot = self.store.read(cx).snapshot.clone();
        let items = agents(&snapshot.findings, self.project.key.as_deref());
        self.agent.agents(items, window, cx);
        self.ranking_scroll = UniformListScrollHandle::new();
        cx.notify();
    }
    fn change_agent(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.agent.pick(key, window, cx);
        self.ranking_scroll = UniformListScrollHandle::new();
        cx.notify();
    }
}
impl Board {
    fn ranking(&self, cx: &Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let snap = self.store.read(cx).snapshot.clone();
        let agent = self.agent.key.clone();
        let project = self.project.key.clone();
        let count = snap
            .findings
            .ranking(project.as_deref(), agent.as_deref())
            .len();
        if count == 0 {
            return div()
                .child(
                    if self.agent.key.is_some() {
                        t!("scope.empty")
                    } else {
                        t!("rollup.empty")
                    }
                    .to_string(),
                )
                .into_any_element();
        }
        uniform_list("ranking", count, move |range, _, _| {
            let rows = snap.findings.ranking(project.as_deref(), agent.as_deref());
            range
                .map(|i| {
                    let row = &rows[i];
                    let value = crate::run_view::finding_text(&row.finding);
                    let frequency = t!(
                        "rollup.frequency",
                        affected = row.affected,
                        total = row.total
                    )
                    .to_string();
                    let request = SourceRequest {
                        occurrences: row.finding.occurrences.clone().into(),
                        what: frequency.clone(),
                        subject: row.group.clone(),
                        value: value.clone(),
                        sources: row.finding.sources.clone().into(),
                        marks: match row.finding.kind {
                            micromanage_core::findings::Kind::Permission => nav::MARK_TIME,
                            micromanage_core::findings::Kind::Error => &["is_error", "timestamp"],
                            micromanage_core::findings::Kind::Cache => nav::MARK_TOKENS,
                            _ => nav::MARK_TIME,
                        },
                    };
                    div()
                        .group(ROW_GROUP)
                        .h(px(68.))
                        .border_b_1()
                        .border_color(t.rule)
                        .flex()
                        .flex_col()
                        .justify_center()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(
                            div()
                                .flex()
                                .gap(space::GAP)
                                .text_color(t.label)
                                .child(frequency)
                                .child(div().truncate().child(row.group.clone())),
                        )
                        .child(div().flex().child(number(
                            ("finding", i),
                            value,
                            Some(request),
                            false,
                            t,
                        )))
                        .into_any_element()
                })
                .collect()
        })
        .track_scroll(&self.ranking_scroll)
        .size_full()
        .into_any_element()
    }
}

impl Render for Board {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let board = cx.entity();
        panel(t)
            .size_full()
            .flex()
            .flex_col()
            .p(space::PANEL_PAD)
            .gap(space::GAP)
            .text(Text::Data)
            .child(div().flex().gap(space::GAP).child(segmented(
                "mode",
                vec![
                    t!("rollup.ranking").to_string(),
                    t!("rollup.groups").to_string(),
                ],
                usize::from(self.editing),
                t,
                move |i, _, cx| {
                    board.update(cx, |v, cx| {
                        v.editing = i == 1;
                        cx.notify();
                    })
                },
            )))
            .when(!self.editing, |row| row.child(self.filter(cx)))
            .child(div().flex_1().min_h_0().child(if self.editing {
                self.groups(cx)
            } else {
                self.ranking(cx)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_offer_local_agents() {
        use micromanage_core::findings::ProjectFindings;
        let mut report = Report::default();
        for (slug, agent) in [("first", "reviewer"), ("second", "writer")] {
            let mut p = ProjectFindings {
                name: "app".into(),
                ..Default::default()
            };
            p.by_agent.insert(agent.into(), vec![]);
            report.projects.insert(slug.into(), p);
        }
        assert_eq!(agents(&report, None).count(), 0);
        for (slug, name) in [("first", "reviewer"), ("second", "writer")] {
            assert_eq!(agents(&report, Some(slug)).collect::<Vec<_>>(), [name]);
        }
    }

    #[test]
    fn edits_survive_reopen_and_bad_files_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config/groups.toml");
        let mut groups = read(&path).unwrap();
        groups.names.insert("session.agent".into(), "Review".into());
        toggle(&mut groups.excluded, "session.agent");
        save(&path, &groups).unwrap();
        toggle(&mut groups.excluded_groups, "Review");
        save(&path, &groups).unwrap();
        let loaded = read(&path).unwrap();
        assert_eq!(loaded.names, groups.names);
        assert_eq!(loaded.excluded, groups.excluded);
        assert_eq!(loaded.excluded_groups, groups.excluded_groups);
        fs::write(&path, "[").unwrap();
        assert!(read(&path).is_err());
    }
}
