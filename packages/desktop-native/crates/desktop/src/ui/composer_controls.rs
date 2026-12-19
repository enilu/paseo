use super::*;

fn actual_key(field: &str) -> &str {
    match field {
        "model" => "model",
        "mode" => "currentModeId",
        _ => "thinkingOptionId",
    }
}
fn options(agent: &Value, provider: &Value, field: &str) -> Vec<Choice> {
    let values = match field {
        "model" => provider["models"].as_array(),
        "mode" => agent["availableModes"]
            .as_array()
            .or_else(|| provider["modes"].as_array()),
        _ => provider["models"]
            .as_array()
            .and_then(|models| {
                models.iter().find(|m| {
                    text(m, "id") == text(agent, "model")
                        || (text(agent, "model").is_empty() && m["isDefault"] == true)
                })
            })
            .and_then(|m| m["thinkingOptions"].as_array()),
    };
    let mut choices = Vec::new();
    if field != "mode" {
        choices.push(Choice {
            id: String::new(),
            label: if field == "model" {
                "默认模型"
            } else {
                "默认强度"
            }
            .into(),
            description: String::new(),
            unavailable: false,
        });
    }
    choices.extend(values.into_iter().flatten().map(|v| Choice::from(v, "id")));
    choices
}
fn can_change(state: &Snapshot, agent: &Value) -> bool {
    state.ready
        && !state.busy
        && !state.providers_loading
        && state.providers_error.is_empty()
        && state.view_error.is_empty()
        && !text(agent, "id").is_empty()
        && !agent["archivedAt"].is_string()
        && state.permissions.is_empty()
        && !matches!(text(agent, "status"), "running" | "initializing")
}
impl Desktop {
    fn toolbar_options(&self, field: &str) -> Vec<Choice> {
        let agent = self.current_agent();
        let provider = self
            .state
            .providers
            .iter()
            .find(|p| p["provider"] == agent["provider"])
            .unwrap_or(&Value::Null);
        options(&agent, provider, field)
    }
    pub(super) fn sync_toolbar_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agent = self.current_agent();
        for (field, picker) in [
            ("model", &self.toolbar_model),
            ("mode", &self.toolbar_mode),
            ("thinking", &self.toolbar_thinking),
        ] {
            conversation::set_picker(
                picker,
                self.toolbar_options(field),
                text(&agent, actual_key(field)),
                window,
                cx,
            );
        }
    }
    pub(super) fn apply_toolbar_choice(
        &mut self,
        field: &str,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent = self.current_agent();
        // Restore the acknowledged value until the daemon accepts the change.
        self.sync_toolbar_controls(window, cx);
        if self.active_draft().is_some() {
            if self.draft_submitting.is_none()
                && self
                    .toolbar_options(field)
                    .iter()
                    .any(|c| c.id == value && !c.unavailable)
            {
                if let Some(d) = self.active_draft_mut() {
                    d.setup[actual_key(field)] = json!(value);
                }
                self.sync_toolbar_controls(window, cx);
                self.persist_fork_drafts();
                cx.notify();
            }
            return;
        }
        if !can_change(&self.state, &agent)
            || text(&agent, actual_key(field)) == value
            || !self
                .toolbar_options(field)
                .iter()
                .any(|c| c.id == value && !c.unavailable)
        {
            cx.notify();
            return;
        }
        if self.stress {
            // Preview is isolated from the network and saved configuration.
            if let Some(a) = self
                .state
                .agents
                .iter_mut()
                .find(|a| a["id"] == agent["id"])
            {
                a[actual_key(field)] = json!(value);
            }
            self.update_current_controls(window, cx);
        } else {
            self.dispatch(
                Command::Configure {
                    agent_id: text(&agent, "id").into(),
                    provider: text(&agent, "provider").into(),
                    field: field.into(),
                    value: (!value.is_empty()).then_some(value),
                },
                cx,
            );
        }
        cx.notify();
    }
    pub(super) fn toolbar_controls(&self, _cx: &mut Context<Self>) -> AnyElement {
        let a = self.current_agent();
        let disabled = if self.active_draft().is_some() {
            self.draft_submitting.is_some()
                || self.state.providers_loading
                || !self.state.providers_error.is_empty()
        } else {
            !can_change(&self.state, &a)
        };
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .flex_1()
            .min_w_0()
            .child(
                Button::new("attach-image")
                    .icon(IconName::Plus)
                    .ghost()
                    .size(px(30.))
                    .accessibility_label("添加图片")
                    .tooltip("添加图片 · 也可 Ctrl+V 粘贴截图")
                    .disabled(
                        text(&a, "id").is_empty()
                            || self.image_processing.is_some()
                            || self.pending_send.is_some()
                            || self.draft_submitting.is_some()
                            || a["archivedAt"].is_string(),
                    )
                    .on_click(_cx.listener(|this, _, window, cx| this.choose_images(window, cx))),
            );
        if self
            .active_draft()
            .is_some_and(|d| d.project_conversation || !d.new_workspace)
        {
            row = row.child(
                div().w(px(130.)).h(px(28.)).child(
                    Select::new(&self.provider)
                        .accessibility_label("选择智能体")
                        .appearance(false)
                        .small()
                        .disabled(disabled),
                ),
            );
        }
        if let Some(d) = self
            .active_draft()
            .filter(|d| d.project_conversation && d.workspace["projectKind"] == "git")
        {
            let view = _cx.entity().downgrade();
            let selected = d.worktree;
            row = row.child(
                Button::new("project-isolation")
                    .label(if selected {
                        "独立工作区"
                    } else {
                        "本地"
                    })
                    .accessibility_label("工作目录隔离")
                    .ghost()
                    .small()
                    .disabled(disabled)
                    .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                        let local = view.clone();
                        let isolated = view.clone();
                        menu.item(PopupMenuItem::new("本地").checked(!selected).on_click(
                            move |_, _, cx| {
                                let _ = local.update(cx, |this, cx| {
                                    if let Some(d) = this.active_draft_mut() {
                                        d.worktree = false;
                                    }
                                    this.persist_fork_drafts();
                                    cx.notify();
                                });
                            },
                        ))
                        .item(
                            PopupMenuItem::new("独立工作区").checked(selected).on_click(
                                move |_, _, cx| {
                                    let _ = isolated.update(cx, |this, cx| {
                                        if let Some(d) = this.active_draft_mut() {
                                            d.worktree = true;
                                        }
                                        this.persist_fork_drafts();
                                        cx.notify();
                                    });
                                },
                            ),
                        )
                    }),
            );
        }
        for (field, label, picker, max_width, icon) in [
            (
                "model",
                "选择模型",
                &self.toolbar_model,
                190.,
                crate::assets::provider_icon(text(&a, "provider")),
            ),
            (
                "thinking",
                "思考强度",
                &self.toolbar_thinking,
                112.,
                Icon::new(gpui_kit::assets::IconName::Brain),
            ),
            (
                "mode",
                "运行模式",
                &self.toolbar_mode,
                140.,
                Icon::new(gpui_kit::assets::IconName::ShieldCheck),
            ),
        ] {
            let choices = self.toolbar_options(field);
            if field != "model"
                && choices.iter().all(|c| c.id.is_empty())
                && text(&a, actual_key(field)).is_empty()
            {
                continue;
            }
            let selected = choices.iter().find(|c| c.id == text(&a, actual_key(field)));
            let title = selected
                .map(|c| c.label.as_str())
                .unwrap_or_else(|| text(&a, actual_key(field)));
            let width = (title
                .chars()
                .map(|c| if c.is_ascii() { 7.0 } else { 14.0 })
                .sum::<f32>()
                + 36.)
                .clamp(76., max_width);
            row = row.child(
                div()
                    .h(px(30.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .pl_1()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .child(icon.size(px(17.)).text_color(rgb(MUTED)))
                    .child(
                        div().w(px(width)).child(
                            Select::new(picker)
                                .id(SharedString::from(format!("composer-{field}")))
                                .accessibility_label(label)
                                .appearance(false)
                                .small()
                                .placeholder(if field == "model" {
                                    "默认模型"
                                } else {
                                    "默认"
                                })
                                .search_placeholder("搜索模型名称或 ID…")
                                .menu_width(px(if field == "model" { 340. } else { 260. }))
                                .menu_max_h(px(320.))
                                .disabled(disabled),
                        ),
                    ),
            );
        }
        row.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{can_change, options};
    use paseo_native_client::Snapshot;
    use paseo_native_protocol::{Value, json};
    #[test]
    fn toolbar_options_preserve_ids_defaults_and_unavailable_models() {
        let agent = json!({"id":"a","provider":"codex","model":"wire","currentModeId":"plan","availableModes":[{"id":"plan","label":"计划"}]});
        let provider = json!({"models":[{"id":"wire","label":"Model label","thinkingOptions":[{"id":"high","label":"高"}]},{"id":"blocked","isSelectable":false}],"modes":[{"id":"other"}]});
        let models = options(&agent, &provider, "model");
        assert_eq!(models[0].id, "");
        assert_eq!(models[1].id, "wire");
        assert_eq!(models[1].label, "Model label");
        assert!(models[2].unavailable);
        assert_eq!(options(&agent, &provider, "mode")[0].id, "plan");
        assert_eq!(options(&agent, &provider, "thinking")[1].id, "high");
    }
    #[test]
    fn toolbar_cannot_change_running_archived_busy_or_permission_blocked_agents() {
        let mut state = Snapshot {
            ready: true,
            ..Snapshot::default()
        };
        let mut agent = json!({"id":"a","status":"idle"});
        assert!(can_change(&state, &agent));
        for status in ["running", "initializing"] {
            agent["status"] = json!(status);
            assert!(!can_change(&state, &agent));
        }
        agent["status"] = json!("idle");
        agent["archivedAt"] = json!("now");
        assert!(!can_change(&state, &agent));
        agent["archivedAt"] = Value::Null;
        state.busy = true;
        assert!(!can_change(&state, &agent));
        state.busy = false;
        state.permissions.push(json!({}));
        assert!(!can_change(&state, &agent));
    }
}
