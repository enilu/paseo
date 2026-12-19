//! Provider usage reports for the sidebar summary. Uses the daemon's
//! `usage.list_reports` flow: one request, streamed per-source updates, then
//! a closing response. Feature-gated on `features.usageSources`; older hosts
//! fall back to `provider.usage.list` unless neither exists.
use anyhow::{Context, Result};
use paseo_native_protocol::{json, text};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageWindow {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub short_label: String,
    #[serde(default)]
    pub used_pct: Option<f64>,
    #[serde(default)]
    pub remaining_pct: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageSourceSummary {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub has_error: bool,
    pub windows: Vec<UsageWindow>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageSnapshot {
    pub sources: Vec<UsageSourceSummary>,
}

fn pct_used(window: &paseo_native_protocol::Value) -> Option<f64> {
    window["usedPct"].as_f64().or_else(|| {
        window["remainingPct"]
            .as_f64()
            .map(|remaining| 100.0 - remaining)
    })
}

fn short_label(window: &paseo_native_protocol::Value) -> String {
    let short = text(window, "shortLabel");
    if !short.is_empty() {
        return short.to_string();
    }
    let id = text(window, "id");
    if !id.is_empty() {
        return id.to_string();
    }
    text(window, "label").to_string()
}

fn source_from_report(id: &str, entry: &paseo_native_protocol::Value) -> UsageSourceSummary {
    let report = &entry["report"];
    let windows = report["windows"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|w| pct_used(w).is_some())
                .map(|w| UsageWindow {
                    label: text(w, "label").to_string(),
                    short_label: short_label(w),
                    used_pct: pct_used(w),
                    remaining_pct: w["remainingPct"].as_f64(),
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    UsageSourceSummary {
        id: id.to_string(),
        label: text(entry, "sourceLabel").to_string(),
        has_error: report["status"] != "available",
        windows,
    }
}

/// Loads every source's report and keeps each summary window (`summary:true`,
/// falling back to all windows when a source sends none).
pub async fn load_summary(
    rpc: &crate::transport::Rpc,
    mut stream: tokio::sync::broadcast::Receiver<paseo_native_protocol::Value>,
) -> Result<UsageSnapshot> {
    let request_id = uuid::Uuid::new_v4().to_string();
    let request = json!({
        "type": "usage.list_reports.request",
        "requestId": request_id,
    });
    let mut pending = rpc.request_no_queue(request);
    let mut sources: Vec<UsageSourceSummary> = Vec::new();
    loop {
        tokio::select! {
            reply = &mut pending => {
                let response = reply??;
                if response["payload"]["error"].is_string()
                    && !text(&response["payload"], "error").is_empty()
                {
                    anyhow::bail!("{}", text(&response["payload"], "error"));
                }
                break;
            }
            event = stream.recv() => {
                let Ok(event) = event else { anyhow::bail!("连接已断开"); };
                if text(&event, "requestId") != request_id {
                    continue;
                }
                match text(&event, "type") {
                    "usage.list_reports.update" => {
                        let report = &event["payload"]["report"];
                        let id = text(report, "id").to_string();
                        let source = source_from_report(&id, report);
                        if let Some(slot) = sources.iter_mut().find(|s| s.id == id) {
                            *slot = source;
                        } else {
                            sources.push(source);
                        }
                    }
                    "rpc_error" => anyhow::bail!("主机不支持额度查询"),
                    _ => {}
                }
            }
        }
    }
    Ok(UsageSnapshot { sources })
}

/// Older hosts: one-shot provider usage list without streaming.
pub async fn load_legacy_summary(rpc: &crate::transport::Rpc) -> Result<UsageSnapshot> {
    let response = rpc
        .request(json!({"type": "provider.usage.list.request"}))
        .await
        .context("额度查询超时")?;
    let mut sources = Vec::new();
    if let Some(providers) = response["payload"]["providers"].as_array() {
        for provider in providers {
            let id = text(provider, "providerId").to_string();
            let windows = provider["windows"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter(|w| pct_used(w).is_some())
                        .map(|w| UsageWindow {
                            label: text(w, "label").to_string(),
                            short_label: short_label(w),
                            used_pct: pct_used(w),
                            remaining_pct: w["remainingPct"].as_f64(),
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            sources.push(UsageSourceSummary {
                id,
                label: text(provider, "displayName").to_string(),
                has_error: text(provider, "status") != "available",
                windows,
            });
        }
    }
    Ok(UsageSnapshot { sources })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_from_available_report_keeps_summary_shape() {
        let report = json!({
            "id": "src-1",
            "sourceLabel": "Claude",
            "report": {
                "status": "available",
                "windows": [
                    {"id": "5h", "label": "5 hours", "shortLabel": "5h", "usedPct": 31.0, "summary": true},
                    {"id": "wk", "label": "Weekly", "usedPct": null, "remainingPct": 80.0}
                ]
            }
        });
        let source = source_from_report("src-1", &report);
        assert_eq!(source.label, "Claude");
        assert!(!source.has_error);
        assert_eq!(source.windows.len(), 2);
        assert_eq!(source.windows[0].short_label, "5h");
        assert_eq!(source.windows[0].used_pct, Some(31.0));
        assert_eq!(source.windows[1].used_pct, Some(20.0));
    }

    #[test]
    fn source_from_error_report_marks_error() {
        let report = json!({
            "id": "src-2",
            "sourceLabel": "Codex",
            "report": {"status": "error", "error": "login required"}
        });
        let source = source_from_report("src-2", &report);
        assert!(source.has_error);
        assert!(source.windows.is_empty());
    }
}
