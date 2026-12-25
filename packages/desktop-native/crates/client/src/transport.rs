use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use paseo_native_protocol::{Value, hello, json, session, text, unwrap_session};
use std::{collections::HashMap, time::Duration};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};
use uuid::Uuid;

type Reply = oneshot::Sender<Result<Value>>;

const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(15);
const FOREGROUND_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum ConnectError {
    InvalidEndpoint(String),
    Authentication(String),
    IncompatibleProtocol,
    UnsupportedDaemon,
    Stopped(String),
}
impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidEndpoint(reason) => write!(f, "{reason}"),
            Self::Authentication(reason) => write!(f, "连接认证失败：{reason}，请检查连接密码"),
            Self::IncompatibleProtocol => write!(f, "daemon 协议版本不兼容，请更新客户端或主机"),
            Self::UnsupportedDaemon => write!(f, "daemon 不支持所需订阅能力，请更新主机"),
            Self::Stopped(reason) => write!(f, "{reason}"),
        }
    }
}
impl std::error::Error for ConnectError {}

fn closed(frame: Option<tokio_tungstenite::tungstenite::protocol::CloseFrame>) -> anyhow::Error {
    match frame.as_ref().map(|frame| u16::from(frame.code)) {
        Some(4401) => ConnectError::Authentication("主机拒绝了连接凭据".into()).into(),
        Some(4003) => ConnectError::IncompatibleProtocol.into(),
        _ => anyhow::anyhow!("Daemon disconnected"),
    }
}

async fn write_frame<S>(socket: &mut S, frame: Message) -> Result<()>
where
    S: futures_util::Sink<Message> + Unpin,
    S::Error: std::error::Error + Send + Sync + 'static,
{
    tokio::time::timeout(WRITE_TIMEOUT, socket.send(frame))
        .await
        .context("Socket write timeout")??;
    Ok(())
}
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
    verification: watch::Sender<u64>,
}

impl Rpc {
    pub fn verify_connection(&self) {
        self.verification
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }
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
        tokio::time::timeout(timeout, async {
            self.tx
                .send(Outgoing::Request(message, tx))
                .await
                .context("Connection closed")?;
            rx.await
                .context("Connection closed before acknowledgement")?
        })
        .await
        .map_err(|_| {
            anyhow::Error::new(RequestTimeout {
                read_only,
                seconds: timeout.as_secs(),
            })
        })?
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
        tokio::time::timeout(WRITE_TIMEOUT * 2, async {
            self.tx
                .send(Outgoing::Binary(frame.to_vec(), tx))
                .await
                .context("Connection closed")?;
            rx.await
                .context("Connection closed before binary flush")??;
            Ok::<_, anyhow::Error>(())
        })
        .await
        .context("Binary send timeout")??;
        Ok(())
    }

    pub async fn notify(&self, message: Value) -> Result<()> {
        tokio::time::timeout(WRITE_TIMEOUT, self.tx.send(Outgoing::Notify(message)))
            .await
            .context("Send queue timeout")?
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
        validate_endpoint(endpoint, !password.is_empty())
            .map_err(|error| ConnectError::InvalidEndpoint(error.to_string()))?;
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
        write_frame(
            &mut socket,
            Message::Text(hello(client_id, password).to_string().into()),
        )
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
                            match text(&v, "reason") {
                                "password_required" | "incorrect_password" => {
                                    return Err(ConnectError::Authentication(
                                        text(&v, "reason").into(),
                                    )
                                    .into());
                                }
                                "incompatible_protocol" => {
                                    return Err(ConnectError::IncompatibleProtocol.into());
                                }
                                reason => bail!("Daemon rejected connection: {reason}"),
                            }
                        }
                        if text(&v["payload"], "status") == "server_info" {
                            let info = v["payload"].clone();
                            if info["protocolVersion"].as_u64().is_some_and(|v| v != 1) {
                                return Err(ConnectError::IncompatibleProtocol.into());
                            }
                            return Ok(info);
                        }
                    }
                    Message::Ping(v) => write_frame(&mut socket, Message::Pong(v)).await?,
                    Message::Close(frame) => return Err(closed(frame)),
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
        let (verification, mut verification_rx) = watch::channel(0_u64);
        let task = tokio::spawn(async move {
            let mut pending: HashMap<String, Reply> = HashMap::new();
            let mut deadline = tokio::time::Instant::now();
            let mut probing = false;
            let mut foreground = false;
            let mut received_activity = false;
            let mut failures = 0;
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
                                    write_frame(&mut socket, Message::Binary(frame.into())).await?;
                                    let _=reply.send(Ok(json!({"type":"binary.sent"})));
                                    continue;
                                },
                            };
                            write_frame(&mut socket, Message::Text(session(message).to_string().into())).await?;
                        }
                        frame=socket.next()=> {
                            match frame.context("Daemon disconnected")?? {
                                Message::Text(s)=> {
                                    let message=unwrap_session(serde_json::from_str(&s)?);
                                    received_activity = true;
                                    failures = 0;
                                    if text(&message,"type") == "pong" {
                                        probing=false; foreground=false;
                                        deadline=tokio::time::Instant::now()+HEARTBEAT_INTERVAL;
                                        continue;
                                    }
                                    let payload=&message["payload"];
                                    let id=text(payload,"requestId");
                                    if let Some(reply)=pending.remove(id) {
                                        let error=payload.get("error").filter(|e|!e.is_null());
                                        if error.is_some() { let _=reply.send(Err(DaemonError(payload.clone()).into())); }
                                        else { let _=reply.send(Ok(message)); }
                                    } else { let _=events.send(message); }
                                }
                                Message::Ping(v)=>write_frame(&mut socket,Message::Pong(v)).await?,
                                Message::Close(frame)=>return Err(closed(frame)),
                                Message::Binary(_)=>{ received_activity=true; failures=0; }
                                _=>{}
                            }
                        }
                        changed=verification_rx.changed()=>{
                            if changed.is_err() { break; }
                            if foreground { continue; }
                            foreground=true; probing=true; failures=0; received_activity=false;
                            write_frame(&mut socket,Message::Text(json!({"type":"ping"}).to_string().into())).await?;
                            deadline=tokio::time::Instant::now()+FOREGROUND_TIMEOUT;
                        }
                        _=tokio::time::sleep_until(deadline)=>{
                            if probing {
                                // A timer delayed by suspension is not proof of a dead peer.
                                let suspended=foreground && tokio::time::Instant::now().saturating_duration_since(deadline)>Duration::from_secs(2);
                                if received_activity || suspended { failures=0; } else { failures+=1; }
                                if failures>=2 { bail!("服务器心跳超时，正在重新连接"); }
                                if !foreground || received_activity {
                                    probing=false; foreground=false;
                                    deadline=tokio::time::Instant::now()+HEARTBEAT_INTERVAL;
                                    continue;
                                }
                            }
                            pending.retain(|_,tx|!tx.is_closed());
                            // Application Ping reaches the daemon even when a WS proxy answers control Ping itself.
                            write_frame(&mut socket,Message::Text(json!({"type":"ping"}).to_string().into())).await?;
                            probing=true; received_activity=false;
                            deadline=tokio::time::Instant::now()+if foreground {FOREGROUND_TIMEOUT}else{HEARTBEAT_TIMEOUT};
                        },
                    }
                }
                Ok(())
            }.await;
            let error = outcome.err();
            let terminal = error
                .as_ref()
                .is_some_and(|e| e.downcast_ref::<ConnectError>().is_some());
            let reason = error
                .map(|e| e.to_string())
                .unwrap_or_else(|| "Connection closed".into());
            for (_, reply) in pending {
                let _ = reply.send(Err(anyhow::anyhow!(reason.clone())));
            }
            let _ = events.send(json!({"type":"native.disconnected","reason":reason,"terminal":terminal,"immediate":foreground && failures>=2}));
        });
        Ok(Self {
            rpc: Rpc { tx, verification },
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
        for _ in 0..45 {
            tokio::time::advance(Duration::from_secs(1)).await;
            tokio::task::yield_now().await;
        }
        let event = tokio::time::timeout(Duration::from_secs(1), connection.events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(event["type"], "native.disconnected");
        assert!(text(&event, "reason").contains("心跳超时"));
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

    #[tokio::test]
    async fn blocked_binary_send_does_not_disable_connection_watchdog() {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(1024).unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let listener = socket.listen(1).unwrap();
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
            let _ = wait.await;
        });
        let mut connection = Connection::connect(&endpoint, "blocked-send", "")
            .await
            .unwrap();
        let rpc = connection.rpc.clone();
        let send = tokio::spawn(async move {
            let frame = vec![0; 1024 * 1024];
            for _ in 0..256 {
                rpc.send_binary(&frame).await?;
            }
            Ok::<_, anyhow::Error>(())
        });
        let event = tokio::time::timeout(Duration::from_secs(12), connection.events.recv()).await;
        let _ = finish.send(());
        server.await.unwrap();
        let event = event
            .expect("blocked send left the connection watchdog stuck")
            .unwrap();
        assert_eq!(event["type"], "native.disconnected");
        assert!(text(&event, "reason").contains("Socket write timeout"));
        assert!(send.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn foreground_checks_replace_a_silent_socket_after_two_five_second_windows() {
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
            let _ = wait.await;
        });
        let mut connection = Connection::connect(&endpoint, "foreground", "")
            .await
            .unwrap();
        connection.rpc.verify_connection();
        let rpc = connection.rpc.clone();
        let checks = tokio::spawn(async move {
            for _ in 0..9 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                rpc.verify_connection();
            }
        });
        assert!(
            tokio::time::timeout(Duration::from_secs(9), connection.events.recv())
                .await
                .is_err()
        );
        let event = tokio::time::timeout(Duration::from_secs(3), connection.events.recv())
            .await
            .unwrap()
            .unwrap();
        checks.abort();
        assert_eq!(event["type"], "native.disconnected");
        assert_eq!(event["immediate"], true);
        let _ = finish.send(());
        server.await.unwrap();
    }
}
