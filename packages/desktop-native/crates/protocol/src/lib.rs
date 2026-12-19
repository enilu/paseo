//! Wire helpers. Authoritative schemas live in packages/protocol/src/messages.ts.
use serde::{Deserialize, Serialize};
pub use serde_json::{Value, json};
use std::sync::Arc;

pub fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

pub fn hello(client_id: &str, password: &str) -> Value {
    let mut v = json!({"type":"hello", "clientId":client_id, "clientType":"browser",
    "protocolVersion":1, "appVersion":concat!("native-",env!("CARGO_PKG_VERSION")), "capabilities":{
        "hello_rejection":true, "all_providers":true,
        "owned_subscriptions":true, "explicit_event_subscriptions":true,
        "selective_agent_timeline":true, "reasoning_merge_enum":true,
        "timeline_replacement_invalidation":true, "timeline_rewind_operations":true
    }});
    if !password.is_empty() {
        v["auth"] = json!({"kind":"password","password":password});
    }
    v
}

pub fn session(message: Value) -> Value {
    json!({"type":"session", "message":message})
}

pub fn unwrap_session(value: Value) -> Value {
    if text(&value, "type") == "session" {
        value["message"].clone()
    } else {
        value
    }
}

/// Matches question-form.ts, including its legacy isOther spelling.
pub fn questions(input: &Value) -> Option<Vec<Value>> {
    let items = input.get("questions")?.as_array()?;
    if items.is_empty() {
        return None;
    }
    let mut result = Vec::new();
    for item in items {
        item.get("header")?.as_str()?;
        item.get("question")?.as_str()?;
        let options = item.get("options")?.as_array()?;
        for option in options {
            option.get("label")?.as_str()?;
        }
        let mut normalized = item.clone();
        normalized["allowOther"] = json!(item["allowOther"] == true || item["isOther"] == true);
        result.push(normalized);
    }
    Some(result)
}

pub fn question_answers(
    questions: &[Value],
    selections: &[Vec<usize>],
    other_texts: &[String],
) -> Result<Value, String> {
    if questions.is_empty()
        || questions.len() != selections.len()
        || questions.len() != other_texts.len()
    {
        return Err("不支持的问题格式".into());
    }
    let mut answers = serde_json::Map::new();
    for ((q, indices), other) in questions.iter().zip(selections).zip(other_texts) {
        let mut indices = indices.clone();
        indices.sort_unstable();
        indices.dedup();
        let mut labels = indices
            .iter()
            .filter_map(|i| q["options"][*i]["label"].as_str().map(str::to_string))
            .collect::<Vec<_>>();
        let text_allowed =
            q["allowOther"] == true || q["options"].as_array().is_some_and(Vec::is_empty);
        let other = other.trim();
        if text_allowed && !other.is_empty() {
            if q["multiSelect"] != true {
                labels.clear();
            }
            labels.push(other.to_string());
        }
        if labels.is_empty() && !(text_allowed && q["allowEmpty"] == true) {
            return Err("请回答每个问题后提交".into());
        }
        answers.insert(text(q, "header").to_string(), json!(labels.join(", ")));
    }
    Ok(Value::Object(answers))
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Cursor {
    pub epoch: String,
    pub seq: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineEntry {
    pub item: Value,
    pub seq_start: u64,
    pub seq_end: u64,
    #[serde(default)]
    pub timestamp: String,
    #[serde(default)]
    pub turn_id: Option<String>,
}

impl TimelineEntry {
    pub fn key(&self) -> String {
        let item = &self.item;
        for field in ["callId", "messageId", "clientMessageId"] {
            if !text(item, field).is_empty() {
                return format!("{}:{}", text(item, "type"), text(item, field));
            }
        }
        format!("{}:{}", text(item, "type"), self.seq_start)
    }

    pub fn body(&self) -> String {
        for field in ["text", "message"] {
            if let Some(s) = self.item[field].as_str() {
                return s.to_string();
            }
        }
        serde_json::to_string_pretty(&self.item).unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Timeline {
    pub entries: Vec<Arc<TimelineEntry>>,
    pub epoch: String,
    pub start: Option<Cursor>,
    pub end: Option<Cursor>,
    pub has_older: bool,
    pub revision: u64,
    positions: Arc<std::collections::HashMap<String, usize>>,
}

impl Timeline {
    fn reindex(&mut self) {
        self.positions = Arc::new(
            self.entries
                .iter()
                .enumerate()
                .map(|(i, e)| (e.key(), i))
                .collect(),
        );
    }
    /// Only authoritative projected pages enter this store. Live events invalidate it.
    /// This avoids duplicating the provider-specific live-delta reducers in the TS app.
    pub fn apply_page(&mut self, page: &Value) -> Result<(), serde_json::Error> {
        let incoming: Vec<TimelineEntry> = serde_json::from_value(page["entries"].clone())?;
        let epoch = text(page, "epoch");
        let reset = page["reset"].as_bool() == Some(true) || self.epoch != epoch;
        if reset {
            self.entries.clear();
            self.positions = Default::default();
            self.start = None;
            self.end = None;
        }
        self.epoch = epoch.to_string();
        if let Some(retirements) = page["retirements"].as_array() {
            for retirement in retirements {
                let from = retirement["retireFromSeq"].as_u64().unwrap_or(u64::MAX);
                let to = retirement["seq"].as_u64().unwrap_or(0);
                self.entries
                    .retain(|e| !(e.seq_start >= from && e.seq_start < to));
            }
        }
        if self.positions.len() != self.entries.len() {
            self.reindex();
        }
        let mut inserted = false;
        for entry in incoming {
            let key = entry.key();
            if let Some(index) = self.positions.get(&key) {
                let old = &mut self.entries[*index];
                if entry.seq_end >= old.seq_end {
                    inserted |= entry.seq_start != old.seq_start;
                    *old = Arc::new(entry);
                }
            } else {
                Arc::make_mut(&mut self.positions).insert(key, self.entries.len());
                inserted = true;
                self.entries.push(Arc::new(entry));
            }
        }
        if inserted {
            self.entries.sort_by_key(|e| e.seq_start);
            self.reindex();
        }
        let start: Option<Cursor> = serde_json::from_value(page["startCursor"].clone())?;
        let end: Option<Cursor> = serde_json::from_value(page["endCursor"].clone())?;
        if (reset || text(page, "direction") != "after")
            && (self.start.is_none() || text(page, "direction") == "before" || reset)
        {
            self.start = start;
            self.has_older = page["hasOlder"].as_bool().unwrap_or(false);
        }
        if (reset || text(page, "direction") != "before")
            && let Some(end) = end
            && (reset
                || self
                    .end
                    .as_ref()
                    .is_none_or(|old| old.epoch != end.epoch || old.seq <= end.seq))
        {
            self.end = Some(end);
        }
        self.revision += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timeline_turn_ids_survive_projection_and_legacy_entries_remain_compatible() {
        let base = json!({"item":{"type":"assistant_message","text":"reply"},"seqStart":1,"seqEnd":2,"timestamp":"2026-12-18T00:00:05Z"});
        let legacy: TimelineEntry = serde_json::from_value(base.clone()).unwrap();
        assert_eq!(legacy.turn_id, None);
        let mut canonical = base;
        canonical["turnId"] = json!("turn-a");
        let entry: TimelineEntry = serde_json::from_value(canonical).unwrap();
        assert_eq!(entry.turn_id.as_deref(), Some("turn-a"));
        assert_eq!(serde_json::to_value(entry).unwrap()["turnId"], "turn-a");
    }
    fn page(seq: u64, body: &str) -> Value {
        json!({"epoch":"one", "direction":"after", "reset":false,
            "entries":[{"item":{"type":"assistant_message","text":body,"messageId":"m"},"seqStart":1,"seqEnd":seq}],
            "startCursor":{"epoch":"one","seq":1},"endCursor":{"epoch":"one","seq":seq},"hasOlder":false})
    }
    #[test]
    fn projected_updates_replace_and_stale_pages_cannot_regress() {
        let mut t = Timeline::default();
        t.apply_page(&page(2, "a")).unwrap();
        t.apply_page(&page(4, "abcd")).unwrap();
        t.apply_page(&page(2, "a")).unwrap();
        assert_eq!(t.entries.len(), 1);
        assert_eq!(t.entries[0].body(), "abcd");
        assert_eq!(t.end.unwrap().seq, 4);
    }
    #[test]
    fn index_survives_prepend_retirement_and_snapshot_copy() {
        let mut timeline = Timeline::default();
        timeline.apply_page(&page(2, "first")).unwrap();
        let snapshot = timeline.clone();
        let mut older = page(3, "older");
        older["entries"][0]["item"]["messageId"] = json!("older");
        older["entries"][0]["seqStart"] = json!(0);
        timeline.apply_page(&older).unwrap();
        timeline.apply_page(&page(4, "updated")).unwrap();
        assert_eq!(timeline.entries[0].body(), "older");
        assert_eq!(timeline.entries[1].body(), "updated");
        assert_eq!(snapshot.entries[0].body(), "first");
        let mut retire = page(5, "final");
        retire["retirements"] = json!([{"retireFromSeq":0,"seq":1}]);
        timeline.apply_page(&retire).unwrap();
        assert_eq!(timeline.entries.len(), 1);
        assert_eq!(timeline.entries[0].body(), "final");
    }
    #[test]
    fn streaming_updates_keep_one_row_per_message_with_large_history() {
        let entries=(0..10_000).map(|i|json!({"item":{"type":"assistant_message","messageId":format!("m{i}"),"text":"history"},"seqStart":i,"seqEnd":i})).collect::<Vec<_>>();
        let mut timeline = Timeline::default();
        timeline
            .apply_page(&json!({"epoch":"one","entries":entries}))
            .unwrap();
        let started = std::time::Instant::now();
        for i in 0..1000 {
            let snapshot = timeline.clone();
            let mut update = page(10_000 + i, &format!("stream {i}"));
            update["entries"][0]["seqStart"] = json!(9999);
            update["entries"][0]["item"]["messageId"] = json!("m9999");
            timeline.apply_page(&update).unwrap();
            assert_eq!(snapshot.entries.len(), 10_000);
        }
        assert_eq!(timeline.entries.len(), 10_000);
        assert_eq!(timeline.entries.last().unwrap().body(), "stream 999");
        eprintln!(
            "10k retained rows / 1000 streaming snapshot updates: {:?}",
            started.elapsed()
        );
    }
    #[test]
    fn epoch_reset_discards_old_rows_and_unknown_items_survive() {
        let mut t = Timeline::default();
        t.apply_page(&page(2, "old")).unwrap();
        let mut p = page(1, "new");
        p["epoch"] = json!("two");
        p["entries"][0]["item"] = json!({"type":"future","data":123});
        t.apply_page(&p).unwrap();
        assert_eq!(t.entries.len(), 1);
        assert_eq!(t.epoch, "two");
        assert!(t.entries[0].body().contains("123"));
    }
    #[test]
    fn handshake_does_not_claim_plugins_or_binary_transport() {
        let v = hello("test", "");
        assert!(v.get("auth").is_none());
        assert!(v["capabilities"].get("binary_chunking_v1").is_none());
        assert!(v["capabilities"].get("plugin_timeline_items").is_none());
    }

    #[test]
    fn questions_preserve_multiple_choices_and_custom_text() {
        let qs=questions(&json!({"questions":[{"header":"Language","question":"Choose", "options":[{"label":"Rust"},{"label":"Go"}],"multiSelect":true,"isOther":true}]})).unwrap();
        assert_eq!(
            question_answers(&qs, &[vec![1, 0]], &[" C++ ".into()]).unwrap(),
            json!({"Language":"Rust, Go, C++"})
        );
        let mut single = qs.clone();
        single[0]["multiSelect"] = json!(false);
        assert_eq!(
            question_answers(&single, &[vec![0]], &["Kotlin".into()]).unwrap(),
            json!({"Language":"Kotlin"})
        );
        assert!(question_answers(&qs, &[vec![]], &[String::new()]).is_err());
        assert!(questions(&json!({"questions":[{"header":"broken"}]})).is_none());
    }

    #[test]
    fn backward_page_does_not_move_the_live_cursor() {
        let mut t = Timeline::default();
        t.apply_page(&page(10, "new")).unwrap();
        let mut older = page(2, "old");
        older["direction"] = json!("before");
        older["entries"][0]["item"]["messageId"] = json!("older");
        older["hasOlder"] = json!(true);
        t.apply_page(&older).unwrap();
        assert_eq!(t.end.unwrap().seq, 10);
        assert!(t.has_older);
        assert_eq!(t.entries.len(), 2);
    }
}
