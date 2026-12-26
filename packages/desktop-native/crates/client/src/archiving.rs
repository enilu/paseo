use super::*;
use futures_util::StreamExt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArchiveOutcome {
    Archived,
    Canceled,
    Failed(String),
    Unconfirmed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveResult {
    pub sequence: u64,
    pub workspace_id: String,
    pub agent_ids: Vec<String>,
    pub outcome: ArchiveOutcome,
    pub notice: Option<String>,
}

pub(super) struct PendingArchive {
    workspace: Value,
    index: usize,
    agent_ids: Vec<String>,
}

pub(super) enum ArchiveEvent {
    Finished(String, Result<Value>),
    Reconciled(String, u64, Vec<Value>),
}

impl Session {
    pub(super) fn begin_archive(
        &mut self,
        workspace_id: String,
        events: &mpsc::Sender<ArchiveEvent>,
        tasks: &mut tokio::task::JoinSet<()>,
    ) {
        if self.archives.contains_key(&workspace_id) {
            return;
        }
        let Some((index, workspace)) = self
            .state
            .workspaces
            .iter()
            .enumerate()
            .find(|(_, w)| text(w, "id") == workspace_id)
        else {
            self.state.error = "会话已不在当前列表，请刷新后再试。".into();
            return;
        };
        let agent_ids = self
            .state
            .agents
            .iter()
            .filter(|a| text(a, "workspaceId") == workspace_id)
            .map(|a| text(a, "id").to_string())
            .collect();
        self.archives.insert(
            workspace_id.clone(),
            PendingArchive {
                workspace: workspace.clone(),
                index,
                agent_ids,
            },
        );
        Arc::make_mut(&mut self.state.archiving_workspaces).insert(workspace_id.clone());
        self.state.archived_workspace = None;
        self.state.error.clear();
        let rpc = self.rpc.clone();
        let events = events.clone();
        tasks.spawn(async move {
            let response = rpc
                .request_with_timeout(
                    json!({"type":"archive_workspace_request","workspaceId":workspace_id}),
                    Duration::from_secs(180),
                )
                .await;
            let _ = events
                .send(ArchiveEvent::Finished(workspace_id, response))
                .await;
        });
    }

    pub(super) fn finish_archive(
        &mut self,
        workspace_id: String,
        result: Result<Value>,
        events: &mpsc::Sender<ArchiveEvent>,
        tasks: &mut tokio::task::JoinSet<()>,
    ) {
        let Some(backup) = self.archives.remove(&workspace_id) else {
            return;
        };
        Arc::make_mut(&mut self.state.archiving_workspaces).remove(&workspace_id);
        let notice = result
            .as_ref()
            .ok()
            .and_then(|response| response["payload"]["directoryLeftBehind"]["reason"].as_str())
            .map(|reason| format!("会话已归档，独立目录已保留：{reason}"));
        let outcome = match result {
            Ok(response) if response["payload"]["canceled"] == true => ArchiveOutcome::Canceled,
            Ok(response) if response["payload"]["archivedAt"].is_string() => {
                ArchiveOutcome::Archived
            }
            Ok(_) => ArchiveOutcome::Unconfirmed("主机未确认归档结果，请刷新核对后再试。".into()),
            Err(error)
                if error
                    .downcast_ref::<crate::transport::DaemonError>()
                    .is_some_and(|e| e.0["canceled"] == true) =>
            {
                ArchiveOutcome::Canceled
            }
            Err(error)
                if error
                    .downcast_ref::<crate::transport::DaemonError>()
                    .is_some() =>
            {
                ArchiveOutcome::Failed(error.to_string())
            }
            Err(error) => ArchiveOutcome::Unconfirmed(error.to_string()),
        };
        if outcome == ArchiveOutcome::Archived {
            Arc::make_mut(&mut self.state.workspaces).retain(|w| text(w, "id") != workspace_id);
            if backup.agent_ids.contains(&self.state.active_agent) {
                self.clear_active();
            }
            self.open_tabs.retain(|id| !backup.agent_ids.contains(id));
            self.state.archived_workspace = Some(workspace_id.clone());
        } else {
            if !self
                .state
                .workspaces
                .iter()
                .any(|w| text(w, "id") == workspace_id)
            {
                let workspaces = Arc::make_mut(&mut self.state.workspaces);
                workspaces.insert(backup.index.min(workspaces.len()), backup.workspace.clone());
            }
            let name = text(&backup.workspace, "name");
            self.state.error = match &outcome {
                ArchiveOutcome::Canceled => format!("“{name}”的归档已取消，会话已恢复。"),
                ArchiveOutcome::Failed(error) => {
                    format!("归档“{name}”失败，已恢复列表显示：{error}")
                }
                ArchiveOutcome::Unconfirmed(error) => {
                    format!("“{name}”的归档结果尚未确认，已恢复列表显示，请核对主机状态：{error}")
                }
                ArchiveOutcome::Archived => unreachable!(),
            };
        }
        let sequence = self
            .state
            .archive_results
            .last()
            .map_or(1, |r| r.sequence + 1);
        let results = Arc::make_mut(&mut self.state.archive_results);
        results.push(ArchiveResult {
            sequence,
            workspace_id: workspace_id.clone(),
            agent_ids: backup.agent_ids.clone(),
            outcome,
            notice,
        });
        if results.len() > 64 {
            results.remove(0);
        }
        // Reconcile only affected agent records, independently of the archive acknowledgement.
        let rpc = self.rpc.clone();
        let events = events.clone();
        tasks.spawn(async move {
            let agents = futures_util::stream::iter(backup.agent_ids)
                .map(|id| {
                    let rpc = rpc.clone();
                    async move {
                        rpc.request_read(
                            json!({"type":"fetch_agent_request","agentId":id}),
                            Duration::from_secs(20),
                        )
                        .await
                        .ok()
                        .and_then(|r| {
                            r["payload"]["agent"]
                                .is_object()
                                .then(|| r["payload"]["agent"].clone())
                        })
                    }
                })
                .buffer_unordered(4)
                .filter_map(|agent| async move { agent })
                .collect()
                .await;
            let _ = events
                .send(ArchiveEvent::Reconciled(workspace_id, sequence, agents))
                .await;
        });
    }

    pub(super) fn archive_event(
        &mut self,
        event: ArchiveEvent,
        events: &mpsc::Sender<ArchiveEvent>,
        tasks: &mut tokio::task::JoinSet<()>,
    ) {
        match event {
            ArchiveEvent::Finished(id, result) => self.finish_archive(id, result, events, tasks),
            ArchiveEvent::Reconciled(id, sequence, agents) => {
                if self.archives.contains_key(&id)
                    || !self
                        .state
                        .archive_results
                        .iter()
                        .rev()
                        .find(|r| r.workspace_id == id)
                        .is_some_and(|r| {
                            r.sequence == sequence
                                && (r.outcome != ArchiveOutcome::Archived
                                    || !self.state.workspaces.iter().any(|w| text(w, "id") == id))
                        })
                {
                    return;
                }
                for agent in agents {
                    self.upsert_agent(agent);
                }
            }
        }
    }

    pub(super) fn fail_archives(&mut self, reason: &str) {
        let (events, _) = mpsc::channel(1);
        let mut tasks = tokio::task::JoinSet::new();
        for id in self.archives.keys().cloned().collect::<Vec<_>>() {
            self.finish_archive(
                id,
                Err(anyhow::anyhow!(reason.to_string())),
                &events,
                &mut tasks,
            );
        }
        // Dropping this set cancels reconciliation on the old connection; reconnect does authoritative reads.
    }

    pub(super) fn preserve_pending_directory(
        &self,
        workspaces: &mut Vec<Value>,
        agents: &mut Vec<Value>,
    ) {
        for (id, pending) in &self.archives {
            if !workspaces.iter().any(|w| text(w, "id") == id) {
                workspaces.push(pending.workspace.clone());
            }
            agents.retain(|a| !pending.agent_ids.iter().any(|id| text(a, "id") == id));
            agents.extend(
                self.state
                    .agents
                    .iter()
                    .filter(|a| pending.agent_ids.iter().any(|id| text(a, "id") == id))
                    .cloned(),
            );
        }
    }

    pub(super) fn agent_is_archiving(&self, id: &str) -> bool {
        self.archives
            .values()
            .any(|pending| pending.agent_ids.iter().any(|agent| agent == id))
    }
}
