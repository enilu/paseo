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
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub short_label: String,
    #[serde(default)]
    pub used_pct: Option<f64>,
    #[serde(default)]
    pub remaining_pct: Option<f64>,
    #[serde(default)]
    pub summary: bool,
    #[serde(default)]
    pub resets_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageBalance {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub used: Option<f64>,
    pub remaining: Option<f64>,
    pub limit: Option<f64>,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub resets_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageSourceSummary {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub has_error: bool,
    #[serde(default)]
    pub needs_manual_refresh: bool,
    #[serde(default)]
    pub error_message: String,
    pub windows: Vec<UsageWindow>,
    #[serde(default)]
    pub detail_windows: Vec<UsageWindow>,
    #[serde(default)]
    pub balances: Vec<UsageBalance>,
    #[serde(default)]
    pub plan_label: String,
    #[serde(default)]
    pub account_label: String,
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

fn parse_window(window: &paseo_native_protocol::Value) -> UsageWindow {
    UsageWindow {
        id: text(window, "id").to_string(),
        label: text(window, "label").to_string(),
        short_label: short_label(window),
        used_pct: pct_used(window),
        remaining_pct: window["remainingPct"].as_f64(),
        summary: window["summary"] == true,
        resets_at: text(window, "resetsAt").to_string(),
    }
}

fn parse_all_windows(report: &paseo_native_protocol::Value) -> Vec<UsageWindow> {
    let Some(items) = report["windows"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .map(parse_window)
        .filter(|w| w.used_pct.is_some())
        .collect()
}

fn is_rolling(window: &UsageWindow) -> bool {
    [
        window.id.as_str(),
        window.label.as_str(),
        window.short_label.as_str(),
    ]
    .iter()
    .any(|value| value.to_ascii_lowercase().contains("rolling"))
}

fn parse_windows(report: &paseo_native_protocol::Value) -> Vec<UsageWindow> {
    let all = parse_all_windows(report);
    if all.iter().any(|w| w.summary) {
        all.into_iter()
            .filter(|w| w.summary && !is_rolling(w))
            .collect()
    } else {
        all.into_iter().filter(|w| !is_rolling(w)).collect()
    }
}

fn parse_balances(report: &paseo_native_protocol::Value) -> Vec<UsageBalance> {
    report["balances"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|balance| UsageBalance {
            id: text(balance, "id").to_string(),
            label: text(balance, "label").to_string(),
            used: balance["used"].as_f64(),
            remaining: balance["remaining"].as_f64(),
            limit: balance["limit"].as_f64(),
            unit: text(balance, "unit").to_string(),
            resets_at: text(balance, "resetsAt").to_string(),
        })
        .collect()
}

fn report_error_message(report: &paseo_native_protocol::Value) -> String {
    match text(report, "status") {
        "available" => String::new(),
        "not_fetched" => "需要手动刷新，请点击右上角「刷新额度」获取最新额度。".to_string(),
        "error" => text(report, "error").to_string(),
        "unavailable" => {
            let problem = &report["problem"];
            let detail = text(problem, "detail");
            if detail == "Manual refresh required" {
                "需要手动刷新，请点击右上角「刷新额度」获取最新额度。".to_string()
            } else if !detail.is_empty() {
                detail.to_string()
            } else {
                match text(problem, "kind") {
                    "expired" => "登录凭证已过期，请重新登录该 provider。".to_string(),
                    "rejected" => "登录凭证被拒绝，请重新登录该 provider。".to_string(),
                    _ => String::new(),
                }
            }
        }
        _ => String::new(),
    }
}

fn source_from_report(id: &str, entry: &paseo_native_protocol::Value) -> UsageSourceSummary {
    let report = &entry["report"];
    let fallback = &entry["lastSuccessful"]["report"];
    let effective =
        if text(report, "status") != "available" && text(fallback, "status") == "available" {
            fallback
        } else {
            report
        };
    let detail_windows = parse_all_windows(effective);
    let windows = parse_windows(effective);
    let status = text(report, "status");
    let needs_manual_refresh = status == "not_fetched"
        || (status == "unavailable"
            && text(&report["problem"], "detail") == "Manual refresh required");
    UsageSourceSummary {
        id: id.to_string(),
        label: text(entry, "sourceLabel").to_string(),
        has_error: report["status"] != "available",
        needs_manual_refresh,
        error_message: report_error_message(report),
        windows,
        detail_windows,
        balances: parse_balances(effective),
        plan_label: text(effective, "planLabel").to_string(),
        account_label: text(&entry["account"], "label").to_string(),
    }
}

/// Loads every source's report and keeps each summary window (`summary:true`,
/// falling back to all windows when a source sends none).
pub async fn load_summary(
    rpc: &crate::transport::Rpc,
    stream: tokio::sync::broadcast::Receiver<paseo_native_protocol::Value>,
) -> Result<UsageSnapshot> {
    load_summary_inner(rpc, stream, false).await
}

pub async fn load_summary_force(
    rpc: &crate::transport::Rpc,
    stream: tokio::sync::broadcast::Receiver<paseo_native_protocol::Value>,
) -> Result<UsageSnapshot> {
    load_summary_inner(rpc, stream, true).await
}

async fn collect_usage_stream(
    request_id: &str,
    mut stream: tokio::sync::broadcast::Receiver<paseo_native_protocol::Value>,
    timeout: std::time::Duration,
) -> Result<UsageSnapshot> {
    let mut sources: Vec<UsageSourceSummary> = Vec::new();
    tokio::time::timeout(timeout, async {
        loop {
            match stream.recv().await {
                Ok(event) => {
                    let kind = text(&event, "type");
                    if kind == "native.disconnected" {
                        anyhow::bail!("连接已断开");
                    }
                    // The daemon puts `requestId` inside `payload` (matching `daemon-client-core.ts`),
                    // with a fallback to top-level `requestId` for compatibility with mock fixtures.
                    let event_request_id = {
                        let nested = text(&event["payload"], "requestId");
                        if nested.is_empty() {
                            text(&event, "requestId")
                        } else {
                            nested
                        }
                    };
                    if event_request_id != request_id {
                        continue;
                    }
                    match kind {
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
                        "usage.list_reports.response" => {
                            if !text(&event["payload"], "error").is_empty() {
                                anyhow::bail!("{}", text(&event["payload"], "error"));
                            }
                            break;
                        }
                        "rpc_error" => {
                            let err = text(&event["payload"], "error");
                            if err.is_empty() {
                                anyhow::bail!("主机不支持额度查询");
                            }
                            anyhow::bail!("{err}");
                        }
                        _ => {}
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    anyhow::bail!("连接已断开");
                }
            }
        }
        Ok::<(), anyhow::Error>(())
    })
    .await
    .context("额度查询超时")??;
    sort_sources(&mut sources);
    Ok(UsageSnapshot { sources })
}

fn sort_sources(sources: &mut [UsageSourceSummary]) {
    sources.sort_by(|a, b| {
        a.label
            .to_ascii_lowercase()
            .cmp(&b.label.to_ascii_lowercase())
            .then_with(|| a.label.cmp(&b.label))
            .then_with(|| {
                a.account_label
                    .to_ascii_lowercase()
                    .cmp(&b.account_label.to_ascii_lowercase())
            })
            .then_with(|| a.id.to_ascii_lowercase().cmp(&b.id.to_ascii_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

async fn load_summary_inner(
    rpc: &crate::transport::Rpc,
    stream: tokio::sync::broadcast::Receiver<paseo_native_protocol::Value>,
    force_refresh: bool,
) -> Result<UsageSnapshot> {
    let request_id = uuid::Uuid::new_v4().to_string();
    let mut request = json!({
        "type": "usage.list_reports.request",
        "requestId": request_id,
    });
    if force_refresh {
        request["forceRefresh"] = json!(true);
    }
    // Do not register this as a normal correlated RPC. The daemon sends one
    // `usage.list_reports.update` for every source with the same requestId,
    // and the transport would otherwise resolve the pending request on the
    // first update and swallow the stream.
    rpc.notify(request).await?;
    // Match the TS client's 60s timeout so discovery + daemon's 20s per-source deadline
    // (including Antigravity's 18s CLI probe) never race a short client timeout.
    collect_usage_stream(&request_id, stream, std::time::Duration::from_secs(60)).await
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
            let detail_windows = parse_all_windows(provider);
            let windows = parse_windows(provider);
            sources.push(UsageSourceSummary {
                id,
                label: text(provider, "displayName").to_string(),
                has_error: text(provider, "status") != "available",
                needs_manual_refresh: false,
                error_message: text(provider, "error").to_string(),
                windows,
                detail_windows,
                balances: parse_balances(provider),
                plan_label: text(provider, "planLabel").to_string(),
                account_label: String::new(),
            });
        }
    }
    sort_sources(&mut sources);
    Ok(UsageSnapshot { sources })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_sources_orders_alphabetically_regardless_of_arrival_order() {
        let mut sources = vec![
            UsageSourceSummary {
                id: "opencode-go".into(),
                label: "OpenCode Go".into(),
                has_error: false,
                needs_manual_refresh: false,
                error_message: String::new(),
                windows: Vec::new(),
                detail_windows: Vec::new(),
                balances: Vec::new(),
                plan_label: String::new(),
                account_label: String::new(),
            },
            UsageSourceSummary {
                id: "codex".into(),
                label: "Codex".into(),
                has_error: false,
                needs_manual_refresh: false,
                error_message: String::new(),
                windows: Vec::new(),
                detail_windows: Vec::new(),
                balances: Vec::new(),
                plan_label: String::new(),
                account_label: "b@example.com".into(),
            },
            UsageSourceSummary {
                id: "antigravity".into(),
                label: "Antigravity".into(),
                has_error: false,
                needs_manual_refresh: false,
                error_message: String::new(),
                windows: Vec::new(),
                detail_windows: Vec::new(),
                balances: Vec::new(),
                plan_label: String::new(),
                account_label: String::new(),
            },
        ];
        sort_sources(&mut sources);
        let labels: Vec<&str> = sources.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, vec!["Antigravity", "Codex", "OpenCode Go"]);
    }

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
        assert_eq!(source.windows.len(), 1);
        assert_eq!(source.windows[0].short_label, "5h");
        assert_eq!(source.windows[0].used_pct, Some(31.0));
        assert_eq!(source.detail_windows.len(), 2);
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
        assert_eq!(source.error_message, "login required");
        assert!(source.windows.is_empty());
    }

    #[test]
    fn manual_refresh_unavailable_and_last_successful_are_preserved() {
        let manual = json!({
            "id": "antigravity:acc",
            "sourceLabel": "Antigravity",
            "report": {
                "status": "unavailable",
                "problem": {"kind": "no_quota", "detail": "Manual refresh required"}
            }
        });
        let source = source_from_report("antigravity:acc", &manual);
        assert!(source.has_error);
        assert!(source.needs_manual_refresh);
        assert!(source.error_message.contains("刷新额度"));

        let cached = json!({
            "id": "codex:acc",
            "sourceLabel": "Codex",
            "report": {"status": "error", "error": "rate limited"},
            "lastSuccessful": {
                "report": {
                    "status": "available",
                    "windows": [
                        {"id": "wk", "label": "Weekly", "shortLabel": "wk", "usedPct": 42.0, "summary": true}
                    ]
                }
            }
        });
        let source = source_from_report("codex:acc", &cached);
        assert!(source.has_error);
        assert!(!source.needs_manual_refresh);
        assert_eq!(source.error_message, "rate limited");
        assert_eq!(source.windows.len(), 1);
        assert_eq!(source.windows[0].used_pct, Some(42.0));
    }

    #[tokio::test]
    async fn collect_usage_stream_matches_payload_request_id_and_survives_lag() {
        let (tx, rx) = tokio::sync::broadcast::channel(2);
        // Overflow the tiny channel with unrelated events so rx starts lagged.
        for i in 0..4 {
            let _ = tx.send(json!({"type": "agent_stream", "payload": {"seq": i}}));
        }
        let sender = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            let _ = tx.send(json!({
                "type": "usage.list_reports.update",
                "payload": {
                    "requestId": "other-req",
                    "report": {"id": "ignored", "sourceLabel": "Ignored", "report": {"status": "available", "windows": []}}
                }
            }));
            let _ = tx.send(json!({
                "type": "usage.list_reports.update",
                "payload": {
                    "requestId": "req-1",
                    "report": {
                        "id": "antigravity:1",
                        "sourceLabel": "Antigravity",
                        "report": {
                            "status": "available",
                            "windows": [
                                {"id": "gemini", "label": "Gemini", "shortLabel": "Gemini wk", "usedPct": 18.0, "summary": true}
                            ]
                        }
                    }
                }
            }));
            let _ = tx.send(json!({
                "type": "usage.list_reports.response",
                "payload": {"requestId": "req-1", "error": null}
            }));
        });
        let snap = collect_usage_stream("req-1", rx, std::time::Duration::from_secs(2))
            .await
            .unwrap();
        sender.await.unwrap();
        assert_eq!(snap.sources.len(), 1);
        assert_eq!(snap.sources[0].id, "antigravity:1");
        assert_eq!(snap.sources[0].windows[0].used_pct, Some(18.0));
    }
}
