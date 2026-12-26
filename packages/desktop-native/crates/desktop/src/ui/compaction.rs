use super::*;
use paseo_native_protocol::TimelineEntry;
use std::collections::VecDeque;

#[derive(Debug, PartialEq)]
pub(super) struct Marker {
    loading: bool,
    trigger: Option<String>,
    pre_tokens: Option<f64>,
}

impl Marker {
    fn label(&self) -> String {
        if self.loading {
            return "正在压缩...".into();
        }
        match self.trigger.as_deref() {
            Some("auto") => "上下文已自动压缩".into(),
            Some("manual") => "上下文已手动压缩".into(),
            _ => match self.pre_tokens.filter(|n| *n != 0.) {
                Some(tokens) => format!("上下文已压缩（{}K tokens）", (tokens / 1000.).round()),
                None => "上下文已压缩".into(),
            },
        }
    }

    fn render(
        &self,
        key: String,
        width: paseo_native_client::appearance::ContentWidth,
        gutter: Pixels,
        colors: Palette,
    ) -> AnyElement {
        let icon = if self.loading {
            gpui_kit::component::spinner::Spinner::new()
                .with_size(px(12.))
                .color(rgb(colors.muted).into())
                .into_any_element()
        } else {
            Icon::new(gpui_kit::assets::IconName::Scissors)
                .size(px(12.))
                .into_any_element()
        };
        let line = || div().flex_1().h(px(1.)).bg(rgb(colors.border));
        div()
            .id(SharedString::from(key))
            .w_full()
            .px(gutter)
            .py_3()
            .flex()
            .justify_center()
            .child(
                layout_settings::content_column(width)
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(rems(13. / 14.))
                    .text_color(rgb(colors.muted))
                    .child(line())
                    .child(icon)
                    .child(self.label())
                    .child(line()),
            )
            .into_any_element()
    }
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Rows {
    markers: HashMap<usize, Marker>,
    pub hidden: HashSet<usize>,
}

impl Rows {
    pub fn render(
        &self,
        index: usize,
        key: String,
        width: paseo_native_client::appearance::ContentWidth,
        gutter: Pixels,
        colors: Palette,
    ) -> Option<AnyElement> {
        self.markers
            .get(&index)
            .map(|marker| marker.render(key, width, gutter, colors))
    }
}

/// Match the original stream reducer's first-loading-to-completed transition.
/// This is a presentation projection: canonical entries, keys and pagination
/// cursors stay untouched. Rebuilding from ordered entries also handles loading
/// records arriving in an older history page after the completion was displayed.
pub(super) fn derive(entries: &[Arc<TimelineEntry>]) -> Rows {
    let mut result = Rows::default();
    let mut pending = VecDeque::new();
    for (index, entry) in entries.iter().enumerate() {
        let item = &entry.item;
        if text(item, "type") != "compaction" {
            continue;
        }
        let loading = match text(item, "status") {
            "loading" => true,
            "completed" => false,
            _ => continue,
        };
        let marker = Marker {
            loading,
            trigger: item["trigger"].as_str().map(str::to_owned),
            pre_tokens: item["preTokens"].as_f64(),
        };
        if !loading
            && let Some(start) = pending.pop_front()
            && let Some(previous) = result.markers.get_mut(&start)
        {
            previous.loading = false;
            previous.trigger = marker.trigger.or_else(|| previous.trigger.take());
            previous.pre_tokens = marker.pre_tokens.or(previous.pre_tokens);
            result.hidden.insert(index);
            continue;
        }
        result.markers.insert(index, marker);
        if loading {
            pending.push_back(index);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Rows, derive};
    use crate::ui::chat_preferences;
    use paseo_native_protocol::{Timeline, TimelineEntry, Value, json, text};
    use std::{collections::HashSet, sync::Arc};

    fn entry(seq: u64, item: Value) -> Arc<TimelineEntry> {
        Arc::new(TimelineEntry {
            item,
            seq_start: seq,
            seq_end: seq,
            timestamp: String::new(),
            turn_id: None,
        })
    }

    #[test]
    fn completed_marker_icon_is_embedded_in_the_application() {
        let path = gpui_kit::assets::IconName::Scissors.path();
        let bytes = gpui_kit::AssetSource::load(&crate::assets::Assets, &path).unwrap();
        assert!(bytes.is_some_and(|bytes| !bytes.is_empty()));
    }

    #[test]
    fn manual_compaction_updates_one_marker_without_changing_canonical_history() {
        let mut entries = vec![
            entry(1, json!({"type":"user_message", "text":"/compact"})),
            entry(
                2,
                json!({"type":"compaction", "status":"loading", "trigger":"manual"}),
            ),
        ];
        let loading = derive(&entries);
        assert_eq!(loading.markers[&1].label(), "正在压缩...");
        assert!(loading.hidden.is_empty());
        let original = entries[1].clone();
        entries.push(entry(3, json!({"type":"compaction", "status":"completed"})));
        let completed = derive(&entries);
        assert_eq!(completed.markers.len(), 1);
        assert_eq!(completed.markers[&1].label(), "上下文已手动压缩");
        assert_eq!(completed.hidden, HashSet::from([2]));
        assert!(Arc::ptr_eq(&original, &entries[1]));
        assert_eq!(text(&entries[1].item, "status"), "loading");
        assert_eq!(entries[2].seq_end, 3);
    }

    #[test]
    fn labels_follow_original_priority_and_token_rounding() {
        for (item, expected) in [
            (
                json!({"status":"loading", "trigger":"auto", "preTokens":12500}),
                "正在压缩...",
            ),
            (
                json!({"status":"completed", "trigger":"auto", "preTokens":12500}),
                "上下文已自动压缩",
            ),
            (
                json!({"status":"completed", "trigger":"manual", "preTokens":12500}),
                "上下文已手动压缩",
            ),
            (
                json!({"status":"completed", "preTokens":12500}),
                "上下文已压缩（13K tokens）",
            ),
            (json!({"status":"completed", "preTokens":0}), "上下文已压缩"),
            (json!({"status":"completed"}), "上下文已压缩"),
        ] {
            let mut item = item;
            item["type"] = json!("compaction");
            assert_eq!(derive(&[entry(1, item)]).markers[&0].label(), expected);
        }
    }

    #[test]
    fn completion_inherits_missing_metadata_and_overrides_supplied_metadata() {
        let loading = entry(
            1,
            json!({"type":"compaction", "status":"loading", "preTokens":1200}),
        );
        let inherited = derive(&[
            loading.clone(),
            entry(2, json!({"type":"compaction", "status":"completed"})),
        ]);
        assert_eq!(inherited.markers[&0].pre_tokens, Some(1200.));
        let overridden = derive(&[
            loading,
            entry(
                2,
                json!({"type":"compaction", "status":"completed", "trigger":"auto", "preTokens":2400}),
            ),
        ]);
        assert_eq!(overridden.markers[&0].pre_tokens, Some(2400.));
        assert_eq!(overridden.markers[&0].label(), "上下文已自动压缩");
    }

    #[test]
    fn repeated_compactions_and_unrelated_rows_stay_distinct() {
        let entries = vec![
            entry(
                1,
                json!({"type":"compaction", "status":"loading", "trigger":"manual"}),
            ),
            entry(2, json!({"type":"assistant_message", "text":"reply"})),
            entry(3, json!({"type":"compaction", "status":"completed"})),
            entry(
                4,
                json!({"type":"compaction", "status":"loading", "trigger":"auto"}),
            ),
            entry(5, json!({"type":"compaction", "status":"completed"})),
        ];
        let rows = derive(&entries);
        assert_eq!(rows.markers.len(), 2);
        assert_eq!(rows.markers[&0].label(), "上下文已手动压缩");
        assert_eq!(rows.markers[&3].label(), "上下文已自动压缩");
        assert_eq!(rows.hidden, HashSet::from([2, 4]));
    }

    #[test]
    fn partial_history_reconnect_and_prepend_keep_one_completed_marker() {
        let loading = entry(
            1,
            json!({"type":"compaction", "status":"loading", "trigger":"auto", "preTokens":1200}),
        );
        let completed = entry(2, json!({"type":"compaction", "status":"completed"}));
        let mut timeline = Timeline::default();
        let page = |entries: Vec<&TimelineEntry>| json!({"epoch":"test", "entries":entries, "hasOlder":true});
        let tail = page(vec![&completed]);
        timeline.apply_page(&tail).unwrap();
        assert_eq!(
            derive(&timeline.entries).markers[&0].label(),
            "上下文已压缩"
        );
        timeline.apply_page(&page(vec![&loading])).unwrap();
        let rows = derive(&timeline.entries);
        assert_eq!(rows.markers.len(), 1);
        assert_eq!(rows.markers[&0].label(), "上下文已自动压缩");
        assert_eq!(rows.hidden, HashSet::from([1]));
        timeline.apply_page(&tail).unwrap();
        assert_eq!(derive(&timeline.entries), rows);
        let mut restored = Timeline::default();
        restored
            .apply_page(&page(vec![&loading, &completed]))
            .unwrap();
        assert_eq!(derive(&restored.entries), rows);
        assert_eq!(restored.entries.len(), 2);
    }

    #[test]
    fn pending_compaction_is_not_completed_by_idle_or_errors() {
        let entries = vec![
            entry(1, json!({"type":"compaction", "status":"loading"})),
            entry(2, json!({"type":"error", "message":"compaction failed"})),
        ];
        let rows = derive(&entries);
        assert!(rows.markers[&0].loading);
        assert!(rows.hidden.is_empty());
        assert_eq!(derive(&[]), Rows::default());
    }

    #[test]
    fn collapsed_work_keeps_compaction_visible() {
        let entries = vec![
            entry(1, json!({"type":"user_message", "text":"/compact"})),
            entry(2, json!({"type":"tool_call", "name":"shell"})),
            entry(3, json!({"type":"compaction", "status":"loading"})),
            entry(4, json!({"type":"compaction", "status":"completed"})),
            entry(5, json!({"type":"assistant_message", "text":"done"})),
        ];
        let folds = chat_preferences::fold_turns(&entries, false, &HashSet::new());
        assert!(!folds.hidden.contains(&2));
        assert!(derive(&entries).markers.contains_key(&2));
    }
}
