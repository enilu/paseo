use super::layout_settings::{OUTLINE_LEFT, OUTLINE_RAIL_WIDTH};
use super::*;
use crate::config::{ChatDisplay, SendShortcut};
use paseo_native_client::controller::SendBehavior;
use paseo_native_protocol::TimelineEntry;

pub(super) fn key_action(
    settings: &Settings,
    control: bool,
    shift: bool,
    alt: bool,
    running: bool,
) -> Option<SendBehavior> {
    if shift || alt {
        return None;
    }
    match settings.send_shortcut()? {
        SendShortcut::CtrlEnter if !control => None,
        SendShortcut::Enter if control && running => Some(match settings.chat.send_behavior {
            SendBehavior::Queue => SendBehavior::Interrupt,
            _ => SendBehavior::Queue,
        }),
        _ => Some(settings.chat.send_behavior),
    }
}
pub(super) fn details_open(
    kind: &str,
    chat: &crate::config::ChatSettings,
    override_value: Option<bool>,
) -> bool {
    override_value.unwrap_or(match kind {
        "reasoning" => chat.auto_expand_reasoning,
        "todo" => false,
        _ => chat.display == ChatDisplay::Full,
    })
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FoldSummary {
    pub key: String,
    pub steps: usize,
    pub tools: usize,
    pub label: String,
}

#[derive(Default)]
pub(super) struct FoldedTurns {
    pub hidden: HashSet<usize>,
    pub summaries: HashMap<usize, FoldSummary>,
}

fn tool_file_path(item: &Value) -> Option<&str> {
    let detail = &item["detail"];
    for key in ["filePath", "path", "file_path"] {
        let value = text(detail, key);
        if !value.is_empty() {
            return Some(value);
        }
    }
    let input = &item["input"];
    for key in ["Path", "path", "filePath", "file_path", "TargetFile", "target_file"] {
        let value = text(input, key);
        if !value.is_empty() {
            return Some(value);
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ToolCategory {
    Edit,
    Command,
    Read,
    Search,
    Other,
}

pub(super) fn classify_tool_call(item: &Value) -> ToolCategory {
    match text(&item["detail"], "type") {
        "edit" | "write" => return ToolCategory::Edit,
        "shell" => return ToolCategory::Command,
        "read" => return ToolCategory::Read,
        "search" => return ToolCategory::Search,
        _ => {}
    }
    let name = text(item, "name").trim().to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "shell" | "bash" | "exec" | "run_command" | "terminal"
    ) || name.contains("command")
    {
        ToolCategory::Command
    } else if name.contains("edit")
        || name.contains("write")
        || name.contains("patch")
        || name.contains("replace")
    {
        ToolCategory::Edit
    } else if name.contains("read") || name.contains("view_file") || name.contains("get_file") {
        ToolCategory::Read
    } else if name.contains("search")
        || name.contains("grep")
        || name.contains("find")
        || name.contains("glob")
        || name.contains("list_dir")
    {
        ToolCategory::Search
    } else {
        ToolCategory::Other
    }
}

pub(super) fn format_single_tool_title(item: &Value) -> String {
    let category = classify_tool_call(item);
    let base = tool_file_path(item)
        .and_then(|p| p.rsplit(['/', '\\']).next())
        .filter(|s| !s.is_empty());
    let action = match category {
        ToolCategory::Read => match base {
            Some(file) => format!("读取 {file}"),
            None => "读取了 1 个文件".to_string(),
        },
        ToolCategory::Edit => match base {
            Some(file) => format!("编辑 {file}"),
            None => "编辑了 1 个文件".to_string(),
        },
        ToolCategory::Command => {
            let cmd = text(&item["detail"], "command").trim();
            if !cmd.is_empty() {
                let short: String = cmd.chars().take(48).collect();
                if cmd.chars().count() > 48 {
                    format!("运行 {short}…")
                } else {
                    format!("运行 {short}")
                }
            } else {
                "运行了 1 个命令".to_string()
            }
        }
        ToolCategory::Search => "搜索了 1 次".to_string(),
        ToolCategory::Other => {
            let name = text(item, "name");
            if name.is_empty() {
                "工具调用".to_string()
            } else {
                name.to_string()
            }
        }
    };
    match text(item, "status") {
        "completed" | "" => action,
        "running" | "executing" => format!("{action} · 进行中"),
        "failed" => format!("{action} · 失败"),
        "pending" => format!("{action} · 等待中"),
        "cancelled" => format!("{action} · 已取消"),
        other => format!("{action} · {other}"),
    }
}

fn join_zh_parts(parts: &[String]) -> String {
    match parts.len() {
        0 => String::new(),
        1 => parts[0].clone(),
        2 => format!("{} 并 {}", parts[0], parts[1]),
        _ => format!("{}，并 {}", parts[..parts.len() - 1].join("，"), parts[parts.len() - 1]),
    }
}

pub(super) fn summarize_work_entries<'a>(
    entries: impl IntoIterator<Item = &'a TimelineEntry>,
) -> String {
    let mut edited_paths = HashSet::new();
    let mut edited_unnamed = 0usize;
    let mut read_paths = HashSet::new();
    let mut read_unnamed = 0usize;
    let mut command_count = 0usize;
    let mut search_count = 0usize;
    let mut other_count = 0usize;
    let mut thought_count = 0usize;
    let mut total_steps = 0usize;

    for entry in entries {
        total_steps += 1;
        match text(&entry.item, "type") {
            "reasoning" => thought_count += 1,
            "tool_call" => match classify_tool_call(&entry.item) {
                ToolCategory::Edit => match tool_file_path(&entry.item) {
                    Some(path) => {
                        edited_paths.insert(path.to_string());
                    }
                    None => edited_unnamed += 1,
                },
                ToolCategory::Command => command_count += 1,
                ToolCategory::Read => match tool_file_path(&entry.item) {
                    Some(path) => {
                        read_paths.insert(path.to_string());
                    }
                    None => read_unnamed += 1,
                },
                ToolCategory::Search => search_count += 1,
                ToolCategory::Other => other_count += 1,
            },
            _ => {}
        }
    }

    let edited_count = edited_paths.len() + edited_unnamed;
    let read_count = read_paths.len() + read_unnamed;
    let mut parts = Vec::new();
    if edited_count > 0 {
        parts.push(format!("编辑了 {edited_count} 个文件"));
    }
    if command_count > 0 {
        parts.push(format!("运行了 {command_count} 个命令"));
    }
    if read_count > 0 {
        parts.push(format!("读取了 {read_count} 个文件"));
    }
    if search_count > 0 {
        parts.push(format!("搜索了 {search_count} 次"));
    }
    if other_count > 0 {
        parts.push(format!("使用了 {other_count} 个其他工具"));
    }
    if !parts.is_empty() {
        return join_zh_parts(&parts);
    }
    if thought_count > 0 {
        return "已思考".to_string();
    }
    format!("工作过程 · {total_steps} 步")
}

fn fold_consecutive_tool_runs(
    entries: &[Arc<TimelineEntry>],
    expanded: &HashSet<String>,
    result: &mut FoldedTurns,
) {
    let mut index = 0;
    while index < entries.len() {
        if result.hidden.contains(&index) || result.summaries.contains_key(&index) {
            index += 1;
            continue;
        }
        if !matches!(text(&entries[index].item, "type"), "tool_call" | "reasoning") {
            index += 1;
            continue;
        }
        let start = index;
        let mut tools = 0usize;
        while index < entries.len()
            && !result.hidden.contains(&index)
            && !result.summaries.contains_key(&index)
            && matches!(text(&entries[index].item, "type"), "tool_call" | "reasoning")
        {
            if text(&entries[index].item, "type") == "tool_call" {
                tools += 1;
            }
            index += 1;
        }
        let count = index - start;
        if count < 2 || tools == 0 {
            continue;
        }
        let key = entries[start].key();
        let label = summarize_work_entries(entries[start..index].iter().map(|e| e.as_ref()));
        result.summaries.insert(
            start,
            FoldSummary {
                key: key.clone(),
                steps: count,
                tools,
                label,
            },
        );
        if !expanded.contains(&key) {
            result.hidden.extend((start + 1)..index);
        }
    }
}

pub(super) fn fold_turns(
    entries: &[Arc<TimelineEntry>],
    active: bool,
    expanded: &HashSet<String>,
) -> FoldedTurns {
    let mut result = FoldedTurns::default();
    let mut start = 0;
    while start < entries.len() {
        let mut end = start + 1;
        while end < entries.len() {
            let b = &entries[end];
            // A daemon can assign a fresh turn id to each tool call in one
            // response. Keep those calls in the same visible work section so
            // a burst of shell commands is represented by one summary row.
            // User messages and provider switches remain hard boundaries.
            let boundary = if text(&b.item, "type") == "provider_switch" {
                true
            } else if text(&b.item, "type") == "user_message" {
                match (entries[end - 1].turn_id.as_deref(), b.turn_id.as_deref()) {
                    (Some(previous), Some(current)) => previous != current,
                    _ => true,
                }
            } else {
                false
            };
            if boundary {
                break;
            }
            end += 1;
        }
        // Partial history and running turns never hide their current work.
        if text(&entries[start].item, "type") == "user_message" {
            let reply = (start + 1..end)
                .rev()
                .find(|&i| text(&entries[i].item, "type") == "assistant_message");
            let work_end = reply.unwrap_or(end);
            let work: Vec<_> = (start + 1..work_end)
                .filter(|&i| {
                    matches!(
                        text(&entries[i].item, "type"),
                        "assistant_message" | "reasoning" | "tool_call" | "todo"
                    )
                })
                .collect();
            let tools = work
                .iter()
                .filter(|&&i| text(&entries[i].item, "type") == "tool_call")
                .count();
            // Completed turns keep the existing whole-turn summary. For the
            // active turn, fold a burst of shell/tool calls once it reaches
            // four items, while leaving the latest call visible so progress
            // remains apparent.
            let completed = end < entries.len() || !active;
            let fold_active_tools = !completed && tools >= 4;
            if !work.is_empty() && (reply.is_some() && completed || fold_active_tools) {
                let key = entries[start].key();
                let label = summarize_work_entries(work.iter().map(|&i| entries[i].as_ref()));
                result.summaries.insert(
                    start,
                    FoldSummary {
                        key: key.clone(),
                        steps: work.len(),
                        tools,
                        label,
                    },
                );
                if !expanded.contains(&key) {
                    if fold_active_tools {
                        result
                            .hidden
                            .extend(work.iter().copied().take(work.len() - 1));
                    } else {
                        result.hidden.extend(work);
                    }
                }
            }
        }
        start = end;
    }
    fold_consecutive_tool_runs(entries, expanded, &mut result);
    result
}

pub(super) fn fold_shell_calls(
    entries: &[Arc<TimelineEntry>],
    expanded: &HashSet<String>,
    _active: bool,
) -> FoldedTurns {
    let mut result = FoldedTurns::default();
    fold_consecutive_tool_runs(entries, expanded, &mut result);
    result
}

pub(super) fn fold_for_display(
    entries: &[Arc<TimelineEntry>],
    active: bool,
    expanded: &HashSet<String>,
    display: ChatDisplay,
) -> FoldedTurns {
    match display {
        ChatDisplay::CollapseTurns => fold_turns(entries, active, expanded),
        ChatDisplay::CollapseToolCalls => fold_shell_calls(entries, expanded, active),
        ChatDisplay::Full => FoldedTurns::default(),
    }
}

pub(super) fn settings_picker(
    items: &[(&str, &str)],
    value: &str,
    window: &mut Window,
    cx: &mut Context<Desktop>,
) -> Picker {
    let choices: Vec<Choice> = items
        .iter()
        .map(|(id, label)| Choice {
            id: (*id).into(),
            label: (*label).into(),
            description: String::new(),
            unavailable: false,
        })
        .collect();
    let picker = cx.new(|cx| SelectState::new(SearchableVec::new(choices), None, window, cx));
    picker.update(cx, |s, cx| {
        s.set_selected_value(&value.to_string(), window, cx)
    });
    picker
}
impl Desktop {
    pub(super) fn refresh_chat_layout(&mut self, cx: &mut Context<Self>) {
        self.folded_turns = fold_for_display(
            &self.state.timeline.entries,
            transcript::is_active(&self.state),
            &self.expanded_turns,
            self.settings.chat.display,
        );
        self.folded_turns.hidden.extend(&self.compactions.hidden);
        let count = self.state.timeline.entries.len();
        self.list.remeasure_items(0..count);
        cx.notify();
    }
    pub(super) fn chat_setting_changed(
        &mut self,
        field: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        match field {
            "shortcut" => {
                self.settings.ctrl_enter_send = value != "button";
                self.settings.chat.send_shortcut = match value {
                    "button" => None,
                    "enter" => Some(SendShortcut::Enter),
                    _ => Some(SendShortcut::CtrlEnter),
                };
                self.composer
                    .update(cx, |s, cx| s.set_submit_on_enter(value == "enter", cx));
            }
            "behavior" => {
                self.settings.chat.send_behavior = match value {
                    "interrupt" => SendBehavior::Interrupt,
                    "steer" => SendBehavior::Steer,
                    _ => SendBehavior::Queue,
                }
            }
            "display" => {
                self.settings.chat.display = match value {
                    "full" => ChatDisplay::Full,
                    "turns" => ChatDisplay::CollapseTurns,
                    _ => ChatDisplay::CollapseToolCalls,
                };
                self.detail_overrides.clear();
                self.expanded_turns.clear();
                self.refresh_chat_layout(cx);
            }
            _ => return,
        }
        self.save_appearance(cx);
    }
    pub(super) fn outline_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings.chat.outline || self.active_draft().is_some() {
            return;
        }
        if let Some((agent, seq)) = self.outline_jump.clone() {
            if agent != self.state.active_agent || !self.state.connected {
                self.outline_jump = None;
            } else if let Some(index) = self
                .state
                .timeline
                .entries
                .iter()
                .position(|e| e.seq_start == seq && text(&e.item, "type") == "user_message")
            {
                self.outline_jump = None;
                self.list.scroll_to(ListOffset {
                    item_ix: index,
                    offset_in_item: px(0.),
                });
                window.refresh();
            } else if !self.state.busy {
                if self.state.timeline.has_older {
                    self.dispatch(Command::Older, cx);
                } else {
                    self.outline_jump = None;
                    self.local_error = "所选提示词已不在当前历史中，请刷新会话后重试。".into();
                }
            }
        }
        let latest = self
            .state
            .timeline
            .entries
            .iter()
            .rev()
            .find(|e| text(&e.item, "type") == "user_message")
            .map(|e| e.seq_start)
            .unwrap_or(0);
        let key = (
            self.state.active_agent.clone(),
            self.state.timeline.epoch.clone(),
            latest,
        );
        if self.state.ready
            && !self.state.busy
            && self.state.can_outline
            && !key.0.is_empty()
            && !key.1.is_empty()
            && self.outline_requested.as_ref() != Some(&key)
        {
            self.outline_requested = Some(key);
            self.dispatch(Command::Outline, cx);
        }
    }
    pub(super) fn outline_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        if !self.settings.chat.outline {
            return div().into_any_element();
        }
        let prompts: Vec<(u64, String)> = if self.state.outline["agentId"]
            == self.state.active_agent
            && self.state.outline["epoch"] == self.state.timeline.epoch
        {
            self.state.outline["prompts"]
                .as_array()
                .map(|ps| {
                    ps.iter()
                        .filter_map(|p| Some((p["seq"].as_u64()?, text(p, "preview").to_string())))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            self.state
                .timeline
                .entries
                .iter()
                .filter(|e| text(&e.item, "type") == "user_message")
                .map(|e| (e.seq_start, e.body()))
                .collect()
        };
        if prompts.len() < 2 {
            return div().into_any_element();
        }
        let top = self.list.logical_scroll_top().item_ix;
        let seq = self
            .state
            .timeline
            .entries
            .get(top)
            .map(|e| e.seq_start)
            .unwrap_or(u64::MAX);
        let active = prompts.iter().rposition(|(s, _)| *s <= seq);
        const SLOT_HEIGHT: f32 = 14.;
        const MAX_OUTLINE_TICKS: usize = 24;
        const MAX_RAIL_HEIGHT: f32 = 340.;
        let total = prompts.len();
        let sampled = sample_outline_indices(total, MAX_OUTLINE_TICKS, active);
        let hovered = self.outline_hovered.filter(|&i| i < total);
        let mut rail = div()
            .id("chat-outline")
            .w(px(OUTLINE_RAIL_WIDTH))
            .max_h(px(MAX_RAIL_HEIGHT))
            .overflow_y_scroll()
            .track_scroll(&self.outline_scroll)
            .flex()
            .flex_col()
            .gap_0();
        for (slot, &i) in sampled.iter().enumerate() {
            let seq = prompts[i].0;
            let is_active = active == Some(i);
            let is_hovered = hovered == Some(i);
            let dot_width = if is_hovered {
                12.
            } else if is_active {
                10.
            } else {
                6.
            };
            rail = rail.child(
                div()
                    .id(("outline-prompt", slot))
                    .w(px(OUTLINE_RAIL_WIDTH))
                    .h(px(SLOT_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_start()
                    .pl_1()
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                        if *is_hovered {
                            if this.outline_hovered != Some(i) {
                                this.outline_hovered = Some(i);
                                cx.notify();
                            }
                        } else if this.outline_hovered == Some(i) {
                            this.outline_hovered = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.outline_jump = Some((this.state.active_agent.clone(), seq));
                        this.outline_tick(window, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(dot_width))
                            .h(px(if is_hovered { 3.5 } else { 3. }))
                            .rounded_full()
                            .bg(rgb(if is_active || is_hovered {
                                colors.text
                            } else {
                                colors.muted
                            })),
                    ),
            );
        }
        // Render the preview card outside the scrollable rail so overflow clipping
        // cannot hide it, and omit interactive handlers so clicks pass through.
        let preview_card = hovered.and_then(|i| {
            let slot = sampled.iter().position(|&idx| idx == i)?;
            let (_, preview) = prompts.get(i)?;
            let preview = if total > MAX_OUTLINE_TICKS {
                format!("{}/{} · {}", i + 1, total, preview.trim())
            } else {
                preview.trim().to_string()
            };
            let scroll_y = self.outline_scroll.offset().y.as_f32();
            let rail_height = (sampled.len() as f32 * SLOT_HEIGHT).min(MAX_RAIL_HEIGHT);
            let max_top = (rail_height - 32.).max(0.);
            let top = (slot as f32 * SLOT_HEIGHT + scroll_y - 8.).clamp(0., max_top);
            Some(
                div()
                    .absolute()
                    .left(px(OUTLINE_RAIL_WIDTH + 6.))
                    .top(px(top))
                    .w(px(300.))
                    .max_h(px(88.))
                    .overflow_hidden()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(self.surface(colors.surface, 0.98))
                    .border_1()
                    .border_color(rgb(colors.border))
                    .shadow_md()
                    .text_sm()
                    .text_color(rgb(colors.text))
                    .child(preview),
            )
        });
        div()
            .absolute()
            .left(px(OUTLINE_LEFT))
            .top(px(54.))
            .child(rail)
            .when_some(preview_card, |container, card| container.child(card))
            .into_any_element()
    }
    pub(super) fn turn_summary(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(summary) = self.folded_turns.summaries.get(&index) else {
            return div().into_any_element();
        };
        let key = summary.key.clone();
        let label = summary.label.clone();
        let open = self.expanded_turns.contains(&key);
        let colors = *palette(cx);
        div()
            .mt_1()
            .child(
                Button::new(("turn-summary", index))
                    .ghost()
                    .small()
                    .icon(if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .label(label)
                    .text_color(rgb(colors.muted))
                    .accessibility_label(if open {
                        "收起工作过程"
                    } else {
                        "展开工作过程"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.expanded_turns.remove(&key) {
                            this.expanded_turns.insert(key.clone());
                        }
                        this.refresh_chat_layout(cx);
                    })),
            )
            .into_any_element()
    }
}
pub(super) fn sample_outline_indices(
    total: usize,
    max_ticks: usize,
    active: Option<usize>,
) -> Vec<usize> {
    if max_ticks == 0 || total == 0 {
        return Vec::new();
    }
    if total <= max_ticks {
        return (0..total).collect();
    }
    if max_ticks == 1 {
        return vec![active.unwrap_or(0).min(total - 1)];
    }
    let mut indices: Vec<usize> = (0..max_ticks)
        .map(|slot| ((slot * (total - 1)) + (max_ticks - 1) / 2) / (max_ticks - 1))
        .collect();
    indices.dedup();
    if let Some(target) = active.filter(|&i| i < total)
        && !indices.contains(&target)
        && let Some((pos, _)) = indices
            .iter()
            .enumerate()
            .min_by_key(|(_, idx)| idx.abs_diff(target))
    {
        indices[pos] = target;
        indices.sort_unstable();
        indices.dedup();
    }
    indices
}

#[cfg(test)]
mod tests {
    use super::{
        details_open, fold_for_display, fold_shell_calls, fold_turns, key_action,
        sample_outline_indices,
    };
    use crate::config::{ChatDisplay, ChatSettings, SendShortcut, Settings};
    use paseo_native_client::controller::SendBehavior;
    use paseo_native_protocol::{TimelineEntry, json};
    use std::{collections::HashSet, sync::Arc};
    fn entries(kinds: &[(&str, &str)]) -> Vec<Arc<TimelineEntry>> {
        kinds
            .iter()
            .enumerate()
            .map(|(i, (kind, turn))| {
                Arc::new(TimelineEntry {
                    item: json!({"type":kind,"messageId":i.to_string()}),
                    seq_start: i as u64,
                    seq_end: i as u64,
                    timestamp: String::new(),
                    turn_id: Some((*turn).into()),
                })
            })
            .collect()
    }
    #[test]
    fn folds_only_completed_whole_turns_and_keeps_last_reply_and_steering() {
        let entries = entries(&[
            ("user_message", "a"),
            ("reasoning", "a"),
            ("user_message", "a"),
            ("tool_call", "a"),
            ("assistant_message", "a"),
            ("user_message", "b"),
            ("tool_call", "b"),
            ("assistant_message", "b"),
        ]);
        let folded = fold_turns(&entries, true, &HashSet::new());
        assert_eq!(folded.hidden, HashSet::from([1, 3]));
        assert!(folded.summaries.contains_key(&0));
        assert!(!folded.summaries.contains_key(&5));
        let opened = fold_turns(&entries, true, &HashSet::from([entries[0].key()]));
        assert!(opened.hidden.is_empty());
        assert!(
            fold_turns(&entries[1..], false, &HashSet::new())
                .hidden
                .iter()
                .all(|i| *i >= 4)
        );
    }
    #[test]
    fn groups_tool_calls_even_when_daemon_changes_turn_id_per_call() {
        let entries = entries(&[
            ("user_message", "request"),
            ("tool_call", "shell-1"),
            ("tool_call", "shell-2"),
            ("tool_call", "shell-3"),
            ("tool_call", "shell-4"),
        ]);
        let folded = fold_turns(&entries, true, &HashSet::new());
        assert_eq!(folded.hidden, HashSet::from([1, 2, 3]));
        assert_eq!(
            folded.summaries.get(&0).map(|summary| summary.tools),
            Some(4)
        );
    }
    #[test]
    fn collapses_consecutive_mixed_tool_calls_with_overview_label() {
        let entries = [
            ("assistant_message", "reply", ""),
            ("tool_call", "read_file", "r1"),
            ("tool_call", "read_file", "r2"),
            ("tool_call", "edit_file", "e1"),
            ("tool_call", "run_command", "c1"),
            ("todo", "", "t1"),
            ("tool_call", "read_file", "r3"),
            ("tool_call", "read_file", "r4"),
        ]
        .iter()
        .enumerate()
        .map(|(i, (kind, name, message_id))| {
            Arc::new(TimelineEntry {
                item: json!({"type": kind, "name": name, "messageId": message_id}),
                seq_start: i as u64,
                seq_end: i as u64,
                timestamp: String::new(),
                turn_id: None,
            })
        })
        .collect::<Vec<_>>();
        let folded = fold_shell_calls(&entries, &HashSet::new(), false);
        assert_eq!(folded.hidden, HashSet::from([2, 3, 4, 7]));
        assert_eq!(
            folded.summaries.get(&1).map(|s| s.label.as_str()),
            Some("编辑了 1 个文件，运行了 1 个命令，并 读取了 2 个文件")
        );
        assert_eq!(
            folded.summaries.get(&6).map(|s| s.label.as_str()),
            Some("读取了 2 个文件")
        );
        assert_eq!(
            fold_for_display(
                &entries,
                false,
                &HashSet::new(),
                ChatDisplay::CollapseToolCalls
            )
            .hidden,
            folded.hidden
        );
    }
    #[test]
    fn shortcuts_match_web_and_preserve_shift_newline_and_legacy_disable() {
        let mut s = Settings::default();
        assert_eq!(
            key_action(&s, false, false, false, true),
            Some(SendBehavior::Queue)
        );
        assert_eq!(
            key_action(&s, true, false, false, true),
            Some(SendBehavior::Interrupt)
        );
        s.chat.send_shortcut = Some(SendShortcut::Enter);
        assert_eq!(
            key_action(&s, false, false, false, true),
            Some(SendBehavior::Queue)
        );
        assert_eq!(
            key_action(&s, true, false, false, true),
            Some(SendBehavior::Interrupt)
        );
        s.chat.send_behavior = SendBehavior::Steer;
        assert_eq!(
            key_action(&s, true, false, false, true),
            Some(SendBehavior::Queue)
        );
        assert_eq!(key_action(&s, false, true, false, true), None);
        assert_eq!(key_action(&s, false, false, true, true), None);
        s.chat.send_shortcut = None;
        s.ctrl_enter_send = false;
        assert_eq!(key_action(&s, false, false, false, true), None);
    }
    #[test]
    fn caps_long_outline_while_keeping_ends_and_active_prompt() {
        assert_eq!(sample_outline_indices(5, 24, Some(2)), vec![0, 1, 2, 3, 4]);
        let sampled = sample_outline_indices(100, 24, Some(57));
        assert_eq!(sampled.len(), 24);
        assert_eq!(sampled.first(), Some(&0));
        assert_eq!(sampled.last(), Some(&99));
        assert!(sampled.contains(&57));
        assert!(sampled.windows(2).all(|w| w[0] < w[1]));
    }
    #[test]
    fn reasoning_preference_is_independent_of_tool_defaults_and_manual_override() {
        let mut s = ChatSettings::default();
        assert!(!details_open("reasoning", &s, None));
        s.display = ChatDisplay::Full;
        assert!(details_open("tool_call", &s, None));
        assert!(!details_open("reasoning", &s, None));
        s.auto_expand_reasoning = true;
        assert!(details_open("reasoning", &s, None));
        assert!(!details_open("reasoning", &s, Some(false)));
        s.display = ChatDisplay::CollapseToolCalls;
        assert!(details_open("tool_call", &s, Some(true)));
    }
}
