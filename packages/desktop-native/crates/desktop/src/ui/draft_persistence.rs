use super::draft_state::{ForkDraft, save_to};
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
    time::Duration,
};

pub(super) struct Outcome {
    pub revision: u64,
    pub result: Result<(usize, f64, f64), String>,
}
#[derive(Default)]
struct State {
    pending: Option<(u64, Arc<[ForkDraft]>)>,
    closing: bool,
    outcome: Option<Outcome>,
}
pub(super) struct Writer {
    state: Arc<(Mutex<State>, Condvar)>,
    task: Option<JoinHandle<()>>,
    latest: Option<Arc<[ForkDraft]>>,
    pub revision: u64,
}
impl Writer {
    pub fn new(path: PathBuf) -> std::io::Result<Self> {
        Self::with_save(move |drafts| save_to(&path, drafts).map_err(|e| e.to_string()))
    }
    fn with_save(
        save: impl Fn(&[ForkDraft]) -> Result<(usize, f64, f64), String> + Send + 'static,
    ) -> std::io::Result<Self> {
        let state = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let worker = state.clone();
        let task = std::thread::Builder::new()
            .name("fork-draft-save".into())
            .spawn(move || {
                loop {
                    let (revision, drafts) = {
                        let (lock, wake) = &*worker;
                        let mut state = lock.lock().unwrap();
                        while state.pending.is_none() && !state.closing {
                            state = wake.wait(state).unwrap();
                        }
                        if state.pending.is_none() && state.closing {
                            break;
                        }
                        // Coalesce bursts without postponing the write indefinitely.
                        if !state.closing {
                            state = wake
                                .wait_timeout_while(state, Duration::from_millis(200), |s| {
                                    !s.closing
                                })
                                .unwrap()
                                .0;
                        }
                        state.pending.take().unwrap()
                    };
                    let result = save(&drafts);
                    worker.0.lock().unwrap().outcome = Some(Outcome { revision, result });
                }
            })?;
        Ok(Self {
            state,
            task: Some(task),
            latest: None,
            revision: 0,
        })
    }
    pub fn queue(&mut self, drafts: &[ForkDraft]) -> u64 {
        if self.latest.as_deref() == Some(drafts) {
            return self.revision;
        }
        self.revision += 1;
        let snapshot: Arc<[ForkDraft]> = drafts.to_vec().into();
        self.latest = Some(snapshot.clone());
        self.state.0.lock().unwrap().pending = Some((self.revision, snapshot));
        self.state.1.notify_one();
        self.revision
    }
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        let outcome = self.state.0.lock().unwrap().outcome.take()?;
        if outcome.revision == self.revision && outcome.result.is_err() {
            self.latest = None;
        }
        Some(outcome)
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.state.0.lock().unwrap().closing = true;
        self.state.1.notify_one();
        // Flush the newest snapshot on normal exit. Only shutdown waits for I/O.
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Writer;
    use crate::ui::draft_state::ForkDraft;
    use paseo_native_protocol::json;
    use std::path::PathBuf;
    use std::sync::{Arc, mpsc};

    fn draft() -> ForkDraft {
        ForkDraft::new(
            "fixture".into(),
            json!({"provider":"codex","cwd":"fixture"}),
            json!({"id":"w","workspaceDirectory":"fixture"}),
            false,
            Some(
                json!({"type":"text","contextKind":"chat_history","text":"history".repeat(15000)}),
            ),
            100,
            "bounded".into(),
        )
    }
    #[test]
    fn saving_is_nonblocking_coalesces_and_flushes_latest_on_close() {
        let (seen, saved) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut writer = Writer::with_save(move |drafts| {
            seen.send(drafts[0].prompt.clone()).unwrap();
            if drafts[0].prompt == "first" {
                gate.recv().unwrap();
            }
            Ok((1, 0., 0.))
        })
        .unwrap();
        let mut drafts = vec![draft()];
        let attachment = drafts[0].attachment.clone().unwrap();
        drafts[0].prompt = "first".into();
        writer.queue(&drafts);
        assert_eq!(
            saved
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap(),
            "first"
        );
        for prompt in ["middle", "latest"] {
            drafts[0].prompt = prompt.into();
            writer.queue(&drafts);
        }
        assert!(Arc::ptr_eq(
            &attachment,
            writer.latest.as_ref().unwrap()[0]
                .attachment
                .as_ref()
                .unwrap()
        ));
        assert!(
            saved.try_recv().is_err(),
            "disk is blocked but UI queued both changes"
        );
        release.send(()).unwrap();
        drop(writer);
        assert_eq!(saved.recv().unwrap(), "latest");
        assert!(saved.try_recv().is_err());
    }
    #[test]
    fn failed_save_can_retry_the_same_contents() {
        let (seen, saved) = mpsc::channel();
        let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls = attempts.clone();
        let mut writer = Writer::with_save(move |_| {
            let attempt = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            seen.send(()).unwrap();
            if attempt == 0 {
                Err("disk unavailable".into())
            } else {
                Ok((1, 0., 0.))
            }
        })
        .unwrap();
        let drafts = vec![draft()];
        assert_eq!(writer.queue(&drafts), 1);
        saved
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if let Some(result) = writer.take_outcome() {
                assert!(result.result.is_err());
                break;
            }
            assert!(std::time::Instant::now() < until);
            std::thread::yield_now();
        }
        assert_eq!(writer.queue(&drafts), 2);
        saved.recv().unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            if let Some(result) = writer.take_outcome() {
                assert!(result.result.is_ok());
                break;
            }
            assert!(std::time::Instant::now() < until);
            std::thread::yield_now();
        }
        assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
    }
    #[test]
    fn disk_failure_preserves_latest_draft_and_recovery_writes_compatible_json() {
        let root = std::env::var_os("PASEO_NATIVE_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&root).unwrap();
        let blocked = root.join("blocked");
        std::fs::write(&blocked, b"fixture").unwrap();
        let path = blocked.join("fork-drafts.json");
        let mut writer = Writer::new(path.clone()).unwrap();
        let mut drafts = vec![draft()];
        writer.queue(&drafts);
        let wait = |writer: &mut Writer| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                if let Some(result) = writer.take_outcome() {
                    return result;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
        };
        assert!(wait(&mut writer).result.is_err());
        assert!(drafts[0].attachment.is_some());
        std::fs::remove_file(&blocked).unwrap();
        drafts[0].prompt = "recovered latest draft".into();
        writer.queue(&drafts);
        assert!(wait(&mut writer).result.is_ok());
        let restored: Vec<ForkDraft> =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(restored, drafts);
        drop(writer);
        let resolved = root.canonicalize().unwrap();
        let base = root.parent().unwrap().canonicalize().unwrap();
        assert!(resolved.starts_with(&base) && resolved != base);
        std::fs::remove_dir_all(&resolved).unwrap();
    }
}
