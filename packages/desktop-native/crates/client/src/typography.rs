//! Local typography preferences, matching the desktop app's five font controls.
use serde::{Deserialize, Serialize};

pub const DEFAULT_UI_SIZE: f32 = 14.;
pub const DEFAULT_CONTENT_SIZE: f32 = 15.;
pub const DEFAULT_CODE_SIZE: f32 = 12.;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FontSettings {
    pub ui_font_family: String,
    pub mono_font_family: String,
    pub ui_base_font_size: f32,
    pub content_font_size: f32,
    pub code_font_size: f32,
}
impl Default for FontSettings {
    fn default() -> Self {
        Self {
            ui_font_family: String::new(),
            mono_font_family: String::new(),
            ui_base_font_size: DEFAULT_UI_SIZE,
            content_font_size: DEFAULT_CONTENT_SIZE,
            code_font_size: DEFAULT_CODE_SIZE,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum FontField {
    UiFamily,
    UiSize,
    ContentSize,
    CodeFamily,
    CodeSize,
}
impl FontField {
    pub const ALL: [Self; 5] = [
        Self::UiFamily,
        Self::UiSize,
        Self::ContentSize,
        Self::CodeFamily,
        Self::CodeSize,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::UiFamily => "界面字体",
            Self::UiSize => "界面字号",
            Self::ContentSize => "内容字号",
            Self::CodeFamily => "代码字体",
            Self::CodeSize => "代码字号",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Self::UiFamily => "用于整个应用。留空使用系统默认，可按顺序填写多个字体。",
            Self::UiSize => "用于导航、控件和标签（10–21 px）。",
            Self::ContentSize => "用于聊天文本和渲染后的 Markdown（10–21 px）。",
            Self::CodeFamily => "用于代码、内联代码和工具输出。留空使用系统默认。",
            Self::CodeSize => "用于代码块和工具输出（9–22 px），独立于界面和内容字号。",
        }
    }
    pub fn is_family(self) -> bool {
        matches!(self, Self::UiFamily | Self::CodeFamily)
    }
    fn bounds(self) -> (f32, f32) {
        if matches!(self, Self::CodeSize) {
            (9., 22.)
        } else {
            (10., 21.)
        }
    }
}
impl FontSettings {
    pub fn normalize(&mut self) {
        self.ui_font_family = sanitize_family(&self.ui_font_family).unwrap_or_default();
        self.mono_font_family = sanitize_family(&self.mono_font_family).unwrap_or_default();
        self.ui_base_font_size = normalized_size(self.ui_base_font_size, 10., 21., DEFAULT_UI_SIZE);
        self.content_font_size =
            normalized_size(self.content_font_size, 10., 21., DEFAULT_CONTENT_SIZE);
        self.code_font_size = normalized_size(self.code_font_size, 9., 22., DEFAULT_CODE_SIZE);
    }
    pub fn value(&self, field: FontField) -> String {
        match field {
            FontField::UiFamily => self.ui_font_family.clone(),
            FontField::CodeFamily => self.mono_font_family.clone(),
            FontField::UiSize => self.ui_base_font_size.to_string(),
            FontField::ContentSize => self.content_font_size.to_string(),
            FontField::CodeSize => self.code_font_size.to_string(),
        }
    }
    /// Invalid drafts keep the committed value; callers can also use this on a preview copy.
    pub fn edit(&mut self, field: FontField, value: &str) -> bool {
        if field.is_family() {
            let Some(value) = sanitize_family(value) else {
                return false;
            };
            match field {
                FontField::UiFamily => self.ui_font_family = value,
                _ => self.mono_font_family = value,
            }
        } else {
            let Ok(value) = value.trim().parse::<f32>() else {
                return false;
            };
            if !value.is_finite() {
                return false;
            }
            let (min, max) = field.bounds();
            let value = value.floor().clamp(min, max);
            match field {
                FontField::UiSize => self.ui_base_font_size = value,
                FontField::ContentSize => self.content_font_size = value,
                _ => self.code_font_size = value,
            }
        }
        true
    }
}
fn normalized_size(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.floor().clamp(min, max)
    } else {
        default
    }
}

/// Accept the same quoted/comma-separated family lists as the original settings.
pub fn sanitize_family(value: &str) -> Option<String> {
    let value = value.trim();
    if value.chars().count() > 200 || value.chars().any(|c| c.is_control() || ";{}<>".contains(c)) {
        return None;
    }
    let mut quote = None;
    let mut escaped = false;
    for c in value.chars() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if c == '\'' || c == '"' {
            quote = Some(c);
        } else if "()[]/*".contains(c) {
            return None;
        }
    }
    if quote.is_some() || escaped {
        None
    } else {
        Some(value.into())
    }
}

pub fn resolve_family(stack: &str, installed: &[String], mono: bool) -> String {
    let default = if mono { "Consolas" } else { "Segoe UI" };
    let mut quote = None;
    let mut escaped = false;
    let mut name = String::new();
    let mut candidates = Vec::new();
    for c in stack.chars() {
        if escaped {
            name.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                name.push(c);
            }
        } else if c == '\'' || c == '"' {
            quote = Some(c);
        } else if c == ',' {
            candidates.push(std::mem::take(&mut name));
        } else {
            name.push(c);
        }
    }
    candidates.push(name);
    for name in candidates {
        let name = name.trim();
        let generic = match name.to_ascii_lowercase().as_str() {
            "system-ui" | "sans-serif" | "ui-sans-serif" => Some("Segoe UI"),
            "monospace" | "ui-monospace" => Some("Consolas"),
            "serif" | "ui-serif" => Some("Times New Roman"),
            _ => None,
        };
        let name = generic.unwrap_or(name);
        if let Some(found) = installed
            .iter()
            .find(|font| font.eq_ignore_ascii_case(name))
        {
            return found.clone();
        }
    }
    default.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_and_defaults_match_the_desktop_font_controls() {
        let mut fonts = FontSettings::default();
        assert_eq!(
            (
                fonts.ui_base_font_size,
                fonts.content_font_size,
                fonts.code_font_size
            ),
            (14., 15., 12.)
        );
        assert!(fonts.edit(FontField::UiSize, "99"));
        assert!(fonts.edit(FontField::ContentSize, "1"));
        assert!(fonts.edit(FontField::CodeSize, "14.9"));
        assert_eq!(
            (
                fonts.ui_base_font_size,
                fonts.content_font_size,
                fonts.code_font_size
            ),
            (21., 10., 14.)
        );
        for value in ["", "text", "NaN", "inf"] {
            assert!(!fonts.edit(FontField::CodeSize, value));
        }
        assert_eq!(fonts.code_font_size, 14.);
    }
    #[test]
    fn persisted_values_normalize_without_compounding_or_coupling_sizes() {
        let mut fonts = FontSettings {
            ui_base_font_size: 17.,
            content_font_size: 100.,
            code_font_size: f32::NAN,
            ..Default::default()
        };
        fonts.normalize();
        let restored: FontSettings =
            serde_json::from_slice(&serde_json::to_vec(&fonts).unwrap()).unwrap();
        assert_eq!(restored, fonts);
        fonts.normalize();
        assert_eq!(fonts, restored);
        assert_eq!(
            (
                fonts.ui_base_font_size,
                fonts.content_font_size,
                fonts.code_font_size
            ),
            (17., 21., 12.)
        );
    }
    #[test]
    fn family_drafts_reject_incomplete_or_invalid_values_and_support_defaults() {
        let mut fonts = FontSettings::default();
        assert!(fonts.edit(FontField::UiFamily, " 'Segoe UI', 微软雅黑 "));
        for value in [
            "'unfinished",
            "broken; font",
            "name\nother",
            "url(file)",
            "/*comment*/",
        ] {
            assert!(!fonts.edit(FontField::UiFamily, value));
        }
        assert_eq!(fonts.ui_font_family, "'Segoe UI', 微软雅黑");
        assert!(fonts.edit(FontField::UiFamily, "  "));
        assert!(fonts.ui_font_family.is_empty());
    }
    #[test]
    fn family_lists_select_installed_fonts_and_fall_back_locally() {
        let names = vec![
            "Segoe UI".into(),
            "Consolas".into(),
            "微软雅黑".into(),
            "A, B".into(),
        ];
        assert_eq!(
            resolve_family("Missing, '微软雅黑', serif", &names, false),
            "微软雅黑"
        );
        assert_eq!(resolve_family("'A, B', Consolas", &names, true), "A, B");
        assert_eq!(resolve_family("consolas", &names, true), "Consolas");
        assert_eq!(resolve_family("Missing", &names, false), "Segoe UI");
        assert_eq!(resolve_family("monospace", &names, true), "Consolas");
    }
}
