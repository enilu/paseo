//! Windows toast notifications for agent attention events, mirroring the
//! original client's OS notifications (finished / error / permission).
use anyhow::{Context, Result};
use std::sync::{Mutex, OnceLock};

pub const APP_ID: &str = "Paseo.Native";
static ACTIVATED_AGENTS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn activated_agents() -> &'static Mutex<Vec<String>> {
    ACTIVATED_AGENTS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn take_activated_agents() -> Vec<String> {
    activated_agents()
        .lock()
        .map(|mut ids| ids.drain(..).collect())
        .unwrap_or_default()
}

pub fn send_toast(title: &str, body: &str, agent_id: &str) -> Result<()> {
    if title.trim().is_empty() {
        return Ok(());
    }
    // Installed builds register this AUMID on their Start Menu shortcut, so
    // clicking a toast can be delivered back to the running Paseo process.
    // Portable builds fall back to PowerShell's documented AUMID below.
    let action_id = agent_id.to_string();
    let notification = tauri_winrt_notification::Toast::new(APP_ID)
        .title(title)
        .text1(body)
        .sound(None)
        .on_activated(move |_| {
            if let Ok(mut ids) = activated_agents().lock() {
                ids.push(action_id.clone());
            }
            Ok(())
        });
    match notification.show() {
        Ok(()) => Ok(()),
        Err(primary) => {
            let action_id = agent_id.to_string();
            tauri_winrt_notification::Toast::new(tauri_winrt_notification::Toast::POWERSHELL_APP_ID)
                .title(title)
                .text1(body)
                .sound(None)
                .on_activated(move |_| {
                    if let Ok(mut ids) = activated_agents().lock() {
                        ids.push(action_id.clone());
                    }
                    Ok(())
                })
                .show()
                .with_context(|| format!("系统通知发送失败（自定义 AUMID: {primary}）"))
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_title_is_skipped_without_error() {
        assert!(super::send_toast("  ", "body", "agent").is_ok());
    }
}
