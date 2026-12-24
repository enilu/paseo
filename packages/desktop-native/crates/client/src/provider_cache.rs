use paseo_native_protocol::Value;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_CACHE_BYTES: usize = 4 * 1024 * 1024;
const MAX_CACHE_FILES: usize = 16;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CachedProviders {
    version: u8,
    #[serde(default)]
    pub hash: Option<String>,
    pub entries: Vec<Value>,
}

fn hash_key(endpoint: &str, cwd: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in endpoint.bytes().chain([0]).chain(cwd.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}.json")
}

fn cache_path(base_dir: &Path, endpoint: &str, cwd: &str) -> PathBuf {
    base_dir.join("providers").join(hash_key(endpoint, cwd))
}

pub(super) fn load(base_dir: &Path, endpoint: &str, cwd: &str) -> Option<CachedProviders> {
    if endpoint.is_empty() {
        return None;
    }
    let path = cache_path(base_dir, endpoint, cwd);
    let raw = std::fs::read(&path).ok()?;
    let stored: CachedProviders = match serde_json::from_slice(&raw) {
        Ok(value) => value,
        Err(_) => {
            let _ = std::fs::remove_file(&path);
            return None;
        }
    };
    if stored.version != 1 || stored.entries.is_empty() {
        return None;
    }
    Some(stored)
}

pub(super) fn save(
    base_dir: &Path,
    endpoint: &str,
    cwd: &str,
    hash: Option<String>,
    entries: &[Value],
) {
    if endpoint.is_empty() || entries.is_empty() {
        return;
    }
    let stored = CachedProviders {
        version: 1,
        hash,
        entries: entries.to_vec(),
    };
    let Ok(bytes) = serde_json::to_vec(&stored) else {
        return;
    };
    if bytes.len() > MAX_CACHE_BYTES {
        return;
    }
    let dir = base_dir.join("providers");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(hash_key(endpoint, cwd));
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, bytes).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    prune(&dir);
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
    if files.len() <= MAX_CACHE_FILES {
        return;
    }
    files.sort_by_key(|(modified, _)| *modified);
    let remove_count = files.len() - MAX_CACHE_FILES;
    for (_, path) in files.into_iter().take(remove_count) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paseo_native_protocol::json;

    #[test]
    fn roundtrip_provider_cache() {
        let dir = std::env::temp_dir().join(format!("paseo-prov-cache-{}", uuid::Uuid::new_v4()));
        let entries = vec![json!({"provider": "codex", "models": [{"id": "m1"}]})];
        save(
            &dir,
            "wss://host/ws",
            "/repo",
            Some("hash-1".into()),
            &entries,
        );
        let loaded = load(&dir, "wss://host/ws", "/repo").expect("cached providers");
        assert_eq!(loaded.hash.as_deref(), Some("hash-1"));
        assert_eq!(loaded.entries, entries);
        assert!(load(&dir, "wss://host/ws", "/other").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
