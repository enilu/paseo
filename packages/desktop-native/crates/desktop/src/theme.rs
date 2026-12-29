//! Native Light/Dark theme adapter and local font resolution.
use gpui_kit::{component::Theme, *};

use paseo_native_client::appearance::ThemeChoice;
pub use paseo_native_client::colors::Palette;

struct ActivePalette(Palette);
impl Global for ActivePalette {}

pub fn palette(cx: &App) -> &Palette {
    &cx.global::<ActivePalette>().0
}

pub fn font_families(
    fonts: &paseo_native_client::typography::FontSettings,
    cx: &App,
) -> (String, String) {
    static INSTALLED: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let installed = INSTALLED.get_or_init(|| cx.text_system().all_font_names());
    (
        paseo_native_client::typography::resolve_family(&fonts.ui_font_family, installed, false),
        paseo_native_client::typography::resolve_family(&fonts.mono_font_family, installed, true),
    )
}

pub fn apply_fonts(fonts: &paseo_native_client::typography::FontSettings, cx: &mut App) {
    let (ui, mono) = font_families(fonts, cx);
    Theme::update(cx, |theme| {
        theme.font_family = ui.into();
        theme.mono_font_family = mono.into();
        theme.font_size = px(fonts.ui_base_font_size);
        theme.mono_font_size = px(fonts.code_font_size);
    });
}

pub fn install(choice: ThemeChoice, cx: &mut App) {
    let p = Palette::for_theme(choice);
    cx.set_global(ActivePalette(p));
    Theme::change(
        match choice {
            ThemeChoice::Dark => gpui_kit::component::ThemeMode::Dark,
            ThemeChoice::Light => gpui_kit::component::ThemeMode::Light,
        },
        None,
        cx,
    );
    Theme::update(cx, |theme| {
        theme.font_family = "Segoe UI".into();
        theme.font_size = px(paseo_native_client::typography::DEFAULT_UI_SIZE);
        theme.mono_font_size = px(paseo_native_client::typography::DEFAULT_CODE_SIZE);
        theme.radius = px(6.);
        theme.radius_lg = px(12.);
        let c = &mut theme.colors;
        c.background = rgb(p.page).alpha(0.).into();
        c.foreground = rgb(p.text).into();
        c.border = rgb(p.border).into();
        c.input = rgb(p.border).into();
        c.muted = rgb(p.surface).into();
        c.muted_foreground = rgb(p.muted).into();
        c.primary = rgb(p.accent).into();
        c.primary_hover = rgb(p.primary_hover).into();
        c.primary_active = rgb(p.primary_active).into();
        c.primary_foreground = rgb(0xffffff).into();
        c.button = rgb(p.hover).into();
        c.button_hover = rgb(p.button_hover).into();
        c.button_active = rgb(p.button_active).into();
        c.button_foreground = rgb(p.text).into();
        c.button_primary = c.primary;
        c.button_primary_hover = c.primary_hover;
        c.button_primary_active = c.primary_active;
        c.button_primary_foreground = c.primary_foreground;
        c.secondary = rgb(p.hover).into();
        c.secondary_hover = c.button_hover;
        c.secondary_active = c.button_active;
        c.secondary_foreground = c.foreground;
        c.accent = rgb(p.hover).into();
        c.accent_foreground = rgb(p.text).into();
        c.popover = rgb(p.surface).into();
        c.popover_foreground = rgb(p.text).into();
        c.list = rgb(p.surface).into();
        c.list_hover = rgb(p.hover).into();
        c.list_active = rgb(p.list_active).into();
        c.list_active_border = rgb(p.border).into();
        c.sidebar = rgb(p.sidebar).into();
        c.sidebar_foreground = rgb(p.text).into();
        c.sidebar_border = rgb(p.border).into();
        c.ring = rgb(p.green).alpha(0.5).into();
        c.selection = rgb(p.accent).alpha(0.35).into();
        c.link = rgb(p.green).into();
        c.link_hover = rgb(p.link_hover).into();
        c.link_active = rgb(p.green).into();
        c.slider_bar = rgb(p.accent).into();
        c.slider_thumb = rgb(p.green).into();
        c.progress_bar = rgb(p.accent).into();
        c.title_bar = rgb(p.sidebar).into();
        c.title_bar_border = rgb(p.border).into();
        c.caret = rgb(p.text).into();
        c.table = rgb(p.surface).into();
        c.table_even = rgb(p.hover).into();
        c.table_head = rgb(p.hover).into();
    });
}

pub fn apply_surface_translucency(choice: ThemeChoice, surface_alpha: f32, cx: &mut App) {
    let p = Palette::for_theme(choice);
    let has_wallpaper = surface_alpha < 0.999;
    let table_alpha = if has_wallpaper {
        (surface_alpha * 0.72).clamp(0.18, 0.92)
    } else {
        1.
    };
    let table_even_alpha = if has_wallpaper {
        (surface_alpha * 0.55).clamp(0.12, 0.85)
    } else {
        1.
    };
    let table_head_alpha = if has_wallpaper {
        (surface_alpha * 0.88).clamp(0.24, 0.95)
    } else {
        1.
    };
    let muted_alpha = if has_wallpaper {
        (surface_alpha * 0.88).clamp(0.24, 0.95)
    } else {
        1.
    };
    Theme::update(cx, |theme| {
        let c = &mut theme.colors;
        c.muted = rgb(p.surface).alpha(muted_alpha).into();
        c.table = rgb(p.surface).alpha(table_alpha).into();
        c.table_even = rgb(p.hover).alpha(table_even_alpha).into();
        c.table_head = rgb(p.hover).alpha(table_head_alpha).into();
        c.title_bar = if has_wallpaper {
            rgb(p.page).alpha(0.).into()
        } else {
            rgb(p.page).into()
        };
        c.title_bar_border = if has_wallpaper {
            rgb(p.border).alpha(0.3).into()
        } else {
            rgb(p.border).into()
        };
    });
}
