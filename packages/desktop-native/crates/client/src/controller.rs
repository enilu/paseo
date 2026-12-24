use crate::transport::{Connection, Rpc};
use anyhow::{Result, bail};
use paseo_native_protocol::{Timeline, Value, json, text};
use std::{sync::Arc, time::Duration};
use tokio::sync::{mpsc, watch};
use uuid::Uuid;
#[path = "directory_cache.rs"]
mod directory_cache;
#[path = "provider_cache.rs"]
mod provider_cache;
#[path = "timeline_cache.rs"]
mod timeline_cache;
#[path = "viewing.rs"]
mod viewing;

#[derive(Clone)]
pub struct ConnectionConfig {
    pub endpoint: String,
    pub client_id: String,
    pub password: String,
    pub active_agent: String,
    pub open_tabs: Vec<String>,
    pub cache_dir: Option<std::path::PathBuf>,
}

/// A daemon-generated attention event that should be shown as an OS
/// notification. The daemon computes `shouldNotify` per client, so the native
/// client must consume this event instead of inferring completion from agent
/// snapshots.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttentionNotification {
    pub agent_id: String,
    pub reason: String,
    pub timestamp: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug)]
pub enum Command {
    WorkspaceTitle {
        workspace_id: String,
        title: String,
    },
    WorkspaceRead {
        workspace_id: String,
        unread: bool,
    },
    ArchiveWorkspace(String),
    UndoWorkspaceArchive(String),
    AddProject {
        path: String,
        access_code: String,
    },
    Outline,
    RefreshUsage,
    Refresh,
    ClientHeartbeat {
        focused_agent_id: Option<String>,
        app_visible: bool,
        last_activity_at: String,
    },
    CloseView,
    PrepareFork {
        request_id: String,
        agent_id: String,
        boundary: Option<paseo_native_protocol::Cursor>,
        boundary_message_id: Option<String>,
    },
    SubmitDraft {
        draft_id: String,
        request: Box<crate::ForkRequest>,
        source: Value,
        workspace: Value,
        attachment: Option<Value>,
        images: Vec<crate::images::ComposerImage>,
    },
    PinWorkspace {
        workspace_id: String,
        pinned: bool,
    },
    CreateWorkspace {
        path: String,
        provider: String,
        idempotency_key: String,
    },
    Open(String),
    OpenTabs(Vec<String>),
    Older,
    Create {
        workspace: Value,
        provider: String,
        model: String,
        mode: String,
        thinking: String,
    },
    Send {
        text: String,
        message_id: String,
        behavior: SendBehavior,
        images: Vec<crate::images::ComposerImage>,
        attachments: Vec<crate::uploads::UploadedAttachment>,
    },
    ProviderSwitch {
        agent_id: String,
        provider: String,
        model: Option<String>,
        mode: Option<String>,
        thinking: Option<String>,
        provider_options: Option<Value>,
        text: String,
        message_id: String,
        images: Vec<crate::images::ComposerImage>,
        attachments: Vec<crate::uploads::UploadedAttachment>,
    },
    ProviderControls {
        request_key: String,
        draft_config: Value,
    },
    ListCommands {
        agent_id: String,
    },
    ListFiles {
        cwd: String,
        path: String,
    },
    ConfigureOption {
        agent_id: String,
        provider: String,
        key: String,
        value: Value,
    },
    UploadFile {
        file_name: String,
        bytes: Vec<u8>,
        modified_at: String,
    },
    Stop(String),
    Configure {
        agent_id: String,
        provider: String,
        field: String,
        value: Option<String>,
    },
    Rename {
        agent_id: String,
        name: String,
    },
    Archive {
        agent_id: String,
        archived: bool,
    },
    Providers(String),
    CancelShare,
    Share {
        base_url: String,
        allow_collaboration: bool,
    },
    Permission {
        agent_id: String,
        request_id: String,
        response: Value,
    },
}
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SendBehavior {
    Interrupt,
    Steer,
    #[default]
    Queue,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub stop_completed: u64,
    pub stop_agent: String,
    pub can_mark_unread: bool,
    pub archived_workspace: Option<String>,
    pub can_undo_workspace_archive: bool,
    pub can_add_project: bool,
    pub added_project: Option<String>,
    pub share_error: String,
    pub view_loading: bool,
    pub view_error: String,
    pub providers_loading: bool,
    pub providers_error: String,
    pub connected: bool,
    pub ready: bool,
    pub status: String,
    pub error: String,
    pub busy: bool,
    pub share_busy: bool,
    pub projects: Arc<Vec<Value>>,
    pub workspaces: Arc<Vec<Value>>,
    pub agents: Arc<Vec<Value>>,
    pub providers: Arc<Vec<Value>>,
    pub active_agent: String,
    pub timeline: Arc<Timeline>,
    pub permissions: Vec<Value>,
    pub sent_message: Option<String>,
    pub failed_send: Option<(String, String)>,
    pub share: Option<crate::sharing::ShareLink>,
    pub can_share_collaboratively: bool,
    pub can_fork: bool,
    pub can_fork_at_message: bool,
    pub prepared_fork: Option<crate::forking::PreparedFork>,
    pub failed_fork: Option<(String, String)>,
    pub submitted_draft: Option<String>,
    pub rejected_draft: Option<String>,
    pub can_outline: bool,
    pub can_queue: bool,
    pub can_upload_image_attachments: bool,
    pub can_switch_provider: bool,
    pub provider_controls_key: String,
    pub provider_controls: Vec<Value>,
    pub provider_controls_options: Value,
    pub commands_agent: String,
    pub commands: Vec<Value>,
    pub explorer_cwd: String,
    pub explorer_path: String,
    pub explorer_entries: Vec<Value>,
    pub outline: Value,
    pub usage: crate::usage::UsageSnapshot,
    pub usage_loading: bool,
    pub usage_error: String,
    pub uploaded_file: Option<(String, crate::uploads::UploadedAttachment)>,
    pub attention: Option<AttentionNotification>,
}

pub struct Worker {
    pub views: watch::Sender<Option<String>>,
    pub commands: mpsc::Sender<Command>,
    pub priority: mpsc::Sender<Command>,
    pub updates: watch::Receiver<Snapshot>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn start(runtime: &tokio::runtime::Handle, config: ConnectionConfig) -> Worker {
    let (views, mut views_rx) = watch::channel::<Option<String>>(None);
    let (priority, priority_rx) = mpsc::channel::<Command>(32);
    let priority_rx = Arc::new(tokio::sync::Mutex::new(priority_rx));
    let (commands, mut commands_rx) = mpsc::channel(32);
    let (updates_tx, updates) = watch::channel(Snapshot::default());
    let task=runtime.spawn(async move {
        let mut state=Snapshot { active_agent:config.active_agent.clone(), ..Default::default() };
        let mut delay=1_u64;
        let mut view_state=viewing::ViewState::default();
        let mut open_tabs=config.open_tabs.clone();
        loop {
            state.connected=false; state.ready=false; state.busy=false; state.share_busy=false;state.view_loading=false;state.providers_loading=false;
            state.status="正在连接 daemon…".into(); updates_tx.send_replace(state.clone());
            let result=Connection::connect(&config.endpoint,&config.client_id,&config.password).await;
            match result {
                Ok(mut connection)=>{
                    state.connected=true; state.error.clear();
                    state.can_fork=connection.server_info["features"]["agentForkContext"]==true;
                    state.can_outline=connection.server_info["features"]["agentTimelinePromptIndex"]==true;
                    state.can_queue=connection.server_info["features"]["nonAgentMessageQueue"]==true;
                    state.can_upload_image_attachments=connection.server_info["features"]["uploadedImageAttachments"]==true;
                    state.can_switch_provider=connection.server_info["features"]["providerSwitching"]==true;
                    state.can_add_project=connection.server_info["features"]["projectAdd"]==true;
                    state.can_mark_unread=connection.server_info["features"]["workspaceMarkUnread"]==true;
                    state.can_undo_workspace_archive=connection.server_info["features"]["workspaceArchiveUndo"]==true;
                    state.can_fork_at_message=state.can_fork&&connection.server_info["features"]["agentForkContextCursor"]==true;
                    state.can_share_collaboratively=connection.server_info["features"]["agentCollaborativeSharing"]==true;
                    state.status=format!("已连接 · {}",text(&connection.server_info,"serverId"));
                    updates_tx.send_replace(state.clone());
                    // Owned by this connection: cancellation also releases its receiver lock.
                    let mut priority_tasks=tokio::task::JoinSet::new();
                    let (priority_done,mut priority_results)=mpsc::channel(32);
                    let rx=priority_rx.clone(); let rpc=connection.rpc.clone();
                    priority_tasks.spawn(async move {
                        let mut rx=rx.lock().await;
                        while let Some(command)=rx.recv().await {
                            let agent=if let Command::Stop(id)=&command {Some(id.clone())}else{None};
                            let result=priority_command(&rpc,command).await;
                            if priority_done.send((agent,result)).await.is_err() {break;}
                        }
                    });
                    let mut shares=tokio::task::JoinSet::new();
                    let mut view_tasks=tokio::task::JoinSet::new();
                    let mut send_tasks=tokio::task::JoinSet::new();
                    let mut usage_tasks: tokio::task::JoinSet<Result<crate::usage::UsageSnapshot>> =
                        tokio::task::JoinSet::new();
                    let mut manual_usage_tasks: tokio::task::JoinSet<Result<crate::usage::UsageSnapshot>> =
                        tokio::task::JoinSet::new();
                    let (view_events,mut view_results)=mpsc::channel(32);
                    let (send_events,mut send_results)=mpsc::channel::<SendEvent>(32);
                    let sync_notify=Arc::new(tokio::sync::Notify::new());
                    let (view_cancel,_)=watch::channel(0_u64);
                    let mut session=Session { state:state.clone(), rpc:connection.rpc.clone(),
                        views:std::mem::take(&mut view_state),
                        info:connection.server_info.clone(), timeline_subscription:None, directory_subscriptions:Vec::new(),
                        endpoint:config.endpoint.clone(), cache_dir:config.cache_dir.clone(),
                        open_tabs:std::mem::take(&mut open_tabs),
                        subscribed_agents:std::collections::HashSet::new(),
                        dirty_agents:std::collections::HashSet::new(),
                        reset_agents:std::collections::HashSet::new(),
                        syncing_background:None,
                        last_disk_save:std::collections::HashMap::new(),
                        dirty:false, reset_next:false, pending_upload:None };
                    match session.bootstrap().await {
                        Ok(())=>{
                            delay=1; session.state.ready=true;
                            updates_tx.send_replace(session.state.clone());
                            let mut timer=tokio::time::interval(Duration::from_millis(100));
                    let mut usage_timer=tokio::time::interval(Duration::from_secs(300));
                    usage_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                    let usage_events=connection.events.resubscribe();
                    // usageSources: streaming reports (v0.1.98+). Older hosts still
                    // serve the one-shot provider.usage.list, so always poll.
                    let usage_sources=connection.server_info["features"]["usageSources"]==true;
                    let supports_usage=true;
                            loop {
                                let result:Result<()>=tokio::select! {
                                    changed=views_rx.changed()=>{
                                        if changed.is_err(){return;}
                                        let target=views_rx.borrow_and_update().clone();
                                        if let Some(id)=target {
                                            session.begin_view(id,&view_cancel,&view_events,&mut view_tasks);
                                            if session.state.providers_loading {
                                                session.load_view_models(&view_events,&mut view_tasks,false);
                                            }
                                        }
                                        updates_tx.send_replace(session.state.clone());Ok(())
                                    },
                                    event=view_results.recv()=>{
                                        if let Some(event)=event {
                                            let completed=matches!(&event,viewing::ViewEvent::Complete {generation,..} if *generation==session.views.generation);
                                            session.view_event(event,&mut view_tasks);
                                            updates_tx.send_replace(session.state.clone());
                                            if completed && session.state.providers_loading {session.load_view_models(&view_events,&mut view_tasks,false);}
                                        }
                                        Ok(())
                                    },
                                    _=view_tasks.join_next(),if !view_tasks.is_empty()=>{Ok(())},
                                    _=send_tasks.join_next(),if !send_tasks.is_empty()=>{Ok(())},
                                    event=send_results.recv()=>{
                                        if let Some(event)=event {
                                            match event {
                                                SendEvent::Accepted { agent_id, message_id } => {
                                                    session.state.sent_message = Some(message_id);
                                                    if agent_id == session.state.active_agent {
                                                        session.dirty = true;
                                                        sync_notify.notify_one();
                                                    } else if session.subscribed_agents.contains(&agent_id) {
                                                        session.dirty_agents.insert(agent_id);
                                                    }
                                                }
                                                SendEvent::Failed { message_id, error } => {
                                                    session.state.failed_send = Some((message_id, error.clone()));
                                                    session.state.error = error;
                                                }
                                            }
                                            updates_tx.send_replace(session.state.clone());
                                        }
                                        Ok(())
                                    },
                                    result=usage_tasks.join_next(),if !usage_tasks.is_empty()=>{
                                        if let Some(Ok(Ok(snapshot)))=result
                                            && (session.state.usage.sources!=snapshot.sources
                                                || !session.state.usage_error.is_empty())
                                        {
                                            session.state.usage=snapshot;
                                            session.state.usage_error.clear();
                                            updates_tx.send_replace(session.state.clone());
                                        }
                                        Ok(())
                                    },
                                    result=manual_usage_tasks.join_next(),if !manual_usage_tasks.is_empty()=>{
                                        session.state.usage_loading=false;
                                        match result {
                                            Some(Ok(Ok(snapshot))) => {
                                                session.state.usage=snapshot;
                                                session.state.usage_error.clear();
                                            }
                                            Some(Ok(Err(error))) => {
                                                session.state.usage_error=format!("额度刷新失败：{error}");
                                            }
                                            Some(Err(_)) => {
                                                session.state.usage_error="额度刷新任务中断，请重试".into();
                                            }
                                            None => {}
                                        }
                                        updates_tx.send_replace(session.state.clone());
                                        Ok(())
                                    },
                                    command=commands_rx.recv()=>{
                                        let Some(command)=command else { return; };
                                        if matches!(command,Command::Outline) {
                                            session.load_view_outline(&view_events,&mut view_tasks);continue;
                                        }
                                        if matches!(command,Command::RefreshUsage) {
                                            if session.state.usage_loading {
                                                continue;
                                            }
                                            usage_tasks.abort_all();
                                            session.state.usage_loading=true;
                                            session.state.usage_error.clear();
                                            updates_tx.send_replace(session.state.clone());
                                            let rpc=connection.rpc.clone();
                                            let stream=usage_events.resubscribe();
                                            manual_usage_tasks.spawn(async move {
                                                if usage_sources {
                                                    crate::usage::load_summary_force(&rpc,stream).await
                                                } else {
                                                    crate::usage::load_legacy_summary(&rpc).await
                                                }
                                            });
                                            continue;
                                        }
                                        if let Command::ClientHeartbeat { focused_agent_id, app_visible, last_activity_at } = command {
                                            let _ = session.rpc.notify(json!({
                                                "type":"client_heartbeat",
                                                "deviceType":"web",
                                                "focusedAgentId":focused_agent_id,
                                                "focusedTerminalId":null,
                                                "lastActivityAt":last_activity_at,
                                                "appVisible":app_visible,
                                            })).await;
                                            continue;
                                        }
                                        if let Command::Open(id)=command {
                                            session.begin_view(id,&view_cancel,&view_events,&mut view_tasks);
                                            if session.state.providers_loading {
                                                session.load_view_models(&view_events,&mut view_tasks,false);
                                            }
                                            updates_tx.send_replace(session.state.clone());continue;
                                        }
                                        if let Command::OpenTabs(tabs)=command {
                                            session.set_open_tabs(tabs,&view_events,&mut view_tasks);
                                            continue;
                                        }
                                        if let Command::Providers(cwd)=command {
                                            session.explicit_view_models(cwd,&view_events,&mut view_tasks);
                                            updates_tx.send_replace(session.state.clone());continue;
                                        }
                                        if let Command::ProviderControls { request_key, draft_config } = command {
                                            session.load_provider_controls(request_key, draft_config, &view_events, &mut view_tasks);
                                            updates_tx.send_replace(session.state.clone());
                                            continue;
                                        }
                                        if let Command::ListCommands { agent_id } = command {
                                            if session.load_commands(agent_id, &view_events, &mut view_tasks) {
                                                updates_tx.send_replace(session.state.clone());
                                            }
                                            continue;
                                        }
                                        if let Command::ListFiles { cwd, path } = command {
                                            if session.load_files(cwd, path, &view_events, &mut view_tasks) {
                                                updates_tx.send_replace(session.state.clone());
                                            }
                                            continue;
                                        }
                                        if matches!(command,Command::CancelShare) {
                                            shares.shutdown().await;session.state.share_busy=false;
                                            updates_tx.send_replace(session.state.clone());continue;
                                        }
                                        if matches!(command, Command::Send { .. } | Command::ProviderSwitch { .. }) {
                                            session.spawn_send(command, &send_events, &mut send_tasks);
                                            updates_tx.send_replace(session.state.clone());
                                            continue;
                                        }
                                        if session.state.view_loading && matches!(command, Command::Older | Command::PrepareFork { .. }) {
                                            session.state.error="会话正在同步，请稍后再操作。".into();
                                            updates_tx.send_replace(session.state.clone());
                                            continue;
                                        }
                                        if let Command::Share {base_url,allow_collaboration}=command {
                                            if session.state.share_busy {continue;}
                                            session.state.share_busy=true; session.state.share=None;session.state.share_error.clear();
                                            let rpc=session.rpc.clone();let agent=session.state.active_agent.clone();
                                            let features=session.info["features"].clone();
                                            shares.spawn(async move { let result=crate::sharing::create_share(&rpc,&agent,&base_url,allow_collaboration,&features).await;(agent,result) });
                                            updates_tx.send_replace(session.state.clone());continue;
                                        }
                                        session.state.busy=true; session.state.error.clear();
                                        updates_tx.send_replace(session.state.clone());
                                        let fork_request=match &command {Command::PrepareFork {request_id,..}=>Some(request_id.clone()),_=>None};
                                        let result=session.command(command).await;
                                        session.state.busy=false;
                                        if let Err(error)=result {
                                            session.state.error=error.to_string();
                                            if let Some(id)=fork_request {session.state.failed_fork=Some((id,error.to_string()));}
                                        }
                                        updates_tx.send_replace(session.state.clone());
                                        Ok(())
                                    },
                                    result=shares.join_next(),if !shares.is_empty()=>{
                                        session.state.share_busy=false;
                                        match result {Some(Ok((_,Ok(link))))=>{
                                            if link.agent_id==session.state.active_agent {session.state.share=Some(link);}
                                        },Some(Ok((agent,Err(e))))=>{if agent==session.state.active_agent {session.state.share_error=e.to_string();}},
                                        Some(Err(_))=>session.state.share_error="分享任务已中断，请重试".into(),None=>{}}
                                        Ok(())
                                    },
                                    result=priority_results.recv()=>{
                                        if let Some((agent,result))=result {
                                            if let Some(agent)=agent {
                                                session.state.stop_completed+=1;session.state.stop_agent=agent;
                                                if result.is_ok() && session.state.error=="停止请求被拒绝，请重试" {session.state.error.clear();}
                                            }
                                            if let Err(e)=result {session.state.error=e.to_string();}
                                        }
                                        session.dirty=true;Ok(())
                                    },
                                    _=usage_timer.tick(),if supports_usage && !session.state.usage_loading && usage_tasks.is_empty()=>{
                                        let rpc=connection.rpc.clone();
                                        let stream=usage_events.resubscribe();
                                        usage_tasks.spawn(async move {
                                            if usage_sources {
                                                match crate::usage::load_summary(&rpc,stream).await {
                                                    Ok(snapshot) if !snapshot.sources.is_empty() => Ok(snapshot),
                                                    _ => crate::usage::load_legacy_summary(&rpc).await,
                                                }
                                            } else {
                                                crate::usage::load_legacy_summary(&rpc).await
                                            }
                                        });
                                        Ok(())
                                    },
                                    event=connection.events.recv()=>{
                                        match event {
                                            Ok(event)=>session.event(event),
                                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>{
                                                session.dirty=true;session.reset_next=true;
                                                session.state.error="连接事件积压，正在重新同步。".into();
                                                session.refresh().await
                                            },
                                            Err(_)=>Err(anyhow::anyhow!("Connection closed")),
                                        }
                                    },
                                    _=sync_notify.notified(), if session.dirty && !session.state.active_agent.is_empty() && !session.state.view_loading=>{
                                        session.dirty=false;
                                        let direction=if session.reset_next {"tail"}else{"after"};
                                        session.sync(direction).await
                                    },
                                    _=timer.tick()=>{
                                        if session.dirty && !session.state.active_agent.is_empty() && !session.state.view_loading {
                                            session.dirty=false;
                                            let direction=if session.reset_next {"tail"}else{"after"};
                                            session.sync(direction).await
                                        } else if !session.state.view_loading && session.syncing_background.is_none() && !session.dirty_agents.is_empty() {
                                            session.spawn_background_sync(&view_events,&mut view_tasks);
                                            Ok(())
                                        } else if session.state.active_agent.is_empty() && session.open_tabs.is_empty() {
                                            if let Some(id)=session.timeline_subscription.take() {
                                                session.subscribed_agents.clear();
                                                session.rpc.request(json!({"type":"subscription.release.request","subscriptionId":id})).await.map(|_|())
                                            }else{Ok(())}
                                        } else { Ok(()) }
                                    },
                                };
                                updates_tx.send_if_modified(|current| {
                                    // Wake the UI only after a meaningful state change, never on idle ticks.
                                    let next=&session.state;
                                    if current.timeline.revision!=next.timeline.revision || current.busy!=next.busy || current.share_busy!=next.share_busy
                                        || current.stop_completed!=next.stop_completed
                                        || current.share_error!=next.share_error || current.added_project!=next.added_project || current.archived_workspace!=next.archived_workspace
                                        || current.view_loading!=next.view_loading || current.view_error!=next.view_error
                                        || current.providers_loading!=next.providers_loading || current.providers_error!=next.providers_error
                                        || current.error!=next.error || !Arc::ptr_eq(&current.agents,&next.agents)
                                        || current.permissions!=next.permissions || current.active_agent!=next.active_agent
                                        || !Arc::ptr_eq(&current.workspaces,&next.workspaces) || !Arc::ptr_eq(&current.projects,&next.projects) || !Arc::ptr_eq(&current.providers,&next.providers)
                                        || current.sent_message!=next.sent_message
                                        || current.failed_send!=next.failed_send
                                        || current.prepared_fork.as_ref().map(|f| &f.request_id)!=next.prepared_fork.as_ref().map(|f| &f.request_id)
                                        || current.failed_fork!=next.failed_fork
                                        || current.outline!=next.outline
                                        || current.submitted_draft!=next.submitted_draft
                                        || current.rejected_draft!=next.rejected_draft
                                        || current.share.as_ref().map(|s|&s.url)!=next.share.as_ref().map(|s|&s.url)
                                        || current.uploaded_file.as_ref().map(|u|&u.1.id)!=next.uploaded_file.as_ref().map(|u|&u.1.id)
                                        || current.usage_loading != next.usage_loading
                                        || current.usage_error != next.usage_error
                                        || current.attention != next.attention {
                                        *current=next.clone(); true
                                    } else { false }
                                });
                                if let Err(error)=result { session.state.error=error.to_string(); break; }
                            }
                        },
                        Err(error)=>session.state.error=error.to_string(),
                    }
                    session.views.remember(&session.state.active_agent,&session.state.timeline);
                    session.persist_timeline(&session.state.active_agent.clone(),&session.state.timeline.clone(),true);
                    session.views.reset_connection();
                    open_tabs=session.open_tabs;
                    view_state=session.views;state=session.state;
                },
                Err(error)=>state.error=error.to_string(),
            }
            state.connected=false; state.ready=false; state.busy=false; state.share_busy=false; state.usage_loading=false; state.permissions.clear();
            // Never replay queued mutations after a disconnect.
            while commands_rx.try_recv().is_ok() {}
            while priority_rx.lock().await.try_recv().is_ok() {}
            state.status=format!("连接中断，{delay} 秒后重试；未确认的操作请先核对历史。 ");
            updates_tx.send_replace(state.clone());
            if state.error.contains("rejected") || state.error.contains("requires wss") || state.error.contains("Unsupported") {
                return;
            }
            tokio::select! { _=tokio::time::sleep(Duration::from_secs(delay))=>{}, command=commands_rx.recv()=>{if command.is_none(){return;}} }
            delay=(delay*2).min(30);
        }
    });
    Worker {
        views,
        commands,
        priority,
        updates,
        task,
    }
}

enum SendEvent {
    Accepted {
        agent_id: String,
        message_id: String,
    },
    Failed {
        message_id: String,
        error: String,
    },
}

async fn prepare_send_payload(
    rpc: &Rpc,
    images: Vec<crate::images::ComposerImage>,
    attachments: Vec<crate::uploads::UploadedAttachment>,
    can_upload_image_attachments: bool,
) -> Result<(Vec<Value>, Vec<Value>)> {
    let mut wire_attachments: Vec<Value> = attachments.iter().map(|a| a.to_wire()).collect();
    if images.is_empty() {
        return Ok((Vec::new(), wire_attachments));
    }
    if can_upload_image_attachments {
        // Read raw PNG bytes directly (no pointless base64 encode->decode round-trip)
        // and upload all images concurrently.
        let raw_images =
            tokio::task::spawn_blocking(move || crate::images::read_batch(&images)).await??;
        let uploads = raw_images.into_iter().map(|bytes| {
            let rpc = rpc.clone();
            async move {
                crate::uploads::upload_file_bytes(
                    &rpc,
                    &format!("{}.png", Uuid::new_v4()),
                    bytes,
                    "0",
                )
                .await
            }
        });
        for uploaded in futures_util::future::try_join_all(uploads).await? {
            let mut wire = uploaded.to_wire();
            wire["role"] = json!("image");
            wire_attachments.push(wire);
        }
        Ok((Vec::new(), wire_attachments))
    } else {
        let encoded = tokio::task::spawn_blocking(move || crate::images::encode(&images)).await??;
        Ok((encoded, wire_attachments))
    }
}

async fn fetch_directory(rpc: &Rpc, kind: &str) -> Result<(Vec<Value>, Vec<String>)> {
    let mut entries = Vec::new();
    let mut subscriptions = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut request = json!({"type":kind,"page":{"limit":200}});
        if kind == "fetch_agents_request" {
            request["filter"] = json!({"includeArchived":true});
        }
        if let Some(c) = &cursor {
            request["page"]["cursor"] = json!(c);
        } else {
            request["subscribe"] = json!({});
        }
        let response = rpc.request_read(request, Duration::from_secs(60)).await?;
        let p = &response["payload"];
        if let Some(id) = p["subscriptionId"].as_str() {
            subscriptions.push(id.to_string());
        }
        entries.extend(array(p, "entries"));
        if p["pageInfo"]["hasMore"] != true {
            break;
        }
        let next = p["pageInfo"]["nextCursor"]
            .as_str()
            .filter(|c| Some(*c) != cursor.as_deref())
            .ok_or_else(|| anyhow::anyhow!("Invalid directory pagination cursor"))?;
        cursor = Some(next.to_string());
    }
    Ok((entries, subscriptions))
}

struct Session {
    views: viewing::ViewState,
    state: Snapshot,
    rpc: Rpc,
    info: Value,
    timeline_subscription: Option<String>,
    directory_subscriptions: Vec<String>,
    endpoint: String,
    cache_dir: Option<std::path::PathBuf>,
    open_tabs: Vec<String>,
    subscribed_agents: std::collections::HashSet<String>,
    dirty_agents: std::collections::HashSet<String>,
    reset_agents: std::collections::HashSet<String>,
    syncing_background: Option<String>,
    last_disk_save: std::collections::HashMap<String, std::time::Instant>,
    dirty: bool,
    reset_next: bool,
    pending_upload: Option<(String, crate::uploads::UploadedAttachment)>,
}
impl Session {
    fn spawn_send(
        &mut self,
        command: Command,
        events: &mpsc::Sender<SendEvent>,
        tasks: &mut tokio::task::JoinSet<()>,
    ) {
        self.state.error.clear();
        self.state.failed_send = None;
        let rpc = self.rpc.clone();
        let active_agent = self.state.active_agent.clone();
        let view_error = self.state.view_error.clone();
        let can_queue = self.state.can_queue;
        let can_switch_provider = self.state.can_switch_provider;
        let can_upload_image_attachments = self.state.can_upload_image_attachments;
        let events = events.clone();
        match command {
            Command::Send {
                text: body,
                message_id,
                behavior,
                images,
                attachments,
            } => {
                tasks.spawn(async move {
                    let result: Result<()> = async {
                        if !view_error.is_empty() {
                            bail!("请先重新加载会话再发送消息");
                        }
                        if active_agent.is_empty()
                            || (body.trim().is_empty()
                                && images.is_empty()
                                && attachments.is_empty())
                        {
                            bail!("Open an agent and enter a message");
                        }
                        if behavior == SendBehavior::Queue && !can_queue {
                            bail!("主机不支持排队发送，请升级主机或选择其他发送方式");
                        }
                        let (request_images, wire_attachments) = prepare_send_payload(
                            &rpc,
                            images,
                            attachments,
                            can_upload_image_attachments,
                        )
                        .await?;
                        let mut request = json!({
                            "type": "send_agent_message_request",
                            "agentId": active_agent,
                            "text": body,
                            "messageId": message_id,
                            "activeTurnBehavior": behavior,
                            "images": request_images,
                        });
                        if !wire_attachments.is_empty() {
                            request["attachments"] = json!(wire_attachments);
                        }
                        let response = rpc
                            .request_with_timeout(request, Duration::from_secs(60))
                            .await?;
                        if response["payload"]["accepted"] == false {
                            bail!("Message rejected");
                        }
                        Ok(())
                    }
                    .await;
                    let event = match result {
                        Ok(()) => SendEvent::Accepted {
                            agent_id: active_agent,
                            message_id,
                        },
                        Err(e) => SendEvent::Failed {
                            message_id,
                            error: e.to_string(),
                        },
                    };
                    let _ = events.send(event).await;
                });
            }
            Command::ProviderSwitch {
                agent_id,
                provider,
                model,
                mode,
                thinking,
                provider_options,
                text: body,
                message_id,
                images,
                attachments,
            } => {
                tasks.spawn(async move {
                    let result: Result<()> = async {
                        if !can_switch_provider {
                            bail!("主机不支持 Provider 切换，请升级主机");
                        }
                        let (request_images, wire_attachments) = prepare_send_payload(
                            &rpc,
                            images,
                            attachments,
                            can_upload_image_attachments,
                        )
                        .await?;
                        let mut request = json!({
                            "type": "agent.provider.switch.request",
                            "agentId": agent_id,
                            "provider": provider,
                            "text": body,
                            "messageId": message_id,
                            "images": request_images,
                            "attachments": wire_attachments,
                        });
                        if let Some(model) = model {
                            request["model"] = json!(model);
                        }
                        if let Some(mode) = mode {
                            request["modeId"] = json!(mode);
                        }
                        if let Some(thinking) = thinking {
                            request["thinkingOptionId"] = json!(thinking);
                        }
                        if let Some(options) = provider_options
                            .filter(|v| v.as_object().is_some_and(|m| !m.is_empty()))
                        {
                            request["providerOptions"] = options;
                        }
                        let response = rpc
                            .request_with_timeout(request, Duration::from_secs(120))
                            .await?;
                        if response["payload"]["accepted"] != true {
                            bail!(
                                "Provider 切换未被接受：{}",
                                text(&response["payload"], "error")
                            );
                        }
                        Ok(())
                    }
                    .await;
                    let event = match result {
                        Ok(()) => SendEvent::Accepted {
                            agent_id,
                            message_id,
                        },
                        Err(e) => SendEvent::Failed {
                            message_id,
                            error: e.to_string(),
                        },
                    };
                    let _ = events.send(event).await;
                });
            }
            _ => unreachable!(),
        }
    }
    fn clear_active(&mut self) {
        if self
            .state
            .agents
            .iter()
            .any(|a| text(a, "id") == self.state.active_agent)
        {
            self.views
                .remember(&self.state.active_agent, &self.state.timeline);
        }
        self.views.generation += 1;
        self.state.view_loading = false;
        self.state.view_error.clear();
        self.state.busy = false;
        self.state.active_agent.clear();
        self.state.timeline = Arc::new(Timeline::default());
        self.state.permissions.clear();
        self.state.share = None;
        self.dirty = false;
        self.reset_next = false;
    }
    async fn bootstrap(&mut self) -> Result<()> {
        if self.info["features"]["ownedSubscriptions"] != true
            || self.info["features"]["explicitEventSubscriptions"] != true
        {
            bail!(
                "Unsupported daemon: ownedSubscriptions and explicitEventSubscriptions are required"
            );
        }
        self.rpc.request(json!({"type":"session.events.set_subscription.request","events":[
            "project.update","providers_snapshot_update","agent_permission_request","agent_permission_resolved","agent_attention_required","status.server_info"],"notifications":true})).await?;
        if let Some(dir) = self.cache_dir.clone() {
            let endpoint = self.endpoint.clone();
            if let Ok(Some(cached)) =
                tokio::task::spawn_blocking(move || directory_cache::load(&dir, &endpoint)).await
            {
                if self.state.projects.is_empty() && !cached.projects.is_empty() {
                    self.state.projects = Arc::new(cached.projects);
                }
                if self.state.workspaces.is_empty() && !cached.workspaces.is_empty() {
                    self.state.workspaces = Arc::new(cached.workspaces);
                }
                if self.state.agents.is_empty() && !cached.agents.is_empty() {
                    self.state.agents = Arc::new(cached.agents);
                }
            }
        }
        self.refresh().await?;
        if !self.state.active_agent.is_empty() {
            if self.state.timeline.epoch.is_empty()
                && let Some(dir) = self.cache_dir.clone()
            {
                let endpoint = self.endpoint.clone();
                let id = self.state.active_agent.clone();
                if let Ok(Some(cached)) =
                    tokio::task::spawn_blocking(move || timeline_cache::load(&dir, &endpoint, &id))
                        .await
                {
                    self.state.timeline = cached;
                }
            }
            self.observe().await?;
            self.sync("after").await?;
        }
        Ok(())
    }
    async fn refresh(&mut self) -> Result<()> {
        let old_subs: Vec<String> = self.directory_subscriptions.drain(..).collect();
        if !old_subs.is_empty() {
            let rpc = self.rpc.clone();
            tokio::spawn(async move {
                let releases = old_subs.into_iter().map(|id| {
                    let rpc = rpc.clone();
                    async move {
                        let _ = rpc
                            .request_read(
                                json!({"type":"subscription.release.request","subscriptionId":id}),
                                Duration::from_secs(20),
                            )
                            .await;
                    }
                });
                futures_util::future::join_all(releases).await;
            });
        }
        let rpc_projects = self.rpc.clone();
        let rpc_workspaces = self.rpc.clone();
        let rpc_agents = self.rpc.clone();
        let (projects_res, (workspaces, ws_subs), (agent_entries, agent_subs)) = tokio::try_join!(
            rpc_projects.request_read(
                json!({"type":"project.list.request"}),
                Duration::from_secs(60)
            ),
            fetch_directory(&rpc_workspaces, "fetch_workspaces_request"),
            fetch_directory(&rpc_agents, "fetch_agents_request"),
        )?;
        self.directory_subscriptions.extend(ws_subs);
        self.directory_subscriptions.extend(agent_subs);
        let projects = array(&projects_res["payload"], "projects");
        let agents: Vec<Value> = agent_entries
            .into_iter()
            .map(|v| v["agent"].clone())
            .collect();
        if let Some(dir) = self.cache_dir.clone() {
            let endpoint = self.endpoint.clone();
            let save_projects = projects.clone();
            let save_workspaces = workspaces.clone();
            let save_agents = agents.clone();
            tokio::task::spawn_blocking(move || {
                directory_cache::save(
                    &dir,
                    &endpoint,
                    &save_projects,
                    &save_workspaces,
                    &save_agents,
                );
            });
        }
        self.state.projects = Arc::new(projects);
        self.state.workspaces = Arc::new(workspaces);
        self.state.agents = Arc::new(agents);
        self.providers(None).await?;
        if !self.state.active_agent.is_empty()
            && !self
                .state
                .agents
                .iter()
                .any(|a| text(a, "id") == self.state.active_agent)
        {
            self.clear_active();
        }
        Ok(())
    }

    async fn providers(&mut self, cwd: Option<&str>) -> Result<()> {
        let key = cwd.unwrap_or_default().to_string();
        let cached = if let Some(dir) = self.cache_dir.clone() {
            let endpoint = self.endpoint.clone();
            let key_copy = key.clone();
            tokio::task::spawn_blocking(move || provider_cache::load(&dir, &endpoint, &key_copy))
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        let mut request = json!({"type":"get_providers_snapshot_request"});
        if self.info["features"]["providersSnapshotCwd"] == true
            && let Some(cwd) = cwd
        {
            request["cwd"] = json!(cwd);
        }
        if let Some(hash) = cached.as_ref().and_then(|c| c.hash.as_deref()) {
            request["ifNoneMatch"] = json!(hash);
        }
        match self
            .rpc
            .request_read_with_retry(request, Duration::from_secs(90))
            .await
        {
            Ok(response) => {
                let payload = &response["payload"];
                let not_modified = payload["notModified"] == true;
                let entries = paseo_native_protocol::expand_provider_snapshot(payload);
                if not_modified && entries.is_empty() {
                    if let Some(cached) = cached {
                        let entries = Arc::new(cached.entries);
                        self.views.store_models(key, cached.hash, entries.clone());
                        self.state.providers = entries;
                    }
                } else if !entries.is_empty() {
                    let hash = payload["snapshotHash"].as_str().map(str::to_string);
                    if let Some(dir) = self.cache_dir.clone() {
                        let endpoint = self.endpoint.clone();
                        let save_entries = entries.clone();
                        let save_hash = hash.clone();
                        let save_key = key.clone();
                        tokio::task::spawn_blocking(move || {
                            provider_cache::save(
                                &dir,
                                &endpoint,
                                &save_key,
                                save_hash,
                                &save_entries,
                            );
                        });
                    }
                    let entries = Arc::new(entries);
                    self.views.store_models(key, hash, entries.clone());
                    self.state.providers = entries;
                }
                Ok(())
            }
            Err(err)
                if err
                    .downcast_ref::<crate::transport::RequestTimeout>()
                    .is_some() =>
            {
                if let Some(cached) = cached {
                    let entries = Arc::new(cached.entries);
                    self.views.store_models(key, cached.hash, entries.clone());
                    self.state.providers = entries;
                    self.state.providers_error.clear();
                } else {
                    self.state.providers_error = format!("模型选项加载失败：{err}");
                }
                Ok(())
            }
            Err(err) => Err(err),
        }
    }
    async fn observe(&mut self) -> Result<()> {
        if let Some(id) = self.timeline_subscription.take() {
            self.rpc
                .request(json!({"type":"subscription.release.request","subscriptionId":id}))
                .await?;
        }
        let desired = self.desired_subscribed_agents();
        if desired.is_empty() {
            self.subscribed_agents.clear();
            return Ok(());
        }
        let response = self
            .rpc
            .request(json!({"type":"agent.timeline.set_subscription.request",
            "agentIds": desired}))
            .await?;
        self.views.subscription_sequence += 1;
        self.timeline_subscription = response["payload"]["subscriptionId"]
            .as_str()
            .map(str::to_string);
        self.subscribed_agents = desired.into_iter().collect();
        Ok(())
    }
    async fn sync(&mut self, direction: &str) -> Result<()> {
        if self.state.active_agent.is_empty() {
            return Ok(());
        }
        let mut direction = direction.to_string();
        loop {
            let mut request = json!({"type":"fetch_agent_timeline_request","agentId":self.state.active_agent,
                "direction":direction,"limit":40,"projection":"projected"});
            let cursor = if direction == "before" {
                &self.state.timeline.start
            } else {
                &self.state.timeline.end
            };
            if direction != "tail" {
                if let Some(cursor) = cursor {
                    request["cursor"] = json!(cursor);
                } else {
                    request["direction"] = json!("tail");
                }
            }
            if self.info["features"]["wholeTurnTimeline"] == true {
                request["wholeTurns"] = json!(true);
            }
            let response = match self
                .rpc
                .request_read(request, Duration::from_secs(60))
                .await
            {
                Ok(response) => response,
                Err(e) => {
                    if e.downcast_ref::<crate::transport::DaemonError>().is_some() {
                        // A history failure belongs to this conversation, not the connection.
                        self.clear_active();
                        self.state.error = e.to_string();
                        return Ok(());
                    }
                    if e.downcast_ref::<crate::transport::RequestTimeout>()
                        .is_some()
                    {
                        // A read timeout belongs to this sync pass, not the whole WebSocket.
                        self.state.view_error = e.to_string();
                        return Ok(());
                    }
                    return Err(e);
                }
            };
            let mut page = response["payload"].clone();
            if self.reset_next {
                page["reset"] = json!(true);
                self.reset_next = false;
            }
            let p = &page;
            let previous = self.state.timeline.end.clone();
            Arc::make_mut(&mut self.state.timeline).apply_page(p)?;
            if p["agent"].is_object() {
                self.upsert_agent(p["agent"].clone());
            }
            if p["hasNewer"] != true || direction == "before" {
                break;
            }
            if previous == self.state.timeline.end {
                bail!("Timeline catch-up made no progress");
            }
            direction = "after".into();
        }
        self.persist_timeline(
            &self.state.active_agent.clone(),
            &self.state.timeline.clone(),
            false,
        );
        Ok(())
    }
    fn upsert_agent(&mut self, agent: Value) {
        let id = text(&agent, "id");
        if let Some(old) = self.state.agents.iter().find(|a| text(a, "id") == id)
            && !text(old, "updatedAt").is_empty()
            && !text(&agent, "updatedAt").is_empty()
            && text(old, "updatedAt") > text(&agent, "updatedAt")
        {
            return;
        }

        if id == self.state.active_agent {
            self.state.permissions = array(&agent, "pendingPermissions");
        }
        if let Some(old) = Arc::make_mut(&mut self.state.agents)
            .iter_mut()
            .find(|a| text(a, "id") == id)
        {
            *old = agent;
        } else {
            Arc::make_mut(&mut self.state.agents).push(agent);
        }
    }
    fn record_attention(
        &mut self,
        agent_id: &str,
        reason: &str,
        timestamp: &str,
        should_notify: bool,
        notification: &Value,
    ) {
        if !should_notify
            || agent_id.is_empty()
            || !matches!(reason, "finished" | "error" | "permission")
        {
            return;
        }
        let title = text(notification, "title");
        let body = text(notification, "body");
        let (title, body) = if title.is_empty() {
            let title = match reason {
                "permission" => "会话需要权限批准",
                "error" => "会话出错，需要关注",
                _ => "会话已完成",
            };
            let body = if body.is_empty() {
                match reason {
                    "permission" => "需要权限批准",
                    "error" => "会话执行失败",
                    _ => "会话已完成",
                }
            } else {
                body
            };
            (title, body)
        } else {
            (title, body)
        };
        self.state.attention = Some(AttentionNotification {
            agent_id: agent_id.to_string(),
            reason: reason.to_string(),
            timestamp: timestamp.to_string(),
            title: title.to_string(),
            body: body.to_string(),
        });
    }
    async fn command(&mut self, command: Command) -> Result<()> {
        match command {
            Command::WorkspaceTitle {
                workspace_id,
                title,
            } => {
                let title = title.trim();
                if title.is_empty() {
                    bail!("请输入会话名称");
                }
                let response=self.rpc.request(json!({"type":"workspace.title.set.request","workspaceId":workspace_id,"title":title})).await?;
                if response["payload"]["accepted"] != true {
                    bail!("重命名未被接受");
                }
                let accepted = response["payload"]["title"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("主机未确认会话名称"))?;
                if let Some(w) = Arc::make_mut(&mut self.state.workspaces)
                    .iter_mut()
                    .find(|w| text(w, "id") == workspace_id)
                {
                    w["title"] = json!(accepted);
                    w["name"] = json!(accepted);
                }
            }
            Command::WorkspaceRead {
                workspace_id,
                unread,
            } => {
                if unread && !self.state.can_mark_unread {
                    bail!("主机不支持标记未读，请升级主机");
                }
                let response=self.rpc.request(json!({"type":if unread{"workspace.mark_unread.request"}else{"workspace.clear_attention.request"},"workspaceId":workspace_id})).await?;
                if response["payload"]["success"] != true {
                    bail!("未能更新会话已读状态");
                }
                if let Some(w) = Arc::make_mut(&mut self.state.workspaces)
                    .iter_mut()
                    .find(|w| text(w, "id") == workspace_id)
                {
                    w["status"] = json!(if unread { "attention" } else { "done" });
                }
                if !unread {
                    for a in Arc::make_mut(&mut self.state.agents)
                        .iter_mut()
                        .filter(|a| text(a, "workspaceId") == workspace_id)
                    {
                        a["requiresAttention"] = json!(false);
                        a["attentionReason"] = Value::Null;
                    }
                }
            }
            Command::UndoWorkspaceArchive(workspace_id) => {
                if !self.state.can_undo_workspace_archive {
                    bail!("主机不支持撤销归档，请升级主机");
                }
                let response = self
                    .rpc
                    .request_with_timeout(
                        json!({"type":"workspace.archive.undo.request","workspaceId":workspace_id}),
                        Duration::from_secs(180),
                    )
                    .await?;
                if response["payload"]["accepted"] != true {
                    bail!("主机未确认撤销归档，请先刷新核对");
                }
                self.refresh().await?;
                self.state.archived_workspace = None;
            }
            Command::ArchiveWorkspace(workspace_id) => {
                self.state.archived_workspace = None;
                let response = self
                    .rpc
                    .request_with_timeout(
                        json!({"type":"archive_workspace_request","workspaceId":workspace_id}),
                        Duration::from_secs(180),
                    )
                    .await?;
                if !response["payload"]["archivedAt"].is_string() {
                    bail!("主机未确认归档结果，请先刷新核对");
                }
                self.state.archived_workspace = Some(workspace_id.clone());
                let active_archived = self.state.agents.iter().any(|a| {
                    text(a, "id") == self.state.active_agent
                        && text(a, "workspaceId") == workspace_id
                });
                if active_archived {
                    self.clear_active();
                }
                self.refresh().await?;
            }
            Command::AddProject { path, access_code } => {
                if !self.state.can_add_project {
                    bail!("主机不支持添加项目，请升级主机");
                }
                if path.trim().is_empty() {
                    bail!("请输入主机上的项目目录");
                }
                self.state.added_project = None;
                let mut request = json!({"type":"project.add.request","cwd":path.trim()});
                if !access_code.trim().is_empty() {
                    request["accessCode"] = json!(access_code.trim());
                }
                let response = self.rpc.request(request).await?;
                let project = &response["payload"]["project"];
                let id = text(project, "projectId");
                if id.is_empty() {
                    bail!("未能添加项目，请检查主机目录和访问码");
                }
                self.state.added_project = Some(id.into());
                self.upsert_project(project.clone());
            }
            Command::Outline | Command::RefreshUsage => {
                bail!("Outline/RefreshUsage must run through the view scheduler")
            }
            Command::ProviderControls { .. }
            | Command::ListCommands { .. }
            | Command::ListFiles { .. } => {
                bail!("Background read must run through the view scheduler")
            }
            Command::PinWorkspace {
                workspace_id,
                pinned,
            } => {
                let response = self.rpc.request(json!({"type":"workspace.pin.set.request","workspaceId":workspace_id,"pinned":pinned})).await?;
                let payload = &response["payload"];
                if payload["accepted"] != true {
                    bail!("置顶失败：{}", text(payload, "error"));
                }
                if let Some(workspace) = Arc::make_mut(&mut self.state.workspaces)
                    .iter_mut()
                    .find(|w| text(w, "id") == workspace_id)
                {
                    workspace["pinnedAt"] = payload["pinnedAt"].clone();
                }
            }
            Command::CreateWorkspace {
                path,
                provider,
                idempotency_key,
            } => {
                if path.trim().is_empty() || provider.is_empty() {
                    bail!("请选择主机目录和 Provider");
                }
                let response = self.rpc.request_with_timeout(json!({"type":"workspace.create.request","source":{"kind":"directory","path":path.trim()},"agent":{"config":{"provider":provider,"cwd":path.trim()}},"idempotencyKey":idempotency_key}), Duration::from_secs(180)).await?;
                let payload = &response["payload"];
                let agent = if payload["agent"].is_object() {
                    &payload["agent"]
                } else {
                    &payload["creation"]["agent"]
                };
                if text(agent, "id").is_empty() {
                    bail!("创建结果未确认，请刷新核对后再操作");
                }
                if payload["workspace"].is_object() {
                    let workspaces = Arc::make_mut(&mut self.state.workspaces);
                    workspaces.retain(|w| w["id"] != payload["workspace"]["id"]);
                    workspaces.push(payload["workspace"].clone());
                }
                self.state.share = None;
                self.state.active_agent = text(agent, "id").into();
                self.upsert_agent(agent.clone());
                self.state.timeline = Arc::new(Timeline::default());
                self.state.permissions.clear();
                self.refresh().await?;
                self.observe().await?;
                self.sync("tail").await?;
            }
            Command::CloseView => self.clear_active(),
            Command::PrepareFork {
                request_id,
                agent_id,
                boundary,
                boundary_message_id,
            } => {
                if !self.state.can_fork {
                    bail!("主机不支持分叉上下文，请升级主机");
                }
                let source = self
                    .state
                    .agents
                    .iter()
                    .find(|a| text(a, "id") == agent_id)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("源会话已不存在"))?;
                let workspace = self
                    .state
                    .workspaces
                    .iter()
                    .find(|w| w["id"] == source["workspaceId"])
                    .cloned()
                    .unwrap_or_else(|| json!({"workspaceDirectory":source["cwd"]}));
                let mut context = json!({"type":"agent.fork_context.request","agentId":agent_id});
                if self.state.can_fork_at_message {
                    if let Some(cursor) = boundary {
                        context["boundaryCursor"] = json!(cursor);
                    }
                    if let Some(id) = boundary_message_id {
                        context["boundaryMessageId"] = json!(id);
                    }
                } else if let Some(id) = boundary_message_id {
                    context["boundaryMessageId"] = json!(id);
                } else if boundary.is_some() {
                    bail!("主机不支持此回复的分叉边界");
                }
                let response = self.rpc.request(context).await?;
                let attachment = response["payload"]["attachment"].clone();
                if attachment["contextKind"] != "chat_history"
                    || text(&attachment, "text").is_empty()
                {
                    bail!("主机没有返回有效的聊天上下文");
                }
                self.state.prepared_fork = Some(crate::forking::PreparedFork {
                    request_id,
                    source,
                    workspace,
                    attachment,
                    item_count: response["payload"]["itemCount"].as_u64().unwrap_or(0),
                });
            }
            Command::SubmitDraft {
                draft_id,
                request,
                source,
                workspace,
                attachment,
                images,
            } => {
                let images =
                    tokio::task::spawn_blocking(move || crate::images::encode(&images)).await??;
                let creation = crate::forking::draft_creation_request(
                    &source, &workspace, &request, attachment, &images,
                )?;
                let response = self
                    .rpc
                    .request_with_timeout(creation, Duration::from_secs(180))
                    .await?;
                let payload = &response["payload"];
                if payload["creation"]["phase"] == "failed" {
                    if text(&payload["agent"], "id").is_empty()
                        && text(&payload["creation"]["agent"], "id").is_empty()
                    {
                        self.state.rejected_draft = Some(draft_id.clone());
                    }
                    bail!("会话创建失败：{}", text(&payload["creation"], "error"));
                }
                let agent = if payload["agent"].is_object() {
                    &payload["agent"]
                } else {
                    &payload["creation"]["agent"]
                };
                let id = text(agent, "id");
                if id.is_empty() {
                    bail!("创建结果未确认，请先刷新核对，不要重复提交");
                }
                if payload["workspace"].is_object() {
                    let workspace = payload["workspace"].clone();
                    let workspaces = Arc::make_mut(&mut self.state.workspaces);
                    workspaces.retain(|w| w["id"] != workspace["id"]);
                    workspaces.push(workspace);
                }
                self.state.submitted_draft = Some(draft_id);
                self.state.active_agent = id.into();
                self.upsert_agent(agent.clone());
                self.state.timeline = Arc::new(Timeline::default());
                self.state.permissions.clear();
                self.observe().await?;
                self.sync("tail").await?;
            }
            Command::Refresh => {
                self.refresh().await?;
                if !self.state.active_agent.is_empty() {
                    self.sync("after").await?;
                }
                self.state.view_error.clear();
            }
            Command::ClientHeartbeat {
                focused_agent_id,
                app_visible,
                last_activity_at,
            } => {
                self.rpc
                    .notify(json!({
                        "type": "client_heartbeat",
                        "deviceType": "web",
                        "focusedAgentId": focused_agent_id,
                        "focusedTerminalId": null,
                        "lastActivityAt": last_activity_at,
                        "appVisible": app_visible,
                    }))
                    .await?;
            }
            Command::Open(_) => bail!("Open must run through the view scheduler"),
            Command::OpenTabs(_) => bail!("OpenTabs must run through the view scheduler"),
            Command::Older => self.sync("before").await?,
            Command::Create {
                workspace,
                provider,
                model,
                mode,
                thinking,
            } => {
                let cwd = text(&workspace, "workspaceDirectory");
                if cwd.is_empty() {
                    bail!("Choose a ready workspace before creating an agent");
                }
                let mut config = json!({"provider":provider,"cwd":cwd});
                if !model.is_empty() {
                    config["model"] = json!(model);
                }
                if !mode.is_empty() {
                    config["modeId"] = json!(mode);
                }
                if !thinking.is_empty() {
                    config["thinkingOptionId"] = json!(thinking);
                }
                let r=self.rpc.request(json!({"type":"agent.create.request","idempotencyKey":Uuid::new_v4().to_string(),
                    "workspaceId":workspace["id"],"config":config})).await?;
                let agent = &r["payload"]["agent"];
                let id = text(agent, "id");
                if id.is_empty() {
                    bail!("Creation acknowledged without an agent; refresh before retrying");
                }
                self.state.active_agent = id.to_string();
                self.upsert_agent(agent.clone());
                self.state.timeline = Arc::new(Timeline::default());
                self.observe().await?;
                self.sync("tail").await?;
            }
            Command::Send { .. } | Command::ProviderSwitch { .. } => {
                bail!("Send must run through the async send scheduler")
            }
            Command::UploadFile {
                file_name,
                bytes,
                modified_at,
            } => {
                let attachment =
                    crate::uploads::upload_file_bytes(&self.rpc, &file_name, bytes, &modified_at)
                        .await?;
                self.state.uploaded_file = Some((file_name.clone(), attachment.clone()));
                self.pending_upload = Some((file_name, attachment));
                self.dirty = true;
            }
            Command::Stop(agent_id) => {
                self.rpc
                    .request(json!({"type":"cancel_agent_request","agentId":agent_id}))
                    .await?;
                self.dirty = true;
            }
            Command::Providers(cwd) => self.providers(Some(&cwd)).await?,
            Command::Configure {
                agent_id,
                provider,
                field,
                value,
            } => {
                let (kind, key) = match field.as_str() {
                    "model" => ("set_agent_model_request", "modelId"),
                    "mode" => ("set_agent_mode_request", "modeId"),
                    "thinking" => ("set_agent_thinking_request", "thinkingOptionId"),
                    _ => bail!("Unknown configuration field"),
                };
                let mut request = json!({"type":kind,"agentId":agent_id});
                request[key] = json!(value);
                if self.info["features"]["providerSwitching"] == true {
                    request["expectedProvider"] = json!(provider);
                }
                let response = self.rpc.request(request).await?;
                if response["payload"]["accepted"] != true {
                    bail!("会话设置未被接受");
                }
                self.sync("after").await?;
            }
            Command::ConfigureOption {
                agent_id,
                provider,
                key,
                value,
            } => {
                let mut request = json!({
                    "type": "agent.config.apply.request",
                    "agentId": agent_id,
                    "config": {
                        "options": {
                            key: value
                        }
                    }
                });
                if self.info["features"]["providerSwitching"] == true {
                    request["expectedProvider"] = json!(provider);
                }
                let response = self.rpc.request(request).await?;
                if response["payload"]["accepted"] != true {
                    bail!("会话选项未被接受");
                }
                self.refresh().await?;
                self.sync("after").await?;
            }
            Command::Rename { agent_id, name } => {
                let r = self
                    .rpc
                    .request(json!({"type":"update_agent_request","agentId":agent_id,"name":name}))
                    .await?;
                if r["payload"]["accepted"] != true {
                    bail!("重命名未被接受");
                }
                self.refresh().await?;
                self.sync("after").await?;
            }
            Command::Archive { agent_id, archived } => {
                self.rpc.request(json!({"type":if archived {"archive_agent_request"}else{"refresh_agent_request"},"agentId":agent_id})).await?;
                self.refresh().await?;
                self.sync("after").await?;
            }
            Command::Share { .. } | Command::CancelShare => bail!("Share must run independently"),
            Command::Permission {
                agent_id,
                request_id,
                response,
            } => {
                // This legacy response is a notification, not a correlated RPC acknowledgement.
                self.rpc
                    .notify(
                        json!({"type":"agent_permission_response","agentId":agent_id,
                    "requestId":request_id,"response":response}),
                    )
                    .await?;
                self.dirty = true;
            }
        }
        Ok(())
    }
    fn upsert_project(&mut self, project: Value) {
        let id = text(&project, "projectId");
        if id.is_empty() {
            return;
        }
        if let Some(old) = Arc::make_mut(&mut self.state.projects)
            .iter_mut()
            .find(|p| text(p, "projectId") == id)
        {
            *old = project;
        } else {
            Arc::make_mut(&mut self.state.projects).push(project);
        }
    }
    fn event(&mut self, message: Value) -> Result<()> {
        let p = &message["payload"];
        if matches!(text(&message, "type"), "agent_update" | "workspace_update")
            && let Some(id) = p["subscriptionId"].as_str()
            && !self
                .directory_subscriptions
                .iter()
                .any(|active| active == id)
            && self.timeline_subscription.as_deref() != Some(id)
        {
            return Ok(());
        }
        match text(&message, "type") {
            "native.disconnected" => bail!("{}", text(&message, "reason")),
            "agent_stream" => {
                if p["event"]["type"] == "attention_required" {
                    self.record_attention(
                        text(p, "agentId"),
                        text(&p["event"], "reason"),
                        text(&p["event"], "timestamp"),
                        p["event"]["shouldNotify"] == true,
                        &p["event"]["notification"],
                    );
                }
                if text(p, "agentId") == self.state.active_agent {
                    self.dirty = true;
                } else if self.subscribed_agents.contains(text(p, "agentId")) {
                    self.dirty_agents.insert(text(p, "agentId").to_string());
                }
            }
            "agent.timeline.replacement" | "agent.timeline.rewind" => {
                if text(p, "agentId") == self.state.active_agent {
                    self.dirty = true;
                    self.reset_next = true;
                } else if self.subscribed_agents.contains(text(p, "agentId")) {
                    let id = text(p, "agentId").to_string();
                    self.dirty_agents.insert(id.clone());
                    self.reset_agents.insert(id);
                }
            }
            "agent_update" => {
                if text(p, "kind") == "remove" {
                    let removed = text(p, "agentId");
                    self.views.remove(removed);
                    self.dirty_agents.remove(removed);
                    self.reset_agents.remove(removed);
                    self.subscribed_agents.remove(removed);
                    self.open_tabs.retain(|id| id != removed);
                    if let Some(dir) = self.cache_dir.clone() {
                        let endpoint = self.endpoint.clone();
                        let agent_id = removed.to_string();
                        tokio::task::spawn_blocking(move || {
                            timeline_cache::remove(&dir, &endpoint, &agent_id);
                        });
                    }
                    Arc::make_mut(&mut self.state.agents).retain(|a| text(a, "id") != removed);
                    if removed == self.state.active_agent {
                        self.clear_active();
                    }
                } else if p["agent"].is_object() {
                    self.upsert_agent(p["agent"].clone());
                }
            }
            "agent_status" => {
                if p["info"].is_object() {
                    self.upsert_agent(p["info"].clone());
                }
            }
            "project.update" => {
                if text(p, "kind") == "remove" {
                    Arc::make_mut(&mut self.state.projects)
                        .retain(|project| project["projectId"] != p["projectId"]);
                    Arc::make_mut(&mut self.state.workspaces)
                        .retain(|workspace| workspace["projectId"] != p["projectId"]);
                } else if p["project"].is_object() {
                    self.upsert_project(p["project"].clone());
                }
            }
            "workspace_update" => {
                if p["workspace"].is_object() {
                    let w = p["workspace"].clone();
                    let workspaces = Arc::make_mut(&mut self.state.workspaces);
                    workspaces.retain(|old| old["id"] != w["id"]);
                    workspaces.push(w);
                } else if text(p, "kind") == "remove" {
                    Arc::make_mut(&mut self.state.workspaces).retain(|w| w["id"] != p["id"]);
                    if p["emptyProject"].is_object() {
                        self.upsert_project(p["emptyProject"].clone());
                    }
                    if let Some(id) = p["removedProjectId"].as_str() {
                        Arc::make_mut(&mut self.state.projects)
                            .retain(|project| text(project, "projectId") != id);
                    }
                }
            }
            "providers_snapshot_update" => {
                let entries = paseo_native_protocol::expand_provider_snapshot(p);
                if !entries.is_empty() {
                    let hash = p["snapshotHash"].as_str().map(str::to_string);
                    let update_cwd = text(p, "cwd").to_string();
                    let entries = Arc::new(entries);
                    self.views
                        .store_models(update_cwd.clone(), hash, entries.clone());
                    if update_cwd == self.views.model_context || self.views.model_context.is_empty()
                    {
                        self.state.providers = entries;
                        self.state.providers_error.clear();
                    }
                } else {
                    self.views.invalidate_models();
                }
            }
            "agent_attention_required" => {
                self.record_attention(
                    text(p, "agentId"),
                    text(p, "reason"),
                    text(p, "timestamp"),
                    p["shouldNotify"] == true,
                    &p["notification"],
                );
            }
            "agent_permission_request" if text(p, "agentId") == self.state.active_agent => {
                self.state
                    .permissions
                    .retain(|r| r["id"] != p["request"]["id"]);
                self.state.permissions.push(p["request"].clone());
            }
            "agent_permission_resolved" if text(p, "agentId") == self.state.active_agent => {
                self.state.permissions.retain(|r| r["id"] != p["requestId"]);
                self.dirty = true;
            }
            _ => {}
        }
        Ok(())
    }
}
fn array(value: &Value, key: &str) -> Vec<Value> {
    value[key].as_array().cloned().unwrap_or_default()
}

async fn priority_command(rpc: &Rpc, command: Command) -> Result<()> {
    match command {
        Command::Stop(agent_id) => {
            let response = rpc
                .request(json!({"type":"cancel_agent_request","agentId":agent_id}))
                .await?;
            if response["payload"]["accepted"] == false || response["payload"]["success"] == false {
                bail!("停止请求被拒绝，请重试");
            }
        }
        Command::Permission {
            agent_id,
            request_id,
            response,
        } => {
            rpc.notify(json!({"type":"agent_permission_response","agentId":agent_id,"requestId":request_id,"response":response})).await?;
        }
        _ => bail!("Unsupported priority command"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use paseo_native_protocol::{session, unwrap_session};
    use tokio_tungstenite::tungstenite::Message;

    async fn fixture(
        initial_agent: &str,
    ) -> (
        Worker,
        mpsc::Receiver<Value>,
        mpsc::Sender<Value>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}/ws", listener.local_addr().unwrap());
        let (record, requests) = mpsc::channel(64);
        let (push, mut pushes) = mpsc::channel::<Value>(16);
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            ws.next().await.unwrap().unwrap();
            ws.send(Message::Text(json!({"type":"status","payload":{"status":"server_info","protocolVersion":1,
                "features":{"workspaceArchiveUndo":true,"workspaceMarkUnread":true,"projectAdd":true,"ownedSubscriptions":true,"explicitEventSubscriptions":true,"providerSwitching":true,"agentForkContext":true,"agentForkContextCursor":true,"nonAgentMessageQueue":true,"agentTimelinePromptIndex":true}}}).to_string().into())).await.unwrap();
            let mut agent = json!({"id":"a","title":"Original","provider":"codex","model":"old","status":"idle","cwd":"/test","workspaceId":"w","pendingPermissions":[]});
            let mut deleted = false;
            let mut workspace_archived = false;
            loop {
                tokio::select! {
                    push=pushes.recv()=>{let Some(push)=push else {break;};
                        if text(&push["payload"],"kind")=="remove" {deleted=true;}
                        if ws.send(Message::Text(session(push).to_string().into())).await.is_err(){break;}
                    },
                    frame=ws.next()=>{
                        let Some(Ok(frame))=frame else {break;};
                        let raw=match frame {Message::Text(s)=>s,Message::Ping(p)=>{let _=ws.send(Message::Pong(p)).await;continue;},_=>continue};
                        let request=unwrap_session(serde_json::from_str(&raw).unwrap());
                        if record.send(request.clone()).await.is_err(){break;}
                        let kind=text(&request,"type");
                        if kind=="agent_permission_response" {continue;}
                        // Keep a share fetch pending to prove the controller can still service events and priority commands.
                        if kind=="fetch_agent_timeline_request" && request["limit"]==100 {continue;}
                        let mut payload=json!({"requestId":request["requestId"],"accepted":true});
                        match kind {
                            "project.list.request"=>payload["projects"]=json!([]),
                            "project.add.request"=>payload["project"]=json!({"projectId":"added","projectDisplayName":"Added","projectRootPath":request["cwd"]}),
                            "fetch_workspaces_request"=>{payload["entries"]=if workspace_archived{json!([])}else{json!([{"id":"w","workspaceDirectory":"/test"}])};payload["subscriptionId"]=json!("workspaces");},
                            "workspace.title.set.request"=>{payload["workspaceId"]=request["workspaceId"].clone();payload["title"]=request["title"].clone();},
                            "workspace.clear_attention.request"|"workspace.mark_unread.request"=>payload["success"]=json!(true),
                            "archive_workspace_request"=>{workspace_archived=true;agent["archivedAt"]=json!("2026-12-18");payload["archivedAt"]=json!("2026-12-18");},
                            "workspace.archive.undo.request"=>{workspace_archived=false;agent["archivedAt"]=Value::Null;},
                            "fetch_agents_request"=>{payload["entries"]=if deleted {json!([])}else{json!([{"agent":agent}])};payload["subscriptionId"]=json!("agents");},
                            "get_providers_snapshot_request"=>payload["entries"]=json!([]),
                            "agent.timeline.list_prompts.request"=>{payload["agentId"]=json!("a");payload["epoch"]=json!("one");payload["prompts"]=json!([{"seq":1,"preview":"First prompt","timestamp":""}]);},
                            "agent.fork_context.request"=>{payload["attachment"]=json!({"type":"text","contextKind":"chat_history","text":"Frozen selected stage"});payload["itemCount"]=json!(3);},
                            "agent.create.request"=>{
                                if request["initialPrompt"]=="reject"{payload["creation"]=json!({"phase":"failed","error":"rejected"});}
                                else {agent["id"]=json!("forked");agent["model"]=request["config"]["model"].clone();payload["agent"]=agent.clone();}
                            },
                            "agent.timeline.set_subscription.request"=>payload["subscriptionId"]=json!("timeline"),
                            "fetch_agent_timeline_request"=>{
                                payload["epoch"]=json!("one");payload["entries"]=json!([]);payload["direction"]=request["direction"].clone();payload["agent"]=agent.clone();
                            },
                            "cancel_agent_request"=>{if request["agentId"]=="reject-stop" {payload["accepted"]=json!(false);}},
                            "set_agent_model_request"=>{
                                if request["modelId"]=="bad" {payload["accepted"]=json!(false);payload["error"]=json!("Model unavailable");}
                                else {agent["model"]=request["modelId"].clone();}
                            },
                            "set_agent_mode_request"=>agent["currentModeId"]=request["modeId"].clone(),
                            "set_agent_thinking_request"=>agent["thinkingOptionId"]=request["thinkingOptionId"].clone(),
                            "update_agent_request"=>agent["title"]=request["name"].clone(),
                            "archive_agent_request"=>agent["archivedAt"]=json!("2026-12-17"),
                            "refresh_agent_request"=>agent["archivedAt"]=Value::Null,
                            _=>{}
                        }
                        if ws.send(Message::Text(session(json!({"type":"response","payload":payload})).to_string().into())).await.is_err(){break;}
                    }
                }
            }
        });
        let worker = start(
            &tokio::runtime::Handle::current(),
            ConnectionConfig {
                endpoint,
                client_id: "test".into(),
                password: String::new(),
                active_agent: initial_agent.into(),
                open_tabs: Vec::new(),
                cache_dir: None,
            },
        );
        (worker, requests, push, server)
    }
    async fn until(worker: &Worker, condition: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let mut updates = worker.updates.clone();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let state = updates.borrow_and_update().clone();
                if condition(&state) {
                    return state;
                }
                updates.changed().await.unwrap();
            }
        })
        .await
        .expect("expected client state")
    }
    async fn request(requests: &mut mpsc::Receiver<Value>, kind: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let r = requests.recv().await.unwrap();
                if text(&r, "type") == kind {
                    return r;
                }
            }
        })
        .await
        .expect("expected wire request")
    }
    #[tokio::test]
    async fn sidebar_actions_target_the_clicked_row_without_changing_the_open_chat() {
        let (worker, mut requests, push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        push.send(json!({"type":"workspace_update","payload":{"workspace":{"id":"other","name":"Other","workspaceDirectory":"/other","status":"done"}}})).await.unwrap();
        until(&worker, |s| s.workspaces.len() == 2).await;
        worker
            .commands
            .send(Command::WorkspaceTitle {
                workspace_id: "other".into(),
                title: " Renamed ".into(),
            })
            .await
            .unwrap();
        let wire = request(&mut requests, "workspace.title.set.request").await;
        assert_eq!(wire["workspaceId"], "other");
        assert_eq!(wire["title"], "Renamed");
        let state = until(&worker, |s| {
            !s.busy
                && s.workspaces
                    .iter()
                    .any(|w| w["id"] == "other" && w["name"] == "Renamed")
        })
        .await;
        assert_eq!(state.active_agent, "a");
        assert_eq!(state.agents[0]["title"], "Original");
        for unread in [true, false] {
            worker
                .commands
                .send(Command::WorkspaceRead {
                    workspace_id: "other".into(),
                    unread,
                })
                .await
                .unwrap();
            let wire = request(
                &mut requests,
                if unread {
                    "workspace.mark_unread.request"
                } else {
                    "workspace.clear_attention.request"
                },
            )
            .await;
            assert_eq!(wire["workspaceId"], "other");
            let state = until(&worker, |s| {
                !s.busy
                    && s.workspaces.iter().any(|w| {
                        w["id"] == "other"
                            && w["status"] == if unread { "attention" } else { "done" }
                    })
            })
            .await;
            assert_eq!(state.active_agent, "a");
        }
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn sidebar_archive_is_acknowledged_before_closing_and_can_be_undone_without_force() {
        let (worker, mut requests, _push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        worker
            .commands
            .send(Command::ArchiveWorkspace("w".into()))
            .await
            .unwrap();
        let wire = request(&mut requests, "archive_workspace_request").await;
        assert_eq!(wire["workspaceId"], "w");
        assert!(wire.get("force").is_none());
        let state = until(&worker, |s| {
            !s.busy && s.archived_workspace.as_deref() == Some("w")
        })
        .await;
        assert!(state.active_agent.is_empty() && state.workspaces.is_empty());
        worker
            .commands
            .send(Command::UndoWorkspaceArchive("w".into()))
            .await
            .unwrap();
        let wire = request(&mut requests, "workspace.archive.undo.request").await;
        assert_eq!(wire["workspaceId"], "w");
        until(&worker, |s| {
            !s.busy && s.archived_workspace.is_none() && s.workspaces.len() == 1
        })
        .await;
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn share_read_failure_is_published_without_blocking_the_chat() {
        let (worker, mut requests, push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        worker
            .commands
            .send(Command::Share {
                base_url: "http://127.0.0.1:9".into(),
                allow_collaboration: false,
            })
            .await
            .unwrap();
        let wire = request(&mut requests, "fetch_agent_timeline_request").await;
        // Bootstrap may have fetched history first.
        let wire = if wire["limit"] == 100 {
            wire
        } else {
            request(&mut requests, "fetch_agent_timeline_request").await
        };
        assert_eq!(wire["limit"], 100);
        push.send(json!({"type":"fetch_agent_timeline_response","payload":{"requestId":wire["requestId"],"error":"private backend error"}})).await.unwrap();
        let state = until(&worker, |s| !s.share_busy && !s.share_error.is_empty()).await;
        assert!(state.error.is_empty() && !state.busy && state.ready);
        assert_eq!(state.share_error, "主机未能读取完整会话记录，请稍后重试");
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn adding_project_does_not_create_an_agent_or_replace_the_active_conversation() {
        let (worker, mut requests, _push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        worker
            .commands
            .send(Command::AddProject {
                path: " /existing ".into(),
                access_code: "".into(),
            })
            .await
            .unwrap();
        let wire = request(&mut requests, "project.add.request").await;
        assert_eq!(wire["cwd"], "/existing");
        assert!(wire.get("accessCode").is_none());
        let state = until(&worker, |s| {
            s.added_project.as_deref() == Some("added") && !s.busy
        })
        .await;
        assert_eq!(state.active_agent, "a");
        assert_eq!(state.agents.len(), 1);
        assert_eq!(state.workspaces.len(), 1);
        assert_eq!(state.projects[0]["projectRootPath"], "/existing");
        assert!(
            !std::iter::from_fn(|| requests.try_recv().ok()).any(|r| matches!(
                text(&r, "type"),
                "agent.create.request" | "workspace.create.request"
            ))
        );
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn project_updates_publish_without_requiring_conversation_changes() {
        let (worker, _requests, push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        push.send(json!({"type":"project.update","payload":{"kind":"upsert","project":{"projectId":"p","projectDisplayName":"Project"}}})).await.unwrap();
        let state = until(&worker, |s| s.projects.len() == 1).await;
        assert_eq!(state.projects[0]["projectDisplayName"], "Project");
        push.send(json!({"type":"project.update","payload":{"kind":"upsert","project":{"projectId":"p","projectDisplayName":"Renamed"}}})).await.unwrap();
        until(&worker, |s| {
            s.projects[0]["projectDisplayName"] == "Renamed"
        })
        .await;
        push.send(json!({"type":"project.update","payload":{"kind":"remove","projectId":"p"}}))
            .await
            .unwrap();
        let state = until(&worker, |s| s.projects.is_empty()).await;
        assert!(state.ready && state.connected);
        assert_eq!(state.active_agent, "a");
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn missing_saved_agent_does_not_prevent_connecting() {
        let (worker, mut requests, _push, server) = fixture("missing").await;
        let state = until(&worker, |s| s.ready).await;
        assert!(state.active_agent.is_empty());
        assert!(state.error.is_empty());
        let wire = request(&mut requests, "fetch_agents_request").await;
        assert_eq!(wire["filter"]["includeArchived"], true);
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn preparing_a_fork_only_exports_and_submission_uses_the_frozen_context() {
        let (worker, mut requests, _push, server) = fixture("a").await;
        until(&worker, |s| s.ready && s.active_agent == "a").await;
        worker
            .commands
            .send(Command::PrepareFork {
                request_id: "failed-preparation".into(),
                agent_id: "missing".into(),
                boundary: None,
                boundary_message_id: None,
            })
            .await
            .unwrap();
        let failed = until(&worker, |s| {
            s.failed_fork
                .as_ref()
                .is_some_and(|(id, _)| id == "failed-preparation")
        })
        .await;
        assert!(!failed.busy);
        assert!(failed.prepared_fork.is_none());
        let boundary = paseo_native_protocol::Cursor {
            epoch: "one".into(),
            seq: 42,
        };
        worker
            .commands
            .send(Command::PrepareFork {
                request_id: "prepare".into(),
                agent_id: "a".into(),
                boundary: Some(boundary.clone()),
                boundary_message_id: Some("message-42".into()),
            })
            .await
            .unwrap();
        let prepared = until(&worker, |s| {
            !s.busy
                && s.prepared_fork
                    .as_ref()
                    .is_some_and(|f| f.request_id == "prepare")
        })
        .await
        .prepared_fork
        .unwrap();
        let wire = request(&mut requests, "agent.fork_context.request").await;
        assert_eq!(
            worker.updates.borrow().failed_fork.as_ref().unwrap().0,
            "failed-preparation"
        );
        assert_eq!(wire["boundaryCursor"], json!(boundary));
        assert_eq!(wire["boundaryMessageId"], "message-42");
        assert_eq!(worker.updates.borrow().active_agent, "a");
        assert_eq!(worker.updates.borrow().agents.len(), 1);
        while let Ok(wire) = requests.try_recv() {
            assert!(!matches!(
                text(&wire, "type"),
                "agent.create.request" | "workspace.create.request"
            ));
        }
        let make_request = |prompt: &str, key: &str| crate::ForkRequest {
            agent_id: "a".into(),
            boundary: None,
            new_workspace: false,
            worktree: false,
            branch: String::new(),
            prompt: prompt.into(),
            model: "draft-model".into(),
            mode: "plan".into(),
            thinking: "high".into(),
            idempotency_key: key.into(),
            message_id: "new-message".into(),
        };
        worker
            .commands
            .send(Command::SubmitDraft {
                images: Vec::new(),
                draft_id: "draft".into(),
                request: Box::new(make_request("reject", "failed-key")),
                source: prepared.source.clone(),
                workspace: prepared.workspace.clone(),
                attachment: Some(prepared.attachment.clone()),
            })
            .await
            .unwrap();
        let failed = until(&worker, |s| !s.busy && s.error.contains("rejected")).await;
        assert_eq!(failed.rejected_draft.as_deref(), Some("draft"));
        assert!(failed.submitted_draft.is_none());
        assert_eq!(failed.active_agent, "a");
        let rejected = request(&mut requests, "agent.create.request").await;
        assert_eq!(rejected["initialPrompt"], "reject");
        worker
            .commands
            .send(Command::SubmitDraft {
                images: Vec::new(),
                draft_id: "draft".into(),
                request: Box::new(make_request("Continue normally", "new-key")),
                source: prepared.source,
                workspace: prepared.workspace,
                attachment: Some(prepared.attachment.clone()),
            })
            .await
            .unwrap();
        until(&worker, |s| {
            !s.busy && s.submitted_draft.as_deref() == Some("draft")
        })
        .await;
        let submitted = request(&mut requests, "agent.create.request").await;
        assert_eq!(submitted["attachments"], json!([prepared.attachment]));
        assert_eq!(submitted["initialPrompt"], "Continue normally");
        assert_eq!(submitted["config"]["model"], "draft-model");
        assert_eq!(submitted["idempotencyKey"], "new-key");
        while let Ok(wire) = requests.try_recv() {
            assert_ne!(text(&wire, "type"), "agent.fork_context.request");
        }
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn slow_share_allows_stop_permissions_and_remote_deletion() {
        let (worker, mut requests, push, server) = fixture("a").await;
        until(&worker, |s| s.ready && s.active_agent == "a").await;
        worker
            .commands
            .send(Command::Share {
                base_url: "http://127.0.0.1".into(),
                allow_collaboration: false,
            })
            .await
            .unwrap();
        request(&mut requests, "fetch_agent_timeline_request").await; // initial history
        let share = request(&mut requests, "fetch_agent_timeline_request").await;
        assert_eq!(share["limit"], 100);
        let state = until(&worker, |s| s.share_busy).await;
        assert!(!state.busy);
        worker
            .priority
            .send(Command::Stop("a".into()))
            .await
            .unwrap();
        assert_eq!(
            request(&mut requests, "cancel_agent_request").await["agentId"],
            "a"
        );
        worker
            .priority
            .send(Command::Permission {
                agent_id: "a".into(),
                request_id: "p".into(),
                response: json!({"behavior":"allow"}),
            })
            .await
            .unwrap();
        assert_eq!(
            request(&mut requests, "agent_permission_response").await["requestId"],
            "p"
        );
        push.send(json!({"type":"agent_update","payload":{"kind":"remove","agentId":"a"}}))
            .await
            .unwrap();
        let state = until(&worker, |s| s.active_agent.is_empty()).await;
        assert!(state.ready && state.connected);
        assert!(state.permissions.is_empty());
        assert!(state.timeline.entries.is_empty());
        worker.commands.send(Command::CancelShare).await.unwrap();
        let state = until(&worker, |s| !s.share_busy).await;
        assert!(state.ready && state.share.is_none());
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn existing_agent_settings_are_acknowledged_and_errors_preserve_connection() {
        let (worker, mut requests, _push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        for (field, value, key) in [
            ("model", "new", "model"),
            ("mode", "plan", "currentModeId"),
            ("thinking", "high", "thinkingOptionId"),
        ] {
            worker
                .commands
                .send(Command::Configure {
                    agent_id: "a".into(),
                    provider: "codex".into(),
                    field: field.into(),
                    value: Some(value.into()),
                })
                .await
                .unwrap();
            let state = until(&worker, |s| {
                !s.busy && s.agents.iter().any(|a| a[key] == value)
            })
            .await;
            assert!(state.ready);
        }
        let wire = request(&mut requests, "set_agent_model_request").await;
        assert_eq!(wire["expectedProvider"], "codex");
        worker
            .commands
            .send(Command::Configure {
                agent_id: "a".into(),
                provider: "codex".into(),
                field: "model".into(),
                value: Some("bad".into()),
            })
            .await
            .unwrap();
        let state = until(&worker, |s| {
            !s.busy && s.error.contains("Model unavailable")
        })
        .await;
        assert!(state.ready && state.connected);
        assert_eq!(state.agents[0]["model"], "new");
        worker
            .commands
            .send(Command::Rename {
                agent_id: "a".into(),
                name: "Renamed".into(),
            })
            .await
            .unwrap();
        until(&worker, |s| !s.busy && s.agents[0]["title"] == "Renamed").await;
        worker
            .commands
            .send(Command::Archive {
                agent_id: "a".into(),
                archived: true,
            })
            .await
            .unwrap();
        until(&worker, |s| {
            !s.busy && s.agents[0]["archivedAt"].is_string()
        })
        .await;
        worker
            .commands
            .send(Command::Archive {
                agent_id: "a".into(),
                archived: false,
            })
            .await
            .unwrap();
        until(&worker, |s| !s.busy && s.agents[0]["archivedAt"].is_null()).await;
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn attention_events_are_forwarded_once_with_notification_details() {
        let (worker, _requests, push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        push.send(json!({
            "type": "agent_attention_required",
            "payload": {
                "agentId": "a",
                "reason": "finished",
                "timestamp": "2026-12-21T12:00:00.000Z",
                "shouldNotify": true,
                "notification": {
                    "title": "Agent finished",
                    "body": "Done",
                    "data": {"agentId": "a", "reason": "finished"}
                }
            }
        }))
        .await
        .unwrap();
        let state = until(&worker, |s| s.attention.is_some()).await;
        let attention = state.attention.expect("attention event");
        assert_eq!(attention.agent_id, "a");
        assert_eq!(attention.timestamp, "2026-12-21T12:00:00.000Z");
        assert_eq!(attention.body, "Done");
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn screenshot_only_send_encodes_png_and_missing_image_never_sends_a_partial_message() {
        let (worker, mut requests, _push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        let directory = std::env::temp_dir().join(format!("paseo-send-image-{}", Uuid::new_v4()));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let attachment = crate::images::import_image(png.get_ref(), &directory).unwrap();
        worker
            .commands
            .send(Command::Send {
                text: String::new(),
                message_id: "image-only".into(),
                behavior: SendBehavior::Interrupt,
                images: vec![attachment.clone()],
                attachments: Vec::new(),
            })
            .await
            .unwrap();
        until(&worker, |s| {
            !s.busy && s.sent_message.as_deref() == Some("image-only")
        })
        .await;
        let wire = request(&mut requests, "send_agent_message_request").await;
        assert_eq!(wire["agentId"], "a");
        assert_eq!(wire["text"], "");
        assert_eq!(
            wire["images"],
            json!(crate::images::encode(std::slice::from_ref(&attachment)).unwrap())
        );
        std::fs::remove_file(&attachment.path).unwrap();
        worker
            .commands
            .send(Command::Send {
                text: "do not send without image".into(),
                message_id: "missing".into(),
                behavior: SendBehavior::Interrupt,
                images: vec![attachment],
                attachments: Vec::new(),
            })
            .await
            .unwrap();
        until(&worker, |s| !s.busy && s.error.contains("附件丢失")).await;
        while let Ok(wire) = requests.try_recv() {
            assert_ne!(wire["messageId"], "missing");
        }
        assert_eq!(
            worker.updates.borrow().sent_message.as_deref(),
            Some("image-only")
        );
        std::fs::remove_dir(directory).unwrap();
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn stop_acknowledgement_wakes_ui_even_without_agent_events_and_rejection_can_retry() {
        let (worker, mut requests, _push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        worker
            .priority
            .send(Command::Stop("a".into()))
            .await
            .unwrap();
        let state = until(&worker, |s| s.stop_completed == 1).await;
        assert_eq!(state.stop_agent, "a");
        assert_eq!(state.active_agent, "a");
        assert_eq!(
            request(&mut requests, "cancel_agent_request").await["agentId"],
            "a"
        );
        worker
            .priority
            .send(Command::Stop("reject-stop".into()))
            .await
            .unwrap();
        let state = until(&worker, |s| s.stop_completed == 2).await;
        assert_eq!(state.stop_agent, "reject-stop");
        assert!(state.error.contains("被拒绝"));
        assert!(state.ready);
        worker
            .priority
            .send(Command::Stop("a".into()))
            .await
            .unwrap();
        until(&worker, |s| s.stop_completed == 3 && s.stop_agent == "a").await;
        drop(worker);
        server.abort();
    }
    #[tokio::test]
    async fn selected_send_behavior_reaches_daemon_and_outline_is_read_only() {
        let (worker, mut requests, _push, server) = fixture("a").await;
        until(&worker, |s| s.ready).await;
        for (i, behavior) in [
            SendBehavior::Queue,
            SendBehavior::Steer,
            SendBehavior::Interrupt,
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("send-{i}");
            worker
                .commands
                .send(Command::Send {
                    images: Vec::new(),
                    attachments: Vec::new(),
                    text: "test".into(),
                    message_id: id.clone(),
                    behavior,
                })
                .await
                .unwrap();
            let state = until(&worker, |s| s.sent_message.as_ref() == Some(&id) && !s.busy).await;
            assert!(state.error.is_empty());
            let wire = request(&mut requests, "send_agent_message_request").await;
            assert_eq!(wire["activeTurnBehavior"], json!(behavior));
        }
        worker.commands.send(Command::Outline).await.unwrap();
        let state = until(&worker, |s| s.outline["agentId"] == "a" && !s.busy).await;
        assert_eq!(state.outline["prompts"][0]["preview"], "First prompt");
        let wire = request(&mut requests, "agent.timeline.list_prompts.request").await;
        assert_eq!(wire["agentId"], "a");
        drop(worker);
        server.abort();
    }
}
