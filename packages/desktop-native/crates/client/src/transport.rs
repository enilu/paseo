use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use paseo_native_protocol::{Value, hello, json, session, text, unwrap_session};
use std::{collections::HashMap, time::Duration};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};
use uuid::Uuid;

type Reply = oneshot::Sender<Result<Value>>;
#[derive(Debug)]
pub struct DaemonError(pub Value);
impl std::fmt::Display for DaemonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Daemon error: {}", self.0["error"])
    }
}
impl std::error::Error for DaemonError {}
#[derive(Debug)]
pub struct RequestTimeout {
    pub read_only: bool,
    pub seconds: u64,
}
impl std::fmt::Display for RequestTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.read_only {
            write!(f, "请求超时（{} 秒），请重试", self.seconds)
        } else {
            write!(
                f,
                "请求超时（{} 秒）；如涉及修改操作，请先核对服务端状态后再重试",
                self.seconds
            )
        }
    }
}
impl std::error::Error for RequestTimeout {}

enum Outgoing {
    Request(Value, Reply),
    Notify(Value),
    Binary(Vec<u8>, Reply),
}

#[derive(Clone)]
pub struct Rpc {
    tx: mpsc::Sender<Outgoing>,
}

impl Rpc {
    pub async fn request(&self, message: Value) -> Result<Value> {
        self.request_with_timeout(message, Duration::from_secs(60))
            .await
    }
    pub async fn request_read(&self, message: Value, timeout: Duration) -> Result<Value> {
        self.request_inner(message, timeout, true).await
    }
    pub async fn request_read_with_retry(
        &self,
        message: Value,
        timeout: Duration,
    ) -> Result<Value> {
        match self.request_read(message.clone(), timeout).await {
            Err(err) if err.downcast_ref::<RequestTimeout>().is_some() => {
                tokio::time::sleep(Duration::from_millis(1500)).await;
                self.request_read(message, timeout).await
            }
            other => other,
        }
    }
    pub async fn request_with_timeout(&self, message: Value, timeout: Duration) -> Result<Value> {
        self.request_inner(message, timeout, false).await
    }
    async fn request_inner(
        &self,
        mut message: Value,
        timeout: Duration,
        read_only: bool,
    ) -> Result<Value> {
        let id = Uuid::new_v4().to_string();
        message["requestId"] = json!(id);
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(Outgoing::Request(message, tx))
            .await
            .context("Connection closed")?;
        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| {
                anyhow::Error::new(RequestTimeout {
                    read_only,
                    seconds: timeout.as_secs(),
                })
            })?
            .context("Connection closed before acknowledgement")?
    }

    /// Sends a request without arming the default timeout; the caller awaits
    /// the returned receiver itself (used by file uploads whose deadline only
    /// starts after the final binary frame is queued).
    pub fn request_no_queue(&self, message: Value) -> oneshot::Receiver<Result<Value>> {
        let mut message = message;
        let id = text(&message, "requestId").to_string();
        if id.is_empty() {
            let id = Uuid::new_v4().to_string();
            message["requestId"] = json!(id);
        }
        let (tx, rx) = oneshot::channel();
        let _ = self.tx.try_send(Outgoing::Request(message, tx));
        rx
    }

    pub async fn send_binary(&self, frame: &[u8]) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(Outgoing::Binary(frame.to_vec(), tx))
            .await
            .context("Connection closed")?;
        let _: Value = rx
            .await
            .context("Connection closed before binary flush")?
            .context("Binary frame rejected")?;
        Ok(())
    }

    pub async fn notify(&self, message: Value) -> Result<()> {
        self.tx
            .send(Outgoing::Notify(message))
            .await
            .context("Connection closed")
    }
}

pub struct Connection {
    pub rpc: Rpc,
    pub events: broadcast::Receiver<Value>,
    pub server_info: Value,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn validate_endpoint(endpoint: &str, has_password: bool) -> Result<()> {
    let url = url::Url::parse(endpoint).context("Invalid WebSocket URL")?;
    if !matches!(url.scheme(), "ws" | "wss") {
        bail!("Use a ws:// or wss:// URL");
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() {
        bail!("Keep credentials out of the URL; use the password field");
    }
    let local = matches!(
        url.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
    );
    if !local && url.scheme() == "ws" && has_password {
        bail!("Remote password authentication requires wss://");
    }
    Ok(())
}

impl Connection {
    pub async fn connect(endpoint: &str, client_id: &str, password: &str) -> Result<Self> {
        validate_endpoint(endpoint, !password.is_empty())?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(64 * 1024 * 1024))
            .max_frame_size(Some(64 * 1024 * 1024));
        let (mut socket, _) = tokio::time::timeout(
            Duration::from_secs(15),
            tokio_tungstenite::connect_async_with_config(endpoint, Some(config), false),
        )
        .await
        .context("Connection timeout")?
        .context("WebSocket connection failed")?;
        socket
            .send(Message::Text(hello(client_id, password).to_string().into()))
            .await?;
        let server_info = tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let frame = socket
                    .next()
                    .await
                    .context("Daemon closed during hello")??;
                match frame {
                    Message::Text(s) => {
                        let v = unwrap_session(serde_json::from_str(&s)?);
                        if text(&v, "type") == "hello.rejected" {
                            bail!("Daemon rejected connection: {}", text(&v, "reason"));
                        }
                        if text(&v["payload"], "status") == "server_info" {
                            let info = v["payload"].clone();
                            if info["protocolVersion"].as_u64().is_some_and(|v| v != 1) {
                                bail!("Unsupported daemon protocol version");
                            }
                            return Ok(info);
                        }
                    }
                    Message::Ping(v) => socket.send(Message::Pong(v)).await?,
                    Message::Close(_) => bail!("Daemon closed during hello"),
                    _ => {}
                }
            }
        })
        .await
        .context("Paseo hello timeout")??;
        let (tx, mut rx) = mpsc::channel(64);
        // Keep a generous buffer because timeline/tool bursts can contain many
        // events while the controller is synchronizing a view or loading usage.
        let (events, event_rx) = broadcast::channel(4096);
        let task = tokio::spawn(async move {
            let mut pending: HashMap<String, Reply> = HashMap::new();
            let mut heartbeat = tokio::time::interval(Duration::from_secs(20));
            let mut last_received = tokio::time::Instant::now();
            let outcome: Result<()> = async {
                loop {
                    tokio::select! {
                        command=rx.recv()=> {
                            let Some(command)=command else { break; };
                            let message=match command {
                                Outgoing::Request(v,reply)=>{
                                    pending.retain(|_,tx|!tx.is_closed());
                                    pending.insert(text(&v,"requestId").to_string(),reply); v
                                },
                                Outgoing::Notify(v)=>v,
                                Outgoing::Binary(frame,reply)=>{
                                    socket.send(Message::Binary(frame.into())).await?;
                                    let _=reply.send(Ok(json!({"type":"binary.sent"})));
                                    continue;
                                },
                            };
                            socket.send(Message::Text(session(message).to_string().into())).await?;
                        }
                        frame=socket.next()=> {
                            match frame.context("Daemon disconnected")?? {
                                Message::Text(s)=> {
                                    let message=unwrap_session(serde_json::from_str(&s)?);
                                    last_received = tokio::time::Instant::now();
                                    let payload=&message["payload"];
                                    let id=text(payload,"requestId");
                                    if let Some(reply)=pending.remove(id) {
                                        let error=payload.get("error").filter(|e|!e.is_null());
                                        if error.is_some() { let _=reply.send(Err(DaemonError(payload.clone()).into())); }
                                        else { let _=reply.send(Ok(message)); }
                                    } else { let _=events.send(message); }
                                }
                                Message::Ping(v)=>socket.send(Message::Pong(v)).await?,
                                Message::Close(_)=>bail!("Daemon disconnected"),
                                Message::Binary(_)=>{ last_received = tokio::time::Instant::now(); }
                                _=>{}
                            }
                        }
                        _=heartbeat.tick()=>{
                            if last_received.elapsed() >= Duration::from_secs(60) {
                                bail!("服务器超过 60 秒没有响应，正在重新连接");
                            }
                            pending.retain(|_,tx|!tx.is_closed());
                            // Application Ping reaches the daemon even when a WS proxy answers control Ping itself.
                            tokio::time::timeout(Duration::from_secs(10), socket.send(Message::Text(json!({"type":"ping"}).to_string().into())))
                                .await.context("Heartbeat send timeout")??;
                        },
                    }
                }
                Ok(())
            }.await;
            let reason = outcome
                .err()
                .map(|e| e.to_string())
                .unwrap_or_else(|| "Connection closed".into());
            for (_, reply) in pending {
                let _ = reply.send(Err(anyhow::anyhow!(reason.clone())));
            }
            let _ = events.send(json!({"type":"native.disconnected","reason":reason}));
        });
        Ok(Self {
            rpc: Rpc { tx },
            events: event_rx,
            server_info,
            task,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_never_go_to_plain_remote_ws() {
        assert!(validate_endpoint("ws://127.0.0.1:1234/ws", true).is_ok());
        assert!(validate_endpoint("ws://example.com/ws", true).is_err());
        assert!(validate_endpoint("wss://example.com/ws", true).is_ok());
        assert!(validate_endpoint("ws://user:secret@localhost/ws", false).is_err());
    }
    #[tokio::test]
    async fn silent_socket_is_reported_disconnected_without_waiting_for_tcp_timeout() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/ws", listener.local_addr().unwrap());
        let (finish, wait) = oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            ws.next().await.unwrap().unwrap();
            ws.send(Message::Text(
                json!({"type":"status","payload":{"status":"server_info","protocolVersion":1}})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
            // Do not poll the socket: simulate a blackholed peer, including missing Pong.
            let _ = wait.await;
            drop(ws);
        });
        let mut connection = Connection::connect(&endpoint, "test", "").await.unwrap();
        tokio::task::yield_now().await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(61)).await;
        let event = tokio::time::timeout(Duration::from_secs(1), connection.events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(event["type"], "native.disconnected");
        assert!(text(&event, "reason").contains("60"));
        let _ = finish.send(());
        server.await.unwrap();
    }
    #[test]
    fn timeout_errors_distinguish_reads_from_mutations() {
        let read_err = RequestTimeout {
            read_only: true,
            seconds: 60,
        }
        .to_string();
        assert!(read_err.contains("60"));
        assert!(!read_err.contains("修改操作"));
        let mutation_err = RequestTimeout {
            read_only: false,
            seconds: 60,
        }
        .to_string();
        assert!(mutation_err.contains("修改操作"));
    }
}
