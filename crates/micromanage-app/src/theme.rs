//! Colours, text styles and spacing from `docs/design/tokens.md`. No size or
//! colour is set anywhere else.

use gpui::{App, Div, Hsla, Pixels, Rgba, Styled, Window, px};
use gpui_component::{ActiveTheme, Theme, ThemeMode, ThemeTokens};

use crate::settings::{Settings, ThemeChoice};

/// The face for chrome: labels, numbers, buttons.
pub const UI_FONT: &str = "Big Board Mono";
/// The face for transcript text, paths and queries (D-6).
pub const CODE_FONT: &str = "JetBrains Mono NL";

pub const FONTS: [&[u8]; 2] = [
    include_bytes!("../assets/fonts/BigBoardMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMonoNL-Regular.ttf"),
];

#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub fill_model: Rgba,
    pub fill_tool: Rgba,
    pub fill_wait: Rgba,
    pub soft_wait: Rgba,
    pub soft_tool: Rgba,
    pub fill_hl: Rgba,
    pub soft_hl: Rgba,
    pub readout: Rgba,
    pub trace: Rgba,
    pub trace_cyan: Rgba,
    pub trace_magenta: Rgba,
    pub label: Rgba,
    pub board: Rgba,
    pub ground: Rgba,
    pub frame: Rgba,
    pub rule: Rgba,
    pub ink: Rgba,
    pub ink_muted: Rgba,
    pub on_trace: Rgba,
    /// Lifetime: the system prompt, the tool definitions and handbacks.
    pub k_sys: Rgba,
    pub k_tools: Rgba,
    pub k_hbf: Rgba,
    /// Lifetime: the result of a call that started a subagent.
    pub k_start: Rgba,
    /// Lifetime: a value seen again later, and nothing else.
    pub hint: Rgba,
    pub soft_hint: Rgba,
}

pub const LIGHT: Tokens = Tokens {
    fill_model: rgb_const(0xdc4a2a),
    fill_tool: rgb_const(0x0b6b7d),
    fill_wait: rgb_const(0xc765be),
    soft_wait: rgb_const(0xf0dcec),
    soft_tool: rgb_const(0xd3e5e6),
    fill_hl: rgb_const(0xc67200),
    soft_hl: rgb_const(0xf4e3c4),
    readout: rgb_const(0x874700),
    trace: rgb_const(0xb72d16),
    trace_cyan: rgb_const(0x1c6a76),
    trace_magenta: rgb_const(0x952b8d),
    label: rgb_const(0xa3391b),
    board: rgb_const(0xf5f3ec),
    ground: rgb_const(0xe6e4dd),
    frame: rgb_const(0x8f9692),
    rule: rgb_const(0xdcd9cf),
    ink: rgb_const(0x1b1d1c),
    ink_muted: rgb_const(0x57534c),
    on_trace: rgb_const(0xffffff),
    k_sys: rgb_const(0xa9a59a),
    k_tools: rgb_const(0xcbc7bb),
    k_hbf: rgb_const(0x4f8a2e),
    k_start: rgb_const(0x8a3d9c),
    hint: rgb_const(0x2a5bd7),
    soft_hint: rgb_const(0xe3eafb),
};

pub const DARK: Tokens = Tokens {
    fill_model: rgb_const(0xff5533),
    fill_tool: rgb_const(0x8fe0ec),
    fill_wait: rgb_const(0xe47fdc),
    soft_wait: rgb_const(0x2f1a2d),
    soft_tool: rgb_const(0x12292d),
    fill_hl: rgb_const(0xffb347),
    soft_hl: rgb_const(0x33260f),
    readout: rgb_const(0xffb347),
    trace: rgb_const(0xff5533),
    trace_cyan: rgb_const(0xa6e6ef),
    trace_magenta: rgb_const(0xe47fdc),
    label: rgb_const(0xff8a5c),
    board: rgb_const(0x0b0d0d),
    ground: rgb_const(0x050606),
    frame: rgb_const(0x3a403e),
    rule: rgb_const(0x212625),
    ink: rgb_const(0xece7dd),
    ink_muted: rgb_const(0xa69f94),
    on_trace: rgb_const(0x0b0d0d),
    k_sys: rgb_const(0x6b706d),
    k_tools: rgb_const(0x464b49),
    k_hbf: rgb_const(0x6fb04a),
    k_start: rgb_const(0xc98ad8),
    hint: rgb_const(0x8fb4ff),
    soft_hint: rgb_const(0x16223d),
};

const fn rgb_const(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

/// The tokens for the current light or dark mode.
pub fn tokens(cx: &App) -> &'static Tokens {
    if cx.theme().mode.is_dark() {
        &DARK
    } else {
        &LIGHT
    }
}

/// `c` over `board`, keeping `share` of it.
pub fn blend(c: Rgba, share: f32, t: &Tokens) -> Rgba {
    let mix = |c: f32, b: f32| b + (c - b) * share;
    Rgba {
        r: mix(c.r, t.board.r),
        g: mix(c.g, t.board.g),
        b: mix(c.b, t.board.b),
        a: 1.0,
    }
}

/// Picks light or dark from the user's choice (or the system's) and points
/// gpui-component's colours at the tokens, so its widgets match the design.
pub fn apply(window: Option<&mut Window>, cx: &mut App) {
    let dark = match cx.global::<Settings>().theme {
        ThemeChoice::System => {
            Theme::sync_system_appearance(window, cx);
            cx.theme().mode.is_dark()
        }
        ThemeChoice::Light => false,
        ThemeChoice::Dark => true,
    };
    let t = if dark { DARK } else { LIGHT };
    let h = |c: Rgba| -> Hsla { c.into() };
    let theme = Theme::global_mut(cx);
    theme.mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    theme.font_family = UI_FONT.into();
    theme.mono_font_family = CODE_FONT.into();
    theme.font_size = px(13.);
    theme.radius = px(0.);
    theme.radius_lg = px(0.);
    theme.shadow = false;
    let c = &mut theme.colors;
    c.background = h(t.ground);
    c.foreground = h(t.ink);
    c.border = h(t.frame);
    c.muted_foreground = h(t.ink_muted);
    c.ring = h(t.readout);
    c.selection = h(t.soft_hl);
    c.popover = h(t.board);
    c.popover_foreground = h(t.ink);
    c.table = h(t.board);
    c.table_head = h(t.board);
    c.table_head_foreground = h(t.ink_muted);
    c.table_even = h(t.board);
    c.table_hover = h(t.ground);
    c.table_active = h(t.soft_hl);
    c.table_active_border = h(t.fill_hl);
    c.table_row_border = h(t.rule);
    c.scrollbar = h(t.board);
    c.scrollbar_thumb = h(t.frame);
    c.scrollbar_thumb_hover = h(t.ink_muted);
    // Widgets paint from the tokens, which are derived from the colours.
    theme.tokens = ThemeTokens::from(theme.colors);
}

/// The text styles. Each is a size and a line height.
#[derive(Debug, Clone, Copy)]
pub enum Text {
    Hero,
    #[allow(dead_code, reason = "category times and medians, T-16 and T-17")]
    Number,
    Title,
    Heading,
    Body,
    Data,
    Caption,
}

impl Text {
    pub fn size(self) -> (Pixels, Pixels) {
        let (s, l) = match self {
            Text::Hero => (40., 44.),
            Text::Number | Text::Title => (20., 26.),
            Text::Heading => (14., 21.),
            Text::Body => (13., 21.),
            Text::Data => (12., 18.),
            Text::Caption => (11., 15.),
        };
        (px(s), px(l))
    }
}

pub trait TextStyle: Styled + Sized {
    fn text(self, style: Text) -> Self {
        let (s, l) = style.size();
        self.text_size(s).line_height(l)
    }
}

impl<E: Styled> TextStyle for E {}

/// Spacing from the tokens.
pub mod space {
    use gpui::{Pixels, px};
    pub const SIDE: Pixels = px(16.);
    pub const GAP: Pixels = px(12.);
    pub const PANEL_PAD: Pixels = px(14.);
    pub const TOP_BAR: Pixels = px(44.);
    pub const BOTTOM_BAR: Pixels = px(30.);
}

/// A boxed panel on `board`.
pub fn panel(t: &Tokens) -> Div {
    gpui::div()
        .bg(t.board)
        .border_1()
        .border_color(t.frame)
        .overflow_hidden()
}
