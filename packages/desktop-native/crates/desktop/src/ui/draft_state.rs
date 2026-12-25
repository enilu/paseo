use paseo_native_protocol::{Value, json, text};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct ForkDraft {
    pub id: String,
    pub endpoint: String,
    pub source: Value,
    pub workspace: Value,
    pub setup: Value,
    pub attachment: Option<Arc<Value>>,
    pub item_count: u64,
    pub caption: String,
    pub prompt: String,
    pub new_workspace: bool,
    #[serde(default)]
    pub project_conversation: bool,
    pub path: String,
    pub worktree: bool,
    pub branch: String,
    pub creation_key: String,
    pub message_id: String,
}
impl ForkDraft {
    pub fn new(
        endpoint: String,
        source: Value,
        workspace: Value,
        new_workspace: bool,
        attachment: Option<Value>,
        item_count: u64,
        caption: String,
    ) -> Self {
        let id = uuid::Uuid::new_v4().to_string();
        let mut setup = source.clone();
        for (key, runtime_key) in [
            ("model", "model"),
            ("currentModeId", "modeId"),
            ("thinkingOptionId", "thinkingOptionId"),
        ] {
            if text(&setup, key).is_empty() {
                setup[key] = source["runtimeInfo"][runtime_key].clone();
            }
        }
        setup["id"] = json!(id);
        setup["status"] = json!("draft");
        setup["archivedAt"] = Value::Null;
        let path = source["projectPlacement"]["checkout"]["cwd"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| source["cwd"].as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| text(&workspace, "workspaceDirectory"))
            .to_string();
        Self {
            id,
            endpoint,
            source,
            workspace,
            setup,
            attachment: attachment.map(Arc::new),
            item_count,
            caption,
            prompt: String::new(),
            new_workspace,
            project_conversation: false,
            path,
            worktree: false,
            branch: String::new(),
            creation_key: uuid::Uuid::new_v4().to_string(),
            message_id: uuid::Uuid::new_v4().to_string(),
        }
    }
    pub fn title(&self) -> &'static str {
        if self.new_workspace && !self.project_conversation {
            "新工作区"
        } else {
            "新会话"
        }
    }
    pub fn ready_to_send(&self, has_attachments: bool) -> bool {
        (!self.prompt.trim().is_empty() || has_attachments)
            && !text(&self.setup, "provider").is_empty()
            && if self.new_workspace {
                !self.path.trim().is_empty()
            } else {
                !text(&self.workspace, "id").is_empty()
            }
    }
}
pub(super) fn load() -> Vec<ForkDraft> {
    crate::config::Settings::drafts_path()
        .ok()
        .and_then(|p| std::fs::read(p.with_file_name("fork-drafts.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
pub(super) fn save_to(
    path: &std::path::Path,
    drafts: &[ForkDraft],
) -> anyhow::Result<(usize, f64, f64)> {
    let started = std::time::Instant::now();
    let bytes = serde_json::to_vec(drafts)?;
    let serialize_ms = started.elapsed().as_secs_f64() * 1000.;
    let writing = std::time::Instant::now();
    std::fs::create_dir_all(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("草稿目录不可用"))?,
    )?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(tmp, path)?;
    Ok((
        bytes.len(),
        serialize_ms,
        writing.elapsed().as_secs_f64() * 1000.,
    ))
}
#[cfg(test)]
mod tests {
    use super::ForkDraft;
    use paseo_native_protocol::json;
    #[test]
    fn project_plus_draft_is_named_as_conversation_and_keeps_project_target_when_restored() {
        let mut draft = ForkDraft::new(
            "ws://fixture/ws".into(),
            json!({"provider":"codex","cwd":"/chosen"}),
            json!({"projectId":"chosen","workspaceDirectory":"/chosen"}),
            true,
            None,
            0,
            String::new(),
        );
        draft.project_conversation = true;
        assert_eq!(draft.title(), "新会话");
        assert!(draft.new_workspace);
        assert_eq!(draft.path, "/chosen");
        let restored: ForkDraft =
            serde_json::from_slice(&serde_json::to_vec(&draft).unwrap()).unwrap();
        assert!(restored.project_conversation);
        assert_eq!(restored.workspace["projectId"], "chosen");
        let mut legacy = serde_json::to_value(draft).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("project_conversation");
        assert!(
            !serde_json::from_value::<ForkDraft>(legacy)
                .unwrap()
                .project_conversation
        );
    }
    #[test]
    fn fork_draft_is_local_and_inherits_settings_without_requiring_a_prompt() {
        let source = json!({"id":"source","provider":"codex","cwd":"C:/repo","runtimeInfo":{"model":"wire-model","modeId":"plan","thinkingOptionId":"high"},"options":{"x":true}});
        let draft = ForkDraft::new(
            "wss://a/ws".into(),
            source.clone(),
            json!({"id":"w"}),
            false,
            Some(json!({"type":"text","contextKind":"chat_history","text":"snapshot"})),
            3,
            "截至所选回复".into(),
        );
        assert!(draft.prompt.is_empty());
        assert!(!draft.ready_to_send(false));
        assert_ne!(draft.id, "source");
        assert_eq!(draft.setup["model"], "wire-model");
        assert_eq!(draft.setup["currentModeId"], "plan");
        assert_eq!(draft.setup["options"], source["options"]);
        let restored: ForkDraft =
            serde_json::from_slice(&serde_json::to_vec(&draft).unwrap()).unwrap();
        assert_eq!(restored.creation_key, draft.creation_key);
        assert_eq!(restored.attachment, draft.attachment);
    }
    #[test]
    fn removed_history_and_workspace_drafts_keep_independent_input_and_identity() {
        let mut a = ForkDraft::new(
            "wss://a/ws".into(),
            json!({"provider":"codex","cwd":"C:/repo"}),
            json!({"id":"w"}),
            true,
            None,
            0,
            String::new(),
        );
        let b = a.clone();
        a.prompt = "Continue".into();
        a.setup["model"] = json!("different");
        assert!(a.ready_to_send(false));
        assert!(b.prompt.is_empty());
        assert_ne!(a.setup, b.setup);
        a.path.clear();
        assert!(!a.ready_to_send(false));
    }
}
