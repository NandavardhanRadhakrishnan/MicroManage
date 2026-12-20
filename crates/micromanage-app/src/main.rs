//! MicroManage desktop app. It renders what `micromanage-core` produces and
//! computes no metrics of its own.

use gpui::{
    App, AppContext, Bounds, Context, IntoElement, ParentElement, Render, Styled, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use gpui_component::{ActiveTheme, Root, StyledExt, label::Label};
use rust_i18n::t;

// Every UI text comes from the design's locale file. No screen holds a text of its own.
rust_i18n::i18n!("../../docs/design", fallback = "en");

struct Shell;

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .bg(cx.theme().background)
            .child(Label::new(t!("app.name").to_string()))
            .child(Label::new(t!("empty.title").to_string()))
    }
}

fn main() {
    // `--smoke` opens the window, waits for two frames and quits. Used to check
    // that the app starts on a machine without clicking anything.
    let smoke = std::env::args().any(|a| a == "--smoke");
    if std::env::args().any(|a| a == "--version") {
        println!("micromanage {}", micromanage_core::version());
        return;
    }

    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |window, cx| {
                    window.set_window_title(&t!("app.name"));
                    if smoke {
                        window.on_next_frame(|window, _| {
                            window.on_next_frame(|window, _| window.remove_window());
                        });
                    }
                    let view = cx.new(|_| Shell);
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
}
