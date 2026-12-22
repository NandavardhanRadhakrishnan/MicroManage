//! Shared searchable project and agent controls.
use crate::theme::{space, tokens};
use crate::widgets::{ButtonKind, button, with_arrows};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Styled, Window, div, px,
};
use gpui_component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use rust_i18n::t;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
struct Choice {
    key: Option<String>,
    title: gpui::SharedString,
}
impl SelectItem for Choice {
    type Value = Option<String>;
    fn title(&self) -> gpui::SharedString {
        self.title.clone()
    }
    fn value(&self) -> &Self::Value {
        &self.key
    }
}
type Choices = SearchableVec<Choice>;
pub struct Picker {
    state: Entity<SelectState<Choices>>,
    items: Vec<Choice>,
    pub key: Option<String>,
}
impl Picker {
    pub fn new<V: 'static>(
        window: &mut Window,
        cx: &mut Context<V>,
        change: fn(&mut V, Option<String>, &mut Window, &mut Context<V>),
    ) -> Self {
        let picker = Self {
            state: cx.new(|cx| {
                SelectState::new(SearchableVec::new(Vec::<Choice>::new()), None, window, cx)
                    .searchable(true)
            }),
            items: vec![],
            key: None,
        };
        cx.subscribe_in(
            &picker.state,
            window,
            move |this, _, e: &SelectEvent<Choices>, w, cx| {
                let SelectEvent::Confirm(key) = e;
                change(this, key.clone().flatten(), w, cx);
            },
        )
        .detach();
        picker
    }
    fn replace(&mut self, items: Vec<Choice>, window: &mut Window, cx: &mut gpui::App) {
        self.items = items;
        if !self.items.iter().any(|i| i.key == self.key) {
            self.key = None;
        }
        self.state.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(self.items.clone()), window, cx);
            state.set_selected_value(&self.key, window, cx);
        });
    }
    pub fn pick(&mut self, key: Option<String>, window: &mut Window, cx: &mut gpui::App) {
        self.key = key;
        self.state.update(cx, |state, cx| {
            state.set_selected_value(&self.key, window, cx);
            cx.notify();
        });
    }
    pub fn required(
        &mut self,
        pairs: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        if !pairs.iter().any(|(k, _)| Some(k) == self.key.as_ref()) {
            self.key = pairs.first().map(|(k, _)| k.clone());
        }
        self.replace(
            pairs
                .into_iter()
                .map(|(key, title)| Choice {
                    key: Some(key),
                    title: title.into(),
                })
                .collect(),
            window,
            cx,
        );
    }
    pub fn next(&self, delta: isize) -> Option<String> {
        let current = self
            .items
            .iter()
            .position(|i| i.key == self.key)
            .unwrap_or_default();
        let n = self.items.len() as isize;
        self.items[(current as isize + delta).rem_euclid(n) as usize]
            .key
            .clone()
    }
    pub fn control(
        &self,
        id: &'static str,
        label: &str,
        cx: &gpui::App,
        step: impl Fn(isize, &mut Window, &mut gpui::App) + Clone + 'static,
    ) -> AnyElement {
        let t = tokens(cx);
        let center = Select::new(&self.state)
            .appearance(false)
            .w(px(198.))
            .h(px(30.))
            .menu_width(px(350.))
            .search_placeholder(t!("scope.search").to_string())
            .accessibility_label(label.to_owned())
            .highlight_matches(true);
        with_arrows(id, center, t, step).into_any_element()
    }
}
impl Picker {
    pub fn projects<'a>(
        &mut self,
        pairs: impl Iterator<Item = (&'a str, &'a str)>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.replace(project_choices(pairs), window, cx);
    }
    pub fn agents<'a>(
        &mut self,
        names: impl Iterator<Item = &'a str>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        let mut items = vec![Choice {
            key: None,
            title: t!("scope.all").to_string().into(),
        }];
        items.extend(
            names
                .collect::<BTreeSet<_>>()
                .into_iter()
                .map(|name| Choice {
                    key: Some(name.to_owned()),
                    title: name.to_owned().into(),
                }),
        );
        self.replace(items, window, cx);
    }
}
fn project_choices<'a>(pairs: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<Choice> {
    let projects: BTreeMap<_, _> = pairs.collect();
    let mut names = BTreeSet::new();
    let mut duplicates = BTreeSet::new();
    for &name in projects.values() {
        if !names.insert(name) {
            duplicates.insert(name);
        }
    }
    let mut items: Vec<_> = projects
        .into_iter()
        .map(|(key, name)| {
            let title = if duplicates.contains(name) {
                format!("{name} ({key})")
            } else {
                name.to_owned()
            };
            Choice {
                key: Some(key.to_owned()),
                title: title.into(),
            }
        })
        .collect();
    items.sort_by(|a, b| a.title.cmp(&b.title));
    items.insert(
        0,
        Choice {
            key: None,
            title: t!("common.all_projects").to_string().into(),
        },
    );
    items
}
pub trait Scoped: Sized + 'static {
    fn project(&self) -> &Picker;
    fn agent(&self) -> &Picker;
    fn change_project(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>);
    fn change_agent(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>);
    fn filter(&self, cx: &Context<Self>) -> AnyElement {
        let project = cx.entity();
        let agent = cx.entity();
        let project_label = t!("common.project").to_string();
        let agent_label = t!("scope.agent").to_string();
        div()
            .flex()
            .gap(space::GAP)
            .items_center()
            .child(project_label.clone())
            .child(self.project().control(
                "project-filter",
                &project_label,
                cx,
                move |delta, w, cx| {
                    project.update(cx, |v, cx| v.change_project(v.project().next(delta), w, cx));
                },
            ))
            .child(agent_label.clone())
            .when_some(self.project().key.as_ref(), |row, _| {
                row.child(self.agent().control(
                    "agent-filter",
                    &agent_label,
                    cx,
                    move |delta, w, cx| {
                        agent.update(cx, |v, cx| v.change_agent(v.agent().next(delta), w, cx));
                    },
                ))
            })
            .when(self.project().key.is_none(), |row| {
                row.child(
                    div()
                        .text_color(tokens(cx).ink_muted)
                        .child(t!("scope.choose_project").to_string()),
                )
            })
            .when(self.agent().key.is_some(), |row| {
                row.child(button(
                    "all-agents",
                    t!("scope.all"),
                    ButtonKind::Outline,
                    true,
                    tokens(cx),
                    cx.listener(|v, _, w, cx| v.change_agent(None, w, cx)),
                ))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_choices_disambiguate_names_and_deduplicate_slugs() {
        let options =
            project_choices([("first", "app"), ("second", "app"), ("first", "app")].into_iter());
        assert_eq!(options.len(), 3);
        assert_ne!(options[1].title, options[2].title);
        assert_eq!(options[0].key, None);
    }
}
