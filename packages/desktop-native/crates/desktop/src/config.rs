use anyhow::{Context, Result};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub const DEFAULT_SIDEBAR_WIDTH: f32 = 320.;
pub const MIN_SIDEBAR_WIDTH: f32 = 240.;
pub const MAX_SIDEBAR_WIDTH: f32 = 520.;

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProviderPreference {
    pub model: String,
    pub mode: String,
    pub thinking: String,
    pub options: HashMap<String, serde_json::Value>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HostSettings {
    pub share_base: String,
    pub active_agent: String,
    pub open_tabs: Vec<String>,
    pub tab_order: Vec<String>,
    pub dismissed_tabs: HashSet<String>,
    pub workspace_agents: HashMap<String, String>,
    pub pinned_collapsed: bool,
    pub sidebar_grouping: SidebarGrouping,
    pub sidebar_show_branch: bool,
    pub pinned_order: Vec<String>,
    pub project_order: Vec<String>,
    pub provider_preferences: HashMap<String, ProviderPreference>,
    pub favorite_models: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SidebarGrouping {
    #[default]
    Recent,
    Project,
    Status,
}

impl SidebarGrouping {
    pub const ALL: [Self; 3] = [Self::Recent, Self::Project, Self::Status];

    pub fn label(self) -> &'static str {
        match self {
            Self::Recent => "最近活动",
            Self::Project => "按项目分组",
            Self::Status => "按状态分组",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub endpoint: String,
    pub client_id: String,
    pub appearance: paseo_native_client::appearance::Appearance,
    pub hosts: HashMap<String, HostSettings>,
    pub auto_connect: bool,
    pub ctrl_enter_send: bool,
    pub sidebar_width: f32,
    pub chat: ChatSettings,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum SendShortcut {
    Enter,
    #[default]
    CtrlEnter,
}
#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChatDisplay {
    Full,
    #[default]
    CollapseToolCalls,
    CollapseTurns,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatSettings {
    pub send_shortcut: Option<SendShortcut>,
    pub send_behavior: paseo_native_client::controller::SendBehavior,
    pub auto_expand_reasoning: bool,
    pub display: ChatDisplay,
    pub outline: bool,
}
impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            send_shortcut: Some(SendShortcut::Enter),
            send_behavior: Default::default(),
            auto_expand_reasoning: false,
            display: Default::default(),
            outline: true,
        }
    }
}
impl Settings {
    pub fn send_shortcut(&self) -> Option<SendShortcut> {
        self.chat
            .send_shortcut
            .or(self.ctrl_enter_send.then_some(SendShortcut::CtrlEnter))
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            endpoint: "ws://127.0.0.1:6768/ws".into(),
            client_id: uuid::Uuid::new_v4().to_string(),
            appearance: Default::default(),
            hosts: HashMap::new(),
            auto_connect: false,
            ctrl_enter_send: false,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            chat: Default::default(),
        }
    }
}
impl Settings {
    pub fn normalized_sidebar_width(&self) -> f32 {
        if self.sidebar_width.is_finite() && self.sidebar_width > 0. {
            self.sidebar_width
                .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH)
        } else {
            DEFAULT_SIDEBAR_WIDTH
        }
    }
}
impl Settings {
    pub fn host(&self) -> HostSettings {
        self.hosts
            .get(self.endpoint.trim())
            .cloned()
            .unwrap_or_default()
    }
    pub fn host_mut(&mut self) -> &mut HostSettings {
        self.hosts
            .entry(self.endpoint.trim().to_string())
            .or_default()
    }
    pub fn drafts_path() -> Result<PathBuf> {
        Ok(Self::path()?.with_file_name("drafts.json"))
    }
    fn path() -> Result<PathBuf> {
        Ok(ProjectDirs::from("sh", "Paseo", "Paseo Native")
            .context("AppData directory unavailable")?
            .config_dir()
            .join("settings.json"))
    }
    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if !path.exists() {
            return Ok(Self::default());
        }
        let mut settings: Self = serde_json::from_slice(&std::fs::read(path)?)
            .context("Unable to read native settings")?;
        // The web client sends on Enter. Migrate old native defaults that had
        // no explicit shortcut so an existing installation follows that rule
        // after the next launch.
        if settings.chat.send_shortcut.is_none() {
            settings.chat.send_shortcut = Some(SendShortcut::Enter);
            settings.ctrl_enter_send = false;
        }
        settings.appearance.normalize();
        settings.sidebar_width = settings.normalized_sidebar_width();
        Ok(settings)
    }
    pub fn wallpaper_dir() -> Result<PathBuf> {
        Ok(ProjectDirs::from("sh", "Paseo", "Paseo Native")
            .context("AppData directory unavailable")?
            .data_local_dir()
            .join("wallpapers"))
    }
    pub fn timeline_cache_dir() -> Result<PathBuf> {
        Ok(ProjectDirs::from("sh", "Paseo", "Paseo Native")
            .context("AppData directory unavailable")?
            .data_local_dir()
            .join("timeline-cache"))
    }
    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        self.save_to(&path)
    }
    fn save_to(&self, path: &std::path::Path) -> Result<()> {
        static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::create_dir_all(path.parent().context("Invalid config directory")?)?;
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(temporary, path)?;
        Ok(())
    }
    fn credential(&self) -> Result<keyring::Entry> {
        keyring::Entry::new("Paseo Native", &self.endpoint)
            .context("Windows Credential Manager unavailable")
    }
    pub fn password(&self) -> Result<String> {
        match self.credential()?.get_password() {
            Ok(password) => Ok(password),
            Err(keyring::Error::NoEntry) => Ok(String::new()),
            Err(error) => Err(error.into()),
        }
    }
    pub fn save_password(&self, password: &str) -> Result<()> {
        let entry = self.credential()?;
        if password.is_empty() {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(e.into()),
            }
        } else {
            entry
                .set_password(password)
                .context("Unable to save password")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn themes_persist_without_resetting_fonts_layout_wallpaper_or_connection() {
        use paseo_native_client::appearance::{ContentWidth, ThemeChoice};
        let directory = std::env::var_os("PASEO_NATIVE_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("theme-settings-{}", uuid::Uuid::new_v4()));
        let path = directory.join("settings.json");
        let mut settings = Settings {
            endpoint: "wss://host.example/ws".into(),
            ..Default::default()
        };
        settings.host_mut().open_tabs = vec!["existing-chat".into()];
        settings.appearance.content_width = ContentWidth::Wide;
        settings.appearance.fonts.ui_base_font_size = 17.;
        settings.appearance.fonts.content_font_size = 19.;
        settings.appearance.wallpaper = Some(PathBuf::from("background.png"));
        settings.appearance.background_opacity = 0.6;
        settings.appearance.transparent_window = true;
        let mut expected = settings.appearance.clone();
        for theme in [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::Dark] {
            settings.appearance.theme = theme;
            settings.save_to(&path).unwrap();
            let mut restored: Settings =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            restored.appearance.normalize();
            expected.theme = theme;
            assert_eq!(restored.appearance, expected);
            assert_eq!(restored.endpoint, settings.endpoint);
            assert_eq!(restored.host().open_tabs, ["existing-chat"]);
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
    #[test]
    fn content_width_persists_locally_without_changing_fonts_or_background() {
        use paseo_native_client::appearance::ContentWidth;
        let directory = std::env::var_os("PASEO_NATIVE_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("content-width-{}", uuid::Uuid::new_v4()));
        let path = directory.join("settings.json");
        let mut settings = Settings::default();
        settings.appearance.fonts.content_font_size = 18.;
        settings.appearance.background_opacity = 0.6;
        for width in ContentWidth::ALL {
            settings.appearance.content_width = width;
            settings.save_to(&path).unwrap();
            let restored: Settings =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(restored.appearance.content_width, width);
            assert_eq!(restored.appearance.fonts, settings.appearance.fonts);
            assert_eq!(restored.appearance.background_opacity, 0.6);
            assert_eq!(restored.host().open_tabs, settings.host().open_tabs);
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
    #[test]
    fn font_preferences_survive_local_save_and_host_changes() {
        let directory = std::env::var_os("PASEO_NATIVE_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("font-settings-{}", uuid::Uuid::new_v4()));
        let path = directory.join("settings.json");
        let mut settings = Settings::default();
        settings.appearance.fonts = paseo_native_client::typography::FontSettings {
            ui_font_family: "Segoe UI, 微软雅黑".into(),
            mono_font_family: "Consolas".into(),
            ui_base_font_size: 17.,
            content_font_size: 19.,
            code_font_size: 14.,
        };
        settings.save_to(&path).unwrap();
        let mut restored: Settings =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(restored.appearance.fonts, settings.appearance.fonts);
        restored.endpoint = "wss://another.example/ws".into();
        assert_eq!(restored.appearance.fonts, settings.appearance.fonts);
        restored.appearance.fonts = Default::default();
        restored.save_to(&path).unwrap();
        let reset: Settings = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            reset.appearance.fonts,
            paseo_native_client::typography::FontSettings::default()
        );
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
    #[test]
    fn workspace_tab_order_and_dismissals_persist_per_host() {
        let mut settings = Settings {
            endpoint: "wss://one.example/ws".into(),
            ..Default::default()
        };
        settings.host_mut().tab_order = vec!["a".into(), "b".into()];
        settings.host_mut().dismissed_tabs.insert("b".into());
        settings.host_mut().open_tabs = vec!["a".into()];
        settings.endpoint = "wss://two.example/ws".into();
        assert!(settings.host().dismissed_tabs.is_empty());
        settings.host_mut().tab_order = vec!["b".into(), "a".into()];
        let mut restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(restored.host().dismissed_tabs.is_empty());
        assert_eq!(restored.host().tab_order, ["b", "a"]);
        restored.endpoint = "wss://one.example/ws".into();
        assert_eq!(restored.host().tab_order, ["a", "b"]);
        assert!(restored.host().dismissed_tabs.contains("b"));
        assert_eq!(restored.host().open_tabs, ["a"]);
    }
    #[test]
    fn sidebar_display_defaults_and_preferences_round_trip() {
        let defaults: HostSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(defaults.sidebar_grouping, SidebarGrouping::Recent);
        assert!(!defaults.sidebar_show_branch);
        for grouping in SidebarGrouping::ALL {
            let prefs = HostSettings {
                sidebar_grouping: grouping,
                sidebar_show_branch: true,
                ..Default::default()
            };
            let restored: HostSettings =
                serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
            assert_eq!(restored.sidebar_grouping, grouping);
            assert!(restored.sidebar_show_branch);
        }
    }
    #[test]
    fn pinned_order_persists_per_host_and_legacy_settings_default_to_no_custom_order() {
        let legacy: HostSettings = serde_json::from_str("{}").unwrap();
        assert!(legacy.pinned_order.is_empty());
        let mut settings = Settings {
            endpoint: "wss://one.example/ws".into(),
            ..Default::default()
        };
        settings.host_mut().pinned_order = vec!["b".into(), "a".into()];
        settings.endpoint = "wss://two.example/ws".into();
        settings.host_mut().pinned_order = vec!["z".into()];
        let directory =
            std::env::temp_dir().join(format!("paseo-pin-order-{}", uuid::Uuid::new_v4()));
        let path = directory.join("settings.json");
        settings.save_to(&path).unwrap();
        let mut restored: Settings =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(restored.host().pinned_order, vec!["z"]);
        restored.endpoint = "wss://one.example/ws".into();
        assert_eq!(restored.host().pinned_order, vec!["b", "a"]);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
    #[test]
    fn settings_round_trip_keeps_each_hosts_share_service_and_active_agent() {
        let mut s = Settings {
            endpoint: "wss://one.example/ws".into(),
            ..Default::default()
        };
        s.host_mut().share_base = "https://shares.one.example".into();
        s.host_mut().active_agent = "agent-one".into();
        s.host_mut().pinned_collapsed = true;
        s.endpoint = "wss://two.example/ws".into();
        assert!(s.host().share_base.is_empty());
        assert!(s.host().active_agent.is_empty());
        assert!(!s.host().pinned_collapsed);
        s.host_mut().active_agent = "agent-two".into();
        let mut loaded: Settings =
            serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(loaded.host().active_agent, "agent-two");
        loaded.endpoint = "wss://one.example/ws".into();
        assert_eq!(loaded.host().active_agent, "agent-one");
        assert_eq!(loaded.host().share_base, "https://shares.one.example");
        assert!(loaded.host().pinned_collapsed);
    }
    #[test]
    fn earlier_preferences_get_safe_startup_and_shortcut_defaults() {
        let s: Settings =
            serde_json::from_str(r#"{"endpoint":"wss://example.com/ws","client_id":"existing"}"#)
                .unwrap();
        assert!(!s.auto_connect);
        assert!(!s.ctrl_enter_send);
        assert!(!s.host().pinned_collapsed);
        assert_eq!(s.client_id, "existing");
        assert!(!s.chat.auto_expand_reasoning);
        assert!(s.chat.outline);
        let old: Settings = serde_json::from_str(r#"{"ctrl_enter_send":false}"#).unwrap();
        assert_eq!(old.send_shortcut(), Some(SendShortcut::Enter));
        let mut changed = old;
        changed.chat.send_shortcut = Some(SendShortcut::Enter);
        changed.chat.display = ChatDisplay::CollapseTurns;
        changed.chat.auto_expand_reasoning = true;
        changed.chat.outline = false;
        changed.chat.send_behavior = paseo_native_client::controller::SendBehavior::Steer;
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&changed).unwrap()).unwrap();
        assert!(restored.send_shortcut() == Some(SendShortcut::Enter));
        assert!(restored.chat.display == ChatDisplay::CollapseTurns);
        assert!(restored.chat.auto_expand_reasoning && !restored.chat.outline);
        assert!(
            restored.chat.send_behavior == paseo_native_client::controller::SendBehavior::Steer
        );
    }
}
