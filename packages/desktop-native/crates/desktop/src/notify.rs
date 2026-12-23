//! Windows toast notifications for agent attention events, mirroring the
//! original client's OS notifications (finished / error / permission).
use anyhow::{Context, Result};

pub const APP_ID: &str = "Paseo.Native";
pub fn send_toast(title: &str, body: &str) -> Result<()> {
    if title.trim().is_empty() {
        return Ok(());
    }
    // Installed builds register this AUMID on their Start Menu shortcut, so
    // clicking a toast can be delivered back to the running Paseo process.
    // Portable builds fall back to PowerShell's documented AUMID below.
    let notification = tauri_winrt_notification::Toast::new(APP_ID)
        .title(title)
        .text1(body)
        .sound(None);
    match notification.show() {
        Ok(()) => Ok(()),
        Err(primary) => {
            tauri_winrt_notification::Toast::new(tauri_winrt_notification::Toast::POWERSHELL_APP_ID)
                .title(title)
                .text1(body)
                .sound(None)
                .show()
                .with_context(|| format!("系统通知发送失败（自定义 AUMID: {primary}）"))
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_title_is_skipped_without_error() {
        assert!(super::send_toast("  ", "body").is_ok());
    }
}
