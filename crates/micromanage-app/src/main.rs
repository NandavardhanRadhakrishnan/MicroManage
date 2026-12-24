//! MicroManage desktop app. It renders what `micromanage-core` produces and
//! computes no metrics of its own.

mod agents;
mod compare;
mod detail_pane;
mod discover;
mod find;
mod findings;
mod format;
mod history_chart;
mod lifetime_axis;
mod lifetime_flags;
mod lifetime_handoff;
mod lifetime_items;
mod lifetime_marks;
mod lifetime_motion;
mod lifetime_open;
mod lifetime_stack;
mod lifetime_step;
mod lifetime_view;
mod nav;
mod pane;
mod run_view;
mod runs;
mod scope;
mod settings;
mod settings_view;
mod shell;
mod source_view;
mod store;
mod theme;
mod timeline;
mod tool_charts;
mod tool_detail;
mod tool_outputs;
mod tool_table;
mod widgets;

use std::borrow::Cow;

use gpui::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_component::Root;
use rust_i18n::t;

// Every UI text comes from the design's locale file. No screen holds a text of its own.
rust_i18n::i18n!("../../docs/design", fallback = "en");

fn main() {
    // `--smoke` opens the window, waits for two frames and quits. Used to check
    // that the app starts on a machine without clicking anything.
    let smoke = std::env::args().any(|a| a == "--smoke");
    if std::env::args().any(|a| a == "--version") {
        println!("micromanage {}", micromanage_core::version());
        return;
    }

    // gpui-component's icons, such as the sort arrows in table headers.
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            let fonts = theme::FONTS.iter().map(|f| Cow::Borrowed(*f)).collect();
            if let Err(e) = cx.text_system().add_fonts(fonts) {
                eprintln!("fonts: {e}");
            }
            cx.set_global(settings::Settings::load());
            theme::apply(None, cx);
            shell::bind_keys(cx);
            let nav = nav::init(cx);
            let store = cx.new(store::Store::new);
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(1280.), px(800.))),
                    ..Default::default()
                },
                move |window, cx| {
                    window.set_window_title(&t!("app.name"));
                    theme::apply(Some(window), cx);
                    if smoke {
                        window.on_next_frame(|window, _| {
                            window.on_next_frame(|window, _| window.remove_window());
                        });
                    }
                    let view = cx.new(|cx| shell::Shell::new(store, nav, window, cx));
                    cx.new(|cx| Root::new(view, window, cx))
                },
            )
            .detach();
        });
}

#[cfg(test)]
mod tests {
    use rust_i18n::t;

    #[test]
    fn texts_come_from_the_design_locale_file() {
        assert_eq!(t!("app.name"), "MicroManage");
        assert_eq!(t!("empty.title"), "No transcripts in this folder");
    }

    #[test]
    fn every_key_the_app_uses_exists() {
        // A missing key comes back as the key itself.
        let src = [
            include_str!("shell.rs"),
            include_str!("findings.rs"),
            include_str!("runs.rs"),
            include_str!("source_view.rs"),
            include_str!("widgets.rs"),
            include_str!("nav.rs"),
            include_str!("settings_view.rs"),
            include_str!("find.rs"),
            include_str!("agents.rs"),
            include_str!("history_chart.rs"),
            include_str!("format.rs"),
            include_str!("run_view.rs"),
            include_str!("lifetime_axis.rs"),
            include_str!("lifetime_flags.rs"),
            include_str!("lifetime_handoff.rs"),
            include_str!("lifetime_items.rs"),
            include_str!("lifetime_motion.rs"),
            include_str!("lifetime_stack.rs"),
            include_str!("lifetime_step.rs"),
            include_str!("lifetime_view.rs"),
            include_str!("detail_pane.rs"),
        ]
        .map(|module| module.split("#[cfg(test)]").next().unwrap())
        .concat();
        let mut missing = Vec::new();
        for (i, _) in src.match_indices('"') {
            let rest = &src[i + 1..];
            let Some(end) = rest.find('"') else { continue };
            let key = &rest[..end];
            let looks_like_key = key.contains('.')
                && !key.ends_with(".toml")
                && key
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '.' || c == '_')
                && key.split('.').count() == 2
                && key.split('.').all(|part| !part.is_empty());
            if looks_like_key && t!(key) == key {
                missing.push(key.to_string());
            }
        }
        assert!(missing.is_empty(), "missing keys: {missing:?}");
    }
}
