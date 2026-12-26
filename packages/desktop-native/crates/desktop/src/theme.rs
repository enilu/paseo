//! Match the default Paseo dark palette in packages/app/src/styles/theme.ts.
use gpui_kit::{component::Theme, *};

pub const PAGE: u32 = 0x181b1a;
pub const SIDEBAR: u32 = 0x141716;
pub const SURFACE: u32 = 0x1e2120;
pub const HOVER: u32 = 0x272a29;
pub const BORDER: u32 = 0x2f3534;
pub const TEXT: u32 = 0xe8ecea;
pub const MUTED: u32 = 0xa1a5a4;
pub const SUBTLE: u32 = 0x717574;
pub const ACCENT: u32 = 0x20744a;
pub const GREEN: u32 = 0x7ccba0;

pub fn install(cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.font_family = "Segoe UI".into();
        theme.font_size = px(14.);
        theme.mono_font_size = px(13.);
        theme.radius = px(6.);
        theme.radius_lg = px(12.);
        let c = &mut theme.colors;
        c.background = rgb(PAGE).alpha(0.).into();
        c.foreground = rgb(TEXT).into();
        c.border = rgb(BORDER).into();
        c.input = rgb(BORDER).into();
        c.muted = rgb(SURFACE).into();
        c.muted_foreground = rgb(MUTED).into();
        c.primary = rgb(ACCENT).into();
        c.primary_hover = rgb(0x278958).into();
        c.primary_active = rgb(0x1b6340).into();
        c.primary_foreground = rgb(0xffffff).into();
        c.button = rgb(HOVER).into();
        c.button_hover = rgb(0x333936).into();
        c.button_active = rgb(0x3a413d).into();
        c.button_foreground = rgb(TEXT).into();
        c.button_primary = c.primary;
        c.button_primary_hover = c.primary_hover;
        c.button_primary_active = c.primary_active;
        c.button_primary_foreground = c.primary_foreground;
        c.secondary = rgb(HOVER).into();
        c.secondary_hover = c.button_hover;
        c.secondary_active = c.button_active;
        c.secondary_foreground = c.foreground;
        c.accent = rgb(HOVER).into();
        c.accent_foreground = rgb(TEXT).into();
        c.popover = rgb(SURFACE).into();
        c.popover_foreground = rgb(TEXT).into();
        c.list = rgb(SURFACE).into();
        c.list_hover = rgb(HOVER).into();
        c.list_active = rgb(0x303a34).into();
        c.list_active_border = rgb(BORDER).into();
        c.sidebar = rgb(SIDEBAR).into();
        c.sidebar_foreground = rgb(TEXT).into();
        c.sidebar_border = rgb(BORDER).into();
        c.ring = rgb(GREEN).alpha(0.5).into();
        c.selection = rgb(ACCENT).alpha(0.35).into();
        c.link = rgb(GREEN).into();
        c.link_hover = rgb(0x9edcba).into();
        c.link_active = rgb(GREEN).into();
        c.slider_bar = rgb(ACCENT).into();
        c.slider_thumb = rgb(GREEN).into();
        c.progress_bar = rgb(ACCENT).into();
        c.title_bar = rgb(SIDEBAR).into();
        c.title_bar_border = rgb(BORDER).into();
        c.caret = rgb(TEXT).into();
    });
}
