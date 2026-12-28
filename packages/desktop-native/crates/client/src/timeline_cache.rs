use paseo_native_protocol::{Cursor, Timeline, TimelineEntry};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_DISK_ITEMS: usize = 50;
const MAX_DISK_ENTRY_BYTES: usize = 4 * 1024 * 1024;
const MAX_DISK_FILES: usize = 24;

#[derive(Serialize, Deserialize)]
struct StoredTimeline {
    version: u8,
    epoch: String,
    start: Option<Cursor>,
    end: Option<Cursor>,
    has_older: bool,
    entries: Vec<TimelineEntry>,
}

fn hash_key(endpoint: &str, agent_id: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in endpoint.bytes().chain([0]).chain(agent_id.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}.json")
}

fn entry_path(dir: &Path, endpoint: &str, agent_id: &str) -> PathBuf {
    dir.join(hash_key(endpoint, agent_id))
}

pub(super) fn load(dir: &Path, endpoint: &str, agent_id: &str) -> Option<Arc<Timeline>> {
    if endpoint.is_empty() || agent_id.is_empty() {
        return None;
    }
    let path = entry_path(dir, endpoint, agent_id);
    let raw = std::fs::read(&path).ok()?;
    let stored: StoredTimeline = match serde_json::from_slice(&raw) {
        Ok(value) => value,
        Err(_) => {
            let _ = std::fs::remove_file(&path);
            return None;
        }
    };
    // 0.1.41 wrote version 2 without changing the storage format.
    if !matches!(stored.version, 1 | 2) || stored.epoch.is_empty() || stored.entries.is_empty() {
        return None;
    }
    let entries = stored.entries.into_iter().map(Arc::new).collect();
    Some(Arc::new(Timeline::from_snapshot(
        stored.epoch,
        entries,
        stored.start,
        stored.end,
        stored.has_older,
    )))
}

pub(super) fn save(dir: &Path, endpoint: &str, agent_id: &str, timeline: &Timeline) {
    if endpoint.is_empty()
        || agent_id.is_empty()
        || timeline.epoch.is_empty()
        || timeline.entries.is_empty()
    {
        return;
    }
    let tail_start = timeline.entries.len().saturating_sub(MAX_DISK_ITEMS);
    let sliced = &timeline.entries[tail_start..];
    let has_older = timeline.has_older || tail_start > 0;
    let start = if tail_start > 0 {
        sliced.first().map(|e| Cursor {
            epoch: timeline.epoch.clone(),
            seq: e.seq_start,
        })
    } else {
        timeline.start.clone()
    };
    let stored = StoredTimeline {
        version: 1,
        epoch: timeline.epoch.clone(),
        start,
        end: timeline.end.clone(),
        has_older,
        entries: sliced.iter().map(|e| (**e).clone()).collect(),
    };
    let Ok(bytes) = serde_json::to_vec(&stored) else {
        return;
    };
    if bytes.len() > MAX_DISK_ENTRY_BYTES {
        return;
    }
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = entry_path(dir, endpoint, agent_id);
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, bytes).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    prune(dir);
}

pub(super) fn remove(dir: &Path, endpoint: &str, agent_id: &str) {
    if endpoint.is_empty() || agent_id.is_empty() {
        return;
    }
    let _ = std::fs::remove_file(entry_path(dir, endpoint, agent_id));
}

fn prune(dir: &Path) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = read_dir
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    if files.len() <= MAX_DISK_FILES {
        return;
    }
    files.sort_by_key(|(modified, _)| *modified);
    let remove_count = files.len() - MAX_DISK_FILES;
    for (_, path) in files.into_iter().take(remove_count) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paseo_native_protocol::json;

    #[test]
    fn roundtrip_and_remove_timeline_cache() {
        let dir = std::env::temp_dir().join(format!("paseo-tl-cache-{}", uuid::Uuid::new_v4()));
        let mut timeline = Timeline::default();
        timeline
            .apply_page(&json!({
                "epoch": "ep-1",
                "direction": "tail",
                "reset": true,
                "entries": [{
                    "item": {"type": "assistant_message", "messageId": "m1", "text": "hello"},
                    "seqStart": 1,
                    "seqEnd": 1
                }],
                "startCursor": {"epoch": "ep-1", "seq": 1},
                "endCursor": {"epoch": "ep-1", "seq": 1},
                "hasOlder": false,
                "hasNewer": false
            }))
            .unwrap();
        save(&dir, "wss://host/ws", "agent-1", &timeline);
        let loaded = load(&dir, "wss://host/ws", "agent-1").expect("cached timeline");
        assert_eq!(loaded.epoch, "ep-1");
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].body(), "hello");
        assert_eq!(loaded.end.as_ref().map(|c| c.seq), Some(1));
        // The model-switch feature did not change the cache storage format.
        let path = entry_path(&dir, "wss://host/ws", "agent-1");
        let mut old: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        old["version"] = json!(2);
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let old = load(&dir, "wss://host/ws", "agent-1").expect("same format remains readable");
        assert_eq!(old.entries[0].body(), "hello");
        save(&dir, "wss://host/ws", "agent-1", &timeline);
        assert!(load(&dir, "wss://host/ws", "agent-1").is_some());
        remove(&dir, "wss://host/ws", "agent-1");
        assert!(load(&dir, "wss://host/ws", "agent-1").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
