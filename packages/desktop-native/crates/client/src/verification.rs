//! Explicit, opt-in DOCX verification. Expected markers are checked locally and
//! are never included in the prompt, so an echo cannot pass the content check.
use crate::{Command, ForkRequest, Snapshot, Worker};
use anyhow::{Context, Result, ensure};
use paseo_native_protocol::{Value, json, text};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Case {
    kind: String,
    path: PathBuf,
    expected: Vec<String>,
}

async fn wait(worker: &Worker, predicate: impl Fn(&Snapshot) -> bool) -> Result<Snapshot> {
    let mut updates = worker.updates.clone();
    tokio::time::timeout(Duration::from_secs(150), async {
        loop {
            let state = updates.borrow_and_update().clone();
            ensure!(state.error.is_empty(), "{}", state.error);
            if predicate(&state) {
                return Ok(state);
            }
            updates
                .changed()
                .await
                .context("Verification connection ended")?;
        }
    })
    .await
    .context("DOCX verification timed out")?
}
pub async fn ready(worker: &Worker) -> Result<Snapshot> {
    wait(worker, |state| state.ready).await
}

pub async fn run_docx(
    worker: &Worker,
    workspace_id: &str,
    manifest: &Path,
    provider: &str,
    model: &str,
) -> Result<Value> {
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(manifest)?)?;
    ensure!(!cases.is_empty(), "No verification cases supplied");
    let initial = ready(worker).await?;
    let workspace = initial
        .workspaces
        .iter()
        .find(|w| text(w, "id") == workspace_id)
        .context("Verification workspace is unavailable")?
        .clone();
    let mut first_agent: Option<String> = None;
    let mut reports = Vec::new();
    for case in cases {
        ensure!(
            case.path.is_absolute()
                && !case.expected.is_empty()
                && case.expected.iter().all(|s| !s.is_empty()),
            "Invalid DOCX verification case"
        );
        ensure!(
            matches!(case.kind.as_str(), "new_tab" | "new_workspace" | "existing"),
            "Unknown verification case"
        );
        let started = Instant::now();
        if case.kind == "existing" {
            let agent = first_agent
                .as_ref()
                .context("An existing-conversation case must follow a new-conversation case")?;
            worker.commands.send(Command::Open(agent.clone())).await?;
            wait(worker, |s| {
                s.active_agent == *agent && !s.view_loading && !s.busy
            })
            .await?;
        }
        let file_name = case
            .path
            .file_name()
            .context("Missing filename")?
            .to_string_lossy()
            .to_string();
        let previous = worker
            .updates
            .borrow()
            .uploaded_file
            .as_ref()
            .map(|(_, a)| a.id.clone());
        worker
            .commands
            .send(Command::UploadFile {
                file_name,
                bytes: std::fs::read(&case.path)?,
                modified_at: "0".into(),
            })
            .await?;
        let uploaded = wait(worker, |s| {
            !s.busy
                && s.uploaded_file
                    .as_ref()
                    .is_some_and(|(_, a)| Some(&a.id) != previous.as_ref())
        })
        .await?
        .uploaded_file
        .context("Upload result missing")?
        .1;
        let upload_ms = started.elapsed().as_secs_f64() * 1000.;
        // No expected document text or local file contents are sent here.
        let prompt="DOCX 附件读取验证：请打开本条消息上传的 Word 文档，提取正文中的所有段落，并逐行原样返回。不要猜测内容，不要改写，也不要修改任何文件。可使用 Python 标准库 zipfile 和 XML 解析。".to_string();
        let message_id = uuid::Uuid::new_v4().to_string();
        if case.kind == "existing" {
            worker
                .commands
                .send(Command::Send {
                    target: None,
                    prepared_images: Vec::new(),
                    images: Vec::new(),
                    attachments: vec![uploaded.clone()],
                    text: prompt,
                    message_id,
                    behavior: Default::default(),
                })
                .await?;
        } else {
            let draft_id = uuid::Uuid::new_v4().to_string();
            worker
                .commands
                .send(Command::SubmitDraft {
                    attachments: vec![uploaded.clone()],
                    images: Vec::new(),
                    draft_id: draft_id.clone(),
                    source: json!({"provider":provider}),
                    workspace: workspace.clone(),
                    attachment: None,
                    request: Box::new(ForkRequest {
                        agent_id: String::new(),
                        boundary: None,
                        new_workspace: case.kind == "new_workspace",
                        worktree: false,
                        branch: String::new(),
                        prompt,
                        model: model.into(),
                        mode: "full-access".into(),
                        thinking: String::new(),
                        idempotency_key: uuid::Uuid::new_v4().to_string(),
                        message_id,
                    }),
                })
                .await?;
            let created = wait(worker, |s| {
                !s.busy && s.submitted_draft.as_deref() == Some(&draft_id)
            })
            .await?;
            if first_agent.is_none() {
                first_agent = Some(created.active_agent);
            }
        }
        let active = worker.updates.borrow().active_agent.clone();
        let checked = wait(worker, |s| {
            s.active_agent == active
                && s.timeline.entries.iter().any(|e| {
                    text(&e.item, "type") == "assistant_message"
                        && case.expected.iter().all(|marker| e.body().contains(marker))
                })
        })
        .await?;
        ensure!(
            checked.permissions.is_empty(),
            "Verification requires a manual permission response"
        );
        let tool_read = checked.timeline.entries.iter().any(|entry| {
            text(&entry.item, "type") == "tool_call" && entry.body().contains(&uploaded.file_name)
        });
        ensure!(
            tool_read,
            "The expected content was returned without an observable DOCX tool read"
        );
        reports.push(json!({"case":case.kind,"agentId":active,"fileName":uploaded.file_name,"upload_ms":upload_ms,
            "elapsed_ms":started.elapsed().as_secs_f64()*1000.,"content_verified":true,"tool_read_verified":tool_read}));
    }
    Ok(json!({"cases":reports,"content_verified":true}))
}
