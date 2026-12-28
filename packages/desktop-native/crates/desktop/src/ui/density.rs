use paseo_native_protocol::{TimelineEntry, text};
use std::{collections::HashSet, sync::Arc};

fn tool(entry: &TimelineEntry) -> bool {
    matches!(text(&entry.item, "type"), "tool_call" | "reasoning" | "todo")
}
fn same_run(a: &TimelineEntry, b: &TimelineEntry) -> bool {
    tool(b)
        && match (a.turn_id.as_deref(), b.turn_id.as_deref()) {
            (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => a == b,
            _ => true,
        }
}
/// Collapsed rows do not separate visible tool groups. Canonical turn boundaries do.
pub(super) fn tool_neighbors(
    entries: &[Arc<TimelineEntry>],
    index: usize,
    hidden: &HashSet<usize>,
) -> (bool, bool) {
    let Some(entry) = entries.get(index).filter(|e| tool(e)) else {
        return (false, false);
    };
    let before = (0..index)
        .rev()
        .find(|i| !hidden.contains(i))
        .is_some_and(|i| same_run(entry, &entries[i]));
    let after = (index + 1..entries.len())
        .find(|i| !hidden.contains(i))
        .is_some_and(|i| same_run(entry, &entries[i]));
    (before, after)
}
#[cfg(test)]
mod tests {
    use super::*;
    use paseo_native_protocol::json;
    fn entry(kind: &str, turn: Option<&str>) -> Arc<TimelineEntry> {
        Arc::new(TimelineEntry {
            item: json!({"type":kind}),
            seq_start: 1,
            seq_end: 1,
            timestamp: String::new(),
            turn_id: turn.map(Into::into),
        })
    }
    #[test]
    fn tool_groups_respect_visible_messages_and_turn_boundaries() {
        let entries = vec![
            entry("user_message", Some("a")),
            entry("tool_call", Some("a")),
            entry("reasoning", Some("a")),
            entry("assistant_message", Some("a")),
            entry("tool_call", Some("a")),
            entry("tool_call", Some("b")),
        ];
        assert_eq!(tool_neighbors(&entries, 1, &HashSet::new()), (false, true));
        assert_eq!(tool_neighbors(&entries, 2, &HashSet::new()), (true, false));
        assert_eq!(tool_neighbors(&entries, 4, &HashSet::new()), (false, false));
        assert_eq!(
            tool_neighbors(&entries, 4, &HashSet::from([3])),
            (true, false)
        );
        assert_eq!(tool_neighbors(&entries, 0, &HashSet::new()), (false, false));
        let legacy = vec![entry("tool_call", None), entry("tool_call", None)];
        assert_eq!(tool_neighbors(&legacy, 0, &HashSet::new()), (false, true));
    }
}
