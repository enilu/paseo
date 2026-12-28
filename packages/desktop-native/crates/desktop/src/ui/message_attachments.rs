use super::*;
use paseo_native_client::uploads::UploadedAttachment;

#[derive(Debug, PartialEq, Eq)]
struct FileCard {
    id: String,
    name: String,
    subtitle: String,
}

fn file_card(file: UploadedAttachment) -> FileCard {
    let file_type = std::path::Path::new(&file.file_name)
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| !ext.is_empty())
        .map(str::to_uppercase)
        .unwrap_or_else(|| "文件".into());
    let size = if file.size < 1024 {
        format!("{} B", file.size)
    } else if file.size < 1024 * 1024 {
        format!("{:.1} KB", file.size as f64 / 1024.)
    } else {
        format!("{:.1} MB", file.size as f64 / (1024. * 1024.))
    };
    FileCard {
        id: file.id,
        name: if file.file_name.is_empty() {
            "文件附件".into()
        } else {
            file.file_name
        },
        subtitle: format!("{file_type} · {size}"),
    }
}

/// Match the message's stable IDs, never its text. Keep the sent-file metadata
/// already persisted by the composer when the timeline contains only the prompt.
fn files_for_message(
    item: &Value,
    endpoint: &str,
    sent: &HashMap<String, Vec<UploadedAttachment>>,
) -> Vec<FileCard> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut append = |file: UploadedAttachment| {
        if !file.id.is_empty() && seen.insert(file.id.clone()) {
            files.push(file_card(file));
        }
    };
    for file in item["attachments"].as_array().into_iter().flatten() {
        if file["type"] == "uploaded_file"
            && file["role"] != "image"
            && let Ok(file) = serde_json::from_value(file.clone())
        {
            append(file);
        }
    }
    for id in [text(item, "clientMessageId"), text(item, "messageId")]
        .into_iter()
        .filter(|id| !id.is_empty())
    {
        let key = format!("sent:{}", draft_key(endpoint, id));
        if let Some(saved) = sent.get(&key) {
            for file in saved {
                append(file.clone());
            }
        }
    }
    files
}

impl Desktop {
    pub(super) fn remeasure_attachment_message(&self, message: &str) {
        // A queued send can be acknowledged after its text-only row was laid
        // out. Update that row's height when its local file metadata arrives.
        if let Some(index) = self.state.timeline.entries.iter().position(|entry| {
            text(&entry.item, "type") == "user_message"
                && [
                    text(&entry.item, "clientMessageId"),
                    text(&entry.item, "messageId"),
                ]
                .contains(&message)
        }) {
            self.list.remeasure_items(index..index + 1);
        }
    }

    pub(super) fn message_attachments(
        &self,
        colors: Palette,
        item: &Value,
        key: &str,
    ) -> AnyElement {
        let files = files_for_message(item, &self.settings.endpoint, &self.attachments);
        let mut row = div().flex().flex_wrap().gap_2();
        if !files.is_empty() {
            row = row.mb_2();
        }
        for file in files {
            let tooltip = format!("{}\n{}", file.name, file.subtitle);
            row = row.child(
                div()
                    .id(SharedString::from(format!(
                        "message-file-{key}-{}",
                        file.id
                    )))
                    .min_w(px(140.))
                    .max_w(px(320.))
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(colors.border))
                    .bg(self.surface(colors.surface, 0.85))
                    .flex()
                    .items_center()
                    .gap_2()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tooltip.clone())
                            .build(window, cx)
                    })
                    .child(
                        Icon::new(gpui_kit::assets::IconName::FileText)
                            .size(px(18.))
                            .text_color(rgb(colors.muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(rems(1.))
                                    .line_height(rems(18. / 14.))
                                    .child(file.name),
                            )
                            .child(
                                div()
                                    .text_size(rems(12. / 14.))
                                    .line_height(rems(16. / 14.))
                                    .text_color(rgb(colors.muted))
                                    .child(file.subtitle),
                            ),
                    ),
            );
        }
        row.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{file_card, files_for_message};
    use crate::ui::conversation::draft_key;
    use paseo_native_client::uploads::UploadedAttachment;
    use paseo_native_protocol::{Timeline, json};
    use std::collections::HashMap;

    fn docx(id: &str, name: &str) -> UploadedAttachment {
        UploadedAttachment {
            id: id.into(),
            file_name: name.into(),
            mime_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                .into(),
            size: 12288,
            path: "/daemon/uploads/test.docx".into(),
        }
    }
    #[test]
    fn sent_docx_stays_visible_in_reopened_history_without_inlining_file_contents() {
        let endpoint = "wss://host.example/ws";
        let sent = HashMap::from([(
            format!("sent:{}", draft_key(endpoint, "client-1")),
            vec![docx("f1", "发版审核.docx")],
        )]);
        let restored: HashMap<String, Vec<UploadedAttachment>> =
            serde_json::from_slice(&serde_json::to_vec(&sent).unwrap()).unwrap();
        let mut history = Timeline::default();
        let page = json!({"epoch":"one","entries":[{"item":{"type":"user_message","text":"请按附件处理","clientMessageId":"client-1","messageId":"provider-1"},"seqStart":1,"seqEnd":1}]});
        history.apply_page(&page).unwrap();
        let live = files_for_message(&history.entries[0].item, endpoint, &sent);
        let stored = serde_json::to_vec(&history.entries[0]).unwrap();
        let entry: paseo_native_protocol::TimelineEntry = serde_json::from_slice(&stored).unwrap();
        let reopened = files_for_message(&entry.item, endpoint, &restored);
        assert_eq!(live, reopened);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].name, "发版审核.docx");
        assert_eq!(live[0].subtitle, "DOCX · 12.0 KB");
        assert_eq!(entry.body(), "请按附件处理");
        assert!(files_for_message(&entry.item, "wss://other.example/ws", &restored).is_empty());
    }
    #[test]
    fn canonical_files_and_both_message_ids_merge_once_without_hiding_same_named_files() {
        let endpoint = "ws://host/ws";
        let first = docx("one", "same.docx");
        let second = docx("two", "same.docx");
        let sent = HashMap::from([
            (
                format!("sent:{}", draft_key(endpoint, "client")),
                vec![first.clone()],
            ),
            (
                format!("sent:{}", draft_key(endpoint, "provider")),
                vec![first.clone(), second],
            ),
        ]);
        let mut image = docx("image", "image.png").to_wire();
        image["role"] = json!("image");
        let item = json!({"type":"user_message","text":"","clientMessageId":"client","messageId":"provider","attachments":[first.to_wire(),image,{"type":"text","title":"context","text":"history"}]});
        let cards = files_for_message(&item, endpoint, &sent);
        assert_eq!(cards.len(), 2);
        assert_eq!((cards[0].id.as_str(), cards[1].id.as_str()), ("one", "two"));
        assert!(cards.iter().all(|card| card.name == "same.docx"));
        let remote = json!({"attachments":[docx("remote","说明.docx").to_wire()]});
        assert_eq!(
            files_for_message(&remote, endpoint, &HashMap::new())[0].name,
            "说明.docx"
        );
    }
    #[test]
    fn attachment_only_provider_message_ids_and_empty_messages_are_handled() {
        let endpoint = "ws://host/ws";
        let sent = HashMap::from([(
            format!("sent:{}", draft_key(endpoint, "provider-only")),
            vec![docx("f", "only.docx")],
        )]);
        assert_eq!(
            files_for_message(
                &json!({"type":"user_message","messageId":"provider-only","text":""}),
                endpoint,
                &sent
            )
            .len(),
            1
        );
        assert!(
            files_for_message(
                &json!({"type":"user_message","text":"same text"}),
                endpoint,
                &sent
            )
            .is_empty()
        );
        assert!(
            files_for_message(
                &json!({"attachments":[{"type":"uploaded_file"}]}),
                endpoint,
                &sent
            )
            .is_empty()
        );
    }
    #[test]
    fn file_types_sizes_and_embedded_icon_are_readable() {
        let endpoint = "ws://host/ws";
        let draft = HashMap::from([(
            draft_key(endpoint, "provider-only"),
            vec![docx("draft", "unsent.docx")],
        )]);
        assert!(
            files_for_message(&json!({"messageId":"provider-only"}), endpoint, &draft).is_empty()
        );
        for (name, size, expected) in [
            ("report.PDF", 42, "PDF · 42 B"),
            ("archive.zip", 1048576, "ZIP · 1.0 MB"),
            ("README", 0, "文件 · 0 B"),
        ] {
            let mut file = docx("f", name);
            file.size = size;
            assert_eq!(file_card(file).subtitle, expected);
        }
        let path = gpui_kit::assets::IconName::FileText.path();
        assert!(
            gpui_kit::AssetSource::load(&crate::assets::Assets, &path)
                .unwrap()
                .is_some()
        );
    }
}
