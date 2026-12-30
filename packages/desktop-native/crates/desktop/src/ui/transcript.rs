use super::*;
use chrono::{DateTime, Local};
use gpui_kit::component::label::Label;
use paseo_native_protocol::{Cursor, TimelineEntry};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Timing {
    completed_at: Option<i64>,
    duration_ms: Option<i64>,
}
fn timestamp(entry: &TimelineEntry) -> Option<i64> {
    DateTime::parse_from_rfc3339(&entry.timestamp)
        .ok()
        .map(|t| t.timestamp_millis())
}
fn trigger(entry: &TimelineEntry) -> bool {
    matches!(
        text(&entry.item, "type"),
        "user_message" | "provider_switch"
    ) || (text(&entry.item, "type") == "tool_call"
        && matches!(
            text(&entry.item, "name"),
            "heartbeat"
                | "agent_message"
                | "agent_finished"
                | "agent_errored"
                | "agent_needs_permission"
                | "agent_closed"
        ))
}
pub(super) fn is_active(state: &Snapshot) -> bool {
    !state.permissions.is_empty()
        || state
            .agents
            .iter()
            .find(|a| text(a, "id") == state.active_agent)
            .is_some_and(|a| matches!(text(a, "status"), "running" | "initializing"))
}
pub(super) fn derive(entries: &[Arc<TimelineEntry>], active: bool) -> HashMap<String, Timing> {
    let mut result = HashMap::new();
    let mut start = None;
    let mut end = None;
    let mut replies = Vec::new();
    let finish = |replies: &mut Vec<String>,
                  start: Option<i64>,
                  end: Option<i64>,
                  result: &mut HashMap<String, Timing>| {
        for key in replies.drain(..) {
            result.insert(
                key,
                Timing {
                    completed_at: end,
                    duration_ms: start.zip(end).map(|(s, e)| (e - s).max(0)),
                },
            );
        }
    };
    for (index, entry) in entries.iter().enumerate() {
        let continues = index > 0
            && match (
                entries[index - 1]
                    .turn_id
                    .as_deref()
                    .filter(|v| !v.is_empty()),
                entry.turn_id.as_deref().filter(|v| !v.is_empty()),
            ) {
                (Some(a), Some(b)) => a == b,
                _ => !trigger(entry),
            };
        if !continues {
            finish(&mut replies, start, end, &mut result);
            start = trigger(entry).then(|| timestamp(entry)).flatten();
        }
        end = timestamp(entry);
        if text(&entry.item, "type") == "assistant_message" {
            replies.push(entry.key());
        }
    }
    if !active {
        finish(&mut replies, start, end, &mut result);
    }
    result
}
fn format_duration(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    if seconds >= 3600 {
        format!(
            "{}h {}m {}s",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}
fn format_time(ms: i64) -> String {
    DateTime::from_timestamp_millis(ms)
        .map(|d| d.with_timezone(&Local).format("%m-%d %H:%M").to_string())
        .unwrap_or_default()
}
pub(super) fn active_turn_elapsed_label(
    entries: &[Arc<TimelineEntry>],
    now_ms: i64,
) -> Option<String> {
    let start_ms = entries
        .iter()
        .rev()
        .find(|entry| trigger(entry))
        .and_then(|entry| timestamp(entry))
        .or_else(|| entries.last().and_then(|entry| timestamp(entry)))?;
    Some(format_duration((now_ms - start_ms).max(0)))
}
pub(super) fn is_final_turn_reply(
    entries: &[Arc<TimelineEntry>],
    index: usize,
    active: bool,
) -> bool {
    let Some(entry) = entries.get(index) else {
        return false;
    };
    if text(&entry.item, "type") != "assistant_message" {
        return false;
    }
    let mut saw_boundary = false;
    for next in &entries[index + 1..] {
        let kind = text(&next.item, "type");
        if kind == "provider_switch" || kind == "user_message" {
            saw_boundary = true;
            break;
        }
        if kind == "assistant_message" {
            return false;
        }
    }
    saw_boundary || !active
}
pub(super) fn valid_boundary(state: &Snapshot, agent: &str, boundary: &Cursor) -> bool {
    state.active_agent == agent
        && !boundary.epoch.is_empty()
        && state.timeline.epoch == boundary.epoch
        && state
            .timeline
            .entries
            .iter()
            .any(|e| e.seq_end == boundary.seq && text(&e.item, "type") == "assistant_message")
}
impl Desktop {
    pub(super) fn reply_footer(
        &self,
        index: usize,
        entry: &TimelineEntry,
        body: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = *palette(cx);
        let boundary = Cursor {
            epoch: self.state.timeline.epoch.clone(),
            seq: entry.seq_end,
        };
        let source = self.state.active_agent.clone();
        let timing = self.reply_timings.get(&entry.key());
        let ended = timing
            .and_then(|t| t.completed_at)
            .or_else(|| timestamp(entry))
            .map(format_time)
            .unwrap_or_default();
        let duration = timing
            .and_then(|t| t.duration_ms)
            .map(|ms| format!("工作了 {}", format_duration(ms)));
        let label = match duration {
            Some(d) if !ended.is_empty() => format!("{d} · {ended}"),
            Some(d) => d,
            _ => ended,
        };
        div()
            .mt(px(4.))
            .flex()
            .items_center()
            .flex_wrap()
            .gap_1()
            .text_size(rems(12. / 14.))
            .text_color(rgb(colors.muted))
            .child(
                Button::new(("copy-reply", index))
                    .icon(IconName::Copy)
                    .ghost()
                    .small()
                    .size(px(24.))
                    .accessibility_label("复制回复")
                    .tooltip("复制这条回复")
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(body.clone()))
                    }),
            )
            .child(self.fork_trigger(format!("fork-reply-{index}"), source, Some(boundary), cx))
            .when(!label.is_empty(), |row| {
                row.child(
                    div()
                        .ml_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(gpui_kit::assets::IconName::Clock)
                                .size(px(13.))
                                .text_color(rgb(colors.subtle)),
                        )
                        .child(
                            Label::new(label)
                                .id(("reply-timing", index))
                                .text_size(rems(12. / 14.))
                                .text_color(rgb(colors.muted)),
                        ),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{derive, format_duration, valid_boundary};
    use paseo_native_client::Snapshot;
    use paseo_native_protocol::{Cursor, TimelineEntry, json};
    use std::sync::Arc;
    fn entry(kind: &str, seq: u64, seconds: u32, turn: Option<&str>) -> Arc<TimelineEntry> {
        Arc::new(TimelineEntry {
            item: json!({"type":kind,"messageId":format!("m{seq}")}),
            seq_start: seq,
            seq_end: seq,
            timestamp: format!("2026-12-18T00:{:02}:{:02}Z", seconds / 60, seconds % 60),
            turn_id: turn.map(Into::into),
        })
    }
    #[test]
    fn canonical_turn_keeps_steering_and_different_turns_separate() {
        let entries = vec![
            entry("user_message", 1, 0, Some("a")),
            entry("assistant_message", 2, 5, Some("a")),
            entry("user_message", 3, 8, Some("a")),
            entry("assistant_message", 4, 15, Some("a")),
            entry("assistant_message", 5, 25, Some("b")),
        ];
        let timings = derive(&entries, false);
        assert_eq!(timings[&entries[1].key()].duration_ms, Some(15000));
        assert_eq!(timings[&entries[3].key()].duration_ms, Some(15000));
        assert_eq!(timings[&entries[4].key()].duration_ms, None);
    }
    #[test]
    fn legacy_turns_exclude_idle_gaps_and_running_tail() {
        let entries = vec![
            entry("user_message", 1, 0, None),
            entry("assistant_message", 2, 7, None),
            entry("user_message", 3, 60, None),
            entry("assistant_message", 4, 66, None),
        ];
        let done = derive(&entries, false);
        assert_eq!(done[&entries[1].key()].duration_ms, Some(7000));
        assert_eq!(done[&entries[3].key()].duration_ms, Some(6000));
        assert!(!derive(&entries, true).contains_key(&entries[3].key()));
    }
    #[test]
    fn partial_or_invalid_history_does_not_invent_a_duration() {
        let entries = vec![entry("assistant_message", 1, 10, None)];
        assert_eq!(derive(&entries, false)[&entries[0].key()].duration_ms, None);
        let mut bad = (*entry("user_message", 1, 0, None)).clone();
        bad.timestamp = "invalid".into();
        let entries = vec![Arc::new(bad), entry("assistant_message", 2, 5, None)];
        assert_eq!(derive(&entries, false)[&entries[1].key()].duration_ms, None);
        assert_eq!(format_duration(917000), "15m 17s");
    }
    #[test]
    fn reply_fork_boundaries_reject_other_agents_epochs_and_future_rows() {
        let mut state = Snapshot {
            active_agent: "a".into(),
            ..Snapshot::default()
        };
        let mut timeline = paseo_native_protocol::Timeline::default();
        timeline.epoch = "e".into();
        state.timeline = Arc::new(timeline);
        Arc::make_mut(&mut state.timeline).entries = vec![
            entry("assistant_message", 1, 5, None),
            entry("assistant_message", 2, 10, None),
        ];
        for seq in [1, 2] {
            assert!(valid_boundary(
                &state,
                "a",
                &Cursor {
                    epoch: "e".into(),
                    seq
                }
            ));
        }
        assert!(!valid_boundary(
            &state,
            "b",
            &Cursor {
                epoch: "e".into(),
                seq: 1
            }
        ));
        assert!(!valid_boundary(
            &state,
            "a",
            &Cursor {
                epoch: "old".into(),
                seq: 1
            }
        ));
        assert!(!valid_boundary(
            &state,
            "a",
            &Cursor {
                epoch: "e".into(),
                seq: 3
            }
        ));
    }

    #[test]
    fn only_final_reply_of_completed_turn_gets_footer() {
        let turn = vec![
            Arc::new(TimelineEntry {
                item: json!({"type":"user_message","text":"start"}),
                seq_start: 1,
                seq_end: 1,
                timestamp: String::new(),
                turn_id: Some("t1".into()),
            }),
            Arc::new(TimelineEntry {
                item: json!({"type":"assistant_message","text":"progress 1"}),
                seq_start: 2,
                seq_end: 2,
                timestamp: String::new(),
                turn_id: Some("t1".into()),
            }),
            Arc::new(TimelineEntry {
                item: json!({"type":"tool_call","name":"run_command"}),
                seq_start: 3,
                seq_end: 3,
                timestamp: String::new(),
                turn_id: Some("t1".into()),
            }),
            Arc::new(TimelineEntry {
                item: json!({"type":"assistant_message","text":"final answer"}),
                seq_start: 4,
                seq_end: 4,
                timestamp: String::new(),
                turn_id: Some("t1".into()),
            }),
        ];
        assert!(!super::is_final_turn_reply(&turn, 1, true));
        assert!(!super::is_final_turn_reply(&turn, 3, true));
        assert!(!super::is_final_turn_reply(&turn, 1, false));
        assert!(super::is_final_turn_reply(&turn, 3, false));
    }

    #[test]
    fn active_turn_elapsed_label_uses_latest_trigger_timestamp() {
        let entries = vec![
            Arc::new(TimelineEntry {
                item: json!({"type":"user_message","text":"old"}),
                seq_start: 1,
                seq_end: 1,
                timestamp: "2026-12-30T10:00:00Z".into(),
                turn_id: Some("t1".into()),
            }),
            Arc::new(TimelineEntry {
                item: json!({"type":"user_message","text":"current"}),
                seq_start: 2,
                seq_end: 2,
                timestamp: "2026-12-30T12:00:00Z".into(),
                turn_id: Some("t2".into()),
            }),
            Arc::new(TimelineEntry {
                item: json!({"type":"tool_call","name":"run_command"}),
                seq_start: 3,
                seq_end: 3,
                timestamp: "2026-12-30T12:01:00Z".into(),
                turn_id: Some("t2".into()),
            }),
        ];
        let now_ms = chrono::DateTime::parse_from_rfc3339("2026-12-30T12:02:10Z")
            .unwrap()
            .timestamp_millis();
        assert_eq!(
            super::active_turn_elapsed_label(&entries, now_ms).as_deref(),
            Some("2m 10s")
        );
    }
}
