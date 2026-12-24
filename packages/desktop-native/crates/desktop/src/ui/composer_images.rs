use super::*;
use paseo_native_client::images::{
    ComposerImage, MAX_IMAGES, import_image, read_bounded, validate_batch,
};
use std::path::{Path, PathBuf};

pub(super) fn load_queue() -> HashMap<String, Vec<QueuedComposerMessage>> {
    Settings::drafts_path()
        .ok()
        .and_then(|p| std::fs::read(p.with_file_name("queue-drafts.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
pub(super) fn load() -> HashMap<String, Vec<ComposerImage>> {
    Settings::drafts_path()
        .ok()
        .and_then(|p| std::fs::read(p.with_file_name("image-drafts.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
pub(super) fn load_attachments()
-> HashMap<String, Vec<paseo_native_client::uploads::UploadedAttachment>> {
    Settings::drafts_path()
        .ok()
        .and_then(|p| std::fs::read(p.with_file_name("attachment-drafts.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
pub(super) enum Source {
    Bytes(Vec<u8>),
    File(PathBuf),
}
/// Matches the formats the bundled image decoder can normalize to PNG.
pub(super) fn image_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "bmp"
        )
    })
}
fn clipboard_image_sources(entries: &[ClipboardEntry]) -> Vec<Source> {
    let mut files = Vec::new();
    let mut seen_files = HashSet::new();
    let mut images = Vec::new();
    for entry in entries {
        match entry {
            ClipboardEntry::ExternalPaths(paths) => {
                for path in paths.paths() {
                    if image_file(path) && path.is_file() && seen_files.insert(path.clone()) {
                        files.push(Source::File(path.clone()));
                    }
                }
            }
            ClipboardEntry::Image(image) => images.push(Source::Bytes(image.bytes().to_vec())),
            _ => {}
        }
    }
    // Windows screenshot/chat apps often populate both CF_DIB (Image) and CF_HDROP
    // (ExternalPaths) for the same image. Prefer file paths when present so one
    // paste imports a single image (and multi-file copies never duplicate the first).
    if !files.is_empty() { files } else { images }
}

impl Desktop {
    pub(super) fn image_key(&self) -> String {
        draft_key(
            &self.settings.endpoint,
            self.active_fork_draft
                .as_deref()
                .unwrap_or(&self.state.active_agent),
        )
    }
    pub(super) fn current_images(&self) -> Vec<ComposerImage> {
        self.images
            .get(&self.image_key())
            .cloned()
            .unwrap_or_default()
    }
    pub(super) fn images_busy(&self) -> bool {
        self.image_processing.as_ref() == Some(&self.image_key())
    }
    pub(super) fn image_directory(&self) -> anyhow::Result<PathBuf> {
        if self.temporary_connection || self.stress {
            Ok(std::env::temp_dir().join(format!("paseo-native-images-{}", std::process::id())))
        } else {
            Ok(Settings::drafts_path()?.with_file_name("composer-images"))
        }
    }
    pub(super) fn persist_images(&mut self) {
        if self.temporary_connection || self.stress {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            let path = Settings::drafts_path()?.with_file_name("image-drafts.json");
            std::fs::create_dir_all(path.parent().unwrap())?;
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec(&self.images)?)?;
            std::fs::rename(tmp, path)?;
            Ok(())
        })();
        if let Err(e) = result {
            self.local_error = format!("图片草稿保存失败：{e}");
        }
    }
    fn image_path_referenced(&self, path: &Path) -> bool {
        self.images
            .values()
            .any(|items| items.iter().any(|img| img.path == path))
            || self.queued_messages.values().any(|items| {
                items
                    .iter()
                    .any(|q| q.images.iter().any(|img| img.path == path))
            })
    }
    pub(super) fn detach_images(&mut self, key: &str) {
        if self.images.remove(key).is_some() {
            self.persist_images();
        }
    }
    pub(super) fn clear_images(&mut self, key: &str) {
        if let Some(images) = self.images.remove(key) {
            if let Ok(directory) = self.image_directory() {
                for image in images {
                    if image.path.parent() == Some(directory.as_path())
                        && !self.image_path_referenced(&image.path)
                    {
                        let _ = std::fs::remove_file(image.path);
                    }
                }
            }
            self.persist_images();
        }
    }
    pub(super) fn record_sent_images(&mut self, message: &str, images: Vec<ComposerImage>) {
        if images.is_empty() {
            return;
        }
        let sent_key = format!("sent:{}", draft_key(&self.settings.endpoint, message));
        self.images.insert(sent_key.clone(), images);
        // Keep recent sent previews bounded; unsent drafts are never evicted.
        while self
            .images
            .iter()
            .filter(|(k, _)| k.starts_with("sent:"))
            .map(|(_, v)| v.iter().map(|i| i.size).sum::<usize>())
            .sum::<usize>()
            > 200 * 1024 * 1024
            || self
                .images
                .keys()
                .filter(|k| k.starts_with("sent:"))
                .count()
                > 100
        {
            let oldest = self
                .images
                .iter()
                .filter(|(k, _)| k.starts_with("sent:") && **k != sent_key)
                .min_by_key(|(_, v)| {
                    v.first()
                        .and_then(|i| std::fs::metadata(&i.path).ok())
                        .and_then(|m| m.modified().ok())
                })
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                self.clear_images(&oldest);
            } else {
                break;
            }
        }
        self.persist_images();
    }
    pub(super) fn sent_images(&mut self, key: &str, message: &str) {
        if let Some(images) = self.images.remove(key) {
            self.record_sent_images(message, images);
        }
    }
    pub(super) fn message_images(&self, item: &Value, cx: &mut Context<Self>) -> AnyElement {
        let images = [text(item, "clientMessageId"), text(item, "messageId")]
            .into_iter()
            .filter(|id| !id.is_empty())
            .find_map(|id| {
                self.images
                    .get(&format!("sent:{}", draft_key(&self.settings.endpoint, id)))
            });
        let mut row = div().flex().flex_wrap().gap_2().mb_2();
        if let Some(images) = images {
            let message_id = text(item, "clientMessageId");
            for (index, image) in images.iter().enumerate() {
                let path = image.path.clone();
                let preview_id = SharedString::from(format!(
                    "open-image-{}-{}",
                    if message_id.is_empty() {
                        text(item, "messageId")
                    } else {
                        message_id
                    },
                    index
                ));
                row = row.child(
                    div()
                        .id(preview_id)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.image_preview = Some(path.clone());
                            cx.notify();
                        }))
                        .child(
                            img(image.path.clone())
                                .size(px(88.))
                                .rounded(px(8.))
                                .object_fit(ObjectFit::Cover),
                        ),
                );
            }
        } else if let Some(images) = item["images"].as_array().filter(|i| !i.is_empty()) {
            row = row.child(
                gpui_kit::component::label::Label::new(format!("{} 张图片", images.len()))
                    .text_sm()
                    .text_color(rgb(MUTED)),
            );
        }
        row.into_any_element()
    }
    pub(super) fn paste_images(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let sources = clipboard_image_sources(item.entries());
        if sources.is_empty() {
            return false;
        }
        self.import_images(sources, window, cx);
        true
    }
    pub(super) fn drop_images(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text(&self.current_agent(), "id").is_empty() {
            self.local_error = "请先选择会话或新建任务，再拖入文件".into();
            cx.notify();
            return;
        }
        let mut images: Vec<Source> = Vec::new();
        let mut files: Vec<PathBuf> = Vec::new();
        for path in paths.paths() {
            if path.is_dir() {
                continue;
            }
            if image_file(path) {
                images.push(Source::File(path.clone()));
            } else {
                files.push(path.clone());
            }
        }
        if images.is_empty() && files.is_empty() {
            self.local_error = "拖入的路径没有可用文件".into();
            cx.notify();
            return;
        }
        if !images.is_empty() {
            self.import_images(images, window, cx);
        }
        if !files.is_empty() {
            self.upload_attachments(files, window, cx);
        }
    }
    pub(super) fn current_attachments(
        &self,
    ) -> Vec<paseo_native_client::uploads::UploadedAttachment> {
        self.attachments
            .get(&self.image_key())
            .cloned()
            .unwrap_or_default()
    }
    pub(super) fn attachments_uploading(&self) -> bool {
        !self.uploads_pending.is_empty()
    }
    pub(super) fn persist_attachments(&mut self) {
        if self.temporary_connection || self.stress {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            let path = Settings::drafts_path()?.with_file_name("attachment-drafts.json");
            std::fs::create_dir_all(path.parent().unwrap())?;
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec(&self.attachments)?)?;
            std::fs::rename(tmp, path)?;
            Ok(())
        })();
        if let Err(e) = result {
            self.local_error = format!("附件草稿保存失败：{e}");
        }
    }
    pub(super) fn record_sent_attachments(
        &mut self,
        message: &str,
        items: Vec<paseo_native_client::uploads::UploadedAttachment>,
    ) {
        if items.is_empty() {
            return;
        }
        let sent_key = format!("sent:{}", draft_key(&self.settings.endpoint, message));
        self.attachments.insert(sent_key, items);
        self.persist_attachments();
    }
    pub(super) fn sent_attachments(&mut self, key: &str, message: &str) {
        if let Some(items) = self.attachments.remove(key) {
            if !items.is_empty() {
                self.record_sent_attachments(message, items);
            } else {
                self.persist_attachments();
            }
        }
    }
    pub(super) fn clear_attachments(&mut self, key: &str) {
        if self.attachments.remove(key).is_some() {
            self.persist_attachments();
        }
    }
    pub(super) fn upload_attachments(
        &mut self,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.uploads_pending.len() >= 10
            || self.pending_send.is_some()
            || self.draft_submitting.is_some()
        {
            self.local_error = "正在上传附件，请稍后再添加".into();
            cx.notify();
            return;
        }
        let key = self.image_key();
        for file in &files {
            let name = file
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| file.to_string_lossy().to_string());
            self.uploads_pending.insert(format!("{key}\u{1}{name}"));
        }
        self.local_error.clear();
        cx.notify();
        for file in files {
            let task_key = key.clone();
            cx.spawn_in(window, async move |this, cx| {
                let result = (|| async {
                    let metadata = std::fs::metadata(&file)
                        .map_err(|e| anyhow::anyhow!("无法读取附件文件：{e}"))?;
                    if metadata.len() > paseo_native_client::uploads::MAX_UPLOAD_BYTES as u64 {
                        anyhow::bail!("单个附件不能超过 100 MB");
                    }
                    let bytes = std::fs::read(&file)
                        .map_err(|e| anyhow::anyhow!("无法读取附件文件：{e}"))?;
                    let modified = metadata
                        .modified()
                        .ok()
                        .map(|t| {
                            let seconds = t
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0);
                            format!("{seconds}000")
                        })
                        .unwrap_or_else(|| "0".to_string());
                    let name = file
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "attachment".to_string());
                    Ok((name, bytes, modified))
                })()
                .await;
                let _ = this.update_in(cx, move |this, window, cx| match result {
                    Err(e) => {
                        this.uploads_pending
                            .retain(|k| !k.starts_with(&format!("{task_key}\u{1}")));
                        this.local_error = format!("上传附件失败：{e}");
                        cx.notify();
                    }
                    Ok((name, bytes, modified)) => {
                        this.dispatch(
                            Command::UploadFile {
                                file_name: name,
                                bytes,
                                modified_at: modified,
                            },
                            cx,
                        );
                        let _ = window;
                    }
                });
            })
            .detach();
        }
    }
    pub(super) fn receive_uploaded_file(
        &mut self,
        file_name: &str,
        attachment: paseo_native_client::uploads::UploadedAttachment,
        cx: &mut Context<Self>,
    ) {
        let key = self.image_key();
        self.uploads_pending
            .retain(|k| !k.starts_with(&format!("{key}\u{1}{file_name}")));
        self.attachments.entry(key).or_default().push(attachment);
        self.persist_attachments();
        cx.notify();
    }
    pub(super) fn attachment_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let key = self.image_key();
        let disabled = self.pending_send.is_some() || self.draft_submitting.is_some();
        let mut row = div().flex().flex_wrap().gap_2().mb_2();
        for item in self.current_attachments() {
            let id = item.id.clone();
            let target_key = key.clone();
            let size_label = if item.size >= 1024 * 1024 {
                format!("{:.1} MB", item.size as f64 / (1024.0 * 1024.0))
            } else {
                format!("{:.0} KB", item.size as f64 / 1024.0)
            };
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(self.surface(SURFACE, 0.9))
                    .max_w(px(260.))
                    .child(
                        div()
                            .text_sm()
                            .text_ellipsis()
                            .child(format!("{} · {}", item.file_name, size_label)),
                    )
                    .child(
                        Button::new(SharedString::from(format!("remove-attachment-{id}")))
                            .icon(IconName::Close)
                            .ghost()
                            .size(px(20.))
                            .accessibility_label("移除附件")
                            .tooltip("移除附件")
                            .disabled(disabled)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(items) = this.attachments.get_mut(&target_key) {
                                    items.retain(|a| a.id != id);
                                    if items.is_empty() {
                                        this.attachments.remove(&target_key);
                                    }
                                }
                                this.persist_attachments();
                                cx.notify();
                            })),
                    ),
            );
        }
        if self.attachments_uploading() {
            row = row.child(
                gpui_kit::component::label::Label::new("正在上传附件…")
                    .text_sm()
                    .text_color(rgb(MUTED)),
            );
        }
        row.into_any_element()
    }
    pub(super) fn queue_track(&self, cx: &mut Context<Self>) -> AnyElement {
        let key = self.image_key();
        let items = self.queued_messages.get(&key).cloned().unwrap_or_default();
        let count = items.len();
        let mut column = div().flex().flex_col().gap_1().mb_2();
        for (idx, item) in items.into_iter().enumerate() {
            let item_id = item.id.clone();
            let send_id = item_id.clone();
            let remove_id = item_id.clone();
            let up_id = item_id.clone();
            let down_id = item_id.clone();
            let edit_key = key.clone();
            let send_key = key.clone();
            let remove_key = key.clone();
            let up_key = key.clone();
            let down_key = key.clone();
            let summary = queued_item_summary(&item);
            column = column.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(self.surface(HOVER, 0.85))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .text_color(rgb(TEXT))
                            .child(summary),
                    )
                    .when(count > 1, |row| {
                        row.child(
                            Button::new(SharedString::from(format!("move-up-queued-{up_id}")))
                                .icon(gpui_kit::assets::IconName::ArrowUp)
                                .ghost()
                                .small()
                                .size(px(24.))
                                .tooltip("上移")
                                .disabled(idx == 0)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_queued_message(&up_key, &up_id, true, cx);
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("move-down-queued-{down_id}")))
                                .icon(gpui_kit::assets::IconName::ArrowDown)
                                .ghost()
                                .small()
                                .size(px(24.))
                                .tooltip("下移")
                                .disabled(idx + 1 >= count)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_queued_message(&down_key, &down_id, false, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(SharedString::from(format!("edit-queued-{item_id}")))
                            .icon(gpui_kit::assets::IconName::Pencil)
                            .ghost()
                            .small()
                            .accessibility_label("编辑排队消息")
                            .tooltip("编辑排队消息")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_queued_message(&edit_key, &item_id, window, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("send-queued-{send_id}")))
                            .icon(gpui_kit::assets::IconName::ArrowUp)
                            .ghost()
                            .small()
                            .accessibility_label("立即发送，中断当前任务")
                            .tooltip("立即发送（中断当前任务）")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.send_queued_now(&send_key, &send_id, window, cx);
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("remove-queued-{remove_id}")))
                            .icon(IconName::Close)
                            .ghost()
                            .small()
                            .accessibility_label("移除排队消息")
                            .tooltip("移除排队消息")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.remove_queued_message(&remove_key, &remove_id, cx);
                            })),
                    ),
            );
        }
        column.into_any_element()
    }
    pub(super) fn persist_queue(&mut self) {
        if self.temporary_connection || self.stress {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            let path = Settings::drafts_path()?.with_file_name("queue-drafts.json");
            std::fs::create_dir_all(
                path.parent()
                    .ok_or_else(|| anyhow::anyhow!("队列草稿目录不可用"))?,
            )?;
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec(&self.queued_messages)?)?;
            std::fs::rename(tmp, path)?;
            Ok(())
        })();
        if let Err(e) = result {
            tracing::warn!(%e, "无法保存排队消息");
        }
    }
    pub(super) fn move_queued_message(
        &mut self,
        key: &str,
        item_id: &str,
        up: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(items) = self.queued_messages.get_mut(key) else {
            return;
        };
        let Some(idx) = items.iter().position(|q| q.id == item_id) else {
            return;
        };
        let target = if up {
            if idx == 0 {
                return;
            }
            idx - 1
        } else {
            if idx + 1 >= items.len() {
                return;
            }
            idx + 1
        };
        items.swap(idx, target);
        self.persist_queue();
        cx.notify();
    }
    pub(super) fn remove_queued_message(
        &mut self,
        key: &str,
        item_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(items) = self.queued_messages.get_mut(key) else {
            return;
        };
        let Some(index) = items.iter().position(|q| q.id == item_id) else {
            return;
        };
        let removed = items.remove(index);
        if items.is_empty() {
            self.queued_messages.remove(key);
        }
        if let Ok(directory) = self.image_directory() {
            for image in removed.images {
                if image.path.parent() == Some(directory.as_path())
                    && !self.image_path_referenced(&image.path)
                {
                    let _ = std::fs::remove_file(image.path);
                }
            }
        }
        self.persist_queue();
        cx.notify();
    }
    pub(super) fn queue_current_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw_text = self.composer.read(cx).value().to_string();
        let pasted = self.current_pasted_texts();
        let text = composer_assist::combine_with_pasted_texts(&raw_text, &pasted);
        let images = self.current_images();
        let attachments = self.current_attachments();
        if text.trim().is_empty() && images.is_empty() && attachments.is_empty() {
            return;
        }
        let key = self.image_key();
        let item = QueuedComposerMessage {
            id: uuid::Uuid::new_v4().to_string(),
            text,
            images,
            attachments,
        };
        self.queued_messages
            .entry(key.clone())
            .or_default()
            .push(item);
        self.composer
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.pasted_texts.remove(&key);
        // Transfer image ownership to the queued message without deleting files on disk.
        self.detach_images(&key);
        self.clear_attachments(&key);
        self.persist_queue();
        cx.notify();
    }
    pub(super) fn edit_queued_message(
        &mut self,
        key: &str,
        item_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.composer.read(cx).value().trim().is_empty()
            || !self.current_images().is_empty()
            || !self.current_attachments().is_empty()
        {
            self.local_error = "请先发送或清空当前输入，再编辑排队消息".into();
            cx.notify();
            return;
        }
        let Some(items) = self.queued_messages.get_mut(key) else {
            return;
        };
        let Some(index) = items.iter().position(|q| q.id == item_id) else {
            return;
        };
        let item = items.remove(index);
        if items.is_empty() {
            self.queued_messages.remove(key);
        }
        let target = self.image_key();
        let text = item.text;
        let images = item.images;
        let attachments = item.attachments;
        self.pasted_texts.remove(&target);
        self.composer
            .update(cx, |s, cx| s.set_value(text.clone(), window, cx));
        if !images.is_empty() {
            self.images.insert(target.clone(), images.clone());
        }
        if !attachments.is_empty() {
            self.attachments.insert(target.clone(), attachments.clone());
        }
        self.persist_images();
        self.persist_attachments();
        self.persist_queue();
        cx.notify();
    }
    pub(super) fn send_queued_now(
        &mut self,
        key: &str,
        item_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(items) = self.queued_messages.get_mut(key) else {
            return;
        };
        let Some(index) = items.iter().position(|q| q.id == item_id) else {
            return;
        };
        let item = items.remove(index);
        if items.is_empty() {
            self.queued_messages.remove(key);
        }
        // Composer content must be idle; refuse if the user is mid-send.
        if self.pending_send.is_some() || self.draft_submitting.is_some() || self.images_busy() {
            self.local_error = "正在发送其他内容，请稍后再试".into();
            // put the item back at the front so nothing is lost
            self.queued_messages
                .entry(key.to_string())
                .or_default()
                .insert(0, item);
            cx.notify();
            return;
        }
        // The composer has its attachments keyed by agent. Swapping a queued
        // item into a non-empty composer would merge attachments and the
        // acknowledgement path would clear the user's draft. Keep the draft
        // intact and ask the user to send or clear it first.
        if !self.composer.read(cx).value().trim().is_empty()
            || !self.current_images().is_empty()
            || !self.current_attachments().is_empty()
        {
            self.local_error = "请先发送或清空当前输入，再立即发送排队消息".into();
            self.queued_messages
                .entry(key.to_string())
                .or_default()
                .insert(0, item);
            cx.notify();
            return;
        }
        if !self.state.ready
            || self.state.busy
            || self.state.active_agent.is_empty()
            || self
                .state
                .agents
                .iter()
                .any(|a| text(a, "id") == self.state.active_agent && a["archivedAt"].is_string())
        {
            self.local_error = "当前会话暂时无法发送排队消息".into();
            self.queued_messages
                .entry(key.to_string())
                .or_default()
                .insert(0, item);
            cx.notify();
            return;
        }
        let target = self.image_key();
        let text = item.text;
        let images = item.images;
        let attachments = item.attachments;
        self.composer
            .update(cx, |s, cx| s.set_value(text.clone(), window, cx));
        if !images.is_empty() {
            self.images.insert(target.clone(), images.clone());
        }
        if !attachments.is_empty() {
            self.attachments.insert(target.clone(), attachments.clone());
        }
        let dispatched = self.send_with_behavior(
            paseo_native_client::controller::SendBehavior::Interrupt,
            window,
            cx,
        );
        if !dispatched {
            // `send_with_behavior` can decline without dispatching (for
            // example after a reconnect race). Restore the queue item rather
            // than silently dropping it or deleting its image files.
            self.composer
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.detach_images(&target);
            self.clear_attachments(&target);
            self.queued_messages
                .entry(key.to_string())
                .or_default()
                .insert(
                    0,
                    QueuedComposerMessage {
                        id: item_id.to_string(),
                        text,
                        images,
                        attachments,
                    },
                );
        }
        self.persist_queue();
        cx.notify();
    }
    pub(super) fn send_next_queued(&mut self, cx: &mut Context<Desktop>) {
        if self.active_draft().is_some() || self.state.active_agent.is_empty() {
            return;
        }
        let key = draft_key(&self.settings.endpoint, &self.state.active_agent);
        let Some(items) = self.queued_messages.get_mut(&key) else {
            return;
        };
        let Some(item) = items.first().cloned() else {
            return;
        };
        items.remove(0);
        if items.is_empty() {
            self.queued_messages.remove(&key);
        }
        let archived = self
            .state
            .agents
            .iter()
            .any(|a| text(a, "id") == self.state.active_agent && a["archivedAt"].is_string());
        if self.pending_send.is_some() || !self.state.ready || self.state.busy || archived {
            self.queued_messages.entry(key).or_default().insert(0, item);
            return;
        }
        let Some(worker) = &self.worker else {
            self.queued_messages.entry(key).or_default().insert(0, item);
            self.local_error = "连接未就绪，请稍后再试".into();
            self.persist_queue();
            cx.notify();
            return;
        };
        let id = item.id.clone();
        let agent_id = self.state.active_agent.clone();
        let restore = item.clone();
        let command = Command::Send {
            images: item.images.clone(),
            attachments: item.attachments.clone(),
            text: item.text.clone(),
            message_id: id.clone(),
            behavior: paseo_native_client::controller::SendBehavior::Queue,
        };
        if let Err(e) = worker.commands.try_send(command) {
            self.local_error = format!("操作未发送：{e}");
            self.queued_messages
                .entry(key)
                .or_default()
                .insert(0, restore);
            self.persist_queue();
            cx.notify();
            return;
        }
        self.local_error.clear();
        let has_images = !item.images.is_empty();
        let image_count = item.images.len();
        self.record_sent_images(&id, item.images);
        self.record_sent_attachments(&id, item.attachments);
        let seq = self
            .state
            .timeline
            .entries
            .last()
            .map(|e| e.seq_end + 1)
            .unwrap_or(1);
        let mut wire_item = json!({
            "type": "user_message",
            "clientMessageId": id,
            "messageId": id,
            "text": item.text,
        });
        if has_images {
            wire_item["images"] = json!((0..image_count).map(|_| json!({})).collect::<Vec<_>>());
        }
        let entry = Arc::new(paseo_native_protocol::TimelineEntry {
            item: wire_item,
            seq_start: seq,
            seq_end: seq,
            timestamp: chrono::Utc::now().to_rfc3339(),
            turn_id: None,
        });
        self.optimistic_sends.push(OptimisticSend {
            id,
            agent_id,
            raw_body: item.text,
            pasted_texts: Vec::new(),
            entry: entry.clone(),
            from_queue: true,
        });
        let old_len = self.state.timeline.entries.len();
        let timeline = Arc::make_mut(&mut self.state.timeline);
        timeline.entries.push(entry);
        timeline.revision = timeline.revision.wrapping_add(1);
        self.list.splice(old_len..old_len, 1);
        self.follow_latest();
        self.persist_queue();
        cx.notify();
    }
    fn import_images(&mut self, sources: Vec<Source>, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_processing.is_some()
            || self.pending_send.is_some()
            || self.draft_submitting.is_some()
        {
            self.local_error = "正在处理或发送图片，请稍后再添加".into();
            cx.notify();
            return;
        }
        let key = self.image_key();
        if text(&self.current_agent(), "id").is_empty() {
            return;
        }
        let existing = self.current_images();
        if existing.len() + sources.len() > MAX_IMAGES {
            self.local_error = "每条消息最多添加 10 张图片".into();
            cx.notify();
            return;
        }
        let directory = match self.image_directory() {
            Ok(d) => d,
            Err(e) => {
                self.local_error = e.to_string();
                cx.notify();
                return;
            }
        };
        self.image_processing = Some(key.clone());
        self.local_error.clear();
        cx.notify();
        self.image_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut imported = Vec::new();
                    let result = (|| -> anyhow::Result<()> {
                        for source in sources {
                            let bytes = match source {
                                Source::Bytes(b) => b,
                                Source::File(p) => read_bounded(&p)?,
                            };
                            imported.push(import_image(&bytes, &directory)?);
                            let mut batch = existing.clone();
                            batch.extend(imported.clone());
                            validate_batch(&batch)?;
                        }
                        Ok(())
                    })();
                    if let Err(e) = result {
                        for image in imported {
                            let _ = std::fs::remove_file(image.path);
                        }
                        return Err(e);
                    }
                    Ok(imported)
                })
                .await;
            let _ = this.update_in(cx, move |this, _, cx| {
                this.image_processing = None;
                match result {
                    Ok(images) => {
                        this.images.entry(key).or_default().extend(images);
                        this.persist_images();
                    }
                    Err(e) => this.local_error = format!("添加图片失败：{e}"),
                }
                cx.notify();
            });
        }));
    }
    pub(super) fn choose_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.image_key();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("选择图片（PNG、JPEG、WebP）".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await {
                let _ = this.update_in(cx, move |this, window, cx| {
                    if this.image_key() == key {
                        this.import_images(
                            paths.into_iter().map(Source::File).collect(),
                            window,
                            cx,
                        );
                    }
                });
            }
        })
        .detach();
    }
    pub(super) fn image_previews(&self, cx: &mut Context<Self>) -> AnyElement {
        let key = self.image_key();
        let disabled = self.pending_send.is_some() || self.draft_submitting.is_some();
        let mut row = div().flex().flex_wrap().gap_2().mb_2();
        for image in self.current_images() {
            let id = image.id.clone();
            let target_key = key.clone();
            let preview_path = image.path.clone();
            let preview_id = SharedString::from(format!("preview-image-{id}"));
            row = row.child(
                div()
                    .relative()
                    .size(px(72.))
                    .flex_none()
                    .rounded(px(8.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .id(preview_id)
                            .size_full()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.image_preview = Some(preview_path.clone());
                                cx.notify();
                            }))
                            .child(
                                img(image.path.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("remove-image-{id}")))
                            .icon(IconName::Close)
                            .ghost()
                            .size(px(22.))
                            .rounded_full()
                            .bg(rgb(SURFACE))
                            .absolute()
                            .top_0()
                            .right_0()
                            .accessibility_label("移除图片")
                            .tooltip("移除图片")
                            .disabled(disabled)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let removed = this.images.get_mut(&target_key).and_then(|items| {
                                    items
                                        .iter()
                                        .position(|i| i.id == id)
                                        .map(|i| items.remove(i))
                                });
                                if let (Some(image), Ok(dir)) = (removed, this.image_directory())
                                    && image.path.parent() == Some(dir.as_path())
                                    && !this.image_path_referenced(&image.path)
                                {
                                    let _ = std::fs::remove_file(image.path);
                                }
                                this.persist_images();
                                cx.notify();
                            })),
                    ),
            );
        }
        if self.images_busy() {
            row = row.child(
                gpui_kit::component::label::Label::new("正在读取图片…")
                    .text_sm()
                    .text_color(rgb(MUTED)),
            );
        }
        row.into_any_element()
    }
}

fn queued_item_summary(item: &QueuedComposerMessage) -> String {
    let mut badges = Vec::new();
    if !item.images.is_empty() {
        badges.push(format!("{} 张图片", item.images.len()));
    }
    if !item.attachments.is_empty() {
        badges.push(format!("{} 个附件", item.attachments.len()));
    }
    let text = item.text.trim();
    if text.is_empty() {
        if badges.is_empty() {
            "[附件]".to_string()
        } else {
            format!("[{}]", badges.join(" · "))
        }
    } else if badges.is_empty() {
        item.text.clone()
    } else {
        format!("{} · {}", item.text, badges.join(" · "))
    }
}

#[cfg(test)]
mod tests {
    use super::{Source, clipboard_image_sources, image_file, queued_item_summary};
    use crate::ui::QueuedComposerMessage;
    use gpui::{ClipboardEntry, ExternalPaths, Image, ImageFormat};
    use paseo_native_client::images::ComposerImage;
    use paseo_native_client::uploads::UploadedAttachment;
    use std::path::PathBuf;

    #[test]
    fn prefers_existing_file_paths_over_duplicate_clipboard_bitmap() {
        let temp =
            std::env::temp_dir().join(format!("paseo-clip-test-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&temp, b"fake-png").unwrap();
        let entries = vec![
            ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, b"fake-png".to_vec())),
            ClipboardEntry::ExternalPaths(ExternalPaths(vec![temp.clone(), temp.clone()].into())),
        ];
        let sources = clipboard_image_sources(&entries);
        let _ = std::fs::remove_file(&temp);
        assert_eq!(sources.len(), 1);
        assert!(matches!(sources[0], Source::File(_)));

        // Falls back to Image when no existing image file path is present.
        let fallback = clipboard_image_sources(&[
            ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, b"only-img".to_vec())),
            ClipboardEntry::ExternalPaths(ExternalPaths(
                vec![PathBuf::from("Z:/definitely-missing-paseo-test.png")].into(),
            )),
        ]);
        assert_eq!(fallback.len(), 1);
        assert!(matches!(fallback[0], Source::Bytes(_)));
    }

    #[test]
    fn image_file_accepts_supported_formats_and_rejects_others() {
        for name in [
            "a.PNG", "b.jpg", "c.JpEg", "d.webp", "e.bmp", "f.jpeg", "g.png",
        ] {
            assert!(
                image_file(&PathBuf::from(name)),
                "{name} should be an image"
            );
        }
        for name in ["a.gif", "b.pdf", "c.txt", "d.heic", "noext", "a.png.exe"] {
            assert!(
                !image_file(&PathBuf::from(name)),
                "{name} should not be an image"
            );
        }
    }

    #[test]
    fn queued_item_summary_shows_text_and_attachment_counts() {
        let img = ComposerImage {
            id: "img-1".into(),
            path: PathBuf::from("img.png"),
            size: 128,
        };
        let att = UploadedAttachment {
            id: "att-1".into(),
            file_name: "log.txt".into(),
            mime_type: "text/plain".into(),
            size: 64,
            path: "/tmp/log.txt".into(),
        };
        let both = QueuedComposerMessage {
            id: "q1".into(),
            text: "额度刷新失败".into(),
            images: vec![img.clone()],
            attachments: vec![att.clone()],
        };
        assert_eq!(
            queued_item_summary(&both),
            "额度刷新失败 · 1 张图片 · 1 个附件"
        );

        let only_img = QueuedComposerMessage {
            id: "q2".into(),
            text: "   ".into(),
            images: vec![img],
            attachments: Vec::new(),
        };
        assert_eq!(queued_item_summary(&only_img), "[1 张图片]");

        let only_text = QueuedComposerMessage {
            id: "q3".into(),
            text: "纯文本".into(),
            images: Vec::new(),
            attachments: Vec::new(),
        };
        assert_eq!(queued_item_summary(&only_text), "纯文本");
    }
}
