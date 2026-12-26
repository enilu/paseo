use super::*;

#[derive(Debug, PartialEq)]
struct Marker {
    title: String,
    endpoints: String,
    context: Option<String>,
    trimmed: Option<String>,
}

fn endpoint(provider: &str, model: &str, providers: &[Value]) -> (String, String) {
    let entry = providers.iter().find(|p| text(p, "provider") == provider);
    let label = entry
        .and_then(|p| p["label"].as_str())
        .unwrap_or(provider)
        .to_string();
    let model_label = entry
        .and_then(|p| p["models"].as_array())
        .and_then(|models| models.iter().find(|m| text(m, "id") == model))
        .and_then(|m| m["label"].as_str())
        .unwrap_or(model);
    let full = if model.is_empty() {
        label.clone()
    } else {
        format!("{label} ({model_label})")
    };
    (label, full)
}

fn grouped(n: u64) -> String {
    let value = n.to_string();
    let mut result = String::new();
    for (index, ch) in value.chars().enumerate() {
        if index > 0 && (value.len() - index).is_multiple_of(3) {
            result.push(',');
        }
        result.push(ch);
    }
    result
}

impl Marker {
    fn from_item(item: &Value, providers: &[Value]) -> Option<Self> {
        if text(item, "type") != "provider_switch" {
            return None;
        }
        let (from, from_full) = endpoint(
            text(item, "fromProvider"),
            text(item, "fromModel"),
            providers,
        );
        let (to, to_full) = endpoint(text(item, "toProvider"), text(item, "toModel"), providers);
        let context = item.get("context").filter(|v| v.is_object());
        let summary = context.map(|c| {
            format!(
                "已传递 {} 项上下文（{} / {} 字符）",
                c["includedItems"].as_u64().unwrap_or(0),
                grouped(c["charCount"].as_u64().unwrap_or(0)),
                grouped(c["budgetChars"].as_u64().unwrap_or(0))
            )
        });
        let trimmed = context
            .filter(|c| c["truncated"] == true)
            .and_then(|c| c["omittedReasons"].as_array())
            .filter(|reasons| !reasons.is_empty())
            .map(|reasons| {
                let reasons = reasons
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|r| match r {
                        "tail_window_limit" => "超出窗口的早期历史",
                        "char_budget" => "字符预算限制",
                        other => other,
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("已裁剪：{reasons}")
            });
        Some(Self {
            title: format!("已从 {from} 切换到 {to}"),
            endpoints: format!("{from_full} → {to_full}"),
            context: summary,
            trimmed,
        })
    }
}

impl Desktop {
    pub(super) fn provider_switch_marker(
        &mut self,
        index: usize,
        key: String,
        item: &Value,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let colors = *palette(cx);
        let marker = Marker::from_item(item, &self.state.providers)?;
        let expandable = marker.context.is_some();
        let expanded = expandable && self.detail_overrides.get(&key).copied().unwrap_or(false);
        let toggle = key.clone();
        let line = || {
            div()
                .flex_1()
                .min_w(px(12.))
                .h(px(1.))
                .bg(rgb(colors.border))
        };
        let trigger = Button::new(("provider-switch", index))
            .ghost()
            .small()
            .min_w_0()
            .max_w(relative(0.85))
            .accessibility_label(marker.title.clone())
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(rems(13. / 14.))
                    .text_color(rgb(colors.muted))
                    .child(Icon::new(gpui_kit::assets::IconName::ArrowRightLeft).size(px(12.)))
                    .child(div().min_w_0().truncate().child(marker.title))
                    .child(
                        div()
                            .w(px(12.))
                            .h(px(12.))
                            .flex_shrink_0()
                            .when(expandable, |d| {
                                d.child(
                                    Icon::new(if expanded {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(px(12.)),
                                )
                            }),
                    ),
            )
            .when(expandable, |button| {
                button.on_click(cx.listener(move |this, _, _, cx| {
                    this.detail_overrides.insert(toggle.clone(), !expanded);
                    this.list.remeasure_items(index..index + 1);
                    cx.notify();
                }))
            });
        Some(
            div()
                .id(SharedString::from(key))
                .w_full()
                .px(self.chat_gutter())
                .py_2()
                .flex()
                .justify_center()
                .child(
                    self.content_column()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(line())
                                .child(trigger)
                                .child(line()),
                        )
                        .when(expanded, |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .max_w(px(480.))
                                    .mx_auto()
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(colors.border))
                                    .bg(self.surface(colors.surface, 0.9))
                                    .text_size(rems(12. / 14.))
                                    .text_color(rgb(colors.muted))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(marker.endpoints)
                                    .children(marker.context)
                                    .children(marker.trimmed),
                            )
                        }),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Marker;
    use crate::ui::chat_preferences;
    use paseo_native_protocol::json;
    use std::{collections::HashSet, sync::Arc};

    #[test]
    fn committed_switch_shows_catalog_labels_and_context_details() {
        let providers = vec![
            json!({"provider":"codex","label":"Codex","models":[{"id":"gpt-test","label":"GPT Test"}]}),
            json!({"provider":"antigravity","label":"Antigravity","models":[{"id":"gemini-test","label":"Gemini Test"}]}),
        ];
        let item = json!({"type":"provider_switch","fromProvider":"codex","toProvider":"antigravity",
            "fromModel":"gpt-test","toModel":"gemini-test","context":{"includedItems":12,"charCount":12345,"budgetChars":100000,
            "truncated":true,"omittedReasons":["tail_window_limit","char_budget","future_reason"]}});
        let marker = Marker::from_item(&item, &providers).unwrap();
        assert_eq!(marker.title, "已从 Codex 切换到 Antigravity");
        assert_eq!(
            marker.endpoints,
            "Codex (GPT Test) → Antigravity (Gemini Test)"
        );
        assert_eq!(
            marker.context.as_deref(),
            Some("已传递 12 项上下文（12,345 / 100,000 字符）")
        );
        assert_eq!(
            marker.trimmed.as_deref(),
            Some("已裁剪：超出窗口的早期历史, 字符预算限制, future_reason")
        );
    }

    #[test]
    fn historical_switch_survives_unavailable_catalog_and_optional_models() {
        let item = json!({"type":"provider_switch","fromProvider":"old-provider","toProvider":"codex",
            "fromModel":"retired-model","toModel":null,"context":{"includedItems":0,"charCount":0,"budgetChars":900,
            "truncated":false,"omittedReasons":["char_budget"]}});
        let marker = Marker::from_item(&item, &[]).unwrap();
        assert_eq!(marker.title, "已从 old-provider 切换到 codex");
        assert_eq!(marker.endpoints, "old-provider (retired-model) → codex");
        assert_eq!(
            marker.context.as_deref(),
            Some("已传递 0 项上下文（0 / 900 字符）")
        );
        assert_eq!(marker.trimmed, None);
        assert!(
            Marker::from_item(&json!({"type":"assistant_message","text":"reply"}), &[]).is_none()
        );
    }

    #[test]
    fn turn_folding_keeps_the_switch_between_old_and_new_provider_messages() {
        let entries = [
            json!({"type":"user_message","messageId":"u1"}),
            json!({"type":"tool_call","callId":"t1"}),
            json!({"type":"assistant_message","messageId":"a1"}),
            json!({"type":"provider_switch","fromProvider":"codex","toProvider":"antigravity"}),
            json!({"type":"user_message","messageId":"u2"}),
            json!({"type":"assistant_message","messageId":"a2"}),
        ]
        .into_iter()
        .enumerate()
        .map(|(seq, item)| {
            Arc::new(paseo_native_protocol::TimelineEntry {
                item,
                seq_start: seq as u64,
                seq_end: seq as u64,
                timestamp: String::new(),
                turn_id: None,
            })
        })
        .collect::<Vec<_>>();
        let folded = chat_preferences::fold_turns(&entries, false, &HashSet::new());
        assert!(folded.hidden.contains(&1));
        assert!(!folded.hidden.contains(&3));
        assert_eq!(
            Marker::from_item(&entries[3].item, &[]).unwrap().title,
            "已从 codex 切换到 antigravity"
        );
    }

    #[test]
    fn switch_without_details_is_a_plain_marker_and_icon_is_bundled() {
        let marker = Marker::from_item(
            &json!({"type":"provider_switch","fromProvider":"a","toProvider":"b"}),
            &[],
        )
        .unwrap();
        assert_eq!(marker.context, None);
        let path = gpui_kit::assets::IconName::ArrowRightLeft.path();
        assert!(
            gpui_kit::AssetSource::load(&crate::assets::Assets, &path)
                .unwrap()
                .is_some()
        );
    }
}
