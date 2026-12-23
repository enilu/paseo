use super::*;
use std::{
    collections::{HashSet, VecDeque},
    time::Instant,
};
use tokio::task::JoinSet;

const HISTORY_LIMIT: usize = 8;
const HISTORY_BYTES: usize = 32 * 1024 * 1024;
#[derive(Default)]
pub(super) struct ViewState {
    histories: VecDeque<(String, Arc<Timeline>, usize)>,
    models: VecDeque<(String, Vec<Value>, Instant)>,
    pending_models: HashSet<String>,
    model_context: String,
    controls_key: String,
    controls_sequence: u64,
    commands_sequence: u64,
    files_sequence: u64,
    outline_sequence: u64,
    pub generation: u64,
}

fn value_size(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len() + 24,
        Value::Array(a) => 24 + a.iter().map(value_size).sum::<usize>(),
        Value::Object(o) => {
            48 + o
                .iter()
                .map(|(k, v)| k.len() + 48 + value_size(v))
                .sum::<usize>()
        }
        _ => 16,
    }
}
impl ViewState {
    pub fn remember(&mut self, id: &str, timeline: &Arc<Timeline>) {
        if id.is_empty() || timeline.epoch.is_empty() {
            return;
        }
        self.histories.retain(|(key, _, _)| key != id);
        let bytes = timeline
            .entries
            .iter()
            .map(|e| value_size(&e.item) + e.timestamp.len() + 128)
            .sum::<usize>();
        if bytes > HISTORY_BYTES {
            return;
        }
        self.histories
            .push_back((id.into(), timeline.clone(), bytes));
        while self.histories.len() > HISTORY_LIMIT
            || self.histories.iter().map(|(_, _, n)| n).sum::<usize>() > HISTORY_BYTES
        {
            self.histories.pop_front();
        }
    }
    fn history(&mut self, id: &str) -> Arc<Timeline> {
        if let Some(i) = self.histories.iter().position(|(key, _, _)| key == id) {
            let entry = self.histories.remove(i).unwrap();
            let timeline = entry.1.clone();
            self.histories.push_back(entry);
            timeline
        } else {
            Arc::default()
        }
    }
    pub fn remove(&mut self, id: &str) {
        self.histories.retain(|(key, _, _)| key != id);
    }
    pub fn invalidate_models(&mut self) {
        self.models.clear();
    }
    pub fn reset_connection(&mut self) {
        self.pending_models.clear();
        self.generation += 1;
    }
}
pub(super) enum ViewEvent {
    Outline {
        generation: u64,
        sequence: u64,
        result: Result<Value>,
    },
    Page {
        generation: u64,
        page: Value,
        timeline: Arc<Timeline>,
    },
    Complete {
        generation: u64,
        subscription: Option<String>,
        error: Option<String>,
    },
    Models {
        cwd: String,
        result: Result<Value>,
    },
    ProviderControls {
        request_key: String,
        sequence: u64,
        result: Result<Value>,
    },
    Commands {
        agent_id: String,
        sequence: u64,
        result: Result<Value>,
    },
    Files {
        cwd: String,
        path: String,
        sequence: u64,
        result: Result<Value>,
    },
}
pub(super) fn release(rpc: Rpc, id: String, tasks: &mut JoinSet<()>) {
    tasks.spawn(async move {
        let _ = rpc
            .request(json!({"type":"subscription.release.request","subscriptionId":id}))
            .await;
    });
}
impl Session {
    pub(super) fn load_commands(
        &mut self,
        agent_id: String,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) {
        if agent_id.is_empty() {
            return;
        }
        self.views.commands_sequence += 1;
        let sequence = self.views.commands_sequence;
        let rpc = self.rpc.clone();
        let events = events.clone();
        let req_agent = agent_id.clone();
        tasks.spawn(async move {
            let result = rpc
                .request(json!({
                    "type": "list_commands_request",
                    "agentId": req_agent,
                }))
                .await;
            let _ = events
                .send(ViewEvent::Commands {
                    agent_id,
                    sequence,
                    result,
                })
                .await;
        });
    }
    pub(super) fn load_files(
        &mut self,
        cwd: String,
        path: String,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) {
        if cwd.trim().is_empty() {
            return;
        }
        self.views.files_sequence += 1;
        let sequence = self.views.files_sequence;
        let rpc = self.rpc.clone();
        let events = events.clone();
        let req_cwd = cwd.clone();
        let req_path = path.clone();
        tasks.spawn(async move {
            let mut request = json!({
                "type": "file_explorer_request",
                "cwd": req_cwd,
                "mode": "list",
            });
            if !req_path.is_empty() {
                request["path"] = json!(req_path);
            }
            let result = rpc.request(request).await;
            let _ = events
                .send(ViewEvent::Files {
                    cwd,
                    path,
                    sequence,
                    result,
                })
                .await;
        });
    }
    pub(super) fn load_provider_controls(
        &mut self,
        request_key: String,
        draft_config: Value,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) {
        self.views.controls_sequence += 1;
        let sequence = self.views.controls_sequence;
        self.views.controls_key = request_key.clone();
        if self.state.provider_controls_key != request_key {
            self.state.provider_controls_key = request_key.clone();
            self.state.provider_controls.clear();
            self.state.provider_controls_options = Value::Null;
        }
        let rpc = self.rpc.clone();
        let events = events.clone();
        tasks.spawn(async move {
            let result = rpc
                .request(json!({
                    "type": "provider.controls.list.request",
                    "draftConfig": draft_config,
                }))
                .await;
            let _ = events
                .send(ViewEvent::ProviderControls {
                    request_key,
                    sequence,
                    result,
                })
                .await;
        });
    }
    pub(super) fn load_view_outline(
        &mut self,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) {
        if !self.state.can_outline || self.state.view_loading || self.state.active_agent.is_empty()
        {
            return;
        }
        self.views.outline_sequence += 1;
        let sequence = self.views.outline_sequence;
        let rpc = self.rpc.clone();
        let events = events.clone();
        let generation = self.views.generation;
        let agent = self.state.active_agent.clone();
        tasks.spawn(async move {
            let result = rpc
                .request(json!({"type":"agent.timeline.list_prompts.request","agentId":agent}))
                .await;
            let _ = events
                .send(ViewEvent::Outline {
                    generation,
                    sequence,
                    result,
                })
                .await;
        });
    }
    fn model_cwd(&self) -> String {
        if self.info["features"]["providersSnapshotCwd"] != true {
            return String::new();
        }
        self.state
            .agents
            .iter()
            .find(|a| text(a, "id") == self.state.active_agent)
            .map(|a| text(a, "cwd").to_string())
            .unwrap_or_default()
    }
    fn cached_view_models(&mut self) -> bool {
        let cwd = self.views.model_context.clone();
        if let Some(i) = self
            .views
            .models
            .iter()
            .position(|(key, _, at)| key == &cwd && at.elapsed() < Duration::from_secs(120))
        {
            let entry = self.views.models.remove(i).unwrap();
            self.state.providers = entry.1.clone();
            self.views.models.push_back(entry);
            self.state.providers_loading = false;
            self.state.providers_error.clear();
            true
        } else {
            false
        }
    }
    pub(super) fn load_view_models(
        &mut self,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
        force: bool,
    ) {
        self.request_view_models(events, tasks, force);
    }
    pub(super) fn explicit_view_models(
        &mut self,
        cwd: String,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) {
        self.views.model_context = if self.info["features"]["providersSnapshotCwd"] == true {
            cwd
        } else {
            String::new()
        };
        self.request_view_models(events, tasks, true);
    }
    fn request_view_models(
        &mut self,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
        force: bool,
    ) {
        let cwd = self.views.model_context.clone();
        if !force && self.cached_view_models() {
            return;
        }
        self.state.providers_loading = true;
        self.state.providers_error.clear();
        if !self.views.pending_models.insert(cwd.clone()) {
            return;
        }
        let rpc = self.rpc.clone();
        let events = events.clone();
        tasks.spawn(async move {
            let mut request = json!({"type":"get_providers_snapshot_request"});
            if !cwd.is_empty() {
                request["cwd"] = json!(cwd);
            }
            let result = rpc.request(request).await;
            let _ = events.send(ViewEvent::Models { cwd, result }).await;
        });
    }
    pub(super) fn begin_view(
        &mut self,
        id: String,
        cancel: &watch::Sender<u64>,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) {
        if self.state.active_agent == id
            && (self.state.view_loading || self.state.view_error.is_empty())
        {
            return;
        }
        self.views
            .remember(&self.state.active_agent, &self.state.timeline);
        self.views.generation += 1;
        let generation = self.views.generation;
        cancel.send_replace(generation);
        self.state.active_agent = id.clone();
        self.state.timeline = self.views.history(&id);
        self.state.share = None;
        self.state.permissions.clear();
        self.state.outline = Value::Null;
        self.state.error.clear();
        self.state.view_error.clear();
        self.state.busy = true;
        self.state.view_loading = true;
        self.dirty = false;
        self.reset_next = false;
        let previous_model_context = self.views.model_context.clone();
        self.views.model_context = self.model_cwd();
        let model_context_changed = previous_model_context != self.views.model_context;
        let had_models = !self.state.providers.is_empty();
        // Keep the loaded catalog when this session shares the previous working
        // directory. A cache miss still refreshes below without flashing the picker.
        self.state.providers_loading = model_context_changed || !had_models;
        self.state.providers_error.clear();
        self.cached_view_models();
        let rpc = self.rpc.clone();
        let info = self.info.clone();
        let events = events.clone();
        let timeline = self.state.timeline.clone();
        let mut cancellation = cancel.subscribe();
        tasks.spawn(async move {
            let mut subscribe=json!({"type":"agent.timeline.set_subscription.request","agentIds":[id]});
            let cursor=timeline.end.clone().or_else(||(!timeline.epoch.is_empty()).then(||paseo_native_protocol::Cursor{epoch:timeline.epoch.clone(),seq:0}));
            if info["features"]["timelineFreshnessCheck"]==true && let Some(cursor)=&cursor {subscribe["cursors"]=json!({id.clone():cursor});}
            // Finish the subscription handshake even if superseded so every allocated handle is released.
            let response=rpc.request(subscribe).await;
            let subscription=response.as_ref().ok().and_then(|r|r["payload"]["subscriptionId"].as_str().map(str::to_string));
            if *cancellation.borrow()!=generation {
                if let Some(id)=subscription {let _=rpc.request(json!({"type":"subscription.release.request","subscriptionId":id})).await;}
                return;
            }
            let outcome:Result<()>=async {
                let response=response?;
                if info["features"]["timelineFreshnessCheck"]==true && cursor.is_some() && response["payload"]["timelines"][&id]=="current" {return Ok(());}
                let mut timeline=timeline;
                let mut direction=if timeline.epoch.is_empty(){"tail"}else{"after"};
                loop {
                    let mut request=json!({"type":"fetch_agent_timeline_request","agentId":id,"direction":direction,"limit":40,"projection":"projected"});
                    if direction=="after" {request["cursor"]=json!(timeline.end.clone().unwrap_or(paseo_native_protocol::Cursor{epoch:timeline.epoch.clone(),seq:0}));}
                    if info["features"]["wholeTurnTimeline"]==true {request["wholeTurns"]=json!(true);}
                    let response=tokio::select! {
                        biased;
                        _=cancellation.changed()=>return Ok(()),
                        page=rpc.request(request)=>page?,
                    };
                    if *cancellation.borrow()!=generation{return Ok(());}
                    let page=response["payload"].clone();let previous=timeline.end.clone();
                    Arc::make_mut(&mut timeline).apply_page(&page)?;
                    events.send(ViewEvent::Page {generation,page:page.clone(),timeline:timeline.clone()}).await.map_err(|_|anyhow::anyhow!("View closed"))?;
                    if page["hasNewer"]!=true{break;}
                    if timeline.end==previous {bail!("Timeline catch-up made no progress");}
                    direction="after";
                }
                Ok(())
            }.await;
            if *cancellation.borrow()!=generation {
                if let Some(id)=subscription {let _=rpc.request(json!({"type":"subscription.release.request","subscriptionId":id})).await;}
                return;
            }
            let _=events.send(ViewEvent::Complete {generation,subscription,error:outcome.err().map(|e|e.to_string())}).await;
        });
    }
    pub(super) fn view_event(&mut self, event: ViewEvent, tasks: &mut JoinSet<()>) {
        match event {
            ViewEvent::Outline {
                generation,
                sequence,
                result,
            } => {
                if generation == self.views.generation
                    && sequence == self.views.outline_sequence
                    && let Ok(response) = result
                {
                    self.state.outline = response["payload"].clone();
                }
            }
            ViewEvent::Page {
                generation,
                page,
                timeline,
            } if generation == self.views.generation => {
                self.state.timeline = timeline;
                if page["agent"].is_object() {
                    self.upsert_agent(page["agent"].clone());
                }
            }
            ViewEvent::Complete {
                generation,
                subscription,
                error,
            } => {
                if generation != self.views.generation {
                    if let Some(id) = subscription {
                        release(self.rpc.clone(), id, tasks);
                    }
                    return;
                }
                if let Some(old) = self.timeline_subscription.take() {
                    release(self.rpc.clone(), old, tasks);
                }
                self.timeline_subscription = subscription;
                self.state.busy = false;
                self.state.view_loading = false;
                self.state.view_error = error.clone().unwrap_or_default();
                if let Some(error) = error {
                    self.state.error = error;
                }
                if let Some(agent) = self
                    .state
                    .agents
                    .iter()
                    .find(|a| text(a, "id") == self.state.active_agent)
                {
                    self.state.permissions = array(agent, "pendingPermissions");
                }
                self.views
                    .remember(&self.state.active_agent, &self.state.timeline);
            }
            ViewEvent::Models { cwd, result } => {
                self.views.pending_models.remove(&cwd);
                match result {
                    Ok(response) => {
                        let entries = array(&response["payload"], "entries");
                        self.views.models.retain(|(key, _, _)| key != &cwd);
                        self.views
                            .models
                            .push_back((cwd.clone(), entries.clone(), Instant::now()));
                        while self.views.models.len() > 8
                            || self
                                .views
                                .models
                                .iter()
                                .map(|(_, entries, _)| {
                                    entries.iter().map(value_size).sum::<usize>()
                                })
                                .sum::<usize>()
                                > 8 * 1024 * 1024
                        {
                            self.views.models.pop_front();
                        }
                        if cwd == self.views.model_context {
                            self.state.providers = entries;
                            self.state.providers_loading = false;
                            self.state.providers_error.clear();
                        }
                    }
                    Err(error) => {
                        if cwd == self.views.model_context {
                            self.state.providers_loading = false;
                            self.state.providers_error = format!("模型选项加载失败：{error}");
                        }
                    }
                }
            }
            ViewEvent::ProviderControls {
                request_key,
                sequence,
                result,
            } => {
                if sequence != self.views.controls_sequence
                    || request_key != self.views.controls_key
                {
                    return;
                }
                match result {
                    Ok(response) if text(&response["payload"], "error").is_empty() => {
                        self.state.provider_controls_key = request_key;
                        self.state.provider_controls = array(&response["payload"], "controls");
                        self.state.provider_controls_options =
                            response["payload"]["options"].clone();
                    }
                    _ => {
                        self.state.provider_controls_key = request_key;
                        self.state.provider_controls.clear();
                        self.state.provider_controls_options = Value::Null;
                    }
                }
            }
            ViewEvent::Commands {
                agent_id,
                sequence,
                result,
            } => {
                if sequence != self.views.commands_sequence {
                    return;
                }
                self.state.commands_agent = agent_id;
                self.state.commands = match result {
                    Ok(response) if text(&response["payload"], "error").is_empty() => {
                        array(&response["payload"], "commands")
                    }
                    _ => Vec::new(),
                };
            }
            ViewEvent::Files {
                cwd,
                path,
                sequence,
                result,
            } => {
                if sequence != self.views.files_sequence {
                    return;
                }
                self.state.explorer_cwd = cwd;
                self.state.explorer_path = path;
                self.state.explorer_entries = match result {
                    Ok(response) if text(&response["payload"], "error").is_empty() => {
                        array(&response["payload"]["directory"], "entries")
                    }
                    _ => Vec::new(),
                };
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HISTORY_BYTES, ViewState};
    use crate::{ConnectionConfig, Snapshot, Worker, start};
    use futures_util::{SinkExt, StreamExt};
    use paseo_native_protocol::{
        Timeline, TimelineEntry, Value, json, session, text, unwrap_session,
    };
    use std::{
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
        time::{Duration, Instant},
    };
    use tokio::{net::TcpListener, sync::mpsc, task::JoinHandle};
    use tokio_tungstenite::tungstenite::Message;

    fn history(id: &str) -> Arc<Timeline> {
        let mut timeline = Timeline::default();
        timeline.epoch = id.into();
        timeline.entries = vec![Arc::new(TimelineEntry {
            item: json!({"type":"assistant_message","text":id}),
            seq_start: 1,
            seq_end: 1,
            timestamp: String::new(),
            turn_id: None,
        })];
        Arc::new(timeline)
    }
    #[test]
    fn bounded_history_cache_reuses_arcs_and_evicts_old_or_oversized_views() {
        let mut cache = ViewState::default();
        let first = history("first");
        cache.remember("first", &first);
        assert!(Arc::ptr_eq(&first, &cache.history("first")));
        for i in 0..8 {
            cache.remember(&i.to_string(), &history(&i.to_string()));
        }
        assert!(cache.history("first").epoch.is_empty());
        assert!(!cache.history("0").epoch.is_empty());
        cache.remember("last", &history("last"));
        assert!(cache.history("1").epoch.is_empty());
        let mut huge = (*history("huge")).clone();
        Arc::make_mut(&mut huge.entries[0]).item["text"] = json!("x".repeat(HISTORY_BYTES + 1));
        cache.remember("huge", &Arc::new(huge));
        assert!(cache.history("huge").epoch.is_empty());
        cache.remove("last");
        assert!(cache.history("last").epoch.is_empty());
    }
    fn agent(id: &str) -> Value {
        json!({"id":id,"provider":"codex","cwd":format!("/{id}"),"workspaceId":"w","status":"idle","pendingPermissions":[]})
    }
    async fn fixture() -> (
        Worker,
        mpsc::UnboundedReceiver<Value>,
        Arc<AtomicU64>,
        JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/ws", listener.local_addr().unwrap());
        let epoch = Arc::new(AtomicU64::new(1));
        let version = epoch.clone();
        let (record, requests) = mpsc::unbounded_channel();
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            ws.next().await.unwrap().unwrap();
            ws.send(Message::Text(json!({"type":"status","payload":{"status":"server_info","protocolVersion":1,"features":{"ownedSubscriptions":true,"explicitEventSubscriptions":true,"providersSnapshotCwd":true,"timelineFreshnessCheck":true,"agentTimelinePromptIndex":true}}}).to_string().into())).await.unwrap();
            let (mut sink, mut stream) = ws.split();
            let (responses, mut output) = mpsc::unbounded_channel();
            let mut delayed = tokio::task::JoinSet::new();
            let mut outline_number = 0;
            loop {
                tokio::select! {
                    Some(response)=output.recv()=>{if sink.send(Message::Text(session(response).to_string().into())).await.is_err(){break;}},
                    Some(frame)=stream.next()=>{
                        let Ok(Message::Text(raw))=frame else{continue;};let wire=unwrap_session(serde_json::from_str(&raw).unwrap());record.send(wire.clone()).unwrap();
                        let kind=text(&wire,"type");let mut payload=json!({"requestId":wire["requestId"],"accepted":true});let mut delay=Duration::ZERO;
                        match kind {
                            "project.list.request"=>payload["projects"]=json!([]),
                            "fetch_workspaces_request"=>{payload["entries"]=json!([{"id":"w","workspaceDirectory":"/test"}]);payload["subscriptionId"]=json!("dir-w");},
                            "fetch_agents_request"=>{payload["entries"]=json!(["a","b","slow"].into_iter().map(|id|json!({"agent":agent(id)})).collect::<Vec<_>>());payload["subscriptionId"]=json!("dir-a");},
                            "agent.timeline.set_subscription.request"=>{
                                let id=text(&wire["agentIds"][0],"");let id=wire["agentIds"][0].as_str().unwrap_or(id);
                                payload["subscriptionId"]=json!(format!("sub-{id}-{}",text(&wire,"requestId")));
                                let expected=format!("{id}-{}",version.load(Ordering::SeqCst));
                                if wire["cursors"][id]["epoch"]==expected {payload["timelines"]=json!({id:"current"});}
                                delay=Duration::from_millis(30);
                            },
                            "fetch_agent_timeline_request"=>{
                                let id=text(&wire,"agentId");let epoch=format!("{id}-{}",version.load(Ordering::SeqCst));
                                payload["agent"]=agent(id);payload["epoch"]=json!(epoch);payload["direction"]=wire["direction"].clone();
                                payload["reset"]=json!(wire["cursor"].is_object()&&wire["cursor"]["epoch"]!=epoch);
                                payload["entries"]=json!([{"item":{"type":"assistant_message","messageId":format!("{id}-message"),"text":epoch},"seqStart":1,"seqEnd":1}]);
                                payload["startCursor"]=json!({"epoch":epoch,"seq":1});payload["endCursor"]=json!({"epoch":epoch,"seq":1});payload["hasOlder"]=json!(false);payload["hasNewer"]=json!(false);
                                delay=Duration::from_millis(if id=="slow"{650}else{40});
                            },
                            "agent.timeline.list_prompts.request"=>{
                            outline_number+=1;payload["agentId"]=wire["agentId"].clone();payload["index"]=json!(outline_number);
                            delay=Duration::from_millis(if outline_number==2 {50}else{800});
                        },
                        "get_providers_snapshot_request"=>{
                                payload["entries"]=json!([{"provider":"codex","models":[{"id":wire["cwd"].as_str().unwrap_or("global")}]}]);
                                if wire["cwd"].is_string(){delay=Duration::from_millis(800);}
                            },
                            "subscription.release.request"=>delay=Duration::from_millis(800),
                            _=>{},
                        }
                        let tx=responses.clone();delayed.spawn(async move{tokio::time::sleep(delay).await;let _=tx.send(json!({"type":"response","payload":payload}));});
                    },
                    else=>break,
                }
            }
        });
        let worker = start(
            &tokio::runtime::Handle::current(),
            ConnectionConfig {
                endpoint,
                client_id: "switch-test".into(),
                password: String::new(),
                active_agent: String::new(),
            },
        );
        until(&worker, |s| s.ready).await;
        (worker, requests, epoch, server)
    }
    async fn until(worker: &Worker, condition: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let mut updates = worker.updates.clone();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let state = updates.borrow_and_update().clone();
                if condition(&state) {
                    return state;
                }
                updates.changed().await.unwrap();
            }
        })
        .await
        .unwrap()
    }
    async fn request(requests: &mut mpsc::UnboundedReceiver<Value>, kind: &str, id: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let wire = requests.recv().await.unwrap();
                if text(&wire, "type") == kind && (id.is_empty() || text(&wire, "agentId") == id) {
                    return wire;
                }
            }
        })
        .await
        .unwrap()
    }
    #[tokio::test]
    async fn first_content_and_cached_switch_do_not_wait_for_models_or_old_release() {
        let (worker, mut requests, _epoch, server) = fixture().await;
        let start = Instant::now();
        worker.views.send_replace(Some("a".into()));
        let state = until(&worker, |s| {
            s.active_agent == "a" && !s.timeline.entries.is_empty() && !s.view_loading
        })
        .await;
        let cold = start.elapsed();
        assert!(cold < Duration::from_millis(450));
        assert!(state.providers_loading);
        request(&mut requests, "get_providers_snapshot_request", "").await;
        until(&worker, |s| !s.providers_loading).await;
        let start = Instant::now();
        worker.views.send_replace(Some("b".into()));
        until(&worker, |s| {
            s.active_agent == "b" && !s.timeline.entries.is_empty() && !s.view_loading
        })
        .await;
        let other = start.elapsed();
        assert!(other < Duration::from_millis(450));
        while requests.try_recv().is_ok() {}
        let start = Instant::now();
        worker.views.send_replace(Some("a".into()));
        let cached = until(&worker, |s| {
            s.active_agent == "a" && !s.timeline.entries.is_empty()
        })
        .await;
        let warm = start.elapsed();
        assert!(warm < Duration::from_millis(100));
        assert_eq!(cached.timeline.entries[0].body(), "a-1");
        until(&worker, |s| s.active_agent == "a" && !s.view_loading).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        while let Ok(wire) = requests.try_recv() {
            assert!(
                text(&wire, "type") != "fetch_agent_timeline_request"
                    || text(&wire, "agentId") != "a",
                "Fresh cached history fetched again"
            );
        }
        println!(
            "cold_first_content_ms={} other_first_content_ms={} cached_first_content_ms={}",
            cold.as_millis(),
            other.as_millis(),
            warm.as_millis()
        );
        tokio::time::sleep(Duration::from_millis(850)).await;
        assert_eq!(
            worker.updates.borrow().providers[0]["models"][0]["id"],
            "/a",
            "Late model response from B replaced A's choices"
        );
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn latest_click_cancels_slow_history_and_epoch_reset_replaces_cache() {
        let (worker, mut requests, epoch, server) = fixture().await;
        worker.views.send_replace(Some("slow".into()));
        request(&mut requests, "fetch_agent_timeline_request", "slow").await;
        worker.views.send_replace(Some("b".into()));
        until(&worker, |s| s.active_agent == "b" && !s.view_loading).await;
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert_eq!(worker.updates.borrow().active_agent, "b");
        assert_eq!(worker.updates.borrow().timeline.entries[0].body(), "b-1");
        assert!(
            std::iter::from_fn(|| requests.try_recv().ok())
                .any(|r| text(&r, "type") == "subscription.release.request"
                    && text(&r, "subscriptionId").starts_with("sub-slow-"))
        );
        worker.views.send_replace(Some("a".into()));
        until(&worker, |s| s.active_agent == "a" && !s.view_loading).await;
        worker.views.send_replace(Some("b".into()));
        until(&worker, |s| s.active_agent == "b" && !s.view_loading).await;
        epoch.store(2, Ordering::SeqCst);
        worker.views.send_replace(Some("a".into()));
        let state = until(&worker, |s| {
            s.active_agent == "a" && !s.view_loading && s.timeline.epoch == "a-2"
        })
        .await;
        assert_eq!(state.timeline.entries.len(), 1);
        assert_eq!(state.timeline.entries[0].body(), "a-2");
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn outline_is_nonblocking_and_discards_superseded_or_other_view_results() {
        let (worker, mut requests, _epoch, server) = fixture().await;
        worker.views.send_replace(Some("a".into()));
        until(&worker, |s| s.active_agent == "a" && !s.view_loading).await;
        worker.commands.send(crate::Command::Outline).await.unwrap();
        request(&mut requests, "agent.timeline.list_prompts.request", "a").await;
        assert!(!worker.updates.borrow().busy);
        worker.commands.send(crate::Command::Outline).await.unwrap();
        request(&mut requests, "agent.timeline.list_prompts.request", "a").await;
        until(&worker, |s| s.outline["index"] == 2).await;
        tokio::time::sleep(Duration::from_millis(850)).await;
        assert_eq!(worker.updates.borrow().outline["index"], 2);
        worker.commands.send(crate::Command::Outline).await.unwrap();
        request(&mut requests, "agent.timeline.list_prompts.request", "a").await;
        let start = Instant::now();
        worker.views.send_replace(Some("b".into()));
        until(&worker, |s| s.active_agent == "b" && !s.view_loading).await;
        assert!(start.elapsed() < Duration::from_millis(450));
        tokio::time::sleep(Duration::from_millis(850)).await;
        assert_ne!(worker.updates.borrow().outline["agentId"], "a");
        drop(worker);
        server.abort();
    }
}
