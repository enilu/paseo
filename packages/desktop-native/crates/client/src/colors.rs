//! Semantic palettes: keep the existing native Dark colors and add a desktop Light palette.
use crate::appearance::ThemeChoice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub page: u32,
    pub sidebar: u32,
    pub surface: u32,
    pub hover: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub subtle: u32,
    pub accent: u32,
    pub green: u32,
    pub primary_hover: u32,
    pub primary_active: u32,
    pub button_hover: u32,
    pub button_active: u32,
    pub list_active: u32,
    pub link_hover: u32,
    pub error_surface: u32,
    pub danger: u32,
    pub warning: u32,
    pub info: u32,
    pub success: u32,
    pub error: u32,
    pub attention: u32,
    pub purple: u32,
    pub plan: u32,
}
impl Palette {
    pub fn for_theme(theme: ThemeChoice) -> Self {
        match theme {
            ThemeChoice::Dark => Self {
                page: 0x181b1a,
                sidebar: 0x141716,
                surface: 0x1e2120,
                hover: 0x272a29,
                border: 0x2f3534,
                text: 0xe8ecea,
                muted: 0xa1a5a4,
                subtle: 0x717574,
                accent: 0x20744a,
                green: 0x7ccba0,
                primary_hover: 0x278958,
                primary_active: 0x1b6340,
                button_hover: 0x333936,
                button_active: 0x3a413d,
                list_active: 0x303a34,
                link_hover: 0x9edcba,
                error_surface: 0x382724,
                danger: 0xf7796d,
                warning: 0xe6b450,
                info: 0x5caaf6,
                success: 0x35c264,
                error: 0xe5484d,
                attention: 0xdb932e,
                purple: 0xb392f0,
                plan: 0x79b8ff,
            },
            ThemeChoice::Light => Self {
                page: 0xffffff,
                sidebar: 0xf4f4f5,
                surface: 0xfafafa,
                hover: 0xe9e9ed,
                border: 0xe4e4e7,
                text: 0x1a1a1e,
                muted: 0x62626b,
                subtle: 0x62626b,
                accent: 0x20744a,
                green: 0x20744a,
                primary_hover: 0x1b6340,
                primary_active: 0x14532d,
                button_hover: 0xe4e4e7,
                button_active: 0xd4d4d8,
                list_active: 0xdcece2,
                link_hover: 0x14532d,
                error_surface: 0xfff1f0,
                danger: 0xb04138,
                warning: 0x895b00,
                info: 0x2563eb,
                success: 0x20744a,
                error: 0xb04138,
                attention: 0x895b00,
                purple: 0x6e42b8,
                plan: 0x1d4ed8,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Palette;
    use crate::appearance::{Appearance, ThemeChoice};
    fn luminance(color: u32) -> f64 {
        let linear = |v: u32| {
            let v = v as f64 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear((color >> 16) & 255)
            + 0.7152 * linear((color >> 8) & 255)
            + 0.0722 * linear(color & 255)
    }
    fn contrast(a: u32, b: u32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    #[test]
    fn old_settings_default_to_dark_and_both_choices_round_trip() {
        let old: Appearance =
            serde_json::from_str(r#"{"content_width":"wide","fonts":{"content_font_size":18}}"#)
                .unwrap();
        assert_eq!(old.theme, ThemeChoice::Dark);
        assert_eq!(old.fonts.content_font_size, 18.);
        assert_eq!(ThemeChoice::ALL.len(), 2);
        for theme in ThemeChoice::ALL {
            let mut prefs = old.clone();
            prefs.theme = theme;
            let restored: Appearance =
                serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
            assert_eq!(restored, prefs);
        }
    }
    #[test]
    fn dark_preserves_the_existing_native_palette() {
        let p = Palette::for_theme(ThemeChoice::Dark);
        assert_eq!(
            [
                p.page, p.sidebar, p.surface, p.hover, p.border, p.text, p.muted, p.subtle,
                p.accent, p.green
            ],
            [
                0x181b1a, 0x141716, 0x1e2120, 0x272a29, 0x2f3534, 0xe8ecea, 0xa1a5a4, 0x717574,
                0x20744a, 0x7ccba0
            ]
        );
    }
    #[test]
    fn both_palettes_keep_text_and_links_readable_on_surfaces() {
        for theme in ThemeChoice::ALL {
            let p = Palette::for_theme(theme);
            for bg in [p.page, p.sidebar, p.surface, p.hover, p.error_surface] {
                assert!(contrast(p.text, bg) >= 7., "{theme:?}: body text contrast");
                assert!(
                    contrast(p.muted, bg) >= 4.5,
                    "{theme:?}: muted text contrast"
                );
                assert!(contrast(p.green, bg) >= 4.5, "{theme:?}: link contrast");
            }
            assert!(
                contrast(0xffffff, p.accent) >= 4.5,
                "{theme:?}: primary button text"
            );
        }
    }
}
