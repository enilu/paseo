//! Read-only by default. --exercise mutates only the explicitly supplied test workspace.
use anyhow::{Context, Result, ensure};
use paseo_native_client::{Command, ConnectionConfig, Snapshot, start};
use paseo_native_protocol::{Value, json, text};
use std::time::Duration;
use tokio::sync::watch;
use uuid::Uuid;

async fn wait(
    updates: &mut watch::Receiver<Snapshot>,
    predicate: impl Fn(&Snapshot) -> bool,
) -> Result<Snapshot> {
    tokio::time::timeout(Duration::from_secs(35), async {
        loop {
            let state = updates.borrow_and_update().clone();
            if !state.error.is_empty() {
                anyhow::bail!("{}", state.error);
            }
            if !state.share_error.is_empty() {
                anyhow::bail!("{}", state.share_error);
            }
            if predicate(&state) {
                return Ok(state);
            }
            updates.changed().await.context("Worker stopped")?;
        }
    })
    .await
    .context("Probe timed out")?
}
#[tokio::main]
async fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let get = |flag: &str| {
        args.iter()
            .position(|s| s == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let endpoint = get("--endpoint")
        .context("Usage: probe --endpoint ws://localhost:port/ws [--exercise --workspace ID]")?;
    let worker = start(
        &tokio::runtime::Handle::current(),
        ConnectionConfig {
            endpoint,
            client_id: Uuid::new_v4().to_string(),
            active_agent: String::new(),
            password: std::env::var("PASEO_NATIVE_PASSWORD").unwrap_or_default(),
            open_tabs: Vec::new(),
            cache_dir: None,
        },
    );
    let mut updates = worker.updates.clone();
    let state = wait(&mut updates, |s| s.ready).await?;
    println!(
        "connected: {} projects, {} workspaces, {} agents, {} providers",
        state.projects.len(),
        state.workspaces.len(),
        state.agents.len(),
        state.providers.len()
    );
    if !args.iter().any(|s| s == "--exercise") {
        return Ok(());
    }
    let workspace_id =
        get("--workspace").context("--exercise requires an explicit --workspace ID")?;
    let workspace = state
        .workspaces
        .iter()
        .find(|w| text(w, "id") == workspace_id)
        .context("Test workspace not found")?
        .clone();
    let provider = get("--provider").unwrap_or_else(|| "claude".into());
    if args.iter().any(|s| s == "--sidebar-exercise") {
        let workspace_count = state.workspaces.len();
        let agent_count = state.agents.len();
        worker
            .commands
            .send(Command::AddProject {
                path: text(&workspace, "workspaceDirectory").into(),
                access_code: String::new(),
            })
            .await?;
        let added = wait(&mut updates, |s| s.added_project.is_some() && !s.busy).await?;
        ensure!(
            added.workspaces.len() == workspace_count && added.agents.len() == agent_count,
            "Adding a project unexpectedly created a conversation"
        );
        println!("PASS add existing project without creating workspace/agent");
        for pinned in [true, false] {
            worker
                .commands
                .send(Command::PinWorkspace {
                    workspace_id: workspace_id.clone(),
                    pinned,
                })
                .await?;
            wait(&mut updates, |s| {
                !s.busy
                    && s.workspaces.iter().any(|w| {
                        text(w, "id") == workspace_id && w["pinnedAt"].is_string() == pinned
                    })
            })
            .await?;
        }
        let key = Uuid::new_v4().to_string();
        worker
            .commands
            .send(Command::CreateWorkspace {
                path: text(&workspace, "workspaceDirectory").into(),
                provider: provider.clone(),
                idempotency_key: key.clone(),
            })
            .await?;
        let created = wait(&mut updates, |s| {
            !s.busy
                && !s.active_agent.is_empty()
                && s.agents
                    .iter()
                    .any(|a| text(a, "id") == s.active_agent && a["workspaceId"] != workspace_id)
        })
        .await?;
        let created_agent = created.active_agent;
        let count = created.workspaces.len();
        updates.borrow_and_update();
        worker
            .commands
            .send(Command::CreateWorkspace {
                path: text(&workspace, "workspaceDirectory").into(),
                provider: provider.clone(),
                idempotency_key: key,
            })
            .await?;
        updates.changed().await?;
        let retried = wait(&mut updates, |s| !s.busy && s.active_agent == created_agent).await?;
        ensure!(
            retried.workspaces.len() == count,
            "Retry duplicated workspace"
        );
        println!("PASS daemon pin/unpin and new workspace with idempotent retry");
    }
    worker
        .commands
        .send(Command::Create {
            workspace,
            provider,
            model: String::new(),
            mode: "default".into(),
            thinking: String::new(),
        })
        .await?;
    let state = wait(&mut updates, |s| {
        !s.busy
            && s.agents
                .iter()
                .any(|a| text(a, "id") == s.active_agent && a["workspaceId"] == workspace_id)
    })
    .await?;
    let agent = state.active_agent.clone();
    let message_id = Uuid::new_v4().to_string();
    worker
        .commands
        .send(Command::Send {
            images: Vec::new(),
            attachments: Vec::new(),
            text: "echo hello".into(),
            message_id: message_id.clone(),
            behavior: Default::default(),
        })
        .await?;
    let state = wait(&mut updates, |s| !s.permissions.is_empty()).await?;
    let request = state.permissions[0].clone();
    let mut response = json!({"behavior":"allow"});
    if text(&request, "kind") == "question" {
        let questions = request["input"]["questions"]
            .as_array()
            .context("Missing test questions")?;
        let mut answers = serde_json::Map::new();
        for q in questions {
            answers.insert(text(q, "header").to_string(), json!("Rust"));
        }
        let mut input = request["input"].clone();
        input["answers"] = Value::Object(answers);
        response["updatedInput"] = input;
    }
    worker
        .commands
        .send(Command::Permission {
            agent_id: agent.clone(),
            request_id: text(&request, "id").into(),
            response,
        })
        .await?;
    let state = wait(&mut updates, |s| {
        s.permissions.is_empty()
            && s.timeline
                .entries
                .iter()
                .any(|e| text(&e.item, "type") == "assistant_message")
    })
    .await?;
    ensure!(
        state.sent_message.as_deref() == Some(&message_id),
        "send acknowledgement missing"
    );
    ensure!(
        state
            .timeline
            .entries
            .iter()
            .any(|e| text(&e.item, "type") == "user_message"),
        "user message missing"
    );
    ensure!(
        state
            .timeline
            .entries
            .iter()
            .any(|e| text(&e.item, "type") == "tool_call"),
        "tool missing"
    );
    println!(
        "PASS create/send/permission/tool/history: {} rows",
        state.timeline.entries.len()
    );
    if args.iter().any(|s| s == "--fork-exercise") {
        ensure!(
            state.can_fork && state.can_fork_at_message,
            "Host does not support fork contexts"
        );
        let source_workspace = state
            .agents
            .iter()
            .find(|a| text(a, "id") == agent)
            .context("Source missing")?["workspaceId"]
            .clone();
        let variants = if args.iter().any(|s| s == "--worktree-exercise") {
            vec![(false, false), (true, false), (true, true)]
        } else {
            vec![(false, false), (true, false)]
        };
        for (new_workspace, worktree) in variants {
            worker.commands.send(Command::Open(agent.clone())).await?;
            wait(&mut updates, |s| s.active_agent == agent && !s.busy).await?;
            let before_count = updates.borrow().agents.len();
            let request_id = Uuid::new_v4().to_string();
            worker
                .commands
                .send(Command::PrepareFork {
                    request_id: request_id.clone(),
                    agent_id: agent.clone(),
                    boundary: state.timeline.end.clone(),
                    boundary_message_id: None,
                })
                .await?;
            let prepared = wait(&mut updates, |s| {
                !s.busy
                    && s.prepared_fork
                        .as_ref()
                        .is_some_and(|f| f.request_id == request_id)
            })
            .await?
            .prepared_fork
            .context("Prepared context missing")?;
            ensure!(
                updates.borrow().agents.len() == before_count,
                "Preparing a fork created an agent"
            );
            worker
                .commands
                .send(Command::SubmitDraft {
                    images: Vec::new(),
                    draft_id: request_id,
                    source: prepared.source,
                    workspace: prepared.workspace,
                    attachment: Some(prepared.attachment),
                    request: Box::new(paseo_native_client::ForkRequest {
                        agent_id: agent.clone(),
                        boundary: None,
                        new_workspace,
                        worktree,
                        branch: String::new(),
                        prompt: "Continue reviewing the fork in isolation.".into(),
                        model: String::new(),
                        mode: "default".into(),
                        thinking: String::new(),
                        idempotency_key: Uuid::new_v4().to_string(),
                        message_id: Uuid::new_v4().to_string(),
                    }),
                })
                .await?;
            let fork = wait(&mut updates, |s| {
                !s.busy && s.active_agent != agent && s.agents.len() > before_count
            })
            .await?;
            let fork_agent = fork
                .agents
                .iter()
                .find(|a| text(a, "id") == fork.active_agent)
                .context("Fork agent missing")?;
            ensure!(
                (fork_agent["workspaceId"] != source_workspace) == new_workspace,
                "Fork target workspace mismatch"
            );
            if worktree {
                let target = fork
                    .workspaces
                    .iter()
                    .find(|w| w["id"] == fork_agent["workspaceId"])
                    .context("Fork workspace missing")?;
                let original = fork
                    .workspaces
                    .iter()
                    .find(|w| w["id"] == source_workspace)
                    .context("Original workspace missing")?;
                ensure!(
                    target["workspaceDirectory"] != original["workspaceDirectory"],
                    "Worktree did not isolate files"
                );
                println!("PASS Git worktree uses a distinct directory");
            }
            ensure!(
                fork.agents.iter().any(|a| text(a, "id") == agent),
                "Source agent disappeared"
            );
            wait(&mut updates, |s| !s.timeline.entries.is_empty()).await?;
        }
        worker.commands.send(Command::Open(agent.clone())).await?;
        let source = wait(&mut updates, |s| s.active_agent == agent && !s.busy).await?;
        ensure!(
            source.timeline.entries.len() == state.timeline.entries.len(),
            "Fork changed source history"
        );
        println!("PASS bounded fork in same workspace / new workspace; source history unchanged");
    }
    if args.iter().any(|s| s == "--settings-exercise") {
        let provider = state
            .agents
            .iter()
            .find(|a| text(a, "id") == agent)
            .map(|a| text(a, "provider"))
            .context("Agent missing")?
            .to_string();
        let model = state
            .providers
            .iter()
            .find(|p| text(p, "provider") == provider)
            .and_then(|p| p["models"].as_array())
            .and_then(|ms| ms.last())
            .map(|m| text(m, "id").to_string())
            .context("Models missing")?;
        for (field, value, key) in [
            ("model", model.as_str(), "model"),
            ("thinking", "high", "thinkingOptionId"),
            ("mode", "always-ask", "currentModeId"),
        ] {
            worker
                .commands
                .send(Command::Configure {
                    agent_id: agent.clone(),
                    provider: provider.clone(),
                    field: field.into(),
                    value: Some(value.into()),
                })
                .await?;
            wait(&mut updates, |s| {
                !s.busy
                    && s.agents
                        .iter()
                        .any(|a| text(a, "id") == agent && a[key] == value)
            })
            .await?;
        }
        worker
            .commands
            .send(Command::Rename {
                agent_id: agent.clone(),
                name: "Native settings integration".into(),
            })
            .await?;
        wait(&mut updates, |s| {
            !s.busy
                && s.agents
                    .iter()
                    .any(|a| text(a, "id") == agent && a["title"] == "Native settings integration")
        })
        .await?;
        worker
            .commands
            .send(Command::Archive {
                agent_id: agent.clone(),
                archived: true,
            })
            .await?;
        wait(&mut updates, |s| {
            !s.busy
                && s.agents
                    .iter()
                    .any(|a| text(a, "id") == agent && a["archivedAt"].is_string())
        })
        .await?;
        worker
            .commands
            .send(Command::Archive {
                agent_id: agent.clone(),
                archived: false,
            })
            .await?;
        wait(&mut updates, |s| {
            !s.busy
                && s.agents
                    .iter()
                    .any(|a| text(a, "id") == agent && a["archivedAt"].is_null())
        })
        .await?;
        println!("PASS model/thinking/mode/rename/archive/restore");
    }
    if args.iter().any(|s| s == "--sidebar-menu-exercise") {
        let before = updates.borrow().active_agent.clone();
        worker
            .commands
            .send(Command::WorkspaceTitle {
                workspace_id: workspace_id.clone(),
                title: "Native sidebar title".into(),
            })
            .await?;
        let renamed = wait(&mut updates, |s| {
            !s.busy
                && s.workspaces
                    .iter()
                    .any(|w| text(w, "id") == workspace_id && w["name"] == "Native sidebar title")
        })
        .await?;
        ensure!(
            renamed.active_agent == before,
            "Renaming sidebar row changed active agent"
        );
        for unread in [true, false] {
            worker
                .commands
                .send(Command::WorkspaceRead {
                    workspace_id: workspace_id.clone(),
                    unread,
                })
                .await?;
            wait(&mut updates, |s| {
                !s.busy
                    && s.workspaces.iter().any(|w| {
                        text(w, "id") == workspace_id
                            && w["status"] == if unread { "attention" } else { "done" }
                    })
            })
            .await?;
        }
        worker
            .commands
            .send(Command::ArchiveWorkspace(workspace_id.clone()))
            .await?;
        wait(&mut updates, |s| {
            !s.busy && s.archived_workspace.as_deref() == Some(&workspace_id)
        })
        .await?;
        worker
            .commands
            .send(Command::UndoWorkspaceArchive(workspace_id.clone()))
            .await?;
        wait(&mut updates, |s| {
            !s.busy
                && s.archived_workspace.is_none()
                && s.workspaces.iter().any(|w| text(w, "id") == workspace_id)
        })
        .await?;
        println!("PASS sidebar title/read/unread/archive/undo");
    }
    if let Some(base_url) = get("--share-base") {
        let output = get("--share-output")
            .context("--share-base requires --share-output (links are not printed to logs)")?;
        worker
            .commands
            .send(Command::Share {
                base_url,
                allow_collaboration: args.iter().any(|s| s == "--share-collaboration"),
            })
            .await?;
        let shared = wait(&mut updates, |s| s.share.is_some() && !s.busy).await?;
        let share = shared.share.context("Missing share result")?;
        ensure!(share.agent_id == agent, "share belongs to wrong agent");
        std::fs::write(output, serde_json::to_vec(&share)?)?;
        println!("PASS encrypted share created (link saved to explicit output file)");
    }
    if let Some(path) = get("--disconnect-file") {
        std::fs::write(path, Uuid::new_v4().to_string())?;
        tokio::time::timeout(Duration::from_secs(15), async {
            let mut disconnected = false;
            loop {
                updates.changed().await?;
                let next = updates.borrow_and_update().clone();
                disconnected |= !next.connected;
                if disconnected
                    && next.connected
                    && next.error.is_empty()
                    && !next.timeline.entries.is_empty()
                {
                    ensure!(
                        next.active_agent == agent,
                        "active agent changed after recovery"
                    );
                    ensure!(
                        next.timeline.entries.len() >= state.timeline.entries.len(),
                        "history lost on automatic recovery"
                    );
                    break;
                }
            }
            Ok::<_, anyhow::Error>(())
        })
        .await
        .context("Automatic reconnect timed out")??;
        println!("PASS automatic reconnect after socket loss");
    }
    // Recreate the physical client, then read the same authoritative history.
    drop(worker);
    let endpoint = get("--endpoint").unwrap();
    let worker = start(
        &tokio::runtime::Handle::current(),
        ConnectionConfig {
            endpoint,
            client_id: Uuid::new_v4().to_string(),
            active_agent: String::new(),
            password: std::env::var("PASEO_NATIVE_PASSWORD").unwrap_or_default(),
            open_tabs: Vec::new(),
            cache_dir: None,
        },
    );
    let mut updates = worker.updates.clone();
    wait(&mut updates, |s| s.ready).await?;
    worker.commands.send(Command::Open(agent.clone())).await?;
    let restored = wait(&mut updates, |s| !s.timeline.entries.is_empty() && !s.busy).await?;
    ensure!(
        restored.timeline.entries.len() >= state.timeline.entries.len(),
        "history lost on reconnect"
    );
    println!(
        "PASS reconnect/history: {} rows",
        restored.timeline.entries.len()
    );
    worker
        .commands
        .send(Command::Send {
            images: Vec::new(),
            attachments: Vec::new(),
            text: "echo hello".into(),
            message_id: Uuid::new_v4().to_string(),
            behavior: Default::default(),
        })
        .await?;
    wait(&mut updates, |s| !s.permissions.is_empty()).await?;
    worker.priority.send(Command::Stop(agent.clone())).await?;
    wait(&mut updates, |s| {
        !s.busy
            && s.permissions.is_empty()
            && s.agents
                .iter()
                .find(|a| text(a, "id") == agent)
                .is_some_and(|a| text(a, "status") != "running")
    })
    .await?;
    println!("PASS cancel while waiting for permission");
    Ok(())
}
