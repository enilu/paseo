//! Windows toast notifications for agent attention events, mirroring the
//! original client's OS notifications (finished / error / permission).
use anyhow::{Context, Result};

pub const APP_ID: &str = "Paseo.Native";

pub fn send_toast(title: &str, body: &str) -> Result<()> {
    if title.trim().is_empty() {
        return Ok(());
    }
    let notification = tauri_winrt_notification::Toast::new(APP_ID)
        .title(title)
        .text1(body)
        .sound(None);
    notification.show().context("系统通知发送失败")
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_title_is_skipped_without_error() {
        assert!(super::send_toast("  ", "body").is_ok());
    }
}
