//! Outgoing shares use exactly the same AES-GCM envelope as protocol/agent-share.ts.
use crate::transport::Rpc;
use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
use anyhow::{Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{SecondsFormat, Utc};
use paseo_native_protocol::{Value, json, text};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use url::Url;

const MAX_ENVELOPE_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct ShareLink {
    pub agent_id: String,
    pub url: String,
    pub expires_at: String,
}
impl std::fmt::Debug for ShareLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareLink")
            .field("agent_id", &self.agent_id)
            .field("url", &"[redacted]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Default follows the active direct daemon's origin, matching app/agent-sharing/host-url.ts.
pub fn default_share_base(endpoint: &str) -> Result<String> {
    let mut url = Url::parse(endpoint)?;
    let scheme = match url.scheme() {
        "ws" => "http",
        "wss" => "https",
        _ => bail!("分享需要有效的直连 WebSocket 地址"),
    };
    url.set_scheme(scheme)
        .map_err(|_| anyhow::anyhow!("无效的分享地址"))?;
    normalize_base(&url.origin().ascii_serialization())
}

pub fn normalize_base(base: &str) -> Result<String> {
    let url = Url::parse(base.trim()).map_err(|_| anyhow::anyhow!("请输入有效的分享服务地址"))?;
    ensure!(
        matches!(url.scheme(), "http" | "https") && url.host().is_some(),
        "分享服务地址必须是 http:// 或 https://"
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path() == "/",
        "分享服务地址应为主机地址，不含路径、凭据、查询参数或片段"
    );
    Ok(url.origin().ascii_serialization())
}

pub fn snapshot(page: &Value, collaboration: Option<Value>) -> Result<Value> {
    ensure!(page["agent"].is_object(), "会话不存在或已被删除");
    // Never share only the UI's loaded page.
    ensure!(
        page["hasOlder"] != true && page["hasNewer"] != true,
        "未获取完整会话，请稍后重试分享"
    );
    let entries = page["entries"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("分享历史格式无效"))?;
    let title = text(&page["agent"], "title").trim();
    let title = if title.is_empty() {
        "Paseo session"
    } else {
        title
    };
    ensure!(
        title.encode_utf16().count() <= 500,
        "会话标题过长，暂时无法分享"
    );
    let mut value = json!({"version":1,"title":title,"sharedAt":Utc::now().to_rfc3339_opts(SecondsFormat::Millis,true),
        "entries":entries.iter().filter(|e|!(text(&e["item"],"type")=="tool_call"&&text(&e["item"]["detail"],"type")=="shell")).collect::<Vec<_>>()});
    if let Some(access) = collaboration {
        value["collaboration"] = access;
    }
    Ok(value)
}

pub fn seal(snapshot: &Value) -> Result<(Value, String)> {
    let plaintext = serde_json::to_vec(snapshot).map_err(|_| anyhow::anyhow!("会话加密失败"))?;
    // Base64 adds one third, plus a 16-byte GCM tag and a small JSON envelope.
    ensure!(
        (plaintext.len() + 16).div_ceil(3) * 4 + 128 <= MAX_ENVELOPE_BYTES,
        "会话超过分享服务的 10 MB 限制"
    );
    let mut key = [0_u8; 32];
    let mut nonce = [0_u8; 12];
    getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!("无法生成分享密钥"))?;
    getrandom::fill(&mut nonce).map_err(|_| anyhow::anyhow!("无法生成分享随机数"))?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| anyhow::anyhow!("会话加密失败"))?;
    let ciphertext = cipher
        .encrypt(&Nonce::from(nonce), plaintext.as_slice())
        .map_err(|_| anyhow::anyhow!("会话加密失败"))?;
    let envelope = json!({"version":1,"iv":URL_SAFE_NO_PAD.encode(nonce),"ciphertext":URL_SAFE_NO_PAD.encode(ciphertext)});
    Ok((envelope, URL_SAFE_NO_PAD.encode(key)))
}

// Read bounded pages so long conversations do not require one huge WebSocket response.
// Keep the first page's boundary; later messages are not silently added to the share.
async fn read_snapshot(rpc: &Rpc, agent_id: &str) -> Result<Value> {
    let mut first = Value::Null;
    let mut cursor = Value::Null;
    let mut pages = Vec::new();
    let mut bytes = 0usize;
    loop {
        let mut request = json!({"type":"fetch_agent_timeline_request","agentId":agent_id,
            "direction":if cursor.is_null(){"tail"}else{"before"},"limit":100,"projection":"projected"});
        if !cursor.is_null() {
            request["cursor"] = cursor.clone();
        }
        let response = rpc
            .request_with_timeout(request, Duration::from_secs(60))
            .await
            .map_err(|error| {
                if error
                    .downcast_ref::<crate::transport::DaemonError>()
                    .is_some()
                {
                    anyhow::anyhow!("主机未能读取完整会话记录，请稍后重试")
                } else if error.chain().any(|e| e.is::<tokio::time::error::Elapsed>()) {
                    anyhow::anyhow!("读取分享记录超时（单页 60 秒），请稍后重试")
                } else {
                    anyhow::anyhow!("读取会话时连接中断，请重新连接后重试")
                }
            })?;
        let page = &response["payload"];
        ensure!(page["agent"].is_object(), "会话不存在或已被删除");
        if first.is_null() {
            first = page.clone();
            first["entries"] = json!([]);
        }
        ensure!(
            page["epoch"] == first["epoch"] && page["reset"] != true,
            "分享期间会话记录发生变化，请重试"
        );
        let rows = page["entries"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("分享历史格式无效"))?;
        let rows = rows
            .iter()
            .filter(|e| {
                !(text(&e["item"], "type") == "tool_call"
                    && text(&e["item"]["detail"], "type") == "shell")
            })
            .cloned()
            .collect::<Vec<_>>();
        bytes += serde_json::to_vec(&rows)?.len();
        ensure!(
            (bytes + 16).div_ceil(3) * 4 + 2048 <= MAX_ENVELOPE_BYTES,
            "会话超过分享服务的 10 MB 限制"
        );
        pages.push(rows);
        if page["hasOlder"] != true {
            break;
        }
        let next = &page["startCursor"];
        ensure!(
            next["seq"].as_u64().is_some()
                && next["epoch"] == first["epoch"]
                && (cursor.is_null() || next["seq"].as_u64() < cursor["seq"].as_u64()),
            "分享历史分页未能前进，请重试"
        );
        cursor = next.clone();
    }
    first["entries"] = Value::Array(pages.into_iter().rev().flatten().collect());
    first["hasOlder"] = json!(false);
    first["hasNewer"] = json!(false);
    snapshot(&first, None)
}

pub async fn create_share(
    rpc: &Rpc,
    agent_id: &str,
    base: &str,
    collaborative: bool,
    features: &Value,
) -> Result<ShareLink> {
    let base = normalize_base(base)?;
    if collaborative {
        ensure!(
            features["agentCollaborativeSharing"] == true,
            "此 daemon 不支持网页协作分享，请升级主机或选择只读分享"
        );
    }
    let mut data = tokio::time::timeout(Duration::from_secs(300), read_snapshot(rpc, agent_id))
        .await
        .map_err(|_| anyhow::anyhow!("完整会话读取超过 5 分钟，请稍后重试"))??;
    if collaborative {
        let access = rpc
            .request(json!({"type":"agent.share.create.request","agentId":agent_id}))
            .await
            .map_err(|_| anyhow::anyhow!("无法创建协作授权，请确认主机的 Relay 配置"))?;
        let access = &access["payload"];
        ensure!(
            access["accessToken"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
                && access["expiresAt"].is_string()
                && access["relay"].is_object(),
            "无法创建协作授权，请确认主机的 Relay 配置"
        );
        data["collaboration"] = json!({"agentId":agent_id,"accessToken":access["accessToken"],"expiresAt":access["expiresAt"],
            "serverId":access["relay"]["serverId"],"daemonPublicKeyB64":access["relay"]["daemonPublicKeyB64"],
            "relay":{"endpoint":access["relay"]["endpoint"],"useTls":access["relay"]["useTls"]}});
    }
    let (envelope, key) = seal(&data)?;
    // Do not forward daemon credentials, follow redirects, log plaintext or include response bodies in errors.
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| anyhow::anyhow!("无法初始化分享上传"))?;
    let response = http
        .post(format!("{base}/api/shares"))
        .json(&envelope)
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("分享上传失败，请检查分享服务地址和网络"))?;
    let status = response.status();
    if !status.is_success() {
        match status.as_u16() {
            404 => bail!("此地址未提供分享服务（404），请填写已部署分享网页和 /api/shares 的地址"),
            413 => bail!("会话超过分享服务的大小限制"),
            503 => bail!("分享服务存储尚未启用（503）"),
            _ => bail!("分享上传失败（HTTP {}）", status.as_u16()),
        }
    }
    let body: Value = response
        .json()
        .await
        .map_err(|_| anyhow::anyhow!("分享服务返回了无效的结果"))?;
    let id = uuid::Uuid::parse_str(text(&body, "shareId"))
        .map_err(|_| anyhow::anyhow!("分享服务返回了无效的分享标识"))?;
    let expires = text(&body, "expiresAt");
    chrono::DateTime::parse_from_rfc3339(expires)
        .map_err(|_| anyhow::anyhow!("分享服务返回了无效的到期时间"))?;
    Ok(ShareLink {
        agent_id: agent_id.into(),
        url: format!("{base}/share/{id}#{key}"),
        expires_at: expires.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use paseo_native_protocol::{session, unwrap_session};
    use tokio_tungstenite::tungstenite::Message;
    async fn read_fixture(mode: &'static str) -> Result<Value> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
            socket.next().await.unwrap().unwrap();
            socket
                .send(Message::Text(
                    json!({"type":"status","payload":{"status":"server_info","protocolVersion":1}})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
            let mut page_number = 0;
            while let Some(Ok(Message::Text(wire))) = socket.next().await {
                let request = unwrap_session(serde_json::from_str(&wire).unwrap());
                if request["type"] != "fetch_agent_timeline_request" {
                    continue;
                }
                assert_eq!(request["limit"], 100);
                assert_eq!(request["projection"], "projected");
                page_number += 1;
                if mode == "slow" && page_number == 1 {
                    tokio::time::sleep(Duration::from_secs(21)).await;
                }
                let mut payload = json!({"requestId":request["requestId"],"agent":{"id":"a","title":"Fixture"},"epoch":"one",
                    "startCursor":{"epoch":"one","seq":if page_number==1{101}else{1}},"hasOlder":page_number==1,"hasNewer":page_number>1,
                    "entries":if page_number==1{json!([{"item":{"type":"assistant_message","text":"new"}},{"item":{"type":"tool_call","detail":{"type":"shell","output":"omitted"}}}])}else{json!([{"item":{"type":"user_message","text":"old"}}])}});
                if page_number == 2 {
                    assert_eq!(request["direction"], "before");
                    assert_eq!(request["cursor"]["seq"], 101);
                }
                if mode == "reset" && page_number == 2 {
                    payload["epoch"] = json!("two");
                    payload["reset"] = json!(true);
                }
                if mode == "error" {
                    payload["error"] = json!("sensitive internal details must not escape");
                }
                if socket
                    .send(Message::Text(
                        session(json!({"type":"fetch_agent_timeline_response","payload":payload}))
                            .to_string()
                            .into(),
                    ))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        let connection =
            crate::transport::Connection::connect(&format!("ws://{address}/ws"), "share-test", "")
                .await
                .unwrap();
        let result = read_snapshot(&connection.rpc, "a").await;
        drop(connection);
        server.abort();
        result
    }
    #[tokio::test]
    async fn complete_share_reads_all_pages_in_order_and_filters_shell() {
        let data = read_fixture("normal").await.unwrap();
        assert_eq!(data["entries"].as_array().unwrap().len(), 2);
        assert_eq!(data["entries"][0]["item"]["text"], "old");
        assert_eq!(data["entries"][1]["item"]["text"], "new");
    }
    #[tokio::test]
    async fn changed_history_or_daemon_failure_never_shares_partial_or_private_error() {
        assert!(
            read_fixture("reset")
                .await
                .unwrap_err()
                .to_string()
                .contains("发生变化")
        );
        let error = read_fixture("error").await.unwrap_err().to_string();
        assert!(!error.contains("sensitive"));
        assert!(error.contains("主机"));
    }
    #[tokio::test]
    async fn long_share_read_outlives_the_old_twenty_second_timeout() {
        assert!(read_fixture("slow").await.is_ok());
    }
    #[test]
    fn encrypted_snapshot_matches_web_format_and_omits_shell() {
        let page = json!({"agent":{"title":" 中文分享 "},"hasOlder":false,"hasNewer":false,"entries":[
            {"item":{"type":"user_message","text":"private prompt"},"provider":"codex"},
            {"item":{"type":"tool_call","detail":{"type":"shell","output":"secret shell"}}}]});
        let snapshot = snapshot(&page, None).unwrap();
        assert_eq!(snapshot["entries"].as_array().unwrap().len(), 1);
        let (envelope, key) = seal(&snapshot).unwrap();
        assert!(!envelope.to_string().contains("private prompt"));
        assert!(!envelope.to_string().contains(&key));
        let bytes = URL_SAFE_NO_PAD.decode(key).unwrap();
        let nonce = URL_SAFE_NO_PAD.decode(text(&envelope, "iv")).unwrap();
        let nonce: [u8; 12] = nonce.try_into().unwrap();
        let cipher = Aes256Gcm::new_from_slice(&bytes).unwrap();
        let mut ciphertext = URL_SAFE_NO_PAD
            .decode(text(&envelope, "ciphertext"))
            .unwrap();
        let decoded = cipher
            .decrypt(&Nonce::from(nonce), ciphertext.as_slice())
            .unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&decoded).unwrap(), snapshot);
        ciphertext[0] ^= 1;
        assert!(
            cipher
                .decrypt(&Nonce::from(nonce), ciphertext.as_slice())
                .is_err()
        );
        let second = seal(&snapshot).unwrap();
        assert_ne!(second.1, URL_SAFE_NO_PAD.encode(bytes));
    }
    #[test]
    fn partial_history_is_rejected_and_base_tracks_host_origin() {
        assert!(snapshot(&json!({"agent":{},"entries":[],"hasOlder":true}), None).is_err());
        assert_eq!(
            default_share_base("wss://host.test:8443/ws").unwrap(),
            "https://host.test:8443"
        );
        assert_eq!(
            default_share_base("ws://[::1]:6768/ws").unwrap(),
            "http://[::1]:6768"
        );
        assert!(normalize_base("https://user:password@host.test").is_err());
        assert!(normalize_base("https://host.test/?token=secret").is_err());
    }
}
