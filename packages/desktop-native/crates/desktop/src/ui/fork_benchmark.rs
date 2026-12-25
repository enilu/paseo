//! Debug-only driver for the real GPUI fork flow against a disposable daemon.
//! Release builds never enable this driver or its persistence override.
use super::*;

pub(super) fn root(args: &[String], endpoint: Option<&str>) -> Option<PathBuf> {
    let local = endpoint
        .and_then(|s| s.strip_prefix("ws://"))
        .and_then(|s| s.split('/').next())
        .and_then(|s| s.parse::<std::net::SocketAddr>().ok())
        .is_some_and(|address| address.ip().is_loopback());
    if !cfg!(debug_assertions) || !local {
        return None;
    }
    let index = args.iter().position(|s| s == "--fork-timing-exercise")?;
    let root = PathBuf::from(args.get(index + 1)?);
    root.is_absolute().then_some(root)
}
impl Desktop {
    pub(super) fn start_fork_benchmark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.fork_test_root.clone() else {
            return;
        };
        self.fork_prepare_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result: anyhow::Result<()> = async {
                for workspace in [false, true] {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                    loop {
                        anyhow::ensure!(
                            std::time::Instant::now() < deadline,
                            "Fork UI did not become ready"
                        );
                        let started = this.update_in(cx, |view, window, cx| {
                            if view.state.ready
                                && !view.state.busy
                                && view.state.active_agent.is_empty()
                                && let Some(agent) = view.state.agents.first()
                            {
                                view.dispatch(Command::Open(text(agent, "id").to_owned()), cx);
                                return false;
                            }
                            if !view.state.ready
                                || view.state.busy
                                || view.state.view_loading
                                || view.state.timeline.entries.is_empty()
                            {
                                return false;
                            }
                            view.open_fork(workspace, view.state.timeline.end.clone(), window, cx);
                            view.pending_fork.is_some()
                        })?;
                        if started {
                            break;
                        }
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(50))
                            .await;
                    }
                    loop {
                        anyhow::ensure!(
                            std::time::Instant::now() < deadline,
                            "Fork UI did not finish preparation"
                        );
                        let ready =
                            this.update_in(cx, |view, _, _| -> anyhow::Result<bool> {
                                anyhow::ensure!(
                                    !view.state.busy,
                                    "Fork preparation locked unrelated actions"
                                );
                                anyhow::ensure!(
                                    view.local_error.is_empty(),
                                    "{}",
                                    view.local_error
                                );
                                Ok(view.active_draft().is_some_and(|d| {
                                    d.new_workspace == workspace
                                        && d.attachment.is_some()
                                        && d.item_count > 0
                                }))
                            })??;
                        if ready {
                            break;
                        }
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(20))
                            .await;
                    }
                    // Allow two frames and the coalesced persistence result to be observed.
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(750))
                        .await;
                    if !workspace && root.join("persistence-failure.request").is_file() {
                        this.update_in(cx, |view, _, _| -> anyhow::Result<()> {
                            anyhow::ensure!(
                                view.local_error.starts_with("分叉草稿保存失败："),
                                "Save failure was not shown"
                            );
                            anyhow::ensure!(
                                view.active_draft().is_some_and(|d| d.attachment.is_some()),
                                "Save failure lost the draft"
                            );
                            Ok(())
                        })??;
                        let blocked = root.join("fork-drafts.json");
                        cx.background_executor()
                            .spawn(async move { std::fs::remove_dir(blocked) })
                            .await?;
                        this.update_in(cx, |view, _, _| {
                            view.active_draft_mut().unwrap().prompt =
                                "Recovered draft input".into();
                            view.persist_fork_drafts();
                        })?;
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(750))
                            .await;
                        this.update_in(cx, |view, _, _| -> anyhow::Result<()> {
                            anyhow::ensure!(
                                !view.local_error.starts_with("分叉草稿保存失败："),
                                "Save recovery left an error"
                            );
                            anyhow::ensure!(
                                view.active_draft()
                                    .is_some_and(|d| d.prompt == "Recovered draft input"),
                                "Save recovery lost input"
                            );
                            Ok(())
                        })??;
                        tracing::info!("fork.exercise.persistence_recovered");
                    }
                    let path = root.join("fork-drafts.json");
                    let drafts = cx
                        .background_executor()
                        .spawn(async move {
                            let bytes = std::fs::read(path)?;
                            Ok::<_, anyhow::Error>(serde_json::from_slice::<
                                Vec<draft_state::ForkDraft>,
                            >(&bytes)?)
                        })
                        .await?;
                    anyhow::ensure!(
                        drafts
                            .iter()
                            .any(|d| d.new_workspace == workspace && d.attachment.is_some()),
                        "Fork draft was not persisted"
                    );
                    this.update_in(cx, |view, window, cx| view.leave_fork_draft(window, cx))?;
                }
                Ok(())
            }
            .await;
            match result {
                Ok(()) => tracing::info!(
                    "fork.exercise.complete: tab and workspace drafts displayed and persisted"
                ),
                Err(error) => tracing::error!(%error,"fork.exercise.failed"),
            }
            let _ = this.update_in(cx, |_, _, cx| cx.quit());
        }));
    }
}
