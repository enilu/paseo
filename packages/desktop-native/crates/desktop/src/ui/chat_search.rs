use super::*;

#[derive(Default)]
pub(super) struct ChatSearchState {
    pub open: bool,
    pub query: String,
    pub matches: Vec<usize>,
    pub current: usize,
    task: Option<Task<()>>,
    epoch: String,
    remote_locations: Option<Vec<u64>>,
    merged_revision: Option<u64>,
    locations: Vec<u64>,
    loading_from: Option<(u64, String, tokio::sync::oneshot::Sender<()>)>,
    landed: Option<u64>,
    fallback: bool,
    unavailable: bool,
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

fn merge_tool_matches(
    remote: &[u64],
    entries: &[Arc<paseo_native_protocol::TimelineEntry>],
    query: &str,
) -> Vec<u64> {
    let needle = query.trim().to_lowercase();
    let mut locations = remote.to_vec();
    locations.extend(entries.iter().filter_map(|entry| {
        if matches!(
            text(&entry.item, "type"),
            "user_message" | "assistant_message"
        ) {
            return None;
        }
        let name = text(&entry.item, "name");
        (!name.is_empty() && name.to_lowercase().contains(&needle)
            || entry.body().to_lowercase().contains(&needle))
        .then_some(entry.seq_end)
    }));
    locations.sort_unstable();
    locations.dedup();
    locations
}

impl Desktop {
    pub(super) fn open_chat_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_draft().is_some() || self.state.active_agent.is_empty() {
            return;
        }
        if !self.chat_search.open {
            self.chat_search = ChatSearchState::default();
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
        self.chat_search = ChatSearchState::default();
        window.focus(&self.composer.read(cx).focus_handle(cx), cx);
        cx.notify();
    }
    pub(super) fn update_chat_search_matches(&mut self, jump: bool, cx: &mut Context<Self>) {
        let query = self.chat_search_input.read(cx).value().to_string();
        let changed = self.chat_search.query != query;
        if changed {
            self.chat_search = ChatSearchState {
                open: true,
                query,
                ..Default::default()
            };
            if !self.chat_search.query.trim().is_empty() {
                let agent_id = self.state.active_agent.clone();
                let query = self.chat_search.query.trim().to_owned();
                if let Some(worker) = &self.worker {
                    let commands = worker.commands.clone();
                    self.chat_search.task = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(180))
                            .await;
                        let (reply, response) = tokio::sync::oneshot::channel();
                        let command = Command::SearchTimeline {
                            agent_id: agent_id.clone(),
                            query: query.clone(),
                            reply,
                        };
                        let result = if commands.send(command).await.is_ok() {
                            response.await.ok().and_then(Result::ok)
                        } else {
                            None
                        };
                        let _ = this.update(cx, |this, cx| {
                            if !this.chat_search.open
                                || this.state.active_agent != agent_id
                                || this.chat_search.query.trim() != query
                            {
                                return;
                            }
                            this.chat_search.task = None;
                            if let Some((epoch, locations)) = result {
                                this.chat_search.epoch = epoch;
                                this.chat_search.remote_locations = Some(locations);
                                this.advance_chat_search(cx);
                            } else {
                                this.chat_search.fallback = true;
                                this.update_chat_search_matches(true, cx);
                            }
                            cx.notify();
                        });
                    }));
                    return;
                }
                self.chat_search.fallback = true;
            }
        }
        if self.chat_search.task.is_some() || self.chat_search.remote_locations.is_some() {
            return;
        }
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
        if self.chat_search.remote_locations.is_some() {
            let len = self.chat_search.locations.len();
            if len > 0 {
                self.chat_search.current =
                    (self.chat_search.current + if forward { 1 } else { len - 1 }) % len;
                self.chat_search.unavailable = false;
                self.advance_chat_search(cx);
                cx.notify();
            }
            return;
        }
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
    pub(super) fn advance_chat_search(&mut self, cx: &mut Context<Self>) {
        if !self.chat_search.open || self.state.view_loading {
            return;
        }
        let Some(remote) = &self.chat_search.remote_locations else {
            if self.chat_search.fallback
                && self.chat_search.merged_revision != Some(self.state.timeline.revision)
            {
                self.chat_search.merged_revision = Some(self.state.timeline.revision);
                self.update_chat_search_matches(false, cx);
            }
            return;
        };
        let revision = self.state.timeline.revision;
        if self.chat_search.merged_revision != Some(revision) {
            let selected = self
                .chat_search
                .locations
                .get(self.chat_search.current)
                .copied();
            let merged = merge_tool_matches(
                remote,
                &self.state.timeline.entries,
                &self.chat_search.query,
            );
            self.chat_search.current = selected
                .and_then(|seq| merged.binary_search(&seq).ok())
                .unwrap_or_else(|| merged.len().saturating_sub(1));
            self.chat_search.locations = merged;
            self.chat_search.merged_revision = Some(revision);
        }
        let Some(seq) = self
            .chat_search
            .locations
            .get(self.chat_search.current)
            .copied()
        else {
            return;
        };
        if !self.state.ready || self.state.timeline.epoch != self.chat_search.epoch {
            self.chat_search.loading_from = None;
            self.chat_search.unavailable = true;
            return;
        }
        if let Some(index) = self
            .state
            .timeline
            .entries
            .iter()
            .position(|row| row.seq_start <= seq && seq <= row.seq_end)
        {
            self.chat_search.loading_from = None;
            self.chat_search.unavailable = false;
            if self.chat_search.landed != Some(seq) {
                self.chat_search.landed = Some(seq);
                self.scroll_to_search_row(index, cx);
            }
            return;
        }
        let Some(start) = self.state.timeline.start.as_ref().map(|cursor| cursor.seq) else {
            self.chat_search.unavailable = true;
            return;
        };
        if let Some((previous, request_id, cancel)) = self.chat_search.loading_from.take() {
            if self.state.search_page_completed.as_ref() != Some(&request_id) {
                self.chat_search.loading_from = Some((previous, request_id, cancel));
                return;
            }
            if start >= previous {
                self.chat_search.unavailable = true;
                return;
            }
        }
        if !self.state.timeline.has_older || start <= seq || self.chat_search.unavailable {
            self.chat_search.unavailable = true;
            return;
        }
        let Some(worker) = &self.worker else { return };
        let request_id = uuid::Uuid::new_v4().to_string();
        let (cancel, cancellation) = tokio::sync::oneshot::channel();
        if worker
            .commands
            .try_send(Command::SearchOlder {
                agent_id: self.state.active_agent.clone(),
                epoch: self.chat_search.epoch.clone(),
                request_id: request_id.clone(),
                cancel: cancellation,
            })
            .is_ok()
        {
            self.chat_search.loading_from = Some((start, request_id, cancel));
        } else {
            self.chat_search.unavailable = true;
        }
    }

    fn scroll_to_chat_match(&mut self, cx: &mut Context<Self>) {
        if let Some(&row_index) = self.chat_search.matches.get(self.chat_search.current) {
            self.scroll_to_search_row(row_index, cx);
        }
    }

    fn scroll_to_search_row(&mut self, row_index: usize, cx: &mut Context<Self>) {
        // If the matched row is hidden inside a collapsed turn/shell summary,
        // expand that summary so the user can actually see the match.
        if self.folded_turns.hidden.contains(&row_index) {
            if let Some((_, summary)) = self
                .folded_turns
                .summaries
                .iter()
                .filter(|(start, _)| **start < row_index)
                .max_by_key(|(start, _)| **start)
            {
                self.expanded_turns.insert(summary.key.clone());
                self.refresh_chat_layout(cx);
            }
        }
        self.list.scroll_to_reveal_item(row_index);
        cx.notify();
    }
    pub(super) fn chat_search_hit(&self, index: usize) -> Option<bool> {
        if !self.chat_search.open {
            return None;
        }
        if self.chat_search.remote_locations.is_some() {
            let locations = &self.chat_search.locations;
            let row = self.state.timeline.entries.get(index)?;
            let position = locations.partition_point(|seq| *seq < row.seq_start);
            return locations
                .get(position)
                .filter(|seq| **seq <= row.seq_end)
                .map(|_| position == self.chat_search.current);
        }
        let pos = self.chat_search.matches.iter().position(|&m| m == index)?;
        Some(pos == self.chat_search.current)
    }
    pub(super) fn chat_search_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        if !self.chat_search.open {
            return div().into_any_element();
        }
        let total = if self.chat_search.remote_locations.is_some() {
            self.chat_search.locations.len()
        } else {
            self.chat_search.matches.len()
        };
        let status = if self.chat_search.query.trim().is_empty() {
            String::new()
        } else if self.chat_search.task.is_some() {
            "搜索历史…".into()
        } else if self.chat_search.unavailable {
            "无法定位，请重新搜索".into()
        } else if self.chat_search.loading_from.is_some() {
            "加载历史…".into()
        } else if self.chat_search.fallback {
            if total == 0 {
                "已加载消息 · 无匹配".into()
            } else {
                format!("已加载消息 · {}/{total}", self.chat_search.current + 1)
            }
        } else if total == 0 {
            "无匹配 · 工具仅查已加载".into()
        } else {
            format!(
                "{}/{} · 工具仅查已加载",
                self.chat_search.current + 1,
                total
            )
        };
        div()
            .absolute()
            .top(px(6.))
            .right(px(52.))
            .w(px(340.))
            .px_2()
            .py_1()
            .rounded_md()
            .bg(self.surface(colors.surface, 0.98))
            .border_1()
            .border_color(rgb(colors.border))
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
                        .text_color(rgb(colors.muted))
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
    use super::{compute_matches, merge_tool_matches};
    use paseo_native_protocol::{TimelineEntry, json};
    use std::sync::Arc;

    #[test]
    fn history_results_include_loaded_tool_name_hits() {
        let entries = vec![Arc::new(paseo_native_protocol::TimelineEntry {
            item: json!({"type":"tool_call","name":"ReadFile"}),
            seq_start: 8,
            seq_end: 10,
            timestamp: String::new(),
            turn_id: None,
        })];
        assert_eq!(
            merge_tool_matches(&[1, 40], &entries, "readfile"),
            vec![1, 10, 40]
        );
        assert_eq!(
            merge_tool_matches(&[1, 10, 40], &entries, "readfile"),
            vec![1, 10, 40]
        );
    }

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
