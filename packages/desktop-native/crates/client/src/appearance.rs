//! UI-independent appearance preferences and managed local wallpaper storage.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub const MAX_WALLPAPER_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
}
impl ThemeChoice {
    pub const ALL: [Self; 2] = [Self::Dark, Self::Light];
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContentWidth {
    #[default]
    Default,
    Wide,
    Full,
}
impl ContentWidth {
    pub const ALL: [Self; 3] = [Self::Default, Self::Wide, Self::Full];
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "默认",
            Self::Wide => "宽版",
            Self::Full => "全宽",
        }
    }
    pub fn max_width(self) -> Option<f32> {
        match self {
            Self::Default => Some(820.),
            Self::Wide => Some(1200.),
            Self::Full => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Appearance {
    pub theme: ThemeChoice,
    pub content_width: ContentWidth,
    pub fonts: crate::typography::FontSettings,
    pub wallpaper: Option<PathBuf>,
    pub background_opacity: f32,
    pub wallpaper_opacity: f32,
    pub transparent_window: bool,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            content_width: ContentWidth::default(),
            fonts: Default::default(),
            wallpaper: None,
            background_opacity: 0.75,
            wallpaper_opacity: 1.,
            transparent_window: false,
        }
    }
}
impl Appearance {
    pub fn normalize(&mut self) {
        self.fonts.normalize();
        self.background_opacity = finite_clamp(self.background_opacity, 0., 1., 0.75);
        self.wallpaper_opacity = finite_clamp(self.wallpaper_opacity, 0., 1., 1.);
    }
    pub fn backdrop_opacity(&self, has_image: bool) -> f32 {
        if has_image || self.transparent_window {
            self.background_opacity
        } else {
            1.
        }
    }
}
fn finite_clamp(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

fn image_extension(bytes: &[u8]) -> Result<&'static str> {
    ensure!(
        bytes.len() as u64 <= MAX_WALLPAPER_BYTES,
        "壁纸不能超过 20 MB"
    );
    let format =
        image::guess_format(bytes).context("无法识别图片，请选择 PNG、JPEG 或 WebP 文件")?;
    let extension = match format {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::WebP => "webp",
        _ => bail!("壁纸只支持 PNG、JPEG 或 WebP"),
    };
    // Validate once off the UI thread so corrupt files never replace the working wallpaper.
    image::load_from_memory_with_format(bytes, format).context("图片已损坏或无法读取")?;
    Ok(extension)
}

pub fn import_wallpaper(source: &Path, directory: &Path) -> Result<PathBuf> {
    let file = fs::File::open(source).context("无法打开壁纸文件")?;
    ensure!(
        file.metadata()?.len() <= MAX_WALLPAPER_BYTES,
        "壁纸不能超过 20 MB"
    );
    let mut bytes = Vec::new();
    file.take(MAX_WALLPAPER_BYTES + 1).read_to_end(&mut bytes)?;
    let extension = image_extension(&bytes)?;
    fs::create_dir_all(directory).context("无法创建本机壁纸目录")?;
    let path = directory.join(format!("wallpaper-{}.{}", uuid::Uuid::new_v4(), extension));
    fs::write(&path, bytes).context("无法保存壁纸副本")?;
    Ok(path)
}

/// Never removes the user's original file or paths outside our dedicated asset directory.
pub fn remove_managed_wallpaper(path: &Path, directory: &Path) {
    if path.parent() == Some(directory)
        && path
            .file_name()
            .and_then(|v| v.to_str())
            .is_some_and(|v| v.starts_with("wallpaper-"))
    {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn content_width_presets_match_original_and_old_settings_keep_default() {
        let old: Appearance = serde_json::from_str(r#"{"background_opacity":0.6}"#).unwrap();
        assert_eq!(old.content_width, ContentWidth::Default);
        assert_eq!(old.background_opacity, 0.6);
        assert_eq!(ContentWidth::Default.max_width(), Some(820.));
        assert_eq!(ContentWidth::Wide.max_width(), Some(1200.));
        assert_eq!(ContentWidth::Full.max_width(), None);
        for (width, name) in ContentWidth::ALL
            .into_iter()
            .zip(["default", "wide", "full"])
        {
            let original = Appearance {
                content_width: width,
                ..Default::default()
            };
            let json = serde_json::to_value(&original).unwrap();
            assert_eq!(json["content_width"], name);
            let restored: Appearance = serde_json::from_value(json).unwrap();
            assert_eq!(restored, original);
        }
    }
    #[test]
    fn defaults_and_clamps_keep_old_preferences_opaque_until_enabled() {
        let mut prefs: Appearance = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.fonts, crate::typography::FontSettings::default());
        assert_eq!(prefs.backdrop_opacity(false), 1.);
        prefs.background_opacity = -1.;
        prefs.wallpaper_opacity = f32::NAN;
        prefs.normalize();
        assert_eq!(prefs.background_opacity, 0.);
        assert_eq!(prefs.wallpaper_opacity, 1.);
        prefs.transparent_window = true;
        assert_eq!(prefs.backdrop_opacity(false), 0.);
    }
    #[test]
    fn managed_copy_survives_original_removal_and_rejects_corrupt_image() {
        let base = std::env::var_os("PASEO_NATIVE_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("appearance-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        let source = base.join("original.png");
        let assets = base.join("assets");
        image::DynamicImage::new_rgb8(2, 2).save(&source).unwrap();
        let imported = import_wallpaper(&source, &assets).unwrap();
        remove_managed_wallpaper(&source, &assets);
        assert!(source.exists());
        fs::remove_file(&source).unwrap();
        assert!(image::open(&imported).is_ok());
        assert!(image_extension(b"broken image").is_err());
        remove_managed_wallpaper(&imported, &assets);
        assert!(!imported.exists());
        fs::remove_dir(assets).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
