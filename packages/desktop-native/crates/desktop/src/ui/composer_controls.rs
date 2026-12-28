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
fn find_model<'a>(provider: &'a Value, model_id: &str) -> Option<&'a Value> {
    let models = provider["models"].as_array()?;
    let trimmed = model_id.trim();
    if !trimmed.is_empty() {
        if let Some(exact) = models.iter().find(|m| text(m, "id") == trimmed) {
            return Some(exact);
        }
        if let Some(alias) = models.iter().find(|m| {
            m["aliases"]
                .as_array()
                .is_some_and(|aliases| aliases.iter().any(|a| a.as_str() == Some(trimmed)))
        }) {
            return Some(alias);
        }
    }
    models
        .iter()
        .find(|m| m["isDefault"] == true && m["isSelectable"] != false)
        .or_else(|| models.iter().find(|m| m["isSelectable"] != false))
        .or_else(|| models.first())
}
fn provider_by_id<'a>(state: &'a Snapshot, provider_id: &str) -> &'a Value {
    state
        .providers
        .iter()
        .find(|p| text(p, "provider") == provider_id)
        .unwrap_or(&Value::Null)
}
fn default_for_provider(provider: &Value, requested_model: &str) -> (String, String, String) {
    let model = if !requested_model.is_empty() {
        requested_model.to_string()
    } else {
        provider["models"]
            .as_array()
            .and_then(|models| {
                models
                    .iter()
                    .find(|m| m["isDefault"] == true && m["isSelectable"] != false)
                    .or_else(|| models.iter().find(|m| m["isSelectable"] != false))
            })
            .map(|m| text(m, "id").to_string())
            .unwrap_or_default()
    };
    let mode = text(provider, "defaultModeId")
        .to_string()
        .if_empty_or_else(|| {
            provider["modes"]
                .as_array()
                .and_then(|modes| modes.first())
                .map(|m| text(m, "id").to_string())
                .unwrap_or_default()
        });
    let thinking = find_model(provider, &model)
        .map(default_thinking_for_model)
        .unwrap_or_default();
    (model, mode, thinking)
}
fn default_thinking_for_model(model: &Value) -> String {
    let explicit = text(model, "defaultThinkingOptionId");
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    model["thinkingOptions"]
        .as_array()
        .and_then(|opts| opts.first())
        .map(|o| text(o, "id").to_string())
        .unwrap_or_default()
}
trait EmptyFallback {
    fn if_empty_or_else(self, f: impl FnOnce() -> String) -> String;
}
impl EmptyFallback for String {
    fn if_empty_or_else(self, f: impl FnOnce() -> String) -> String {
        if self.is_empty() { f() } else { self }
    }
}
fn options(agent: &Value, provider: &Value, field: &str) -> Vec<Choice> {
    let values = match field {
        "model" => provider["models"].as_array(),
        "mode" => agent["availableModes"]
            .as_array()
            .filter(|modes| !modes.is_empty())
            .or_else(|| {
                provider["modes"]
                    .as_array()
                    .filter(|modes| !modes.is_empty())
            }),
        _ => find_model(provider, text(agent, "model"))
            .and_then(|m| m["thinkingOptions"].as_array())
            .filter(|opts| !opts.is_empty()),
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
    if field == "thinking" {
        let current = text(agent, "thinkingOptionId");
        if values.is_some() && !current.is_empty() && !choices.iter().any(|c| c.id == current) {
            choices.push(Choice {
                id: current.to_string(),
                label: current.to_string(),
                description: String::new(),
                unavailable: false,
            });
        }
    }
    choices
}
fn apply_provider_switch_to_draft(
    setup: &mut Value,
    target_provider: &str,
    requested_model: &str,
    provider_val: &Value,
) {
    let (model, mode, thinking) = default_for_provider(provider_val, requested_model);
    setup["provider"] = json!(target_provider);
    setup["model"] = json!(model);
    setup["availableModes"] = provider_val
        .get("modes")
        .filter(|m| m.is_array())
        .cloned()
        .unwrap_or(Value::Null);
    setup["currentModeId"] = json!(mode);
    setup["thinkingOptionId"] = json!(thinking);
    setup["options"] = json!({});
    setup["controls"] = json!([]);
}
fn reconcile_thinking_for_model(
    provider_val: &Value,
    model_id: &str,
    current_thinking: &str,
) -> String {
    let Some(model) = find_model(provider_val, model_id) else {
        return String::new();
    };
    let Some(opts) = model["thinkingOptions"]
        .as_array()
        .filter(|o| !o.is_empty())
    else {
        return String::new();
    };
    if !current_thinking.is_empty() && opts.iter().any(|o| text(o, "id") == current_thinking) {
        return current_thinking.to_string();
    }
    default_thinking_for_model(model)
}
fn draft_controls_config(agent: &Value, cwd: &str) -> Option<(String, Value)> {
    let provider = text(agent, "provider");
    if provider.is_empty() || cwd.trim().is_empty() {
        return None;
    }
    let mut cfg = json!({
        "provider": provider,
        "cwd": cwd.trim(),
    });
    for (wire, key) in [
        ("model", "model"),
        ("modeId", "currentModeId"),
        ("thinkingOptionId", "thinkingOptionId"),
    ] {
        let value = text(agent, key);
        if !value.is_empty() {
            cfg[wire] = json!(value);
        }
    }
    if let Some(opts) = agent["options"].as_object().filter(|m| !m.is_empty()) {
        cfg["providerOptions"] = Value::Object(opts.clone());
    }
    let key = serde_json::to_string(&cfg).ok()?;
    Some((key, cfg))
}
fn read_toggle_value(control: &Value, options: &Value) -> bool {
    let key = text(control, "key");
    options
        .get(key)
        .and_then(Value::as_bool)
        .unwrap_or_else(|| control["defaultValue"].as_bool().unwrap_or(false))
}
fn read_select_value(control: &Value, options: &Value) -> String {
    let key = text(control, "key");
    if let Some(value) = options.get(key).and_then(Value::as_str)
        && control["choices"]
            .as_array()
            .is_some_and(|choices| choices.iter().any(|c| text(c, "value") == value))
    {
        return value.to_string();
    }
    text(control, "defaultValue").to_string()
}
fn is_control_active(control: &Value, options: &Value) -> bool {
    if text(control, "type") == "toggle" {
        read_toggle_value(control, options)
    } else {
        let value = read_select_value(control, options);
        !value.is_empty() && value != text(control, "defaultValue")
    }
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
        items.push(Choice {
            id: encode_model_choice(provider_id, ""),
            label: "默认模型".into(),
            description: String::new(),
            unavailable: false,
        });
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

fn favorite_key(provider: &str, model_id: &str) -> String {
    format!("{provider}:{model_id}")
}

fn preferred_for_provider(
    provider: &Value,
    requested_model: &str,
    pref: Option<&crate::config::ProviderPreference>,
) -> (String, String, String, serde_json::Map<String, Value>) {
    let (default_model, default_mode, default_thinking) =
        default_for_provider(provider, requested_model);
    let Some(pref) = pref else {
        return (
            default_model,
            default_mode,
            default_thinking,
            serde_json::Map::new(),
        );
    };
    let model = if !requested_model.is_empty() {
        requested_model.to_string()
    } else if !pref.model.is_empty()
        && provider["models"].as_array().is_some_and(|ms| {
            ms.iter()
                .any(|m| text(m, "id") == pref.model && m["isSelectable"] != false)
        })
    {
        pref.model.clone()
    } else {
        default_model
    };
    let mode = if !pref.mode.is_empty()
        && provider["modes"]
            .as_array()
            .is_some_and(|ms| ms.iter().any(|m| text(m, "id") == pref.mode))
    {
        pref.mode.clone()
    } else {
        default_mode
    };
    let thinking = reconcile_thinking_for_model(provider, &model, &pref.thinking);
    let mut options = serde_json::Map::new();
    for (k, v) in &pref.options {
        options.insert(k.clone(), v.clone());
    }
    (model, mode, thinking, options)
}

fn model_picker_item(
    colors: Palette,
    label: &str,
    description: &str,
    selected: bool,
    favorite: Option<(String, bool)>,
    view: WeakEntity<Desktop>,
    value: String,
) -> AnyElement {
    let id = SharedString::from(format!("model-picker-item-{value}"));
    let click_value = value.clone();
    let star_view = view.clone();
    div()
        .id(id)
        .w_full()
        .px_2()
        .py_1()
        .rounded_md()
        .when(selected, |r| r.bg(rgb(colors.hover)))
        .hover(|r| r.bg(rgb(colors.hover)))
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .child(label.to_string()),
                )
                .when_some(favorite, |r, (fav_key, is_fav)| {
                    r.child(
                        div()
                            .id(SharedString::from(format!("fav-model-{fav_key}")))
                            .px_1()
                            .text_xs()
                            .text_color(rgb(if is_fav {
                                colors.warning
                            } else {
                                colors.subtle
                            }))
                            .hover(|s| s.text_color(rgb(colors.warning)))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = star_view.update(cx, |this, cx| {
                                    this.toggle_favorite_model(&fav_key, cx);
                                });
                            })
                            .child(if is_fav { "★" } else { "☆" }),
                    )
                })
                .when(selected, |r| {
                    r.child(
                        Icon::new(gpui_kit::assets::IconName::Check)
                            .size(px(14.))
                            .text_color(rgb(colors.muted)),
                    )
                }),
        )
        .when(!description.is_empty(), |r| {
            r.child(
                div()
                    .text_xs()
                    .text_color(rgb(colors.muted))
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
        let colors = *palette(cx);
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
        let effective = self.effective_agent();
        let effective_provider = text(&effective, "provider").to_string();
        let selected_model = if selected_provider == effective_provider {
            text(&effective, "model").to_string()
        } else {
            String::new()
        };
        let query = self.model_picker_search.read(cx).value().to_string();
        let search = self.model_picker_search.clone();
        let view = cx.entity().downgrade();
        let open_view = view.clone();
        let selected_provider_for_open = provider_id.to_string();
        let provider_for_icon = provider_id.to_string();
        let trigger = Button::new("composer-model-picker-trigger")
            .label(title.to_string())
            .icon(crate::assets::provider_icon(&provider_for_icon))
            .ghost()
            .small()
            .w(px(width))
            .dropdown_caret(true)
            .disabled(disabled)
            .accessibility_label("选择模型和 Provider");
        let favorites = self.settings.host().favorite_models;
        let retry_cwd = text(&self.current_agent(), "cwd").to_string();
        let providers_error = self.state.providers_error.clone();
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
                    .border_color(rgb(colors.border))
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(rgb(colors.muted))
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
                            .when(active, |r| r.bg(rgb(colors.hover)))
                            .hover(|r| r.bg(rgb(colors.hover)))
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
                if query.trim().is_empty() && !favorites.is_empty() {
                    let mut fav_items = Vec::new();
                    for provider in &providers {
                        let pid = text(provider, "provider");
                        if let Some(items) = provider["models"].as_array() {
                            for model in items {
                                let mid = text(model, "id");
                                let fkey = favorite_key(pid, mid);
                                if favorites.contains(&fkey) {
                                    let lbl = if text(model, "label").is_empty() {
                                        mid.to_string()
                                    } else {
                                        text(model, "label").to_string()
                                    };
                                    fav_items.push((
                                        pid.to_string(),
                                        mid.to_string(),
                                        lbl,
                                        text(model, "description").to_string(),
                                        fkey,
                                    ));
                                }
                            }
                        }
                    }
                    if !fav_items.is_empty() {
                        models = models.child(
                            div()
                                .px_2()
                                .py_1()
                                .text_xs()
                                .text_color(rgb(colors.muted))
                                .child("收藏模型"),
                        );
                        for (pid, mid, lbl, desc, fkey) in fav_items {
                            let value = encode_model_choice(&pid, &mid);
                            let is_sel = pid == active_provider_for_content
                                && mid == selected_model
                                && selected_provider == pid;
                            models = models.child(model_picker_item(
                                colors,
                                &lbl,
                                &desc,
                                is_sel,
                                Some((fkey, true)),
                                content_view.clone(),
                                value,
                            ));
                        }
                    }
                }
                if let Some(provider) = current {
                    let provider_name = if text(provider, "displayName").is_empty() {
                        selected_provider.clone()
                    } else {
                        text(provider, "displayName").to_string()
                    };
                    let has_error = !providers_error.is_empty()
                        || text(provider, "status") == "error"
                        || !text(provider, "error").is_empty();
                    models = models.child(
                        div()
                            .px_2()
                            .py_1()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(colors.muted))
                                    .child(provider_name),
                            )
                            .when(has_error, |r| {
                                let retry_view = content_view.clone();
                                let cwd = retry_cwd.clone();
                                r.child(
                                    Button::new("retry-model-provider")
                                        .label("重试")
                                        .ghost()
                                        .small()
                                        .on_click(move |_, _, cx| {
                                            let _ = retry_view.update(cx, |this, cx| {
                                                this.dispatch(Command::Providers(cwd.clone()), cx);
                                            });
                                        }),
                                )
                            }),
                    );
                    {
                        let click_view = content_view.clone();
                        let value = encode_model_choice(&selected_provider, "");
                        let is_selected = selected_provider == active_provider_for_content
                            && selected_model.is_empty();
                        models = models.child(model_picker_item(
                            colors,
                            "默认模型",
                            "",
                            is_selected,
                            None,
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
                            let fkey = favorite_key(&selected_provider, &id);
                            let is_fav = favorites.contains(&fkey);
                            let click_view = content_view.clone();
                            let value = encode_model_choice(&selected_provider, &id);
                            models = models.child(model_picker_item(
                                colors,
                                &label,
                                &description,
                                id == selected_model,
                                Some((fkey, is_fav)),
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
                            .text_size(rems(13. / 14.))
                            .w_full(),
                    )
                    .child(div().flex_1().min_h_0().flex().child(rail).child(models))
            })
            .into_any_element()
    }
    fn effective_agent(&self) -> Value {
        let mut agent = self.current_agent();
        let is_draft = self.active_draft().is_some();
        let use_dynamic_controls = is_draft || self.staged_provider_switch.is_some();
        if !is_draft && let Some(staged) = self.staged_provider_switch.as_ref() {
            let target_provider = provider_by_id(&self.state, &staged.provider);
            agent["provider"] = json!(staged.provider);
            agent["model"] = json!(staged.model);
            agent["currentModeId"] = json!(staged.mode);
            agent["thinkingOptionId"] = json!(staged.thinking);
            agent["availableModes"] = target_provider
                .get("modes")
                .filter(|m| m.is_array())
                .cloned()
                .unwrap_or(Value::Null);
            let mut merged = serde_json::Map::new();
            if let Some(resolved) = self.state.provider_controls_options.as_object() {
                merged.extend(resolved.clone());
            }
            merged.extend(staged.options.clone());
            agent["options"] = Value::Object(merged);
            agent["controls"] = json!([]);
        }
        if use_dynamic_controls {
            let cwd = text(&agent, "cwd").to_string();
            let desired_key = draft_controls_config(&agent, &cwd).map(|(k, _)| k);
            if desired_key.as_deref() == Some(self.state.provider_controls_key.as_str()) {
                agent["controls"] = json!(self.state.provider_controls);
                if !is_draft {
                    let mut merged = serde_json::Map::new();
                    if let Some(resolved) = self.state.provider_controls_options.as_object() {
                        merged.extend(resolved.clone());
                    }
                    if let Some(staged) = self.staged_provider_switch.as_ref() {
                        merged.extend(staged.options.clone());
                    }
                    agent["options"] = Value::Object(merged);
                } else if let Some(resolved) = self.state.provider_controls_options.as_object() {
                    let mut merged = resolved.clone();
                    if let Some(edits) = agent["options"].as_object() {
                        merged.extend(edits.clone());
                    }
                    agent["options"] = Value::Object(merged);
                }
            } else {
                agent["controls"] = json!([]);
            }
        }
        agent
    }
    pub(super) fn ensure_provider_controls(&mut self, cx: &mut Context<Self>) {
        if !self.state.ready || self.stress {
            return;
        }
        let is_draft = self.active_draft().is_some();
        if !is_draft && self.staged_provider_switch.is_none() {
            return;
        }
        let mut probe = self.current_agent();
        if !is_draft && let Some(staged) = self.staged_provider_switch.as_ref() {
            probe["provider"] = json!(staged.provider);
            probe["model"] = json!(staged.model);
            probe["currentModeId"] = json!(staged.mode);
            probe["thinkingOptionId"] = json!(staged.thinking);
            probe["options"] = Value::Object(staged.options.clone());
        }
        let cwd = self
            .active_draft()
            .map(|d| d.path.clone())
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| text(&probe, "cwd").to_string());
        let Some((request_key, draft_config)) = draft_controls_config(&probe, &cwd) else {
            return;
        };
        if self.provider_controls_requested.as_deref() == Some(request_key.as_str()) {
            return;
        }
        self.provider_controls_requested = Some(request_key.clone());
        self.dispatch(
            Command::ProviderControls {
                request_key,
                draft_config,
            },
            cx,
        );
    }
    fn toolbar_options(&self, field: &str) -> Vec<Choice> {
        let agent = self.effective_agent();
        let provider = provider_of(&self.state, &agent);
        options(&agent, provider, field)
    }
    pub(super) fn sync_toolbar_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agent = self.effective_agent();
        let provider = provider_of(&self.state, &agent);
        for (field, picker) in [
            ("model", &self.toolbar_model),
            ("mode", &self.toolbar_mode),
            ("thinking", &self.toolbar_thinking),
        ] {
            let (groups, selected) = if field == "model" {
                grouped_model_options(
                    &self.state,
                    &self.current_agent(),
                    self.staged_provider_switch.as_ref(),
                )
            } else {
                (
                    grouped_options(&agent, provider, field),
                    text(&agent, actual_key(field)).to_string(),
                )
            };
            picker.update(cx, |s, cx| {
                s.set_items(groups, window, cx);
                s.set_selected_value(&selected, window, cx);
            });
        }
    }
    fn toggle_favorite_model(&mut self, fav_key: &str, cx: &mut Context<Self>) {
        let favs = &mut self.settings.host_mut().favorite_models;
        if let Some(pos) = favs.iter().position(|k| k == fav_key) {
            favs.remove(pos);
        } else {
            favs.push(fav_key.to_string());
        }
        if !self.temporary_connection {
            let _ = self.settings.save();
        }
        cx.notify();
    }
    fn remember_provider_pref(&mut self, provider: &str, field: &str, value: &str) {
        if provider.is_empty() {
            return;
        }
        let pref = self
            .settings
            .host_mut()
            .provider_preferences
            .entry(provider.to_string())
            .or_default();
        match field {
            "model" => pref.model = value.to_string(),
            "mode" => pref.mode = value.to_string(),
            "thinking" => pref.thinking = value.to_string(),
            _ => return,
        }
        if !self.temporary_connection {
            let _ = self.settings.save();
        }
    }
    fn remember_provider_option(&mut self, provider: &str, key: &str, value: &Value) {
        if provider.is_empty() || key.is_empty() {
            return;
        }
        let pref = self
            .settings
            .host_mut()
            .provider_preferences
            .entry(provider.to_string())
            .or_default();
        pref.options.insert(key.to_string(), value.clone());
        if !self.temporary_connection {
            let _ = self.settings.save();
        }
    }
    fn apply_option_control(&mut self, key: String, value: Value, cx: &mut Context<Self>) {
        let active_provider = text(&self.effective_agent(), "provider").to_string();
        self.remember_provider_option(&active_provider, &key, &value);
        if self.active_draft().is_some() {
            if self.draft_submitting.is_some() {
                return;
            }
            if let Some(d) = self.active_draft_mut() {
                if !d.setup["options"].is_object() {
                    d.setup["options"] = json!({});
                }
                d.setup["options"][&key] = value;
            }
            self.persist_fork_drafts();
            cx.notify();
            return;
        }
        if let Some(staged) = self.staged_provider_switch.as_mut() {
            staged.options.insert(key, value);
            cx.notify();
            return;
        }
        let agent = self.current_agent();
        if !can_change(&self.state, &agent) {
            return;
        }
        if self.stress {
            if let Some(a) = Arc::make_mut(&mut self.state.agents)
                .iter_mut()
                .find(|a| a["id"] == agent["id"])
            {
                if !a["options"].is_object() {
                    a["options"] = json!({});
                }
                a["options"][&key] = value;
            }
            cx.notify();
            return;
        }
        self.dispatch(
            Command::ConfigureOption {
                agent_id: text(&agent, "id").into(),
                provider: text(&agent, "provider").into(),
                key,
                value,
            },
            cx,
        );
        cx.notify();
    }
    pub(super) fn apply_toolbar_choice(
        &mut self,
        field: &str,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let live_agent = self.current_agent();
        let effective = self.effective_agent();
        let (target_provider, target_model) = if field == "model" {
            let (provider, model) = decode_model_choice(&value);
            (
                if provider.is_empty() {
                    text(&effective, "provider").to_string()
                } else {
                    provider.to_string()
                },
                model.to_string(),
            )
        } else {
            (text(&effective, "provider").to_string(), value.clone())
        };
        // Restore the acknowledged value until the daemon accepts the change.
        self.sync_toolbar_controls(window, cx);
        if self.active_draft().is_some() {
            if self.draft_submitting.is_some() {
                return;
            }
            if field == "model" {
                let current_provider = text(&live_agent, "provider").to_string();
                let target_provider_val = provider_by_id(&self.state, &target_provider).clone();
                if target_provider != current_provider {
                    if let Some(d) = self.active_draft_mut() {
                        apply_provider_switch_to_draft(
                            &mut d.setup,
                            &target_provider,
                            &target_model,
                            &target_provider_val,
                        );
                    }
                    self.provider_controls_requested = None;
                } else {
                    let current_thinking = text(&live_agent, "thinkingOptionId").to_string();
                    let next_thinking = reconcile_thinking_for_model(
                        &target_provider_val,
                        &target_model,
                        &current_thinking,
                    );
                    if let Some(d) = self.active_draft_mut() {
                        d.setup["model"] = json!(target_model);
                        d.setup["thinkingOptionId"] = json!(next_thinking);
                    }
                    self.provider_controls_requested = None;
                }
                self.persist_fork_drafts();
                self.sync_toolbar_controls(window, cx);
                self.ensure_provider_controls(cx);
                cx.notify();
                return;
            }
            if self
                .toolbar_options(field)
                .iter()
                .any(|c| c.id == target_model && !c.unavailable)
            {
                if let Some(d) = self.active_draft_mut() {
                    d.setup[actual_key(field)] = json!(target_model);
                }
                self.provider_controls_requested = None;
                self.sync_toolbar_controls(window, cx);
                self.ensure_provider_controls(cx);
                self.persist_fork_drafts();
                cx.notify();
            }
            return;
        }
        if field == "model" && target_provider == text(&live_agent, "provider") {
            let had_staged = self.staged_provider_switch.take().is_some();
            if had_staged {
                self.provider_controls_requested = None;
            }
            self.sync_toolbar_controls(window, cx);
            if text(&live_agent, "model") == target_model {
                cx.notify();
                return;
            }
        }
        if field != "model"
            && let Some(staged) = self.staged_provider_switch.as_ref()
        {
            if !self
                .toolbar_options(field)
                .iter()
                .any(|c| c.id == target_model && !c.unavailable)
            {
                cx.notify();
                return;
            }
            let current = match field {
                "mode" => staged.mode.as_str(),
                _ => staged.thinking.as_str(),
            };
            if current == target_model {
                cx.notify();
                return;
            }
            if let Some(staged) = self.staged_provider_switch.as_mut() {
                if field == "mode" {
                    staged.mode = target_model;
                } else {
                    staged.thinking = target_model;
                }
            }
            self.provider_controls_requested = None;
            self.sync_toolbar_controls(window, cx);
            self.ensure_provider_controls(cx);
            cx.notify();
            return;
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
        if !can_change(&self.state, &live_agent)
            || (field != "model" && text(&live_agent, actual_key(field)) == target_model)
            || (field == "model"
                && target_provider == text(&live_agent, "provider")
                && text(&live_agent, "model") == target_model)
            || !valid_choice
        {
            cx.notify();
            return;
        }
        if field == "model" && target_provider != text(&live_agent, "provider") {
            if !self.state.can_switch_provider {
                self.local_error = "当前主机不支持会话中的 Provider 切换".into();
                cx.notify();
                return;
            }
            let provider_val = provider_by_id(&self.state, &target_provider).clone();
            let same_staged = self
                .staged_provider_switch
                .as_ref()
                .is_some_and(|s| s.provider == target_provider);
            if same_staged {
                let current_thinking = self
                    .staged_provider_switch
                    .as_ref()
                    .map(|s| s.thinking.clone())
                    .unwrap_or_default();
                let next_thinking =
                    reconcile_thinking_for_model(&provider_val, &target_model, &current_thinking);
                if let Some(staged) = self.staged_provider_switch.as_mut() {
                    staged.model = target_model;
                    staged.thinking = next_thinking;
                }
            } else {
                let (model, mode, thinking, options) = preferred_for_provider(
                    &provider_val,
                    &target_model,
                    self.settings
                        .host()
                        .provider_preferences
                        .get(&target_provider),
                );
                self.staged_provider_switch = Some(super::StagedProviderSwitch {
                    provider: target_provider,
                    model,
                    mode,
                    thinking,
                    options,
                });
            }
            self.provider_controls_requested = None;
            self.sync_toolbar_controls(window, cx);
            self.ensure_provider_controls(cx);
            cx.notify();
            return;
        }
        let value = target_model;
        self.remember_provider_pref(text(&live_agent, "provider"), field, &value);
        if self.stress {
            // Preview is isolated from the network and saved configuration.
            if let Some(a) = Arc::make_mut(&mut self.state.agents)
                .iter_mut()
                .find(|a| a["id"] == live_agent["id"])
            {
                a[actual_key(field)] = json!(value);
            }
            self.update_current_controls(window, cx);
        } else {
            self.dispatch(
                Command::Configure {
                    agent_id: text(&live_agent, "id").into(),
                    provider: text(&live_agent, "provider").into(),
                    field: field.into(),
                    value: (!value.is_empty()).then_some(value),
                },
                cx,
            );
        }
        cx.notify();
    }
    pub(super) fn toolbar_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let a = self.effective_agent();
        let active_provider = text(&a, "provider");
        let disabled = if self.active_draft().is_some() {
            self.draft_submitting.is_some()
                || self.state.providers_loading
                || !self.state.providers_error.is_empty()
        } else {
            !can_change(&self.state, &self.current_agent())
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
                    .on_click(cx.listener(|this, _, window, cx| this.choose_images(window, cx))),
            );
        if let Some(staged) = self.staged_provider_switch.as_ref() {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(rgb(colors.muted))
                    .child(format!("将于发送时切换到 {}", staged.provider)),
            );
        }
        if let Some(d) = self
            .active_draft()
            .filter(|d| d.project_conversation && d.workspace["projectKind"] == "git")
        {
            let view = cx.entity().downgrade();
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
                crate::assets::provider_icon(active_provider),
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
            if field != "model" && choices.iter().all(|c| c.id.is_empty()) {
                continue;
            }
            let title = choices
                .iter()
                .find(|c| c.id == text(&a, actual_key(field)))
                .map(|c| c.label.as_str())
                .unwrap_or_else(|| text(&a, actual_key(field)));
            let width = (title
                .chars()
                .map(|c| if c.is_ascii() { 7.0 } else { 14.0 })
                .sum::<f32>()
                + 36.)
                .clamp(76., max_width);
            if field == "model" {
                row = row.child(self.model_picker(title, active_provider, width, disabled, cx));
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
                    .hover(|s| s.bg(rgb(colors.hover)))
                    .child(icon.size(px(17.)).text_color(rgb(colors.muted)))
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
        // Render provider-specific option controls (e.g. Codex Speed/Plan,
        // Claude Fast/Ultracode, OpenCode/ACP Auto Accept) dynamically.
        if let Some(controls) = a["controls"].as_array() {
            let options_val = &a["options"];
            for control in controls {
                let key = text(control, "key").to_string();
                if key.is_empty() {
                    continue;
                }
                let label = text(control, "label").to_string();
                let tooltip = if !text(control, "tooltip").is_empty() {
                    text(control, "tooltip").to_string()
                } else {
                    label.clone()
                };
                let active = is_control_active(control, options_val);
                let icon_name = text(control, "icon").to_string();
                let icon =
                    crate::assets::option_control_icon(&icon_name).text_color(rgb(if active {
                        match key.as_str() {
                            "fast_mode" | "service_tier" => colors.warning,
                            "auto_accept" => colors.green,
                            "ultracode" => colors.purple,
                            "plan_mode" => colors.plan,
                            _ => colors.green,
                        }
                    } else {
                        colors.muted
                    }));
                match text(control, "type") {
                    "toggle" => {
                        let enabled = read_toggle_value(control, options_val);
                        let toggle_tooltip =
                            format!("{tooltip}: {}", if enabled { "已开启" } else { "已关闭" });
                        let click_key = key.clone();
                        row = row.child(
                            Button::new(SharedString::from(format!("composer-opt-{key}")))
                                .icon(icon)
                                .ghost()
                                .small()
                                .size(px(30.))
                                .rounded(px(7.))
                                .accessibility_label(label)
                                .tooltip(toggle_tooltip)
                                .disabled(disabled)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply_option_control(
                                        click_key.clone(),
                                        json!(!enabled),
                                        cx,
                                    );
                                })),
                        );
                    }
                    "select" => {
                        let current = read_select_value(control, options_val);
                        let choices: Vec<(String, String)> = control["choices"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|c| {
                                let value = text(c, "value").to_string();
                                let lbl = if !text(c, "label").is_empty() {
                                    text(c, "label").to_string()
                                } else {
                                    value.clone()
                                };
                                (value, lbl)
                            })
                            .collect();
                        if choices.is_empty() {
                            continue;
                        }
                        let current_label = choices
                            .iter()
                            .find(|(v, _)| v == &current)
                            .map(|(_, l)| l.clone())
                            .unwrap_or_else(|| label.clone());
                        let icon_only = text(control, "desktopTrigger") == "icon";
                        let select_tooltip = if icon_only {
                            format!("{label}: {current_label}")
                        } else {
                            tooltip
                        };
                        let view = cx.entity().downgrade();
                        let menu_key = key.clone();
                        let menu_choices = choices.clone();
                        let menu_current = current.clone();
                        let mut trigger =
                            Button::new(SharedString::from(format!("composer-opt-{key}")))
                                .icon(icon)
                                .ghost()
                                .small()
                                .rounded(px(7.))
                                .accessibility_label(label)
                                .tooltip(select_tooltip)
                                .disabled(disabled);
                        trigger = if icon_only {
                            trigger.size(px(30.))
                        } else {
                            trigger.label(current_label).dropdown_caret(true)
                        };
                        row = row.child(trigger.dropdown_menu_with_anchor(
                            Anchor::BottomLeft,
                            move |menu, _, _| {
                                let mut m = menu;
                                for (value, lbl) in &menu_choices {
                                    let click_view = view.clone();
                                    let click_key = menu_key.clone();
                                    let click_val = value.clone();
                                    m = m.item(
                                        PopupMenuItem::new(lbl.clone())
                                            .checked(value == &menu_current)
                                            .on_click(move |_, _, cx| {
                                                let _ = click_view.update(cx, |this, cx| {
                                                    this.apply_option_control(
                                                        click_key.clone(),
                                                        json!(click_val.clone()),
                                                        cx,
                                                    );
                                                });
                                            }),
                                    );
                                }
                                m
                            },
                        ));
                    }
                    _ => {}
                }
            }
        }
        row.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        apply_provider_switch_to_draft, can_change, default_for_provider, options,
        reconcile_thinking_for_model,
    };
    use paseo_native_client::Snapshot;
    use paseo_native_protocol::{Value, json};
    #[test]
    fn switching_provider_in_draft_resets_modes_thinking_and_options() {
        let mut setup = json!({
            "provider": "codex",
            "model": "gpt-5",
            "currentModeId": "full-access",
            "availableModes": [{"id": "full-access", "label": "Full Access"}],
            "thinkingOptionId": "xhigh",
            "options": {"service_tier": "fast"},
            "controls": [{"type": "select", "key": "service_tier"}]
        });
        let claude = json!({
            "provider": "claude",
            "defaultModeId": "default",
            "modes": [{"id": "default", "label": "Default"}, {"id": "plan", "label": "Plan"}],
            "models": [
                {"id": "claude-opus-4", "isDefault": true, "thinkingOptions": [{"id": "high", "label": "High"}], "defaultThinkingOptionId": "high"},
                {"id": "claude-haiku", "thinkingOptions": []}
            ]
        });
        apply_provider_switch_to_draft(&mut setup, "claude", "", &claude);
        assert_eq!(setup["provider"], "claude");
        assert_eq!(setup["model"], "claude-opus-4");
        assert_eq!(setup["currentModeId"], "default");
        assert_eq!(setup["thinkingOptionId"], "high");
        assert_eq!(setup["options"], json!({}));
        assert_eq!(setup["controls"], json!([]));
        assert_eq!(options(&setup, &claude, "mode").len(), 2);
        assert_eq!(options(&setup, &claude, "mode")[0].id, "default");
        // Model without thinking options drops the thinking choices.
        assert_eq!(
            reconcile_thinking_for_model(&claude, "claude-haiku", "high"),
            ""
        );
        setup["model"] = json!("claude-haiku");
        setup["thinkingOptionId"] = json!("");
        assert!(
            options(&setup, &claude, "thinking")
                .iter()
                .all(|c| c.id.is_empty())
        );
        // Provider without modes clears availableModes so no stale modes remain.
        let pi = json!({"provider": "pi", "models": [{"id": "pi-1", "isDefault": true}]});
        let (model, mode, thinking) = default_for_provider(&pi, "");
        assert_eq!(
            (model.as_str(), mode.as_str(), thinking.as_str()),
            ("pi-1", "", "")
        );
        apply_provider_switch_to_draft(&mut setup, "pi", "", &pi);
        assert!(options(&setup, &pi, "mode").is_empty());
    }
    #[test]
    fn empty_available_modes_falls_back_to_provider_modes_and_aliases_match_thinking() {
        let agent = json!({"provider": "claude", "model": "opus-alias", "availableModes": []});
        let provider = json!({
            "models": [{
                "id": "claude-opus-4",
                "aliases": ["opus-alias"],
                "thinkingOptions": [{"id": "high", "label": "高"}]
            }],
            "modes": [{"id": "plan", "label": "计划"}]
        });
        assert_eq!(options(&agent, &provider, "mode")[0].id, "plan");
        assert_eq!(options(&agent, &provider, "thinking")[1].id, "high");
    }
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
