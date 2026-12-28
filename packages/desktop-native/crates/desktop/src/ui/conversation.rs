use super::*;

pub(super) fn draft_key(endpoint: &str, agent: &str) -> String {
    serde_json::to_string(&(endpoint.trim(), agent)).unwrap_or_default()
}
pub(super) fn load_drafts() -> HashMap<String, String> {
    Settings::drafts_path()
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
pub(super) fn share_base_for(settings: &Settings) -> anyhow::Result<String> {
    let saved = settings.host().share_base;
    if !saved.is_empty() {
        Ok(saved)
    } else {
        paseo_native_client::sharing::default_share_base(&settings.endpoint)
    }
}
pub(super) fn set_picker(
    picker: &Picker,
    mut items: Vec<Choice>,
    value: &str,
    window: &mut Window,
    cx: &mut Context<Desktop>,
) {
    if !value.is_empty() && !items.iter().any(|item| item.id == value) {
        let mut current = Choice::plain(value.into());
        current.description = "当前值（主机目录暂未列出）".into();
        items.insert(0, current);
    }
    picker.update(cx, |s, cx| {
        s.set_items(SearchableVec::new(items), window, cx);
        s.set_selected_value(&value.to_string(), window, cx);
    });
}

impl Desktop {
    pub(super) fn stash_draft(&mut self, cx: &App) {
        if self.active_fork_draft.is_some() {
            self.stash_fork_editor(cx);
            return;
        }
        if self.state.active_agent.is_empty() {
            return;
        }
        let key = draft_key(&self.settings.endpoint, &self.state.active_agent);
        let body = self.composer.read(cx).value().to_string();
        if body.is_empty() {
            self.drafts.remove(&key);
        } else {
            self.drafts.insert(key, body);
        }
    }
    pub(super) fn save_drafts(&mut self, cx: &mut App) {
        if self.temporary_connection || self.stress {
            return;
        }
        self.stash_draft(cx);
        self.persist_fork_drafts();
        self.persist_images();
        let result = (|| -> anyhow::Result<()> {
            let path = Settings::drafts_path()?;
            std::fs::create_dir_all(
                path.parent()
                    .ok_or_else(|| anyhow::anyhow!("Invalid draft directory"))?,
            )?;
            let temp = path.with_extension("json.tmp");
            std::fs::write(&temp, serde_json::to_vec(&self.drafts)?)?;
            std::fs::rename(temp, path)?;
            Ok(())
        })();
        if let Err(e) = result {
            self.local_error = format!("草稿保存失败：{e}");
        }
    }
    pub(super) fn current_agent(&self) -> Value {
        if let Some(d) = self.active_draft() {
            return d.setup.clone();
        }
        self.state
            .agents
            .iter()
            .find(|a| text(a, "id") == self.state.active_agent)
            .cloned()
            .unwrap_or(Value::Null)
    }
    pub(super) fn update_current_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agent = self.current_agent();
        let provider = self
            .state
            .providers
            .iter()
            .find(|p| p["provider"] == agent["provider"]);
        let models = provider
            .and_then(|p| p["models"].as_array())
            .map(|ms| {
                ms.iter()
                    .filter(|m| m["isSelectable"] != false)
                    .map(|m| Choice::from(m, "id"))
                    .collect()
            })
            .unwrap_or_default();
        let modes = agent["availableModes"]
            .as_array()
            .filter(|ms| !ms.is_empty())
            .or_else(|| {
                provider
                    .and_then(|p| p["modes"].as_array())
                    .filter(|ms| !ms.is_empty())
            })
            .map(|ms| ms.iter().map(|m| Choice::from(m, "id")).collect())
            .unwrap_or_default();
        set_picker(
            &self.current_model,
            models,
            text(&agent, "model"),
            window,
            cx,
        );
        set_picker(
            &self.current_mode,
            modes,
            text(&agent, "currentModeId"),
            window,
            cx,
        );
        self.rename.update(cx, |s, cx| {
            s.set_value(text(&agent, "title").to_string(), window, cx)
        });
        self.update_thinking(true, window, cx);
        self.sync_toolbar_controls(window, cx);
    }
    pub(super) fn update_thinking(
        &mut self,
        current: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent = self.current_agent();
        let provider = if current {
            text(&agent, "provider").to_string()
        } else {
            chosen(&self.provider, cx)
        };
        let model = chosen(
            if current {
                &self.current_model
            } else {
                &self.model
            },
            cx,
        );
        let options = self
            .state
            .providers
            .iter()
            .find(|p| text(p, "provider") == provider)
            .and_then(|p| p["models"].as_array())
            .and_then(|ms| {
                ms.iter().find(|m| text(m, "id") == model).or_else(|| {
                    if model.is_empty() {
                        ms.iter().find(|m| m["isDefault"] == true)
                    } else {
                        None
                    }
                })
            })
            .and_then(|m| m["thinkingOptions"].as_array())
            .map(|options| {
                options
                    .iter()
                    .map(|o| Choice::from(o, "id"))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let picker = if current {
            &self.current_thinking
        } else {
            &self.thinking
        };
        let selected = chosen(picker, cx);
        let selected = if selected.is_empty() && current {
            text(&agent, "thinkingOptionId").to_string()
        } else {
            selected
        };
        set_picker(picker, options, &selected, window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::draft_key;
    use std::collections::HashMap;
    #[test]
    fn identical_agent_ids_on_different_servers_have_independent_drafts() {
        let mut drafts = HashMap::new();
        drafts.insert(draft_key("wss://one.example/ws", "a"), "first draft");
        drafts.insert(draft_key("wss://two.example/ws", "a"), "second draft");
        assert_eq!(drafts.len(), 2);
        assert_eq!(
            drafts[&draft_key(" wss://one.example/ws ", "a")],
            "first draft"
        );
    }
}
