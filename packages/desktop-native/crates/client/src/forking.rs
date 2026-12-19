use anyhow::{Result, ensure};
use paseo_native_protocol::{Cursor, Value, json, text};

#[derive(Clone, Debug)]
pub struct PreparedFork {
    pub request_id: String,
    pub source: Value,
    pub workspace: Value,
    pub attachment: Value,
    pub item_count: u64,
}

#[derive(Clone, Debug)]
pub struct ForkRequest {
    pub agent_id: String,
    pub boundary: Option<Cursor>,
    pub new_workspace: bool,
    pub worktree: bool,
    pub branch: String,
    pub prompt: String,
    pub model: String,
    pub mode: String,
    pub thinking: String,
    pub idempotency_key: String,
    pub message_id: String,
}
#[cfg(test)]
pub(crate) fn creation_request(
    source: &Value,
    workspace: &Value,
    request: &ForkRequest,
    attachment: Value,
) -> Result<Value> {
    draft_creation_request(source, workspace, request, Some(attachment), &[])
}
pub(crate) fn draft_creation_request(
    source: &Value,
    workspace: &Value,
    request: &ForkRequest,
    attachment: Option<Value>,
    images: &[Value],
) -> Result<Value> {
    ensure!(
        !request.prompt.trim().is_empty() || !images.is_empty(),
        "请输入任务后发送"
    );
    if let Some(attachment) = &attachment {
        ensure!(
            attachment["type"] == "text"
                && attachment["contextKind"] == "chat_history"
                && attachment["text"].as_str().is_some_and(|s| !s.is_empty()),
            "主机没有返回有效的聊天上下文"
        );
    }
    let cwd = text(workspace, "workspaceDirectory");
    ensure!(
        !cwd.is_empty() && !text(source, "provider").is_empty(),
        "源会话缺少工作区或 Provider 信息"
    );
    let mut config = json!({"provider":source["provider"],"cwd":cwd});
    for (key, value) in [
        ("model", &request.model),
        ("modeId", &request.mode),
        ("thinkingOptionId", &request.thinking),
    ] {
        if !value.is_empty() {
            config[key] = json!(value);
        }
    }
    if source["options"].is_object() {
        config["providerOptions"] = source["options"].clone();
    }
    let agent = json!({"config":config,"initialPrompt":request.prompt,"images":images,"clientMessageId":request.message_id,"attachments":attachment.into_iter().collect::<Vec<_>>()});
    if !request.new_workspace {
        ensure!(!text(workspace, "id").is_empty(), "源会话没有工作区");
        let mut message = agent;
        message["type"] = json!("agent.create.request");
        message["workspaceId"] = workspace["id"].clone();
        message["idempotencyKey"] = json!(request.idempotency_key);
        return Ok(message);
    }
    let mut target = if request.worktree {
        ensure!(
            workspace["projectKind"] == "git",
            "当前项目不是 Git 仓库，不能创建独立 worktree"
        );
        let mut target = json!({"kind":"worktree","cwd":cwd,"action":"branch-off"});
        if !request.branch.trim().is_empty() {
            target["branchName"] = json!(request.branch.trim());
        }
        target
    } else {
        json!({"kind":"directory","path":cwd})
    };
    if !text(workspace, "projectId").is_empty() {
        target["projectId"] = workspace["projectId"].clone();
    }
    Ok(
        json!({"type":"workspace.create.request","source":target,"agent":agent,"idempotencyKey":request.idempotency_key}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> ForkRequest {
        ForkRequest {
            agent_id: "a".into(),
            boundary: None,
            new_workspace: false,
            worktree: false,
            branch: String::new(),
            prompt: "Continue the review".into(),
            model: "model".into(),
            mode: "plan".into(),
            thinking: "high".into(),
            idempotency_key: "once".into(),
            message_id: "message".into(),
        }
    }
    #[test]
    fn draft_send_can_omit_removed_history_but_requires_a_user_message() {
        let source = json!({"provider":"codex"});
        let workspace = json!({"id":"w","workspaceDirectory":"/repo"});
        let mut request = request();
        let message = draft_creation_request(&source, &workspace, &request, None, &[]).unwrap();
        assert_eq!(message["attachments"], json!([]));
        assert_eq!(message["initialPrompt"], request.prompt);
        request.prompt = "  ".into();
        assert!(draft_creation_request(&source, &workspace, &request, None, &[]).is_err());
        let image = json!({"data":"png-base64","mimeType":"image/png"});
        for new_workspace in [false, true] {
            request.new_workspace = new_workspace;
            let result = draft_creation_request(
                &source,
                &workspace,
                &request,
                None,
                std::slice::from_ref(&image),
            )
            .unwrap();
            let agent = if new_workspace {
                &result["agent"]
            } else {
                &result
            };
            assert_eq!(agent["images"], json!([image]));
            assert_eq!(agent["clientMessageId"], "message");
        }
    }
    #[test]
    fn same_workspace_fork_preserves_context_and_options_without_mutating_source() {
        let source = json!({"id":"a","provider":"codex","options":{"speed":"fast"}});
        let attachment = json!({"type":"text","mimeType":"text/plain","contextKind":"chat_history","text":"Conversation context"});
        let result = creation_request(
            &source,
            &json!({"id":"w","workspaceDirectory":"/repo"}),
            &request(),
            attachment.clone(),
        )
        .unwrap();
        assert_eq!(result["workspaceId"], "w");
        assert_eq!(result["attachments"], json!([attachment]));
        assert_eq!(result["config"]["providerOptions"], source["options"]);
        assert_eq!(result["idempotencyKey"], "once");
        assert_eq!(result["initialPrompt"], "Continue the review");
        assert!(source.get("attachments").is_none());
    }
    #[test]
    fn workspace_fork_uses_explicit_isolation_and_rejects_non_git_worktrees() {
        let mut request = request();
        request.new_workspace = true;
        request.worktree = true;
        request.branch = "review-fork".into();
        let a = json!({"type":"text","contextKind":"chat_history","text":"History"});
        let source = json!({"provider":"codex"});
        let workspace =
            json!({"id":"w","projectId":"p","projectKind":"git","workspaceDirectory":"/repo"});
        let r = creation_request(&source, &workspace, &request, a.clone()).unwrap();
        assert_eq!(r["source"]["kind"], "worktree");
        assert_eq!(r["source"]["branchName"], "review-fork");
        assert!(r["agent"]["attachments"].is_array());
        assert!(
            creation_request(
                &source,
                &json!({"workspaceDirectory":"/plain"}),
                &request,
                a.clone()
            )
            .is_err()
        );
        request.worktree = false;
        let r = creation_request(&source, &workspace, &request, a).unwrap();
        assert_eq!(r["source"]["kind"], "directory");
        assert!(r.get("workspaceId").is_none());
    }
}
