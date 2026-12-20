//! Settings (screen 08): the transcript folder and the theme. The price table
//! and index sections are not drawn yet.

use gpui::{
    Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window, div, px,
};
use rust_i18n::t;

use crate::settings::{Settings, ThemeChoice};
use crate::store::Store;
use crate::theme::{Text, TextStyle, panel, space, tokens};
use crate::widgets::{ButtonKind, button, code, heading, segmented};

pub struct SettingsView {
    store: Entity<Store>,
    _subs: Vec<Subscription>,
}

impl SettingsView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.observe(&store, |_, _, cx| cx.notify())];
        SettingsView { store, _subs: subs }
    }
}

const THEMES: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let folder = self
            .store
            .read(cx)
            .folder
            .as_ref()
            .map(|f| f.display().to_string())
            .unwrap_or_default();
        let store = self.store.clone();
        let on = THEMES
            .iter()
            .position(|c| *c == Settings::get(cx).theme)
            .unwrap_or(0);
        let row = |label: String| {
            div()
                .w(px(200.))
                .flex_none()
                .text(Text::Body)
                .text_color(t.ink_muted)
                .child(label)
        };
        let transcripts = panel(t)
            .p(space::PANEL_PAD)
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(heading(t!("settings.transcripts"), t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(row(t!("settings.folder").to_string()))
                    .child(code(t).flex_1().min_w_0().truncate().child(folder))
                    .child(button(
                        "choose-folder",
                        t!("settings.choose"),
                        ButtonKind::Outline,
                        true,
                        t,
                        move |_, _, cx| Store::choose_folder(store.clone(), cx),
                    )),
            );
        let display = panel(t)
            .p(space::PANEL_PAD)
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(heading(t!("settings.display"), t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(row(t!("settings.theme").to_string()))
                    .child(segmented(
                        "theme",
                        vec![
                            t!("settings.theme_system").to_string(),
                            t!("settings.theme_light").to_string(),
                            t!("settings.theme_dark").to_string(),
                        ],
                        on,
                        t,
                        |i, window, cx| {
                            Settings::update(cx, |s| s.theme = THEMES[i]);
                            crate::theme::apply(Some(window), cx);
                            window.refresh();
                        },
                    )),
            );
        div()
            .size_full()
            .max_w(px(900.))
            .flex()
            .flex_col()
            .gap(space::GAP)
            .child(
                div()
                    .text(Text::Title)
                    .child(t!("settings.title").to_string()),
            )
            .child(transcripts)
            .child(display)
    }
}
