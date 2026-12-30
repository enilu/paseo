use super::*;
use draft_state::ForkDraft;
use gpui_kit::component::{label::Label, popover::Popover};
use paseo_native_client::{ForkRequest, forking::PreparedFork};
use paseo_native_protocol::Cursor;

#[derive(Clone)]
pub(super) struct PendingFork {
    pub request_id: String,
    endpoint: String,
    new_workspace: bool,
    caption: String,
    started_at: std::time::Instant,
}
impl Desktop {
    pub(super) fn active_draft(&self) -> Option<&ForkDraft> {
        self.fork_drafts.iter().find(|d| {
            Some(d.id.as_str()) == self.active_fork_draft.as_deref()
                && d.endpoint == self.settings.endpoint
        })
    }
    pub(super) fn active_draft_mut(&mut self) -> Option<&mut ForkDraft> {
        let id = self.active_fork_draft.as_deref()?;
        let endpoint = &self.settings.endpoint;
        self.fork_drafts
            .iter_mut()
            .find(|d| d.id == id && &d.endpoint == endpoint)
    }
    pub(super) fn persist_fork_drafts(&mut self) {
        if (self.temporary_connection && self.fork_test_root.is_none()) || self.stress {
            return;
        }
        if self.fork_writer.is_none() {
            let path = self
                .fork_test_root
                .as_ref()
                .map(|root| Ok(root.join("drafts.json")))
                .unwrap_or_else(Settings::drafts_path);
            let result = path.and_then(|p| {
                Ok(draft_persistence::Writer::new(
                    p.with_file_name("fork-drafts.json"),
                )?)
            });
            match result {
                Ok(writer) => self.fork_writer = Some(writer),
                Err(error) => {
                    self.local_error = format!("分叉草稿保存失败：{error}");
                    return;
                }
            }
        }
        self.fork_writer.as_mut().unwrap().queue(&self.fork_drafts);
    }
    pub(super) fn poll_fork_persistence(&mut self, cx: &mut Context<Self>) {
        let Some(writer) = self.fork_writer.as_mut() else {
            return;
        };
        let Some(outcome) = writer.take_outcome() else {
            return;
        };
        match outcome.result {
            Ok((bytes, serialize_ms, write_ms)) => {
                tracing::info!(
                    revision = outcome.revision,
                    bytes,
                    serialize_ms,
                    write_ms,
                    "fork.persist"
                );
                if outcome.revision == writer.revision
                    && self.local_error.starts_with("分叉草稿保存失败：")
                {
                    self.local_error.clear();
                }
            }
            Err(error) => {
                tracing::warn!(revision=outcome.revision, %error, "fork.persist.failed");
                if outcome.revision == writer.revision {
                    self.local_error =
                        format!("分叉草稿保存失败：{error}；草稿仍保留在当前界面，修改后会重试。");
                }
            }
        }
        cx.notify();
    }
    pub(super) fn stash_fork_editor(&mut self, cx: &App) {
        let prompt = self.composer.read(cx).value().to_string();
        if let Some(d) = self.active_draft_mut() {
            d.prompt = prompt;
        }
    }
    pub(super) fn select_fork_draft(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_submitting.is_some() {
            return;
        }
        self.stash_draft(cx);
        let Some(d) = self
            .fork_drafts
            .iter()
            .find(|d| d.id == id && d.endpoint == self.settings.endpoint)
            .cloned()
        else {
            return;
        };
        self.close_surface(window, cx);
        self.active_fork_draft = Some(id);
        self.settings_page = false;
        self.composer
            .update(cx, |s, cx| s.set_value(d.prompt.clone(), window, cx));
        self.workspace_path
            .update(cx, |s, cx| s.set_value(d.path.clone(), window, cx));
        self.fork_branch
            .update(cx, |s, cx| s.set_value(d.branch.clone(), window, cx));
        self.provider.update(cx, |s, cx| {
            s.set_selected_value(&text(&d.setup, "provider").to_string(), window, cx)
        });
        self.provider_controls_requested = None;
        self.sync_toolbar_controls(window, cx);
        self.ensure_provider_controls(cx);
        self.persist_fork_drafts();
        window.focus(&self.composer.read(cx).focus_handle(cx), cx);
        cx.notify();
    }
    pub(super) fn leave_fork_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stash_fork_editor(cx);
        self.active_fork_draft = None;
        self.provider_controls_requested = None;
        self.persist_fork_drafts();
        self.restore_conversation_editor(window, cx);
    }
    pub(super) fn restore_conversation_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let body = self
            .drafts
            .get(&draft_key(
                &self.settings.endpoint,
                &self.state.active_agent,
            ))
            .cloned()
            .unwrap_or_default();
        self.composer
            .update(cx, |s, cx| s.set_value(body, window, cx));
        self.sync_toolbar_controls(window, cx);
        self.draft_restore_pending = false;
        cx.notify();
    }
    pub(super) fn close_fork_draft(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.draft_submitting.as_deref() == Some(id)
            || self.image_processing.as_ref() == Some(&draft_key(&self.settings.endpoint, id))
        {
            return;
        }
        let was_active = self.active_fork_draft.as_deref() == Some(id);
        if was_active {
            self.leave_fork_draft(window, cx);
        }
        let key = draft_key(&self.settings.endpoint, id);
        self.clear_images(&key);
        self.clear_attachments(&key);
        self.pasted_texts.remove(&key);
        self.fork_drafts.retain(|d| d.id != id);
        if was_active && !self.open_tabs.contains(&self.state.active_agent) {
            if let Some(next) = self.open_tabs.first().cloned() {
                self.dispatch(Command::Open(next), cx);
            } else {
                self.dispatch(Command::CloseView, cx);
            }
        }
        self.persist_fork_drafts();
        cx.notify();
    }
    pub(super) fn open_fork(
        &mut self,
        new_workspace: bool,
        boundary: Option<Cursor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending_fork.is_some()
            || self.active_draft().is_some()
            || !self.state.ready
            || self.state.busy
            || !self.state.can_fork
        {
            return;
        }
        let source = self.current_agent();
        if self.state.can_fork_at_message
            && boundary
                .as_ref()
                .is_some_and(|b| !transcript::valid_boundary(&self.state, text(&source, "id"), b))
        {
            self.local_error = "所选回复已变化，请重新选择。".into();
            cx.notify();
            return;
        }
        let selected = boundary.as_ref().and_then(|b| {
            self.state
                .timeline
                .entries
                .iter()
                .find(|e| e.seq_end == b.seq && e.item["type"] == "assistant_message")
        });
        let message_id = selected
            .map(|e| text(&e.item, "messageId").to_string())
            .filter(|v| !v.is_empty());
        if boundary.is_some() && selected.is_none() {
            self.local_error = "所选回复已变化，请重新选择。".into();
            cx.notify();
            return;
        }
        if boundary.is_some() && !self.state.can_fork_at_message && message_id.is_none() {
            self.local_error = "主机不支持此回复的分叉边界。".into();
            cx.notify();
            return;
        }
        let caption = if boundary.is_some() {
            "截至所选回复"
        } else {
            "截至准备时的会话内容"
        }
        .to_string();
        let request_id = uuid::Uuid::new_v4().to_string();
        self.pending_fork = Some(PendingFork {
            started_at: std::time::Instant::now(),
            request_id: request_id.clone(),
            endpoint: self.settings.endpoint.clone(),
            new_workspace,
            caption,
        });
        self.local_error.clear();
        if self.stress {
            let workspace = self
                .state
                .workspaces
                .iter()
                .find(|w| w["id"] == source["workspaceId"])
                .cloned()
                .unwrap_or(Value::Null);
            let entries = self
                .state
                .timeline
                .entries
                .iter()
                .filter(|e| boundary.as_ref().is_none_or(|b| e.seq_end <= b.seq))
                .collect::<Vec<_>>();
            let attachment = json!({"type":"text","contextKind":"chat_history","text":entries.iter().map(|e|format!("{}\n{}",text(&e.item,"type"),e.body())).collect::<Vec<_>>().join("\n\n")});
            let prepared = PreparedFork {
                request_id,
                source,
                workspace,
                attachment,
                item_count: entries.len() as u64,
                timing: paseo_native_client::forking::ForkTiming {
                    queue_ms: 0.,
                    export_ms: 450.,
                    completed_at: std::time::Instant::now(),
                },
            };
            self.fork_prepare_task = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(450))
                    .await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.finish_fork_preparation(prepared, window, cx)
                });
            }));
        } else {
            self.dispatch(
                Command::PrepareFork {
                    requested_at: std::time::Instant::now(),
                    request_id,
                    agent_id: text(&source, "id").into(),
                    boundary,
                    boundary_message_id: message_id,
                },
                cx,
            );
        }
        cx.notify();
    }
    pub(super) fn finish_fork_preparation(
        &mut self,
        prepared: PreparedFork,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self
            .pending_fork
            .as_ref()
            .filter(|p| p.request_id == prepared.request_id && p.endpoint == self.settings.endpoint)
            .cloned()
        else {
            return;
        };
        self.pending_fork = None;
        let received_at = std::time::Instant::now();
        let timing = prepared.timing.clone();
        let should_select = self.state.active_agent == text(&prepared.source, "id")
            && self.active_fork_draft.is_none();
        if !pending.new_workspace && text(&prepared.workspace, "id").is_empty() {
            self.local_error = "源工作区不可用，不能在其中打开新标签页。".into();
            cx.notify();
            return;
        }
        let draft = ForkDraft::new(
            pending.endpoint,
            prepared.source,
            prepared.workspace,
            pending.new_workspace,
            Some(prepared.attachment),
            prepared.item_count,
            pending.caption,
        );
        let id = draft.id.clone();
        self.fork_drafts.push(draft);
        self.fork_menu = None;
        if should_select {
            self.select_fork_draft(id, window, cx);
        } else {
            self.persist_fork_drafts();
            self.notice = "分叉草稿已准备好，可在标签栏打开。".into();
            cx.notify();
        }
        let target = if pending.new_workspace {
            "workspace"
        } else {
            "tab"
        };
        let request_id = pending.request_id;
        let ui_ms = received_at.elapsed().as_secs_f64() * 1000.;
        let handoff_ms = received_at
            .duration_since(timing.completed_at)
            .as_secs_f64()
            * 1000.;
        tracing::info!(%request_id, target, queue_ms=timing.queue_ms, export_ms=timing.export_ms, handoff_ms, ui_ms,
            ready_ms=pending.started_at.elapsed().as_secs_f64()*1000., "fork.ready");
        if should_select {
            // The second callback runs after a frame containing the draft has
            // had an opportunity to draw; keep this separate from UI preparation.
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |_, _| {
                    tracing::info!(%request_id, target, frame_ms=pending.started_at.elapsed().as_secs_f64()*1000., "fork.frame");
                });
            });
        }
    }
    pub(super) fn new_workspace_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut source = self.current_agent();
        if source.is_null() {
            source = json!({"provider":self.state.providers.iter().find(|p|p["enabled"]!=false).map(|p|text(p,"provider")).unwrap_or(""),"cwd":""});
        }
        let workspace = self
            .state
            .workspaces
            .iter()
            .find(|w| w["id"] == source["workspaceId"])
            .cloned()
            .unwrap_or(Value::Null);
        let draft = ForkDraft::new(
            self.settings.endpoint.clone(),
            source,
            workspace,
            true,
            None,
            0,
            String::new(),
        );
        let id = draft.id.clone();
        self.fork_drafts.push(draft);
        self.select_fork_draft(id, window, cx);
    }
    pub(super) fn new_session_draft(
        &mut self,
        workspace: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut source = self.current_agent();
        if source.is_null() {
            source = json!({"provider":self.state.providers.iter().find(|p|p["enabled"]!=false && p["status"]!="unavailable").map(|p|text(p,"provider")).unwrap_or("")});
        }
        source["cwd"] = workspace["workspaceDirectory"].clone();
        source["projectPlacement"] = Value::Null;
        source["workspaceId"] = workspace["id"].clone();
        let draft = ForkDraft::new(
            self.settings.endpoint.clone(),
            source,
            workspace,
            false,
            None,
            0,
            String::new(),
        );
        let cwd = draft.path.clone();
        let id = draft.id.clone();
        self.fork_drafts.push(draft);
        self.select_fork_draft(id, window, cx);
        self.dispatch(Command::Providers(cwd), cx);
    }
    pub(super) fn new_project_task(
        &mut self,
        project_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self
            .state
            .projects
            .iter()
            .find(|p| text(p, "projectId") == project_id)
            .or_else(|| {
                self.state
                    .workspaces
                    .iter()
                    .find(|w| text(w, "projectId") == project_id)
            })
            .cloned();
        let Some(project) = project else {
            return;
        };
        let path = text(&project, "projectRootPath");
        if path.is_empty() {
            return;
        }
        let workspace = json!({"projectId":project_id,"projectKind":project["projectKind"],"projectDisplayName":project["projectDisplayName"],"workspaceDirectory":path});
        let mut source = self.current_agent();
        if source.is_null() {
            source = json!({"provider":self.state.providers.iter().find(|p|p["enabled"]!=false).map(|p|text(p,"provider")).unwrap_or("")});
        }
        source["cwd"] = json!(path);
        source["projectPlacement"] = Value::Null;
        source["workspaceId"] = Value::Null;
        let draft = ForkDraft::new(
            self.settings.endpoint.clone(),
            source,
            workspace,
            true,
            None,
            0,
            String::new(),
        );
        let mut draft = draft;
        draft.project_conversation = true;
        let id = draft.id.clone();
        self.fork_drafts.push(draft);
        self.select_fork_draft(id, window, cx);
        self.dispatch(Command::Providers(path.into()), cx);
    }
    pub(super) fn submit_fork_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.ready || self.state.busy || self.draft_submitting.is_some() {
            return;
        }
        self.stash_fork_editor(cx);
        let Some(d) = self.active_draft().cloned() else {
            return;
        };
        let pasted = self.current_pasted_texts();
        let prompt = composer_assist::combine_with_pasted_texts(&d.prompt, &pasted);
        if !d.ready_to_send(
            !self.current_images().is_empty()
                || !self.current_attachments().is_empty()
                || !pasted.is_empty(),
        ) || self.images_busy()
            || self.attachments_uploading()
        {
            self.local_error = "请填写主机目录、选择 Provider 并输入任务。".into();
            cx.notify();
            return;
        }
        self.persist_fork_drafts();
        let mut workspace = d.workspace.clone();
        if d.new_workspace {
            if workspace.is_null() {
                workspace = json!({});
            }
            workspace["workspaceDirectory"] = json!(d.path);
            if text(&d.workspace, "workspaceDirectory") != d.path {
                workspace.as_object_mut().unwrap().remove("projectId");
            }
        }
        let request = ForkRequest {
            agent_id: text(&d.source, "id").into(),
            boundary: None,
            new_workspace: d.new_workspace,
            worktree: d.worktree,
            branch: d.branch.clone(),
            prompt: prompt.clone(),
            model: text(&d.setup, "model").into(),
            mode: text(&d.setup, "currentModeId").into(),
            thinking: text(&d.setup, "thinkingOptionId").into(),
            idempotency_key: d.creation_key.clone(),
            message_id: d.message_id.clone(),
        };
        self.draft_submitting = Some(d.id.clone());
        self.local_error.clear();
        if self.stress {
            let mut state = self.state.clone();
            let mut agent = d.setup.clone();
            agent["id"] = json!(format!("preview-created-{}", d.id));
            agent["status"] = json!("idle");
            agent["title"] = json!(prompt.chars().take(30).collect::<String>());
            if d.new_workspace {
                let wid = format!("preview-workspace-{}", d.id);
                workspace["id"] = json!(wid);
                workspace["name"] = json!("新工作区");
                Arc::make_mut(&mut state.workspaces).push(workspace.clone());
                agent["workspaceId"] = workspace["id"].clone();
            }
            state.active_agent = text(&agent, "id").into();
            Arc::make_mut(&mut state.agents).push(agent);
            state.timeline = Arc::new(paseo_native_protocol::Timeline::default());
            state.submitted_draft = Some(d.id);
            self.receive(state, window, cx);
        } else {
            self.dispatch(
                Command::SubmitDraft {
                    attachments: self.current_attachments(),
                    images: self.current_images(),
                    draft_id: d.id,
                    request: Box::new(request),
                    source: d.setup,
                    workspace,
                    attachment: d.attachment.map(|value| (*value).clone()),
                },
                cx,
            );
        }
        cx.notify();
    }
    pub(super) fn fork_trigger(
        &self,
        key: String,
        source: String,
        boundary: Option<Cursor>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = *palette(cx);
        let view = cx.entity().downgrade();
        let change = view.clone();
        let content = view.clone();
        let key_change = key.clone();
        let key_content = key.clone();
        let selected = boundary.as_ref().and_then(|b| {
            self.state
                .timeline
                .entries
                .iter()
                .find(|e| e.seq_end == b.seq)
        });
        let ready = self.state.ready
            && self.active_draft().is_none()
            && self.state.can_fork
            && !self.state.busy
            && (boundary.is_none()
                || self.state.can_fork_at_message
                || selected.is_some_and(|e| !text(&e.item, "messageId").is_empty()));
        Popover::new(SharedString::from(format!("fork-menu-{key}")))
            .anchor(Anchor::TopLeft)
            .open(self.fork_menu.as_deref() == Some(key.as_str()))
            .on_open_change(move |open, _, cx| {
                let _ = change.update(cx, |this, cx| {
                    if this.pending_fork.is_none() {
                        this.fork_menu = (*open).then_some(key_change.clone());
                    }
                    cx.notify();
                });
            })
            .trigger(
                Button::new(SharedString::from(key))
                    .icon(Icon::new(gpui_kit::assets::IconName::Split))
                    .ghost()
                    .small()
                    .size(px(24.))
                    .disabled(!ready && self.pending_fork.is_none())
                    .accessibility_label(if boundary.is_some() {
                        "从此回复分叉"
                    } else {
                        "分叉当前进度"
                    })
                    .tooltip("分叉会话"),
            )
            .content(move |_, _, cx| {
                content
                    .update(cx, |this, cx| {
                        let pending = this.pending_fork.is_some();
                        let mut menu = div().w(px(228.)).flex().flex_col().gap_1();
                        for (label, target) in [("分叉到新标签页", false), ("分叉到新工作区", true)]
                        {
                            let source = source.clone();
                            let boundary = boundary.clone();
                            let selected = this
                                .pending_fork
                                .as_ref()
                                .is_some_and(|p| p.new_workspace == target);
                            menu = menu.child(
                                Button::new(SharedString::from(format!("{key_content}-{target}")))
                                    .ghost()
                                    .w_full()
                                    .justify_start()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(if selected {
                                                gpui_kit::component::spinner::Spinner::new()
                                                    .with_size(px(14.))
                                                    .into_any_element()
                                            } else {
                                                Icon::new(gpui_kit::assets::IconName::Split)
                                                    .size(px(14.))
                                                    .into_any_element()
                                            })
                                            .child(if selected {
                                                "正在准备…"
                                            } else {
                                                label
                                            }),
                                    )
                                    .accessibility_label(label)
                                    .disabled(pending)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.state.active_agent == source {
                                            this.open_fork(target, boundary.clone(), window, cx);
                                        } else {
                                            this.local_error = "源会话已变化，请重新选择。".into();
                                            cx.notify();
                                        }
                                    })),
                            );
                        }
                        if !this.local_error.is_empty() {
                            menu = menu.child(
                                Label::new(this.local_error.clone())
                                    .text_xs()
                                    .text_color(rgb(colors.muted)),
                            );
                        }
                        menu.into_any_element()
                    })
                    .unwrap_or_else(|_| div().into_any_element())
            })
            .into_any_element()
    }
    pub(super) fn draft_attachment(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.active_draft().filter(|d| d.attachment.is_some()) else {
            return div().into_any_element();
        };
        let label = if d.item_count > 0 {
            format!("聊天记录 · {} 项", d.item_count)
        } else {
            "聊天记录".into()
        };
        div()
            .mb_2()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("draft-history")
                    .icon(IconName::FileText)
                    .label(label)
                    .ghost()
                    .small()
                    .tooltip(d.caption.clone())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_surface(DialogKind::DraftContext, window, cx)
                    })),
            )
            .child(
                Button::new("remove-draft-history")
                    .icon(IconName::Close)
                    .ghost()
                    .small()
                    .accessibility_label("移除聊天记录")
                    .tooltip("移除聊天记录")
                    .disabled(self.draft_submitting.is_some())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(d) = this.active_draft_mut() {
                            d.attachment = None;
                        }
                        this.persist_fork_drafts();
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
    pub(super) fn fork_context_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.active_draft() else {
            return div().into_any_element();
        };
        let body = d
            .attachment
            .as_ref()
            .map(|a| text(a, "text").to_string())
            .unwrap_or_default();
        let key = format!("draft-context-{}", d.id);
        let cached = self.markdown.entry(key).or_insert_with(|| {
            (
                body.clone(),
                cx.new(|cx| TextViewState::markdown(&body, cx)),
            )
        });
        if cached.0 != body {
            cached.1.update(cx, |s, cx| s.set_text(&body, cx));
            cached.0 = body;
        }
        div()
            .id("fork-context-content")
            .max_h(px(420.))
            .overflow_y_scroll()
            .child(TextView::new(&cached.1).selectable(true).scrollable(false))
            .into_any_element()
    }
    pub(super) fn draft_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let Some(d) = self.active_draft() else {
            return div().into_any_element();
        };
        if !d.new_workspace || d.project_conversation {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .px_6()
                .child(
                    Icon::new(IconName::Bot)
                        .size(px(32.))
                        .text_color(rgb(colors.green)),
                )
                .child(
                    Label::new(if d.project_conversation {
                        "新建会话"
                    } else {
                        "新会话"
                    })
                    .text_size(rems(20. / 14.)),
                )
                .when(d.project_conversation, |r| {
                    r.child(
                        Label::new(text(&d.workspace, "projectDisplayName").to_string())
                            .text_sm()
                            .text_color(rgb(colors.muted)),
                    )
                    .child(
                        Label::new(d.path.clone())
                            .text_xs()
                            .text_color(rgb(colors.subtle)),
                    )
                })
                .child(
                    Label::new(if d.attachment.is_some() {
                        "已带入聊天记录，输入任务后发送。"
                    } else {
                        "输入任务，开始新的会话。"
                    })
                    .text_sm()
                    .text_color(rgb(colors.muted)),
                )
                .into_any_element();
        }
        let disabled = self.draft_submitting.is_some();
        let git = d.workspace["projectKind"] == "git"
            && text(&d.workspace, "workspaceDirectory") == d.path;
        div()
            .id("workspace-draft-page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_8()
            .py_6()
            .child(
                div()
                    .w_full()
                    .max_w(px(600.))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(Label::new("新建工作区").text_size(rems(20. / 14.)))
                    .child(
                        Label::new("选择主机上的目录，在下方输入任务并发送后创建工作区。")
                            .text_sm()
                            .text_color(rgb(colors.muted)),
                    )
                    .child(chrome::field(
                        "主机目录",
                        Input::new(&self.workspace_path).disabled(disabled),
                    ))
                    .child(chrome::field(
                        "Provider",
                        Select::new(&self.provider)
                            .accessibility_label("工作区 Provider")
                            .disabled(
                                disabled
                                    || self.state.providers_loading
                                    || !self.state.providers_error.is_empty(),
                            ),
                    ))
                    .child(
                        Checkbox::new("workspace-worktree")
                            .label("创建独立 Git worktree")
                            .checked(d.worktree)
                            .disabled(disabled || !git)
                            .on_click(cx.listener(|this, value: &bool, _, cx| {
                                if let Some(d) = this.active_draft_mut() {
                                    d.worktree = *value;
                                }
                                this.persist_fork_drafts();
                                cx.notify();
                            })),
                    )
                    .when(d.worktree, |r| {
                        r.child(chrome::field(
                            "新分支名称（可选）",
                            Input::new(&self.fork_branch).disabled(disabled),
                        ))
                    })
                    .when(!d.worktree, |r| {
                        r.child(
                            Label::new("使用已有目录时，文件改动会与使用同一目录的会话共享。")
                                .text_xs()
                                .text_color(rgb(colors.subtle)),
                        )
                    }),
            )
            .into_any_element()
    }
    pub(super) fn change_draft_provider(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modes = self
            .state
            .providers
            .iter()
            .find(|p| text(p, "provider") == value)
            .map(|p| p["modes"].clone())
            .unwrap_or(Value::Null);
        if let Some(d) = self.active_draft_mut() {
            d.setup["provider"] = json!(value);
            d.setup["model"] = Value::Null;
            d.setup["currentModeId"] = Value::Null;
            d.setup["thinkingOptionId"] = Value::Null;
            d.setup["availableModes"] = modes;
            d.setup["options"] = json!({});
        }
        self.provider_controls_requested = None;
        self.sync_toolbar_controls(window, cx);
        self.ensure_provider_controls(cx);
        self.persist_fork_drafts();
        cx.notify();
    }
    pub(super) fn draft_tabs_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let workspace = self.current_agent()["workspaceId"].clone();
        let mut row = div().flex().flex_none().items_center().gap_1();
        for d in self.fork_drafts.iter().filter(|d| {
            d.endpoint == self.settings.endpoint
                && (d.new_workspace
                    || d.setup["workspaceId"] == workspace
                    || self.active_fork_draft.as_ref() == Some(&d.id))
        }) {
            let id = d.id.clone();
            let close = id.clone();
            let active = self.active_fork_draft.as_ref() == Some(&id);
            let draft_group = SharedString::from(format!("draft-tab-group-{id}"));
            row = row.child(
                div()
                    .id(SharedString::from(format!("draft-tab-slot-{id}")))
                    .group(draft_group.clone())
                    .flex()
                    .items_center()
                    .rounded_md()
                    .when(active, |r| {
                        r.bg(self.surface(colors.hover, 0.45))
                            .border_1()
                            .border_color(rgb(colors.border).alpha(0.4))
                    })
                    .child(
                        Button::new(SharedString::from(format!("draft-tab-{id}")))
                            .icon(crate::assets::provider_icon(text(&d.setup, "provider")))
                            .label(format!("{} · 草稿", d.title()))
                            .ghost()
                            .small()
                            .disabled(self.draft_submitting.is_some())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_fork_draft(id.clone(), window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("close-draft-{close}")))
                            .icon(IconName::Close)
                            .ghost()
                            .small()
                            .invisible()
                            .group_hover(draft_group, |s| s.visible())
                            .accessibility_label(format!("关闭{}草稿", d.title()))
                            .tooltip("关闭草稿")
                            .disabled(self.draft_submitting.as_ref() == Some(&d.id))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_fork_draft(&close, window, cx)
                            })),
                    ),
            );
        }
        row.into_any_element()
    }
}
