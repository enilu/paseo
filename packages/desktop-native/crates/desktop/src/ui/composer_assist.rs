use super::*;

pub(super) const PASTE_FOLD_CHARS: usize = 1000;
pub(super) const PASTE_FOLD_LINES: usize = 25;

#[derive(Clone, Debug)]
pub(super) struct PastedText {
    pub id: String,
    pub preview: String,
    pub content: String,
    pub chars: usize,
    pub lines: usize,
}

impl PastedText {
    pub fn from_text(content: String) -> Self {
        let lines = content.lines().count().max(1);
        let chars = content.chars().count();
        let first_line = content
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        let preview = if first_line.chars().count() > 48 {
            format!("{}…", first_line.chars().take(47).collect::<String>())
        } else if first_line.is_empty() {
            "粘贴文本".to_string()
        } else {
            first_line.to_string()
        };
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            preview,
            content,
            chars,
            lines,
        }
    }
}

pub(super) fn should_fold_paste(text: &str) -> bool {
    text.chars().count() >= PASTE_FOLD_CHARS || text.lines().count() >= PASTE_FOLD_LINES
}

pub(super) fn combine_with_pasted_texts(body: &str, pasted: &[PastedText]) -> String {
    if pasted.is_empty() {
        return body.to_string();
    }
    let mut parts: Vec<&str> = pasted.iter().map(|p| p.content.as_str()).collect();
    if !body.trim().is_empty() {
        parts.push(body);
    }
    parts.join("\n\n")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CompletionTrigger {
    Slash {
        query: String,
    },
    Mention {
        query: String,
        dir: String,
        token_start: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CompletionItem {
    pub label: String,
    pub detail: String,
    pub insert: String,
    pub is_dir: bool,
}

pub(super) fn detect_completion(value: &str) -> Option<CompletionTrigger> {
    if let Some(rest) = value.strip_prefix('/')
        && !rest.chars().any(char::is_whitespace)
    {
        return Some(CompletionTrigger::Slash {
            query: rest.to_lowercase(),
        });
    }
    let token_start = value
        .rfind(char::is_whitespace)
        .map(|i| i + value[i..].chars().next().map_or(1, char::len_utf8))
        .unwrap_or(0);
    let token = &value[token_start..];
    let query = token.strip_prefix('@')?;
    let dir = match query.rfind('/') {
        Some(idx) => query[..idx].to_string(),
        None => String::new(),
    };
    Some(CompletionTrigger::Mention {
        query: query.to_string(),
        dir,
        token_start,
    })
}

pub(super) fn filter_command_completions(commands: &[Value], query: &str) -> Vec<CompletionItem> {
    let needle = query.trim().to_lowercase();
    let mut items = Vec::new();
    for cmd in commands {
        let name = text(cmd, "name");
        if name.is_empty() {
            continue;
        }
        let desc = text(cmd, "description");
        let hint = text(cmd, "argumentHint");
        if !needle.is_empty()
            && !name.to_lowercase().contains(&needle)
            && !desc.to_lowercase().contains(&needle)
        {
            continue;
        }
        items.push(CompletionItem {
            label: format!("/{name}"),
            detail: if !hint.is_empty() && !desc.is_empty() {
                format!("{hint} · {desc}")
            } else if !desc.is_empty() {
                desc.to_string()
            } else {
                hint.to_string()
            },
            insert: format!("/{name} "),
            is_dir: false,
        });
    }
    items.truncate(12);
    items
}

pub(super) fn filter_file_completions(
    entries: &[Value],
    dir: &str,
    query: &str,
) -> Vec<CompletionItem> {
    let leaf = match query.rfind('/') {
        Some(idx) => &query[idx + 1..],
        None => query,
    }
    .to_lowercase();
    let mut items = Vec::new();
    for entry in entries {
        let name = text(entry, "name");
        if name.is_empty() {
            continue;
        }
        let is_dir = text(entry, "kind") == "directory" || entry["isDirectory"] == true;
        if !leaf.is_empty() && !name.to_lowercase().contains(&leaf) {
            continue;
        }
        let rel = if !text(entry, "path").is_empty() {
            text(entry, "path").replace('\\', "/")
        } else if dir.is_empty() {
            name.to_string()
        } else {
            format!("{dir}/{name}")
        };
        let insert = if is_dir {
            format!("@{rel}/")
        } else {
            format!("@{rel} ")
        };
        items.push(CompletionItem {
            label: if is_dir {
                format!("{name}/")
            } else {
                name.to_string()
            },
            detail: rel,
            insert,
            is_dir,
        });
    }
    items.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.label.cmp(&b.label)));
    items.truncate(16);
    items
}

impl Desktop {
    pub(super) fn current_pasted_texts(&self) -> Vec<PastedText> {
        self.pasted_texts
            .get(&self.image_key())
            .cloned()
            .unwrap_or_default()
    }
    pub(super) fn try_fold_long_paste(
        &mut self,
        item: &ClipboardItem,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut text_value = None;
        for entry in item.entries() {
            if let ClipboardEntry::String(s) = entry {
                text_value = Some(s.text.clone());
                break;
            }
        }
        let Some(content) = text_value.filter(|t| should_fold_paste(t)) else {
            return false;
        };
        let key = self.image_key();
        self.pasted_texts
            .entry(key)
            .or_default()
            .push(PastedText::from_text(content));
        cx.notify();
        true
    }
    pub(super) fn pasted_text_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let items = self.current_pasted_texts();
        if items.is_empty() {
            return div().into_any_element();
        }
        let mut row = div().flex().flex_wrap().gap_2().mb_2();
        for item in items {
            let preview_item = item.clone();
            let remove_id = item.id.clone();
            row = row.child(
                div()
                    .h(px(28.))
                    .px_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(colors.border))
                    .bg(rgb(colors.hover).alpha(0.6))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id(SharedString::from(format!("pasted-open-{}", item.id)))
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pasted_preview = Some(preview_item.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(colors.text))
                                    .child(format!("{} 行 · {} 字", item.lines, item.chars)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(colors.muted))
                                    .max_w(px(200.))
                                    .truncate()
                                    .child(item.preview.clone()),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("pasted-remove-{}", item.id)))
                            .icon(IconName::Close)
                            .ghost()
                            .small()
                            .size(px(18.))
                            .tooltip("移除粘贴文本")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let key = this.image_key();
                                if let Some(list) = this.pasted_texts.get_mut(&key) {
                                    list.retain(|p| p.id != remove_id);
                                    if list.is_empty() {
                                        this.pasted_texts.remove(&key);
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        row.into_any_element()
    }
    pub(super) fn record_sent_history(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let key = self.image_key();
        let history = self.input_history.entry(key).or_default();
        if history.last().map(String::as_str) != Some(trimmed) {
            history.push(trimmed.to_string());
            if history.len() > 50 {
                history.remove(0);
            }
        }
        self.recall_index = None;
        self.recall_draft.clear();
    }
    pub(super) fn handle_composer_recall(
        &mut self,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = self.image_key();
        let Some(history) = self.input_history.get(&key).filter(|h| !h.is_empty()) else {
            return false;
        };
        let state = self.composer.read(cx);
        let current_val = state.value().to_string();
        let pos = state.cursor_position();
        let line_count = current_val.lines().count().max(1);
        let next_index = if up {
            if self.recall_index.is_none() {
                if !current_val.is_empty() && pos.line > 0 {
                    return false;
                }
                self.recall_draft = current_val;
                Some(history.len() - 1)
            } else if let Some(i) = self.recall_index {
                Some(i.saturating_sub(1))
            } else {
                None
            }
        } else {
            let Some(i) = self.recall_index else {
                return false;
            };
            if pos.line + 1 < line_count as u32 {
                return false;
            }
            if i + 1 < history.len() {
                Some(i + 1)
            } else {
                let draft = std::mem::take(&mut self.recall_draft);
                self.recall_index = None;
                self.composer
                    .update(cx, |s, cx| s.set_value(draft, window, cx));
                cx.notify();
                return true;
            }
        };
        let Some(idx) = next_index else {
            return false;
        };
        let text = history[idx].clone();
        self.recall_index = Some(idx);
        self.composer
            .update(cx, |s, cx| s.set_value(text, window, cx));
        cx.notify();
        true
    }
    pub(super) fn refresh_composer_completion(&mut self, cx: &mut Context<Self>) {
        if self.active_draft().is_some() || !self.state.ready {
            self.completion_dismissed = None;
            return;
        }
        let value = self.composer.read(cx).value().to_string();
        let Some(trigger) = detect_completion(&value) else {
            self.completion_dismissed = None;
            self.completion_index = 0;
            return;
        };
        if self.completion_dismissed.as_ref() == Some(&trigger) {
            return;
        }
        self.completion_index = 0;
        match &trigger {
            CompletionTrigger::Slash { .. } => {
                let agent_id = self.state.active_agent.clone();
                if !agent_id.is_empty() && self.commands_requested.as_deref() != Some(&agent_id) {
                    self.commands_requested = Some(agent_id.clone());
                    self.dispatch(Command::ListCommands { agent_id }, cx);
                }
            }
            CompletionTrigger::Mention { dir, .. } => {
                let cwd = text(&self.current_agent(), "cwd").to_string();
                let key = format!("{cwd}::{dir}");
                if !cwd.is_empty() && self.files_requested.as_deref() != Some(&key) {
                    self.files_requested = Some(key);
                    self.dispatch(
                        Command::ListFiles {
                            cwd,
                            path: dir.clone(),
                        },
                        cx,
                    );
                }
            }
        }
    }
    pub(super) fn active_completions(
        &self,
        cx: &Context<Self>,
    ) -> Option<(CompletionTrigger, Vec<CompletionItem>)> {
        if self.active_draft().is_some() || self.state.active_agent.is_empty() {
            return None;
        }
        let value = self.composer.read(cx).value().to_string();
        let trigger = detect_completion(&value)?;
        if self.completion_dismissed.as_ref() == Some(&trigger) {
            return None;
        }
        let items = match &trigger {
            CompletionTrigger::Slash { query } => {
                if self.state.commands_agent != self.state.active_agent {
                    return None;
                }
                filter_command_completions(&self.state.commands, query)
            }
            CompletionTrigger::Mention { dir, query, .. } => {
                let agent = self.current_agent();
                let cwd = text(&agent, "cwd");
                if self.state.explorer_cwd != cwd || self.state.explorer_path != *dir {
                    return None;
                }
                filter_file_completions(&self.state.explorer_entries, dir, query)
            }
        };
        (!items.is_empty()).then_some((trigger, items))
    }
    pub(super) fn accept_completion(
        &mut self,
        trigger: &CompletionTrigger,
        item: &CompletionItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.composer.read(cx).value().to_string();
        let next = match trigger {
            CompletionTrigger::Slash { .. } => item.insert.clone(),
            CompletionTrigger::Mention { token_start, .. } => {
                format!("{}{}", &current[..*token_start], item.insert)
            }
        };
        self.completion_index = 0;
        self.completion_dismissed = None;
        self.composer
            .update(cx, |s, cx| s.set_value(next, window, cx));
        if item.is_dir {
            self.refresh_composer_completion(cx);
        }
        window.focus(&self.composer.read(cx).focus_handle(cx), cx);
        cx.notify();
    }
    pub(super) fn completion_popup(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let Some((trigger, items)) = self.active_completions(cx) else {
            return div().into_any_element();
        };
        let selected = self.completion_index.min(items.len().saturating_sub(1));
        let heading = match trigger {
            CompletionTrigger::Slash { .. } => "斜杠命令（Tab / Enter 插入，Esc 关闭）",
            CompletionTrigger::Mention { .. } => "文件引用（Tab / Enter 插入，Esc 关闭）",
        };
        let mut list = self
            .content_column()
            .mb_1()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(colors.border))
            .bg(self.surface(colors.surface, 0.98))
            .shadow_md()
            .max_h(px(240.))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(rgb(colors.subtle))
                    .child(heading),
            );
        for (i, item) in items.into_iter().enumerate() {
            let trigger = trigger.clone();
            let click_item = item.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("completion-{i}")))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(i == selected, |r| r.bg(rgb(colors.hover)))
                    .hover(|r| r.bg(rgb(colors.hover)))
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.accept_completion(&trigger, &click_item, window, cx);
                    }))
                    .child(
                        div()
                            .flex_none()
                            .text_sm()
                            .text_color(rgb(colors.text))
                            .child(item.label),
                    )
                    .when(!item.detail.is_empty(), |r| {
                        r.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(colors.muted))
                                .child(item.detail),
                        )
                    }),
            );
        }
        list.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CompletionTrigger, PastedText, combine_with_pasted_texts, detect_completion,
        filter_command_completions, filter_file_completions, should_fold_paste,
    };
    use paseo_native_protocol::json;

    #[test]
    fn detects_slash_and_mention_completions() {
        assert_eq!(
            detect_completion("/he"),
            Some(CompletionTrigger::Slash { query: "he".into() })
        );
        assert_eq!(detect_completion("/help me"), None);
        assert_eq!(
            detect_completion("check @src/ui/ch"),
            Some(CompletionTrigger::Mention {
                query: "src/ui/ch".into(),
                dir: "src/ui".into(),
                token_start: 6,
            })
        );
        assert_eq!(detect_completion("plain text"), None);
    }

    #[test]
    fn folds_long_paste_and_combines_on_send() {
        let long = (0..30)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(should_fold_paste(&long));
        assert!(!should_fold_paste("short text"));
        let pasted = PastedText::from_text(long.clone());
        assert_eq!(
            combine_with_pasted_texts("summarize this", &[pasted]),
            format!("{long}\n\nsummarize this")
        );
    }

    #[test]
    fn filters_commands_and_files_with_dirs_first() {
        let cmds = vec![
            json!({"name":"review","description":"Review changes","argumentHint":""}),
            json!({"name":"help","description":"Show help","argumentHint":""}),
        ];
        assert_eq!(filter_command_completions(&cmds, "rev").len(), 1);
        let files = vec![
            json!({"name":"main.rs","kind":"file","path":"src/main.rs"}),
            json!({"name":"ui","kind":"directory","path":"src/ui"}),
        ];
        let hits = filter_file_completions(&files, "src", "");
        assert_eq!(hits[0].label, "ui/");
        assert!(hits[0].is_dir);
        assert_eq!(hits[1].insert, "@src/main.rs ");
    }
}
