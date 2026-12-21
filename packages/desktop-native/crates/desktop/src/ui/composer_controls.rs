use super::*;

fn actual_key(field: &str) -> &str {
    match field {
        "model" => "model",
        "mode" => "currentModeId",
        _ => "thinkingOptionId",
    }
}
fn provider_of<'a>(state: &'a Snapshot, agent: &Value) -> &'a Value {
    state
        .providers
        .iter()
        .find(|p| p["provider"] == agent["provider"])
        .unwrap_or(&Value::Null)
}
const MODEL_PROVIDER_SEPARATOR: char = '\u{1f}';

fn encode_model_choice(provider: &str, model: &str) -> String {
    format!("{provider}{MODEL_PROVIDER_SEPARATOR}{model}")
}

fn decode_model_choice(value: &str) -> (&str, &str) {
    value
        .split_once(MODEL_PROVIDER_SEPARATOR)
        .unwrap_or(("", value))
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
/// Groups toolbar options under headed sections like the original model browser.
fn grouped_options(
    agent: &Value,
    provider: &Value,
    field: &str,
) -> SearchableVec<SelectGroup<Choice>> {
    let choices = options(agent, provider, field);
    let mut groups: Vec<SelectGroup<Choice>> = Vec::new();
    let default_items: Vec<Choice> = choices
        .iter()
        .filter(|c| field != "mode" && c.id.is_empty())
        .cloned()
        .collect();
    let main_items: Vec<Choice> = choices
        .into_iter()
        .filter(|c| !(field != "mode" && c.id.is_empty()))
        .collect();
    if !default_items.is_empty() {
        groups.push(SelectGroup::new("默认").items(default_items));
    }
    let main_label = if field == "model" {
        let display = text(provider, "displayName");
        if display.is_empty() {
            "模型".to_string()
        } else {
            display.to_string()
        }
    } else if field == "thinking" {
        "思考强度".to_string()
    } else {
        "运行模式".to_string()
    };
    if !main_items.is_empty() {
        groups.push(SelectGroup::new(main_label).items(main_items));
    }
    SearchableVec::new(groups)
}

fn grouped_model_options(
    state: &Snapshot,
    agent: &Value,
    staged: Option<&super::StagedProviderSwitch>,
) -> (SearchableVec<SelectGroup<Choice>>, String) {
    let active_provider = staged
        .map(|s| s.provider.as_str())
        .unwrap_or_else(|| text(agent, "provider"));
    let selected_model = staged
        .map(|s| s.model.as_str())
        .unwrap_or_else(|| text(agent, "model"));
    let mut groups = Vec::new();
    for provider in state.providers.iter().filter(|p| p["enabled"] != false) {
        let provider_id = text(provider, "provider");
        let Some(models) = provider["models"].as_array() else {
            continue;
        };
        let mut items = Vec::new();
        if provider_id == active_provider {
            items.push(Choice {
                id: encode_model_choice(provider_id, ""),
                label: "默认模型".into(),
                description: String::new(),
                unavailable: false,
            });
        }
        items.extend(models.iter().map(|model| {
            let mut choice = Choice::from(model, "id");
            choice.id = encode_model_choice(provider_id, &choice.id);
            choice
        }));
        if items.is_empty() {
            continue;
        }
        let label = text(provider, "displayName");
        groups.push(
            SelectGroup::new(if label.is_empty() {
                provider_id.to_string()
            } else {
                label.to_string()
            })
            .items(items),
        );
    }
    if groups.is_empty() {
        return (
            grouped_options(agent, provider_of(state, agent), "model"),
            encode_model_choice(active_provider, selected_model),
        );
    }
    (
        SearchableVec::new(groups),
        encode_model_choice(active_provider, selected_model),
    )
}
fn can_change(state: &Snapshot, agent: &Value) -> bool {
    state.ready
        && !state.busy
        && !state.providers_loading
        && state.providers_error.is_empty()
        && state.view_error.is_empty()
        && !text(agent, "id").is_empty()
        && !agent["archivedAt"].is_string()
}

fn model_picker_item(
    label: &str,
    description: &str,
    selected: bool,
    view: WeakEntity<Desktop>,
    value: String,
) -> AnyElement {
    let id = SharedString::from(format!("model-picker-item-{value}"));
    let click_value = value.clone();
    div()
        .id(id)
        .w_full()
        .px_2()
        .py_1()
        .rounded_md()
        .when(selected, |r| r.bg(rgb(HOVER)))
        .hover(|r| r.bg(rgb(HOVER)))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                this.apply_toolbar_choice("model", click_value.clone(), window, cx);
                this.model_picker_open = false;
                cx.notify();
            });
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().text_sm().child(label.to_string()))
                .when(selected, |r| {
                    r.child(
                        Icon::new(gpui_kit::assets::IconName::Check)
                            .size(px(14.))
                            .text_color(rgb(MUTED)),
                    )
                }),
        )
        .when(!description.is_empty(), |r| {
            r.child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .truncate()
                    .child(description.to_string()),
            )
        })
        .into_any_element()
}
impl Desktop {
    fn model_picker(
        &self,
        title: &str,
        provider_id: &str,
        width: f32,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let providers: Vec<Value> = self
            .state
            .providers
            .iter()
            .filter(|p| p["enabled"] != false)
            .cloned()
            .collect();
        let selected_provider = if self.model_picker_provider.is_empty() {
            provider_id.to_string()
        } else {
            self.model_picker_provider.clone()
        };
        let selected_model = self
            .staged_provider_switch
            .as_ref()
            .filter(|s| s.provider == selected_provider)
            .map(|s| s.model.clone())
            .unwrap_or_else(|| text(&self.current_agent(), "model").to_string());
        let query = self.model_picker_search.read(cx).value().to_string();
        let search = self.model_picker_search.clone();
        let view = cx.entity().downgrade();
        let open_view = view.clone();
        let selected_provider_for_open = provider_id.to_string();
        let provider_for_icon = selected_provider.clone();
        let trigger = Button::new("composer-model-picker-trigger")
            .label(title.to_string())
            .icon(crate::assets::provider_icon(&provider_for_icon))
            .ghost()
            .small()
            .w(px(width))
            .dropdown_caret(true)
            .disabled(disabled)
            .accessibility_label("选择模型和 Provider");
        let content_view = view.clone();
        let active_provider_for_content = provider_id.to_string();
        Popover::new("composer-model-picker")
            .trigger(trigger)
            .open(self.model_picker_open)
            .on_open_change(move |open, window, cx| {
                let _ = open_view.update(cx, |this, cx| {
                    this.model_picker_open = *open;
                    if *open {
                        this.model_picker_provider = selected_provider_for_open.clone();
                        this.model_picker_search
                            .update(cx, |s, cx| s.set_value("", window, cx));
                    }
                    cx.notify();
                });
            })
            .content(move |_state, _window, _cx| {
                let mut rail = div()
                    .w(px(176.))
                    .flex_none()
                    .border_r_1()
                    .border_color(rgb(BORDER))
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("配置文件"),
                    );
                for provider in &providers {
                    let id = text(provider, "provider").to_string();
                    let label = if text(provider, "displayName").is_empty() {
                        id.clone()
                    } else {
                        text(provider, "displayName").to_string()
                    };
                    let active = id == selected_provider;
                    let click_view = content_view.clone();
                    let click_id = id.clone();
                    rail = rail.child(
                        div()
                            .id(SharedString::from(format!("model-provider-{id}")))
                            .w_full()
                            .h(px(30.))
                            .px_2()
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_start()
                            .gap_2()
                            .text_left()
                            .when(active, |r| r.bg(rgb(HOVER)))
                            .hover(|r| r.bg(rgb(HOVER)))
                            .on_click(move |_, _, cx| {
                                let _ = click_view.update(cx, |this, cx| {
                                    this.model_picker_provider = click_id.clone();
                                    cx.notify();
                                });
                            })
                            .child(crate::assets::provider_icon(&id).size(px(16.)))
                            .child(div().text_sm().text_left().child(label)),
                    );
                }
                let current = providers
                    .iter()
                    .find(|p| text(p, "provider") == selected_provider);
                let mut models = div()
                    .flex_1()
                    .min_w_0()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_y_scrollbar();
                if let Some(provider) = current {
                    let provider_name = if text(provider, "displayName").is_empty() {
                        selected_provider.clone()
                    } else {
                        text(provider, "displayName").to_string()
                    };
                    models = models.child(
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(provider_name),
                    );
                    if selected_provider == active_provider_for_content {
                        let click_view = content_view.clone();
                        let value = encode_model_choice(&selected_provider, "");
                        models = models.child(model_picker_item(
                            "默认模型",
                            "",
                            selected_model.is_empty(),
                            click_view,
                            value,
                        ));
                    }
                    if let Some(items) = provider["models"].as_array() {
                        for model in items {
                            let id = text(model, "id").to_string();
                            let label = if text(model, "label").is_empty() {
                                id.clone()
                            } else {
                                text(model, "label").to_string()
                            };
                            let description = text(model, "description").to_string();
                            if !query.trim().is_empty()
                                && !format!("{label} {id} {description}")
                                    .to_lowercase()
                                    .contains(&query.trim().to_lowercase())
                            {
                                continue;
                            }
                            let click_view = content_view.clone();
                            let value = encode_model_choice(&selected_provider, &id);
                            models = models.child(model_picker_item(
                                &label,
                                &description,
                                id == selected_model,
                                click_view,
                                value,
                            ));
                        }
                    }
                }
                div()
                    .w(px(560.))
                    .h(px(380.))
                    .flex()
                    .flex_col()
                    .child(
                        Input::new(&search)
                            .appearance(false)
                            .bordered(false)
                            .text_size(px(13.))
                            .w_full(),
                    )
                    .child(div().flex_1().min_h_0().flex().child(rail).child(models))
            })
            .into_any_element()
    }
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
            let (groups, selected) = if field == "model" {
                grouped_model_options(&self.state, &agent, self.staged_provider_switch.as_ref())
            } else {
                (
                    grouped_options(&agent, provider_of(&self.state, &agent), field),
                    text(&agent, actual_key(field)).to_string(),
                )
            };
            picker.update(cx, |s, cx| {
                s.set_items(groups, window, cx);
                s.set_selected_value(&selected, window, cx);
            });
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
        let (target_provider, target_model) = if field == "model" {
            let (provider, model) = decode_model_choice(&value);
            (
                if provider.is_empty() {
                    text(&agent, "provider").to_string()
                } else {
                    provider.to_string()
                },
                model.to_string(),
            )
        } else {
            (text(&agent, "provider").to_string(), value.clone())
        };
        // Restore the acknowledged value until the daemon accepts the change.
        self.sync_toolbar_controls(window, cx);
        if self.active_draft().is_some() {
            if field == "model" {
                if let Some(d) = self.active_draft_mut() {
                    d.setup["provider"] = json!(target_provider);
                    d.setup["model"] = json!(target_model);
                }
                self.persist_fork_drafts();
                self.sync_toolbar_controls(window, cx);
                cx.notify();
                return;
            }
            if self.draft_submitting.is_none()
                && self
                    .toolbar_options(field)
                    .iter()
                    .any(|c| c.id == target_model && !c.unavailable)
            {
                if let Some(d) = self.active_draft_mut() {
                    d.setup[actual_key(field)] = json!(target_model);
                }
                self.sync_toolbar_controls(window, cx);
                self.persist_fork_drafts();
                cx.notify();
            }
            return;
        }
        if field == "model" && target_provider == text(&agent, "provider") {
            self.staged_provider_switch = None;
            self.sync_toolbar_controls(window, cx);
        }
        let valid_choice = if field == "model" {
            self.state
                .providers
                .iter()
                .find(|p| text(p, "provider") == target_provider)
                .and_then(|p| p["models"].as_array())
                .is_some_and(|models| {
                    target_model.is_empty()
                        || models
                            .iter()
                            .any(|m| text(m, "id") == target_model && m["isSelectable"] != false)
                })
        } else {
            self.toolbar_options(field)
                .iter()
                .any(|c| c.id == target_model && !c.unavailable)
        };
        if !can_change(&self.state, &agent)
            || (field != "model" && text(&agent, actual_key(field)) == target_model)
            || (field == "model"
                && target_provider == text(&agent, "provider")
                && text(&agent, "model") == target_model)
            || !valid_choice
        {
            cx.notify();
            return;
        }
        if field == "model" && target_provider != text(&agent, "provider") {
            if !self.state.can_switch_provider {
                self.local_error = "当前主机不支持会话中的 Provider 切换".into();
                cx.notify();
                return;
            }
            self.staged_provider_switch = Some(super::StagedProviderSwitch {
                provider: target_provider,
                model: target_model,
            });
            self.sync_toolbar_controls(window, cx);
            cx.notify();
            return;
        }
        let value = target_model;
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
        let staged_model = self.staged_provider_switch.as_ref();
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
        if let Some(staged) = self.staged_provider_switch.as_ref() {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(format!("将于发送时切换到 {}", staged.provider)),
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
                crate::assets::provider_icon(
                    staged_model
                        .map(|s| s.provider.as_str())
                        .unwrap_or_else(|| text(&a, "provider")),
                ),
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
            let title = if field == "model" {
                if let Some(staged) = staged_model {
                    staged.model.as_str()
                } else {
                    choices
                        .iter()
                        .find(|c| c.id == text(&a, actual_key(field)))
                        .map(|c| c.label.as_str())
                        .unwrap_or_else(|| text(&a, actual_key(field)))
                }
            } else {
                choices
                    .iter()
                    .find(|c| c.id == text(&a, actual_key(field)))
                    .map(|c| c.label.as_str())
                    .unwrap_or_else(|| text(&a, actual_key(field)))
            };
            let width = (title
                .chars()
                .map(|c| if c.is_ascii() { 7.0 } else { 14.0 })
                .sum::<f32>()
                + 36.)
                .clamp(76., max_width);
            if field == "model" {
                row = row.child(
                    self.model_picker(
                        title,
                        staged_model
                            .map(|s| s.provider.as_str())
                            .unwrap_or_else(|| text(&a, "provider")),
                        width,
                        disabled,
                        _cx,
                    ),
                );
                continue;
            }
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
    fn toolbar_change_locks_match_the_original_client() {
        let mut state = Snapshot {
            ready: true,
            ..Snapshot::default()
        };
        let mut agent = json!({"id":"a","status":"idle"});
        assert!(can_change(&state, &agent));
        // The original client allows switching model/thinking/mode while a turn
        // is running; the daemon applies or queues the change.
        for status in ["running", "initializing", "idle"] {
            agent["status"] = json!(status);
            assert!(can_change(&state, &agent));
        }
        agent["archivedAt"] = json!("now");
        assert!(!can_change(&state, &agent));
        agent["archivedAt"] = Value::Null;
        state.busy = true;
        assert!(!can_change(&state, &agent));
    }
}
