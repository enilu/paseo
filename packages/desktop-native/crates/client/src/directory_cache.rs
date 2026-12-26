use paseo_native_protocol::Value;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CachedDirectory {
    version: u8,
    pub projects: Vec<Value>,
    pub workspaces: Vec<Value>,
    pub agents: Vec<Value>,
}

fn hash_endpoint(endpoint: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in endpoint.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}.json")
}

fn cache_path(base_dir: &Path, endpoint: &str) -> PathBuf {
    base_dir.join("directory").join(hash_endpoint(endpoint))
}

pub(super) fn load(base_dir: &Path, endpoint: &str) -> Option<CachedDirectory> {
    if endpoint.is_empty() {
        return None;
    }
    let path = cache_path(base_dir, endpoint);
    let raw = std::fs::read(&path).ok()?;
    let stored: CachedDirectory = match serde_json::from_slice(&raw) {
        Ok(value) => value,
        Err(_) => {
            let _ = std::fs::remove_file(&path);
            return None;
        }
    };
    if stored.version != 1 {
        return None;
    }
    Some(stored)
}

pub(super) fn save(
    base_dir: &Path,
    endpoint: &str,
    projects: &[Value],
    workspaces: &[Value],
    agents: &[Value],
) {
    if endpoint.is_empty() {
        return;
    }
    let stored = CachedDirectory {
        version: 1,
        projects: projects.to_vec(),
        workspaces: workspaces.to_vec(),
        agents: agents.to_vec(),
    };
    let Ok(bytes) = serde_json::to_vec(&stored) else {
        return;
    };
    if bytes.len() > MAX_CACHE_BYTES {
        return;
    }
    let dir = base_dir.join("directory");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(hash_endpoint(endpoint));
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, bytes).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paseo_native_protocol::json;

    #[test]
    fn roundtrip_directory_cache() {
        let dir = std::env::temp_dir().join(format!("paseo-dir-cache-{}", uuid::Uuid::new_v4()));
        let projects = vec![json!({"projectId": "p1"})];
        let workspaces = vec![json!({"id": "w1"})];
        let agents = vec![json!({"id": "a1"})];
        save(&dir, "wss://host/ws", &projects, &workspaces, &agents);
        let loaded = load(&dir, "wss://host/ws").expect("cached directory");
        assert_eq!(loaded.projects, projects);
        assert_eq!(loaded.workspaces, workspaces);
        assert_eq!(loaded.agents, agents);
        assert!(load(&dir, "wss://other/ws").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
