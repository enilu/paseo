use gpui_kit::{
    AssetSource, Result, SharedString,
    component::{Icon, IconName},
};
use std::borrow::Cow;

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Archive,
        Brain,
        ShieldCheck,
        Share2,
        GitFork,
        Clock,
        Split,
        Copy,
        Pencil,
        Pin,
        PinOff,
        Check,
        Circle,
        Zap,
        ListTodo,
        Workflow,
        Settings2,
        Scissors,
        ArrowRightLeft,
        FileText
    ]
);

pub struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let provider: Option<&'static [u8]> = match path {
            "providers/codex.svg" => Some(include_bytes!("../assets/providers/codex.svg")),
            "providers/claude.svg" => Some(include_bytes!("../assets/providers/claude.svg")),
            _ => None,
        };
        if let Some(bytes) = provider {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.extend(
            ["providers/codex.svg", "providers/claude.svg"]
                .into_iter()
                .filter(|p| p.starts_with(path))
                .map(Into::into),
        );
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}
pub fn provider_icon(provider: &str) -> Icon {
    match provider {
        "codex" => Icon::empty().path("providers/codex.svg"),
        "claude" => Icon::empty().path("providers/claude.svg"),
        _ => Icon::new(IconName::Bot),
    }
}
pub fn option_control_icon(icon: &str) -> Icon {
    match icon.to_ascii_lowercase().as_str() {
        "zap" => Icon::new(gpui_kit::assets::IconName::Zap),
        "list-todo" | "listtodo" => Icon::new(gpui_kit::assets::IconName::ListTodo),
        "workflow" => Icon::new(gpui_kit::assets::IconName::Workflow),
        "shield" | "shield-check" => Icon::new(gpui_kit::assets::IconName::ShieldCheck),
        "brain" => Icon::new(gpui_kit::assets::IconName::Brain),
        _ => Icon::new(gpui_kit::assets::IconName::Settings2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn navigation_and_provider_icons_are_embedded() {
        for path in [
            "icons/archive.svg",
            "icons/brain.svg",
            "icons/shield-check.svg",
            "icons/share-2.svg",
            "icons/git-fork.svg",
            "icons/clock.svg",
            "icons/pencil.svg",
            "icons/pin.svg",
            "icons/pin-off.svg",
            "icons/copy.svg",
            "providers/codex.svg",
            "providers/claude.svg",
        ] {
            let bytes = Assets.load(path).unwrap().unwrap();
            assert!(std::str::from_utf8(&bytes).unwrap().contains("<svg"));
            assert!(Assets.list("").unwrap().iter().any(|p| p.as_ref() == path));
        }
    }
}
