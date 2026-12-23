use super::*;

#[derive(Default)]
pub(super) struct ChatSearchState {
    pub open: bool,
    pub query: String,
    pub matches: Vec<usize>,
    pub current: usize,
}

pub(super) fn compute_matches(
    entries: &[Arc<paseo_native_protocol::TimelineEntry>],
    query: &str,
) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    entries
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| {
            let body = entry.body();
            let name = text(&entry.item, "name");
            if body.to_lowercase().contains(&needle)
                || (!name.is_empty() && name.to_lowercase().contains(&needle))
            {
                Some(i)
            } else {
                None
            }
        })
        .collect()
}

impl Desktop {
    pub(super) fn open_chat_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_draft().is_some() || self.state.active_agent.is_empty() {
            return;
        }
        self.chat_search.open = true;
        self.update_chat_search_matches(false, cx);
        self.chat_search_input
            .update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }
    pub(super) fn close_chat_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chat_search.open {
            return;
        }
        self.chat_search.open = false;
        window.focus(&self.composer.read(cx).focus_handle(cx), cx);
        cx.notify();
    }
    pub(super) fn update_chat_search_matches(&mut self, jump: bool, cx: &mut Context<Self>) {
        let query = self.chat_search_input.read(cx).value().to_string();
        let changed = self.chat_search.query != query;
        self.chat_search.query = query;
        self.chat_search.matches =
            compute_matches(&self.state.timeline.entries, &self.chat_search.query);
        if self.chat_search.matches.is_empty() {
            self.chat_search.current = 0;
        } else if changed || self.chat_search.current >= self.chat_search.matches.len() {
            self.chat_search.current = self.chat_search.matches.len() - 1;
        }
        if jump && !self.chat_search.matches.is_empty() {
            self.scroll_to_chat_match(cx);
        }
    }
    pub(super) fn step_chat_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.chat_search.matches.is_empty() {
            self.update_chat_search_matches(true, cx);
            return;
        }
        let len = self.chat_search.matches.len();
        self.chat_search.current = if forward {
            (self.chat_search.current + 1) % len
        } else {
            (self.chat_search.current + len - 1) % len
        };
        self.scroll_to_chat_match(cx);
        cx.notify();
    }
    fn scroll_to_chat_match(&mut self, cx: &mut Context<Self>) {
        let Some(&row_index) = self.chat_search.matches.get(self.chat_search.current) else {
            return;
        };
        // If the matched row is hidden inside a collapsed turn/shell summary,
        // expand that summary so the user can actually see the match.
        if self.folded_turns.hidden.contains(&row_index) {
            if let Some((_, (key, _, _))) = self
                .folded_turns
                .summaries
                .iter()
                .filter(|(start, _)| **start < row_index)
                .max_by_key(|(start, _)| **start)
            {
                self.expanded_turns.insert(key.clone());
                self.refresh_chat_layout(cx);
            }
        }
        self.list.scroll_to_reveal_item(row_index);
        cx.notify();
    }
    pub(super) fn chat_search_hit(&self, index: usize) -> Option<bool> {
        if !self.chat_search.open || self.chat_search.matches.is_empty() {
            return None;
        }
        let pos = self.chat_search.matches.iter().position(|&m| m == index)?;
        Some(pos == self.chat_search.current)
    }
    pub(super) fn chat_search_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.chat_search.open {
            return div().into_any_element();
        }
        let total = self.chat_search.matches.len();
        let status = if self.chat_search.query.trim().is_empty() {
            String::new()
        } else if total == 0 {
            "无匹配".to_string()
        } else {
            format!("{}/{}", self.chat_search.current + 1, total)
        };
        div()
            .absolute()
            .top(px(6.))
            .right(px(52.))
            .w(px(340.))
            .px_2()
            .py_1()
            .rounded_md()
            .bg(self.surface(SURFACE, 0.98))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_md()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.chat_search_input)
                        .appearance(false)
                        .bordered(false)
                        .small(),
                ),
            )
            .when(!status.is_empty(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .px_1()
                        .child(status),
                )
            })
            .child(
                Button::new("chat-search-prev")
                    .icon(IconName::ArrowUp)
                    .ghost()
                    .small()
                    .size(px(24.))
                    .tooltip("上一条 (Shift+Enter)")
                    .disabled(total == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.step_chat_search(false, cx))),
            )
            .child(
                Button::new("chat-search-next")
                    .icon(IconName::ArrowDown)
                    .ghost()
                    .small()
                    .size(px(24.))
                    .tooltip("下一条 (Enter)")
                    .disabled(total == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.step_chat_search(true, cx))),
            )
            .child(
                Button::new("chat-search-close")
                    .icon(IconName::Close)
                    .ghost()
                    .small()
                    .size(px(24.))
                    .tooltip("关闭搜索 (Esc)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.close_chat_search(window, cx)),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::compute_matches;
    use paseo_native_protocol::{TimelineEntry, json};
    use std::sync::Arc;

    #[test]
    fn computes_case_insensitive_matches_over_body_and_tool_name() {
        let entries = vec![
            Arc::new(TimelineEntry {
                item: json!({"type":"user_message","text":"Hello Rust"}),
                seq_start: 1,
                seq_end: 1,
                timestamp: String::new(),
                turn_id: None,
            }),
            Arc::new(TimelineEntry {
                item: json!({"type":"tool_call","name":"shell","text":"echo ok"}),
                seq_start: 2,
                seq_end: 2,
                timestamp: String::new(),
                turn_id: None,
            }),
            Arc::new(TimelineEntry {
                item: json!({"type":"assistant_message","text":"No hit"}),
                seq_start: 3,
                seq_end: 3,
                timestamp: String::new(),
                turn_id: None,
            }),
        ];
        assert_eq!(compute_matches(&entries, "rust"), vec![0]);
        assert_eq!(compute_matches(&entries, "SHELL"), vec![1]);
        assert!(compute_matches(&entries, "   ").is_empty());
    }
}
