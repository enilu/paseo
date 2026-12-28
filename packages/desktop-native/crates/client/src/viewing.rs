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
    models: VecDeque<(String, Option<String>, Arc<Vec<Value>>)>,
    outlines: VecDeque<(String, String, Value)>,
    commands: VecDeque<((String, String), Vec<Value>, Instant)>,
    files: VecDeque<((String, String), Vec<Value>, Instant)>,
    pending_models: HashSet<String>,
    pub(super) model_context: String,
    controls_key: String,
    controls_sequence: u64,
    commands_sequence: u64,
    files_sequence: u64,
    outline_sequence: u64,
    pub subscription_sequence: u64,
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
    pub(super) fn peek_history(&self, id: &str) -> Option<Arc<Timeline>> {
        self.histories
            .iter()
            .find(|(key, _, _)| key == id)
            .map(|(_, timeline, _)| timeline.clone())
    }
    pub fn remove(&mut self, id: &str) {
        self.histories.retain(|(key, _, _)| key != id);
    }
    pub fn invalidate_models(&mut self) {
        self.models.clear();
    }
    pub fn store_models(&mut self, cwd: String, hash: Option<String>, entries: Arc<Vec<Value>>) {
        self.models.retain(|(key, _, _)| key != &cwd);
        self.models.push_back((cwd, hash, entries));
        while self.models.len() > 8
            || self
                .models
                .iter()
                .map(|(_, _, entries)| entries.iter().map(value_size).sum::<usize>())
                .sum::<usize>()
                > 8 * 1024 * 1024
        {
            self.models.pop_front();
        }
    }
    fn remember_outline(&mut self, agent_id: String, epoch: String, payload: Value) {
        if agent_id.is_empty() || epoch.is_empty() {
            return;
        }
        self.outlines
            .retain(|(id, ep, _)| id != &agent_id || ep != &epoch);
        self.outlines.push_back((agent_id, epoch, payload));
        while self.outlines.len() > 12 {
            self.outlines.pop_front();
        }
    }
    fn cached_outline(&mut self, agent_id: &str, epoch: &str) -> Option<Value> {
        let pos = self
            .outlines
            .iter()
            .position(|(id, ep, _)| id == agent_id && ep == epoch)?;
        let entry = self.outlines.remove(pos)?;
        let payload = entry.2.clone();
        self.outlines.push_back(entry);
        Some(payload)
    }
    fn remember_commands(&mut self, agent_id: String, provider: String, entries: Vec<Value>) {
        if agent_id.is_empty() {
            return;
        }
        self.commands
            .retain(|((id, prov), _, _)| id != &agent_id || prov != &provider);
        self.commands
            .push_back(((agent_id, provider), entries, Instant::now()));
        while self.commands.len() > 12 {
            self.commands.pop_front();
        }
    }
    fn cached_commands(&mut self, agent_id: &str, provider: &str) -> Option<Vec<Value>> {
        let pos = self.commands.iter().position(|((id, prov), _, at)| {
            id == agent_id && prov == provider && at.elapsed() < Duration::from_secs(60)
        })?;
        let entry = self.commands.remove(pos)?;
        let values = entry.1.clone();
        self.commands.push_back(entry);
        Some(values)
    }
    fn remember_files(&mut self, cwd: String, path: String, entries: Vec<Value>) {
        if cwd.is_empty() {
            return;
        }
        self.files.retain(|((c, p), _, _)| c != &cwd || p != &path);
        self.files.push_back(((cwd, path), entries, Instant::now()));
        while self.files.len() > 24 {
            self.files.pop_front();
        }
    }
    fn cached_files(&mut self, cwd: &str, path: &str) -> Option<Vec<Value>> {
        let pos = self.files.iter().position(|((c, p), _, at)| {
            c == cwd && p == path && at.elapsed() < Duration::from_secs(30)
        })?;
        let entry = self.files.remove(pos)?;
        let values = entry.1.clone();
        self.files.push_back(entry);
        Some(values)
    }
    pub fn reset_connection(&mut self) {
        self.pending_models.clear();
        self.generation += 1;
    }
}
pub(super) enum ViewEvent {
    SearchPage {
        generation: u64,
        reset_count: u64,
        cursor: paseo_native_protocol::Cursor,
        request_id: String,
        cancel: tokio::sync::oneshot::Receiver<()>,
        page: Option<Value>,
    },
    QueueImages {
        message_id: String,
        result: Result<Vec<crate::uploads::UploadedAttachment>>,
    },
    Outline {
        generation: u64,
        sequence: u64,
        result: Result<Value>,
    },
    Hydrated {
        generation: u64,
        timeline: Arc<Timeline>,
    },
    Page {
        generation: u64,
        page: Value,
        timeline: Arc<Timeline>,
    },
    Complete {
        generation: u64,
        subscription_sequence: Option<u64>,
        subscription: Option<String>,
        subscribed: Option<Vec<String>>,
        error: Option<String>,
        error_is_timeout: bool,
    },
    Subscribed {
        sequence: u64,
        subscription: Option<String>,
        subscribed: Vec<String>,
        timelines: Value,
        error: Option<String>,
    },
    BackgroundPage {
        agent_id: String,
        reset: bool,
        page: Value,
        done: bool,
        failed: bool,
    },
    ModelsHydrated {
        cwd: String,
        hash: Option<String>,
        entries: Vec<Value>,
    },
    Models {
        cwd: String,
        explicit: bool,
        result: Result<(Option<String>, Vec<Value>)>,
    },
    ProviderControls {
        request_key: String,
        sequence: u64,
        result: Result<Value>,
    },
    Commands {
        agent_id: String,
        provider: String,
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
    fn agent_provider(&self, agent_id: &str) -> String {
        self.state
            .agents
            .iter()
            .find(|a| text(a, "id") == agent_id)
            .map(|a| text(a, "provider").to_string())
            .unwrap_or_default()
    }
    pub(super) fn load_commands(
        &mut self,
        agent_id: String,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) -> bool {
        if agent_id.is_empty() {
            return false;
        }
        let provider = self.agent_provider(&agent_id);
        if let Some(cached) = self.views.cached_commands(&agent_id, &provider) {
            self.state.commands_agent = agent_id;
            self.state.commands = cached;
            return true;
        }
        self.views.commands_sequence += 1;
        let sequence = self.views.commands_sequence;
        let rpc = self.rpc.clone();
        let events = events.clone();
        let req_agent = agent_id.clone();
        tasks.spawn(async move {
            let result = rpc
                .request_read(
                    json!({
                        "type": "list_commands_request",
                        "agentId": req_agent,
                    }),
                    Duration::from_secs(60),
                )
                .await;
            let _ = events
                .send(ViewEvent::Commands {
                    agent_id,
                    provider,
                    sequence,
                    result,
                })
                .await;
        });
        false
    }
    pub(super) fn load_files(
        &mut self,
        cwd: String,
        path: String,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) -> bool {
        if cwd.trim().is_empty() {
            return false;
        }
        if let Some(cached) = self.views.cached_files(&cwd, &path) {
            self.state.explorer_cwd = cwd;
            self.state.explorer_path = path;
            self.state.explorer_entries = cached;
            return true;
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
            let result = rpc.request_read(request, Duration::from_secs(60)).await;
            let _ = events
                .send(ViewEvent::Files {
                    cwd,
                    path,
                    sequence,
                    result,
                })
                .await;
        });
        false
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
                .request_read(
                    json!({
                        "type": "provider.controls.list.request",
                        "draftConfig": draft_config,
                    }),
                    Duration::from_secs(60),
                )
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
        if let Some(i) = self.views.models.iter().position(|(key, _, _)| key == &cwd) {
            let entry = self.views.models.remove(i).unwrap();
            self.state.providers = entry.2.clone();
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
        let memory_hash = self
            .views
            .models
            .iter()
            .find(|(key, _, _)| key == &cwd)
            .and_then(|(_, hash, _)| hash.clone());
        self.state.providers_loading = true;
        self.state.providers_error.clear();
        if !self.views.pending_models.insert(cwd.clone()) {
            return;
        }
        let rpc = self.rpc.clone();
        let events = events.clone();
        let cache_dir = self.cache_dir.clone();
        let endpoint = self.endpoint.clone();
        tasks.spawn(async move {
            let disk_cached = if let Some(dir) = cache_dir.clone() {
                let ep = endpoint.clone();
                let key = cwd.clone();
                tokio::task::spawn_blocking(move || provider_cache::load(&dir, &ep, &key))
                    .await
                    .ok()
                    .flatten()
            } else {
                None
            };
            if let Some(cached) = disk_cached.as_ref()
                && !force
            {
                let _ = events
                    .send(ViewEvent::ModelsHydrated {
                        cwd: cwd.clone(),
                        hash: cached.hash.clone(),
                        entries: cached.entries.clone(),
                    })
                    .await;
            }
            let if_none_match = if force {
                None
            } else {
                memory_hash.or_else(|| disk_cached.as_ref().and_then(|c| c.hash.clone()))
            };
            let mut request = json!({"type":"get_providers_snapshot_request"});
            if !cwd.is_empty() {
                request["cwd"] = json!(cwd);
            }
            if let Some(hash) = if_none_match.as_deref() {
                request["ifNoneMatch"] = json!(hash);
            }
            let response = rpc
                .request_read_with_retry(request, Duration::from_secs(90))
                .await;
            let result = match response {
                Ok(response) => {
                    let payload = &response["payload"];
                    let not_modified = payload["notModified"] == true;
                    let entries = paseo_native_protocol::expand_provider_snapshot(payload);
                    if not_modified && entries.is_empty() {
                        if let Some(cached) = disk_cached {
                            Ok((cached.hash, cached.entries))
                        } else {
                            Ok((if_none_match, Vec::new()))
                        }
                    } else {
                        let hash = payload["snapshotHash"].as_str().map(str::to_string);
                        if !entries.is_empty()
                            && let Some(dir) = cache_dir
                        {
                            let ep = endpoint;
                            let key = cwd.clone();
                            let save_hash = hash.clone();
                            let save_entries = entries.clone();
                            tokio::task::spawn_blocking(move || {
                                provider_cache::save(&dir, &ep, &key, save_hash, &save_entries);
                            });
                        }
                        Ok((hash, entries))
                    }
                }
                Err(error) => Err(error),
            };
            let _ = events
                .send(ViewEvent::Models {
                    cwd,
                    explicit: force,
                    result,
                })
                .await;
        });
    }
    pub(super) fn desired_subscribed_agents(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .open_tabs
            .iter()
            .filter(|id| {
                !id.is_empty()
                    && (self.state.agents.is_empty()
                        || self
                            .state
                            .agents
                            .iter()
                            .any(|a| text(a, "id") == id.as_str()))
            })
            .cloned()
            .collect();
        if !self.state.active_agent.is_empty() && !ids.contains(&self.state.active_agent) {
            ids.push(self.state.active_agent.clone());
        }
        ids.sort();
        ids.dedup();
        ids
    }
    fn cursor_for_timeline(timeline: &Timeline) -> Option<paseo_native_protocol::Cursor> {
        timeline.end.clone().or_else(|| {
            (!timeline.epoch.is_empty()).then(|| paseo_native_protocol::Cursor {
                epoch: timeline.epoch.clone(),
                seq: 0,
            })
        })
    }
    fn cached_cursors(&self, desired: &[String]) -> serde_json::Map<String, Value> {
        let mut cursors = serde_json::Map::new();
        for agent_id in desired {
            let timeline = if agent_id == &self.state.active_agent {
                Some(&self.state.timeline)
            } else {
                None
            };
            let cursor = timeline
                .and_then(|t| Self::cursor_for_timeline(t))
                .or_else(|| {
                    self.views
                        .peek_history(agent_id)
                        .and_then(|t| Self::cursor_for_timeline(&t))
                });
            if let Some(cursor) = cursor {
                cursors.insert(agent_id.clone(), json!(cursor));
            }
        }
        cursors
    }
    pub(super) fn persist_timeline(
        &mut self,
        agent_id: &str,
        timeline: &Arc<Timeline>,
        force: bool,
    ) {
        if agent_id.is_empty() || timeline.epoch.is_empty() || timeline.entries.is_empty() {
            return;
        }
        let Some(dir) = self.cache_dir.clone() else {
            return;
        };
        if !force
            && self
                .last_disk_save
                .get(agent_id)
                .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.last_disk_save
            .insert(agent_id.to_string(), Instant::now());
        let endpoint = self.endpoint.clone();
        let id = agent_id.to_string();
        let timeline = timeline.clone();
        tokio::task::spawn_blocking(move || {
            crate::controller::timeline_cache::save(&dir, &endpoint, &id, &timeline);
        });
    }
    pub(super) fn set_open_tabs(
        &mut self,
        tabs: Vec<String>,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) {
        self.open_tabs = tabs;
        let desired = self.desired_subscribed_agents();
        let desired_set: HashSet<String> = desired.iter().cloned().collect();
        self.dirty_agents.retain(|id| desired_set.contains(id));
        self.reset_agents.retain(|id| desired_set.contains(id));
        if !self.state.ready || self.state.view_loading || desired_set == self.subscribed_agents {
            return;
        }
        self.views.subscription_sequence += 1;
        let sequence = self.views.subscription_sequence;
        let rpc = self.rpc.clone();
        let events = events.clone();
        let freshness = self.info["features"]["timelineFreshnessCheck"] == true;
        let cursors = if freshness {
            self.cached_cursors(&desired)
        } else {
            serde_json::Map::new()
        };
        tasks.spawn(async move {
            if desired.is_empty() {
                let _ = events
                    .send(ViewEvent::Subscribed {
                        sequence,
                        subscription: None,
                        subscribed: Vec::new(),
                        timelines: Value::Null,
                        error: None,
                    })
                    .await;
                return;
            }
            let mut subscribe = json!({
                "type": "agent.timeline.set_subscription.request",
                "agentIds": desired,
            });
            if freshness && !cursors.is_empty() {
                subscribe["cursors"] = Value::Object(cursors);
            }
            match rpc
                .request_read_with_retry(subscribe, Duration::from_secs(60))
                .await
            {
                Ok(response) => {
                    let subscription = response["payload"]["subscriptionId"]
                        .as_str()
                        .map(str::to_string);
                    let timelines = response["payload"]["timelines"].clone();
                    let _ = events
                        .send(ViewEvent::Subscribed {
                            sequence,
                            subscription,
                            subscribed: desired,
                            timelines,
                            error: None,
                        })
                        .await;
                }
                Err(error) => {
                    let _ = events
                        .send(ViewEvent::Subscribed {
                            sequence,
                            subscription: None,
                            subscribed: desired,
                            timelines: Value::Null,
                            error: Some(error.to_string()),
                        })
                        .await;
                }
            }
        });
    }
    pub(super) fn spawn_background_sync(
        &mut self,
        events: &mpsc::Sender<ViewEvent>,
        tasks: &mut JoinSet<()>,
    ) {
        let Some(agent_id) = self
            .dirty_agents
            .iter()
            .find(|id| *id != &self.state.active_agent && self.subscribed_agents.contains(*id))
            .cloned()
        else {
            return;
        };
        self.dirty_agents.remove(&agent_id);
        let reset = self.reset_agents.remove(&agent_id);
        self.syncing_background = Some(agent_id.clone());
        let existing = self.views.peek_history(&agent_id);
        let mut direction = if reset {
            "tail"
        } else if existing.as_ref().is_some_and(|t| t.end.is_some()) {
            "after"
        } else {
            "tail"
        };
        let mut cursor = existing.and_then(|t| t.end.clone());
        let whole_turns = self.info["features"]["wholeTurnTimeline"] == true;
        let rpc = self.rpc.clone();
        let events = events.clone();
        tasks.spawn(async move {
            let mut is_reset = reset;
            let mut allow_tail_fallback = direction == "after";
            loop {
                let mut request = json!({
                    "type": "fetch_agent_timeline_request",
                    "agentId": agent_id,
                    "direction": direction,
                    "limit": 40,
                    "projection": "projected",
                });
                if direction == "after"
                    && let Some(c) = &cursor
                {
                    request["cursor"] = json!(c);
                }
                if whole_turns {
                    request["wholeTurns"] = json!(true);
                }
                let Ok(response) = rpc.request_read(request, Duration::from_secs(60)).await else {
                    let _ = events
                        .send(ViewEvent::BackgroundPage {
                            agent_id,
                            reset: false,
                            page: Value::Null,
                            done: true,
                            failed: true,
                        })
                        .await;
                    return;
                };
                let page = response["payload"].clone();
                let next_end: Option<paseo_native_protocol::Cursor> =
                    serde_json::from_value(page["endCursor"].clone()).unwrap_or(None);
                let has_newer = page["hasNewer"] == true;
                // Match original app: if resume `after` overflows (>1 page behind),
                // jump straight to the latest `tail` once instead of paginating old history.
                if allow_tail_fallback && direction == "after" && has_newer {
                    allow_tail_fallback = false;
                    is_reset = true;
                    direction = "tail";
                    cursor = None;
                    continue;
                }
                let progressed = next_end.is_some() && next_end != cursor;
                cursor = next_end;
                let done = !has_newer || !progressed;
                let _ = events
                    .send(ViewEvent::BackgroundPage {
                        agent_id: agent_id.clone(),
                        reset: is_reset,
                        page,
                        done,
                        failed: false,
                    })
                    .await;
                if done {
                    return;
                }
                is_reset = false;
                direction = "after";
            }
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
            && (self.state.view_loading
                || self.timeline_subscription.is_some() && self.state.view_error.is_empty())
        {
            return;
        }
        let previous_id = self.state.active_agent.clone();
        let previous_timeline = self.state.timeline.clone();
        self.views.remember(&previous_id, &previous_timeline);
        self.persist_timeline(&previous_id, &previous_timeline, true);
        self.views.generation += 1;
        let generation = self.views.generation;
        cancel.send_replace(generation);
        self.state.active_agent = id.clone();
        self.state.timeline = self.views.history(&id);
        self.state.share = None;
        self.state.permissions.clear();
        self.state.outline = self
            .views
            .cached_outline(&id, &self.state.timeline.epoch)
            .unwrap_or(Value::Null);
        self.state.error.clear();
        self.state.view_error.clear();
        self.dirty = false;
        self.reset_next = false;
        let previous_model_context = self.views.model_context.clone();
        self.views.model_context = self.model_cwd();
        let model_context_changed = previous_model_context != self.views.model_context;
        let had_models = !self.state.providers.is_empty();
        // Keep the loaded catalog when this session shares the previous working
        // directory. A cache miss still refreshes in parallel without flashing the picker.
        self.state.providers_loading = model_context_changed || !had_models;
        self.state.providers_error.clear();
        self.cached_view_models();
        let already_subscribed =
            self.timeline_subscription.is_some() && self.subscribed_agents.contains(&id);
        let is_dirty = self.dirty_agents.remove(&id);
        let needs_reset = self.reset_agents.remove(&id);
        let bg_syncing = self.syncing_background.as_deref() == Some(id.as_str());
        // Fast path: already subscribed, clean, not mid-background-sync, and cached in memory -> 0 RTT instant switch!
        if already_subscribed
            && !is_dirty
            && !needs_reset
            && !bg_syncing
            && !self.state.timeline.epoch.is_empty()
        {
            self.state.view_loading = false;
            if let Some(agent) = self.state.agents.iter().find(|a| text(a, "id") == id) {
                self.state.permissions = array(agent, "pendingPermissions");
            }
            return;
        }
        self.state.view_loading = true;
        let desired = self.desired_subscribed_agents();
        let freshness = self.info["features"]["timelineFreshnessCheck"] == true;
        let mut cursors = if freshness && !already_subscribed {
            self.cached_cursors(&desired)
        } else {
            serde_json::Map::new()
        };
        let sub_seq = if already_subscribed {
            None
        } else {
            self.views.subscription_sequence += 1;
            Some(self.views.subscription_sequence)
        };
        let rpc = self.rpc.clone();
        let info = self.info.clone();
        let events = events.clone();
        let mut timeline = self.state.timeline.clone();
        let cache_dir = self.cache_dir.clone();
        let endpoint = self.endpoint.clone();
        let mut cancellation = cancel.subscribe();
        tasks.spawn(async move {
            // Hydrate from local disk cache on cold open before hitting the daemon.
            if timeline.epoch.is_empty()
                && !needs_reset
                && let Some(dir) = cache_dir
            {
                let id_copy = id.clone();
                let loaded = tokio::task::spawn_blocking(move || {
                    crate::controller::timeline_cache::load(&dir, &endpoint, &id_copy)
                })
                .await
                .ok()
                .flatten();
                if let Some(cached) = loaded {
                    if *cancellation.borrow() != generation {
                        return;
                    }
                    timeline = cached.clone();
                    if let Some(c) = Self::cursor_for_timeline(&cached) {
                        cursors.insert(id.clone(), json!(c));
                    }
                    let _ = events
                        .send(ViewEvent::Hydrated {
                            generation,
                            timeline: cached,
                        })
                        .await;
                }
            }
            let (subscription, subscribed, skip_fetch, subscribe_error) = if let Some(_seq) = sub_seq
            {
                let mut subscribe = json!({
                    "type": "agent.timeline.set_subscription.request",
                    "agentIds": desired,
                });
                if freshness && !cursors.is_empty() {
                    subscribe["cursors"] = Value::Object(cursors);
                }
                // Finish the subscription handshake even if superseded so every allocated handle is released.
                let response = match rpc
                    .request_read(subscribe.clone(), Duration::from_secs(60))
                    .await
                {
                    Err(e)
                        if e.downcast_ref::<crate::transport::RequestTimeout>().is_some()
                            && *cancellation.borrow() == generation =>
                    {
                        tokio::select! {
                            biased;
                            _ = cancellation.changed() => return,
                            _ = tokio::time::sleep(Duration::from_millis(1500)) => {}
                        }
                        if *cancellation.borrow() != generation {
                            return;
                        }
                        rpc.request_read(subscribe, Duration::from_secs(60)).await
                    }
                    other => other,
                };
                let subscription = response
                    .as_ref()
                    .ok()
                    .and_then(|r| r["payload"]["subscriptionId"].as_str().map(str::to_string));
                if *cancellation.borrow() != generation {
                    if let Some(sub_id) = subscription {
                        let _ = rpc
                            .request(json!({"type":"subscription.release.request","subscriptionId":sub_id}))
                            .await;
                    }
                    return;
                }
                match response {
                    Ok(response) => {
                        let has_cursor = Self::cursor_for_timeline(&timeline).is_some();
                        let current = freshness
                            && !needs_reset
                            && has_cursor
                            && response["payload"]["timelines"][&id] == "current";
                        (subscription, Some(desired), current, None)
                    }
                    Err(e) => (subscription, None, false, Some(e)),
                }
            } else {
                (None, None, false, None)
            };
            let outcome: Result<()> = async {
                if let Some(err) = subscribe_error {
                    return Err(err);
                }
                if skip_fetch {
                    return Ok(());
                }
                let mut direction = if needs_reset || timeline.epoch.is_empty() {
                    "tail"
                } else {
                    "after"
                };
                let mut first_reset = needs_reset;
                let mut allow_tail_fallback = direction == "after";
                loop {
                    let mut request = json!({
                        "type": "fetch_agent_timeline_request",
                        "agentId": id,
                        "direction": direction,
                        "limit": 40,
                        "projection": "projected",
                    });
                    if direction == "after" {
                        request["cursor"] = json!(timeline.end.clone().unwrap_or(
                            paseo_native_protocol::Cursor {
                                epoch: timeline.epoch.clone(),
                                seq: 0,
                            }
                        ));
                    }
                    if info["features"]["wholeTurnTimeline"] == true {
                        request["wholeTurns"] = json!(true);
                    }
                    let response = tokio::select! {
                        biased;
                        _ = cancellation.changed() => return Ok(()),
                        page = rpc.request_read(request.clone(), Duration::from_secs(60)) => match page {
                            Err(e) if e.downcast_ref::<crate::transport::RequestTimeout>().is_some() => {
                                tokio::select! {
                                    biased;
                                    _ = cancellation.changed() => return Ok(()),
                                    _ = tokio::time::sleep(Duration::from_millis(1500)) => {}
                                }
                                tokio::select! {
                                    biased;
                                    _ = cancellation.changed() => return Ok(()),
                                    retry = rpc.request_read(request, Duration::from_secs(60)) => retry?,
                                }
                            }
                            other => other?,
                        },
                    };
                    if *cancellation.borrow() != generation {
                        return Ok(());
                    }
                    let mut page = response["payload"].clone();
                    // Match original app (`fallbackToLatestTailOnOverflow`): when a cached
                    // cursor is more than one page behind, jump straight to `tail` once
                    // instead of painting ancient intermediate pages or looping.
                    if allow_tail_fallback && direction == "after" && page["hasNewer"] == true {
                        allow_tail_fallback = false;
                        first_reset = true;
                        direction = "tail";
                        continue;
                    }
                    if first_reset {
                        page["reset"] = json!(true);
                        first_reset = false;
                    }
                    let previous = timeline.end.clone();
                    Arc::make_mut(&mut timeline).apply_page(&page)?;
                    events
                        .send(ViewEvent::Page {
                            generation,
                            page,
                            timeline: timeline.clone(),
                        })
                        .await
                        .map_err(|_| anyhow::anyhow!("View closed"))?;
                    if response["payload"]["hasNewer"] != true {
                        break;
                    }
                    if timeline.end == previous {
                        bail!("Timeline catch-up made no progress");
                    }
                    direction = "after";
                }
                Ok(())
            }
            .await;
            if *cancellation.borrow() != generation {
                if let Some(sub_id) = subscription {
                    let _ = rpc
                        .request(json!({"type":"subscription.release.request","subscriptionId":sub_id}))
                        .await;
                }
                return;
            }
            let (error, error_is_timeout) = match outcome {
                Ok(()) => (None, false),
                Err(e) => (
                    Some(e.to_string()),
                    e.downcast_ref::<crate::transport::RequestTimeout>()
                        .is_some(),
                ),
            };
            let _ = events
                .send(ViewEvent::Complete {
                    generation,
                    subscription_sequence: sub_seq,
                    subscription,
                    subscribed,
                    error,
                    error_is_timeout,
                })
                .await;
        });
    }
    pub(super) fn view_event(&mut self, event: ViewEvent, tasks: &mut JoinSet<()>) {
        match event {
            ViewEvent::SearchPage {
                generation,
                reset_count,
                cursor,
                request_id,
                mut cancel,
                page,
            } => {
                if generation == self.views.generation
                    && matches!(
                        cancel.try_recv(),
                        Err(tokio::sync::oneshot::error::TryRecvError::Empty)
                    )
                {
                    if self.state.timeline.reset_count == reset_count
                        && self.state.timeline.start.as_ref() == Some(&cursor)
                        && let Some(page) = page
                        && page["reset"] != true
                        && text(&page, "epoch") == cursor.epoch
                    {
                        let mut timeline = self.state.timeline.clone();
                        if Arc::make_mut(&mut timeline).apply_page(&page).is_ok() {
                            self.state.timeline = timeline;
                        }
                    }
                    self.state.search_page_completed = Some(request_id);
                }
            }
            ViewEvent::QueueImages { message_id, result } => {
                if let Err(error) = &result {
                    self.state.error = error.to_string();
                }
                self.state.queued_images = Some((message_id, result.ok()));
            }
            ViewEvent::Outline {
                generation,
                sequence,
                result,
            } => {
                if generation == self.views.generation
                    && sequence == self.views.outline_sequence
                    && let Ok(response) = result
                {
                    let payload = response["payload"].clone();
                    let agent_id = text(&payload, "agentId").to_string();
                    let epoch = text(&payload, "epoch").to_string();
                    self.views
                        .remember_outline(agent_id, epoch, payload.clone());
                    self.state.outline = payload;
                }
            }
            ViewEvent::Hydrated {
                generation,
                timeline,
            } if generation == self.views.generation && self.state.timeline.epoch.is_empty() => {
                self.state.timeline = timeline;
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
                subscription_sequence,
                subscription,
                subscribed,
                error,
                error_is_timeout,
            } => {
                if generation != self.views.generation {
                    if let Some(id) = subscription {
                        release(self.rpc.clone(), id, tasks);
                    }
                    return;
                }
                if let Some(seq) = subscription_sequence {
                    if seq == self.views.subscription_sequence {
                        if let Some(old) = self.timeline_subscription.take() {
                            release(self.rpc.clone(), old, tasks);
                        }
                        self.timeline_subscription = subscription;
                        if let Some(ids) = subscribed {
                            self.subscribed_agents = ids.into_iter().collect();
                        }
                    } else if let Some(id) = subscription {
                        release(self.rpc.clone(), id, tasks);
                    }
                }
                self.state.view_loading = false;
                self.state.view_error = error.clone().unwrap_or_default();
                if let Some(error) = error {
                    // Keep existing timeline readable on a background read timeout
                    // instead of shouting into the global mutation banner.
                    if !error_is_timeout || self.state.timeline.entries.is_empty() {
                        self.state.error = error;
                    }
                }
                if let Some(agent) = self
                    .state
                    .agents
                    .iter()
                    .find(|a| text(a, "id") == self.state.active_agent)
                {
                    self.state.permissions = array(agent, "pendingPermissions");
                }
                let active_id = self.state.active_agent.clone();
                let active_timeline = self.state.timeline.clone();
                self.views.remember(&active_id, &active_timeline);
                self.persist_timeline(&active_id, &active_timeline, true);
            }
            ViewEvent::Subscribed {
                sequence,
                subscription,
                subscribed,
                timelines,
                error,
            } => {
                if sequence != self.views.subscription_sequence {
                    if let Some(id) = subscription {
                        release(self.rpc.clone(), id, tasks);
                    }
                    return;
                }
                if error.is_none() {
                    if let Some(old) = self.timeline_subscription.take() {
                        release(self.rpc.clone(), old, tasks);
                    }
                    self.timeline_subscription = subscription;
                    self.subscribed_agents = subscribed.into_iter().collect();
                    if let Some(map) = timelines.as_object() {
                        for (agent_id, status) in map {
                            if status == "behind" && agent_id != &self.state.active_agent {
                                self.dirty_agents.insert(agent_id.clone());
                            }
                        }
                    }
                } else if let Some(id) = subscription {
                    release(self.rpc.clone(), id, tasks);
                }
            }
            ViewEvent::BackgroundPage {
                agent_id,
                reset,
                mut page,
                done,
                failed,
            } => {
                if !failed && !page.is_null() {
                    if reset {
                        page["reset"] = json!(true);
                    }
                    let mut timeline = self
                        .views
                        .peek_history(&agent_id)
                        .unwrap_or_else(|| Arc::new(Timeline::default()));
                    if Arc::make_mut(&mut timeline).apply_page(&page).is_ok() {
                        self.views.remember(&agent_id, &timeline);
                        if agent_id == self.state.active_agent {
                            self.state.timeline = timeline.clone();
                        }
                        if done {
                            self.persist_timeline(&agent_id, &timeline, true);
                        }
                    }
                    if page["agent"].is_object() {
                        self.upsert_agent(page["agent"].clone());
                    }
                }
                if done && self.syncing_background.as_deref() == Some(agent_id.as_str()) {
                    self.syncing_background = None;
                }
            }
            ViewEvent::ModelsHydrated { cwd, hash, entries } => {
                if !entries.is_empty() {
                    let entries = Arc::new(entries);
                    self.views.store_models(cwd.clone(), hash, entries.clone());
                    if cwd == self.views.model_context && self.state.providers.is_empty() {
                        self.state.providers = entries;
                    }
                }
            }
            ViewEvent::Models {
                cwd,
                explicit,
                result,
            } => {
                self.views.pending_models.remove(&cwd);
                match result {
                    Ok((hash, entries)) => {
                        if !entries.is_empty() {
                            let entries = Arc::new(entries);
                            self.views.store_models(cwd.clone(), hash, entries.clone());
                            if cwd == self.views.model_context {
                                self.state.providers = entries;
                            }
                        }
                        if cwd == self.views.model_context {
                            self.state.providers_loading = false;
                            self.state.providers_error.clear();
                        }
                    }
                    Err(error) => {
                        if cwd == self.views.model_context {
                            self.state.providers_loading = false;
                            // Keep already-loaded models quietly on non-explicit refresh failures.
                            if explicit || self.state.providers.is_empty() {
                                self.state.providers_error = format!("模型选项加载失败：{error}");
                            }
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
                provider,
                sequence,
                result,
            } => {
                if sequence != self.views.commands_sequence {
                    return;
                }
                let commands = match result {
                    Ok(response) if text(&response["payload"], "error").is_empty() => {
                        let items = array(&response["payload"], "commands");
                        self.views
                            .remember_commands(agent_id.clone(), provider, items.clone());
                        items
                    }
                    _ => Vec::new(),
                };
                self.state.commands_agent = agent_id;
                self.state.commands = commands;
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
                let entries = match result {
                    Ok(response) if text(&response["payload"], "error").is_empty() => {
                        let items = array(&response["payload"]["directory"], "entries");
                        self.views
                            .remember_files(cwd.clone(), path.clone(), items.clone());
                        items
                    }
                    _ => Vec::new(),
                };
                self.state.explorer_cwd = cwd;
                self.state.explorer_path = path;
                self.state.explorer_entries = entries;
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
                open_tabs: Vec::new(),
                cache_dir: None,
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
    #[tokio::test]
    async fn open_tabs_enable_instant_switch_parallel_models_and_non_busy_loading() {
        let (worker, mut requests, _epoch, server) = fixture().await;
        worker.views.send_replace(Some("slow".into()));
        // Models must be requested in parallel with the slow timeline fetch, and busy must stay false.
        let mut saw_models = false;
        let mut saw_timeline = false;
        tokio::time::timeout(Duration::from_secs(2), async {
            while !saw_models || !saw_timeline {
                let wire = requests.recv().await.unwrap();
                match text(&wire, "type") {
                    "get_providers_snapshot_request" if wire["cwd"].is_string() => {
                        saw_models = true;
                    }
                    "fetch_agent_timeline_request" if text(&wire, "agentId") == "slow" => {
                        saw_timeline = true;
                        let snap = worker.updates.borrow();
                        assert!(snap.view_loading);
                        assert!(!snap.busy);
                    }
                    _ => {}
                }
            }
        })
        .await
        .unwrap();
        // Subscribe both open tabs ("a" and "b").
        worker
            .commands
            .send(crate::Command::OpenTabs(vec!["a".into(), "b".into()]))
            .await
            .unwrap();
        worker.views.send_replace(Some("a".into()));
        until(&worker, |s| s.active_agent == "a" && !s.view_loading).await;
        worker.views.send_replace(Some("b".into()));
        until(&worker, |s| s.active_agent == "b" && !s.view_loading).await;
        while requests.try_recv().is_ok() {}
        // Switching back to a clean, subscribed, cached tab must require zero RPCs.
        worker.views.send_replace(Some("a".into()));
        let state = until(&worker, |s| {
            s.active_agent == "a" && !s.view_loading && !s.busy
        })
        .await;
        assert_eq!(state.timeline.entries[0].body(), "a-1");
        tokio::time::sleep(Duration::from_millis(80)).await;
        while let Ok(wire) = requests.try_recv() {
            let kind = text(&wire, "type");
            assert_ne!(kind, "agent.timeline.set_subscription.request");
            assert_ne!(kind, "fetch_agent_timeline_request");
        }
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn stale_after_overflow_falls_back_to_tail_once_without_looping() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/ws", listener.local_addr().unwrap());
        let (record, mut requests) = mpsc::unbounded_channel();
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            ws.next().await.unwrap().unwrap();
            ws.send(Message::Text(
                json!({
                    "type": "status",
                    "payload": {
                        "status": "server_info",
                        "protocolVersion": 1,
                        "features": {
                            "ownedSubscriptions": true,
                            "explicitEventSubscriptions": true,
                            "providersSnapshotCwd": true,
                            "timelineFreshnessCheck": true
                        }
                    }
                })
                .to_string()
                .into(),
            ))
            .await
            .unwrap();
            let (mut sink, mut stream) = ws.split();
            let mut phase = 0u32;
            while let Some(frame) = stream.next().await {
                let Ok(Message::Text(raw)) = frame else {
                    continue;
                };
                let wire = unwrap_session(serde_json::from_str(&raw).unwrap());
                record.send(wire.clone()).unwrap();
                let kind = text(&wire, "type");
                let mut payload = json!({"requestId": wire["requestId"], "accepted": true});
                match kind {
                    "project.list.request" => payload["projects"] = json!([]),
                    "fetch_workspaces_request" => {
                        payload["entries"] = json!([{"id":"w","workspaceDirectory":"/test"}]);
                        payload["subscriptionId"] = json!("dir-w");
                    }
                    "fetch_agents_request" => {
                        payload["entries"] = json!([{"agent": agent("a")}, {"agent": agent("b")}]);
                        payload["subscriptionId"] = json!("dir-a");
                    }
                    "agent.timeline.set_subscription.request" => {
                        let id = wire["agentIds"][0].as_str().unwrap_or("");
                        payload["subscriptionId"] = json!(format!("sub-{id}-{phase}"));
                        // Force "a" to be behind on the second visit so `begin_view` issues `after`.
                        if id == "a" && phase >= 1 {
                            payload["timelines"] = json!({"a": "behind"});
                        }
                    }
                    "fetch_agent_timeline_request" => {
                        let id = text(&wire, "agentId");
                        let dir = text(&wire, "direction");
                        payload["agent"] = agent(id);
                        payload["epoch"] = json!(format!("{id}-ep"));
                        payload["direction"] = json!(dir);
                        payload["reset"] = json!(false);
                        payload["hasOlder"] = json!(false);
                        if id == "a" {
                            phase += 1;
                            match (phase, dir) {
                                // Initial visit: seq 1
                                (1, "tail") => {
                                    payload["entries"] = json!([{"item":{"type":"assistant_message","messageId":"m1","text":"old-1"},"seqStart":1,"seqEnd":1}]);
                                    payload["startCursor"] = json!({"epoch":"a-ep","seq":1});
                                    payload["endCursor"] = json!({"epoch":"a-ep","seq":1});
                                    payload["hasNewer"] = json!(false);
                                }
                                // Second visit resume `after`: overflows (hasNewer = true) -> must fall back to `tail`!
                                (2, "after") => {
                                    payload["entries"] = json!([{"item":{"type":"assistant_message","messageId":"m2","text":"ancient-page"},"seqStart":2,"seqEnd":2}]);
                                    payload["startCursor"] = json!({"epoch":"a-ep","seq":2});
                                    payload["endCursor"] = json!({"epoch":"a-ep","seq":2});
                                    payload["hasNewer"] = json!(true);
                                }
                                // Fallback `tail`: returns seq 200 AND simulates live burst (hasNewer = true).
                                (3, "tail") => {
                                    payload["entries"] = json!([{"item":{"type":"assistant_message","messageId":"m200","text":"tail-200"},"seqStart":200,"seqEnd":200}]);
                                    payload["startCursor"] = json!({"epoch":"a-ep","seq":200});
                                    payload["endCursor"] = json!({"epoch":"a-ep","seq":200});
                                    payload["hasNewer"] = json!(true);
                                }
                                // Follow-up `after` after fallback: returns seq 201 and another hasNewer=true -> must NOT reset back to `tail`!
                                (4, "after") => {
                                    payload["entries"] = json!([{"item":{"type":"assistant_message","messageId":"m201","text":"burst-201"},"seqStart":201,"seqEnd":201}]);
                                    payload["startCursor"] = json!({"epoch":"a-ep","seq":201});
                                    payload["endCursor"] = json!({"epoch":"a-ep","seq":201});
                                    payload["hasNewer"] = json!(true);
                                }
                                // Final `after` catches up cleanly.
                                (_, "after") => {
                                    payload["entries"] = json!([{"item":{"type":"assistant_message","messageId":"m202","text":"latest-202"},"seqStart":202,"seqEnd":202}]);
                                    payload["startCursor"] = json!({"epoch":"a-ep","seq":202});
                                    payload["endCursor"] = json!({"epoch":"a-ep","seq":202});
                                    payload["hasNewer"] = json!(false);
                                }
                                _ => {
                                    panic!("Unexpected timeline fetch phase={phase} dir={dir}");
                                }
                            }
                        } else {
                            payload["entries"] = json!([{"item":{"type":"assistant_message","messageId":"b1","text":"b"},"seqStart":1,"seqEnd":1}]);
                            payload["startCursor"] = json!({"epoch":"b-ep","seq":1});
                            payload["endCursor"] = json!({"epoch":"b-ep","seq":1});
                            payload["hasNewer"] = json!(false);
                        }
                    }
                    "get_providers_snapshot_request" => {
                        payload["entries"] = json!([]);
                    }
                    _ => {}
                }
                if sink
                    .send(Message::Text(
                        session(json!({"type": "response", "payload": payload}))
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
        let worker = start(
            &tokio::runtime::Handle::current(),
            ConnectionConfig {
                endpoint,
                client_id: "overflow-test".into(),
                password: String::new(),
                active_agent: String::new(),
                open_tabs: Vec::new(),
                cache_dir: None,
            },
        );
        until(&worker, |s| s.ready).await;
        worker.views.send_replace(Some("a".into()));
        let first = until(&worker, |s| {
            s.active_agent == "a" && !s.view_loading && !s.timeline.entries.is_empty()
        })
        .await;
        assert_eq!(first.timeline.entries[0].body(), "old-1");
        assert_eq!(first.timeline.reset_count, 1);

        worker.views.send_replace(Some("b".into()));
        until(&worker, |s| s.active_agent == "b" && !s.view_loading).await;
        while requests.try_recv().is_ok() {}

        worker.views.send_replace(Some("a".into()));
        let caught_up = until(&worker, |s| {
            s.active_agent == "a"
                && !s.view_loading
                && s.timeline.entries.last().map(|e| e.body()) == Some("latest-202".into())
        })
        .await;
        let bodies: Vec<String> = caught_up
            .timeline
            .entries
            .iter()
            .map(|e| e.body())
            .collect();
        assert_eq!(bodies, vec!["tail-200", "burst-201", "latest-202"]);
        assert_eq!(caught_up.timeline.reset_count, 2);

        let dirs: Vec<String> = std::iter::from_fn(|| requests.try_recv().ok())
            .filter(|w| {
                text(w, "type") == "fetch_agent_timeline_request" && text(w, "agentId") == "a"
            })
            .map(|w| text(&w, "direction").to_string())
            .collect();
        assert_eq!(dirs, vec!["after", "tail", "after", "after"]);

        drop(worker);
        server.abort();
    }
}
