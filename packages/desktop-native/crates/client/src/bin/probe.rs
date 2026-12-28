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

async fn observe(
    updates: &mut watch::Receiver<Snapshot>,
    predicate: impl Fn(&Snapshot) -> bool,
) -> Result<Snapshot> {
    tokio::time::timeout(Duration::from_secs(35), async {
        loop {
            let state = updates.borrow_and_update().clone();
            if predicate(&state) {
                return Ok(state);
            }
            updates.changed().await.context("Worker stopped")?;
        }
    })
    .await
    .context("Archive verification timed out")?
}

async fn begin_archive_probe(
    worker: &paseo_native_client::Worker,
    updates: &mut watch::Receiver<Snapshot>,
    id: &str,
) -> Result<(u64, std::time::Instant)> {
    let sequence = updates
        .borrow()
        .archive_results
        .last()
        .map_or(0, |r| r.sequence);
    let started = std::time::Instant::now();
    worker
        .commands
        .send(Command::ArchiveWorkspace(id.into()))
        .await?;
    let pending = observe(updates, |s| s.archiving_workspaces.contains(id)).await?;
    ensure!(
        pending.workspace_is_hidden(id),
        "pending workspace still visible"
    );
    ensure!(!pending.busy, "archive blocked unrelated UI actions");
    let latency = started.elapsed().as_secs_f64() * 1000.0;
    ensure!(latency < 500.0, "optimistic archive took {latency:.1}ms");
    println!("PASS archive hidden in {latency:.2}ms with the daemon response still pending");
    Ok((sequence, started))
}

async fn finish_archive_probe(
    updates: &mut watch::Receiver<Snapshot>,
    id: &str,
    sequence: u64,
) -> Result<Snapshot> {
    observe(updates, |s| {
        s.archive_results
            .iter()
            .any(|r| r.workspace_id == id && r.sequence > sequence)
    })
    .await
}

async fn exercise_archive(
    worker: &paseo_native_client::Worker,
    updates: &mut watch::Receiver<Snapshot>,
    workspace: &str,
    failure: &str,
    dirty_file: &str,
    mode_file: &str,
) -> Result<()> {
    use paseo_native_client::ArchiveOutcome;
    let (sequence, started) = begin_archive_probe(worker, updates, workspace).await?;
    let other_started = std::time::Instant::now();
    worker
        .commands
        .send(Command::WorkspaceTitle {
            workspace_id: failure.into(),
            title: "Archive failure recovery".into(),
        })
        .await?;
    let responsive = observe(updates, |s| {
        !s.busy
            && s.workspaces
                .iter()
                .any(|w| text(w, "id") == failure && w["title"] == "Archive failure recovery")
    })
    .await?;
    ensure!(
        responsive.archiving_workspaces.contains(workspace),
        "archive ended before the responsiveness check"
    );
    println!(
        "PASS other workspace action acknowledged during archive in {:.2}ms",
        other_started.elapsed().as_secs_f64() * 1000.0
    );
    let done = finish_archive_probe(updates, workspace, sequence).await?;
    ensure!(
        done.archive_results.last().unwrap().outcome == ArchiveOutcome::Archived,
        "archive did not succeed: {}",
        done.error
    );
    ensure!(
        started.elapsed() >= Duration::from_millis(1500),
        "fixture did not delay the daemon response"
    );
    println!(
        "PASS real daemon archive completed in {:.2}ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let failure_agent = done
        .agents
        .iter()
        .find(|a| text(a, "workspaceId") == failure)
        .context("Failure fixture agent missing")?;
    let agent = text(failure_agent, "id").to_string();
    worker.commands.send(Command::Open(agent.clone())).await?;
    let before = observe(updates, |s| s.active_agent == agent && !s.view_loading).await?;
    std::fs::write(mode_file, "reject")?;
    let (sequence, started) = begin_archive_probe(worker, updates, failure).await?;
    let restored = finish_archive_probe(updates, failure, sequence).await?;
    ensure!(
        matches!(
            restored.archive_results.last().unwrap().outcome,
            ArchiveOutcome::Failed(_)
        ),
        "fixture's invalid archive target was not rejected by the daemon: {}",
        restored.error
    );
    ensure!(
        !restored.workspace_is_hidden(failure)
            && restored.workspaces.iter().any(|w| text(w, "id") == failure),
        "failed archive did not restore the row"
    );
    ensure!(
        restored.active_agent == before.active_agent
            && restored.timeline.epoch == before.timeline.epoch,
        "failed archive changed the open conversation"
    );
    ensure!(
        restored.ready && !restored.busy,
        "failed archive disabled the client"
    );
    ensure!(
        std::fs::read_to_string(dirty_file)? == "native archive failure fixture\n",
        "failure fixture file changed or was deleted"
    );
    println!(
        "PASS real daemon refused archive in {:.2}ms; row, active tab, history and dirty file preserved",
        started.elapsed().as_secs_f64() * 1000.0
    );
    // Delete only the exact disposable marker created by this fixture, after verifying its contents.
    std::fs::remove_file(dirty_file)?;
    std::fs::write(mode_file, "pass")?;
    let (sequence, started) = begin_archive_probe(worker, updates, failure).await?;
    let retried = finish_archive_probe(updates, failure, sequence).await?;
    ensure!(
        retried.archive_results.last().unwrap().outcome == ArchiveOutcome::Archived,
        "clean worktree retry failed: {}",
        retried.error
    );
    println!(
        "PASS archive retry succeeded without force in {:.2}ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

fn allow_permission(request: &Value) -> Result<Value> {
    let mut response = json!({"behavior":"allow"});
    if text(request, "kind") == "question" {
        let questions = request["input"]["questions"]
            .as_array()
            .context("Missing test questions")?;
        let mut answers = serde_json::Map::new();
        for question in questions {
            answers.insert(text(question, "header").to_string(), json!("Rust"));
        }
        let mut input = request["input"].clone();
        input["answers"] = Value::Object(answers);
        response["updatedInput"] = input;
    }
    Ok(response)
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
            target: None,
            prepared_images: Vec::new(),
            images: Vec::new(),
            attachments: Vec::new(),
            text: "echo hello".into(),
            message_id: message_id.clone(),
            behavior: Default::default(),
        })
        .await?;
    let state = wait(&mut updates, |s| !s.permissions.is_empty()).await?;
    let request = state.permissions[0].clone();
    let response = allow_permission(&request)?;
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
    if let Some(failure) = get("--archive-failure-workspace") {
        let dirty_file =
            get("--archive-dirty-file").context("Archive test requires the fixture's dirtyFile")?;
        let mode_file = get("--archive-mode-file")
            .context("Archive test requires the fixture's archiveModeFile")?;
        exercise_archive(
            &worker,
            &mut updates,
            &workspace_id,
            &failure,
            &dirty_file,
            &mode_file,
        )
        .await?;
        return Ok(());
    }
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
            wait(&mut updates, |s| {
                s.active_agent == agent && !s.busy && !s.view_loading
            })
            .await?;
            let before_count = updates.borrow().agents.len();
            let request_id = Uuid::new_v4().to_string();
            let preparation_started = std::time::Instant::now();
            worker
                .commands
                .send(Command::PrepareFork {
                    requested_at: std::time::Instant::now(),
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
            println!(
                "fork.timing {}",
                json!({"target":if new_workspace {"workspace"} else {"tab"},"worktree":worktree,
                "queue_ms":prepared.timing.queue_ms,"export_ms":prepared.timing.export_ms,
                "handoff_ms":prepared.timing.completed_at.elapsed().as_secs_f64()*1000.,
                "prepared_ms":preparation_started.elapsed().as_secs_f64()*1000.,"item_count":prepared.item_count})
            );
            ensure!(
                updates.borrow().agents.len() == before_count,
                "Preparing a fork created an agent"
            );
            let creation_started = std::time::Instant::now();
            worker
                .commands
                .send(Command::SubmitDraft {
                    attachments: Vec::new(),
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
            println!(
                "fork.creation {}",
                json!({"target":if new_workspace {"workspace"} else {"tab"},"worktree":worktree,"elapsed_ms":creation_started.elapsed().as_secs_f64()*1000.})
            );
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
    if let Some(path) = get("--restart-file") {
        for round in 1..=2 {
            let before = updates.borrow().clone();
            let old_epoch = before.timeline.epoch.clone();
            let old_rows: Vec<_> = before
                .timeline
                .entries
                .iter()
                .map(|entry| entry.item.clone())
                .collect();
            std::fs::write(&path, Uuid::new_v4().to_string())?;
            let started = std::time::Instant::now();
            tokio::time::timeout(Duration::from_secs(60), async {
                let mut disconnected=false;
                loop {
                    updates.changed().await.context("Reconnect worker stopped")?;
                    let next=updates.borrow_and_update().clone();
                    disconnected |= !next.connected;
                    if disconnected && next.ready && !next.view_loading && next.error.is_empty() {
                        ensure!(next.active_agent==agent,"active agent changed after daemon restart");
                        ensure!(next.timeline.entries.len()>=old_rows.len(),"history lost after daemon restart");
                        for row in &old_rows {
                            ensure!(next.timeline.entries.iter().any(|entry| &entry.item==row),"history row missing after daemon restart");
                        }
                        println!("PASS daemon process restart {round}: same worker and agent, {} history rows, epoch refreshed={}, recovered in {:.2}s",next.timeline.entries.len(),next.timeline.epoch!=old_epoch,started.elapsed().as_secs_f64());
                        break;
                    }
                }
                Ok::<_,anyhow::Error>(())
            }).await.context("Daemon process restart recovery timed out")??;
            // A restarted daemon keeps old agents dormant. Sending a turn both wakes
            // the fake provider and proves that this same client's timeline subscription recovered.
            let assistant_count = updates
                .borrow()
                .timeline
                .entries
                .iter()
                .filter(|entry| text(&entry.item, "type") == "assistant_message")
                .count();
            let recovery_message = Uuid::new_v4().to_string();
            worker
                .commands
                .send(Command::Send {
                    target: None,
                    prepared_images: Vec::new(),
                    images: Vec::new(),
                    attachments: Vec::new(),
                    text: format!("echo hello after daemon restart {round}"),
                    message_id: recovery_message.clone(),
                    behavior: Default::default(),
                })
                .await?;
            let waiting = wait(&mut updates, |s| !s.permissions.is_empty()).await?;
            let permission = &waiting.permissions[0];
            worker
                .priority
                .send(Command::Permission {
                    agent_id: agent.clone(),
                    request_id: text(permission, "id").into(),
                    response: allow_permission(permission)?,
                })
                .await?;
            wait(&mut updates, |s| {
                s.sent_message.as_deref() == Some(&recovery_message)
                    && s.permissions.is_empty()
                    && s.timeline
                        .entries
                        .iter()
                        .filter(|entry| text(&entry.item, "type") == "assistant_message")
                        .count()
                        > assistant_count
            })
            .await?;
            println!(
                "PASS daemon restart {round}: send, permission, and live timeline on the original client"
            );
            let publisher = paseo_native_client::transport::Connection::connect(
                &get("--endpoint").unwrap(),
                &Uuid::new_v4().to_string(),
                &std::env::var("PASEO_NATIVE_PASSWORD").unwrap_or_default(),
            )
            .await?;
            let external_title = format!("Subscription after restart {round}");
            let response = publisher
                .rpc
                .request(
                    json!({"type":"update_agent_request","agentId":agent,"name":external_title}),
                )
                .await?;
            ensure!(
                response["payload"]["accepted"] == true,
                "external update rejected"
            );
            wait(&mut updates, |s| {
                s.agents
                    .iter()
                    .any(|a| text(a, "id") == agent && text(a, "title") == external_title)
            })
            .await?;
            let name = format!("Recovered after restart {round}");
            worker
                .commands
                .send(Command::Rename {
                    agent_id: agent.clone(),
                    name: name.clone(),
                })
                .await?;
            wait(&mut updates, |s| {
                !s.busy
                    && s.agents
                        .iter()
                        .any(|a| text(a, "id") == agent && text(a, "title") == name)
            })
            .await?;
            println!(
                "PASS daemon restart {round}: acknowledged write and subscription update from another client"
            );
        }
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
            target: None,
            prepared_images: Vec::new(),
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
