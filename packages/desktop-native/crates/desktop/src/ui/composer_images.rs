use super::*;
use paseo_native_client::images::{
    ComposerImage, MAX_IMAGES, import_image, read_bounded, validate_batch,
};
use std::path::{Path, PathBuf};

pub(super) fn load() -> HashMap<String, Vec<ComposerImage>> {
    Settings::drafts_path()
        .ok()
        .and_then(|p| std::fs::read(p.with_file_name("image-drafts.json")).ok())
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
    pub(super) fn clear_images(&mut self, key: &str) {
        if let Some(images) = self.images.remove(key) {
            if let Ok(directory) = self.image_directory() {
                for image in images {
                    if image.path.parent() == Some(directory.as_path()) {
                        let _ = std::fs::remove_file(image.path);
                    }
                }
            }
            self.persist_images();
        }
    }
    pub(super) fn sent_images(&mut self, key: &str, message: &str) {
        if let Some(images) = self.images.remove(key) {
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
    }
    pub(super) fn message_images(&self, item: &Value) -> AnyElement {
        let images = [text(item, "clientMessageId"), text(item, "messageId")]
            .into_iter()
            .filter(|id| !id.is_empty())
            .find_map(|id| {
                self.images
                    .get(&format!("sent:{}", draft_key(&self.settings.endpoint, id)))
            });
        let mut row = div().flex().flex_wrap().gap_2().mb_2();
        if let Some(images) = images {
            for image in images {
                row = row.child(
                    img(image.path.clone())
                        .size(px(88.))
                        .rounded(px(8.))
                        .object_fit(ObjectFit::Cover),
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
        let mut sources = Vec::new();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => sources.push(Source::Bytes(image.bytes().to_vec())),
                ClipboardEntry::ExternalPaths(paths) => {
                    for path in paths.paths() {
                        if image_file(path) {
                            sources.push(Source::File(path.clone()));
                        }
                    }
                }
                _ => {}
            }
        }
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
            self.local_error = "请先选择会话或新建任务，再拖入图片".into();
            cx.notify();
            return;
        }
        let sources: Vec<Source> = paths
            .paths()
            .iter()
            .filter(|p| image_file(p))
            .map(|p| Source::File(p.clone()))
            .collect();
        if sources.is_empty() {
            self.local_error = "仅支持拖入 PNG、JPEG、WebP、BMP 图片".into();
            cx.notify();
            return;
        }
        self.import_images(sources, window, cx);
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
                        img(image.path.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover),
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

#[cfg(test)]
mod tests {
    use super::image_file;
    use std::path::PathBuf;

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
}
