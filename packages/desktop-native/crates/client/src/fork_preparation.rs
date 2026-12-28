use super::*;
use crate::forking::{ForkTiming, PreparedFork};

type Completion = Result<PreparedFork>;

impl Session {
    pub(super) fn begin_fork(
        &mut self,
        command: Command,
        tasks: &mut tokio::task::JoinSet<Completion>,
    ) {
        let Command::PrepareFork {
            requested_at,
            request_id,
            agent_id,
            boundary,
            boundary_message_id,
        } = command
        else {
            return;
        };
        if self.state.preparing_fork.is_some() {
            return;
        }
        let captured = (|| -> Result<_> {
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
            Ok((source, workspace, context))
        })();
        let (source, workspace, context) = match captured {
            Ok(value) => value,
            Err(error) => {
                self.state.failed_fork = Some((request_id, error.to_string()));
                return;
            }
        };
        self.state.preparing_fork = Some(request_id.clone());
        self.state.prepared_fork = None;
        self.state.failed_fork = None;
        let rpc = self.rpc.clone();
        tasks.spawn(async move {
            let started = std::time::Instant::now();
            // Match the original client's timeout; a context export is read-only.
            let response = rpc.request_read(context, Duration::from_secs(15)).await?;
            let attachment = response["payload"]["attachment"].clone();
            if attachment["contextKind"] != "chat_history" || text(&attachment, "text").is_empty() {
                bail!("主机没有返回有效的聊天上下文");
            }
            Ok(PreparedFork {
                request_id,
                source,
                workspace,
                attachment,
                item_count: response["payload"]["itemCount"].as_u64().unwrap_or(0),
                timing: ForkTiming {
                    queue_ms: started.duration_since(requested_at).as_secs_f64() * 1000.,
                    export_ms: started.elapsed().as_secs_f64() * 1000.,
                    completed_at: std::time::Instant::now(),
                },
            })
        });
    }

    pub(super) fn finish_fork(
        &mut self,
        result: Option<std::result::Result<Completion, tokio::task::JoinError>>,
    ) {
        let Some(id) = self.state.preparing_fork.take() else {
            return;
        };
        match result {
            Some(Ok(Ok(prepared))) => self.state.prepared_fork = Some(prepared),
            Some(Ok(Err(error))) => {
                self.state.failed_fork = Some((id, format!("分叉准备失败：{error}")))
            }
            _ => self.state.failed_fork = Some((id, "分叉准备任务已中断，请重试。".into())),
        }
    }
}
