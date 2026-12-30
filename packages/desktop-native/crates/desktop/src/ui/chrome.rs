use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogKind {
    SidebarArchive,
    AddProject,
    New,
    Manage,
    Share,
    Details,
    DraftContext,
    Usage,
}

pub(super) fn tool(id: impl Into<ElementId>, icon: IconName, label: &'static str) -> Button {
    Button::new(id)
        .icon(icon)
        .ghost()
        .small()
        .tooltip(label)
        .accessibility_label(label)
}
pub(super) fn field(label: &str, control: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(label.to_string()),
        )
        .child(control)
        .into_any_element()
}
fn format_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}
impl Desktop {
    pub(super) fn load_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stress = true;
        self.temporary_connection = true;
        let mut state = Snapshot {
            ready: true,
            connected: true,
            status: "离线预览".into(),
            active_agent: "preview-0".into(),
            can_fork: true,
            can_fork_at_message: true,
            ..Default::default()
        };
        state.workspaces = Arc::new(vec![
            json!({"id":"preview-workspace","projectId":"preview-project","name":"Windows 客户端界面优化","projectDisplayName":"Paseo","workspaceDirectory":"C:/projects/paseo","pinnedAt":"2026-12-18T00:00:00Z"}),
        ]);
        state.projects = Arc::new(vec![
            json!({"projectId":"preview-project","projectDisplayName":"Paseo","projectRootPath":"C:/projects/paseo"}),
        ]);
        state.providers = Arc::new(vec![
            json!({"provider":"codex","enabled":true,"status":"ready","models":[{"id":"gpt-5.4","isDefault":true,"thinkingOptions":[{"id":"low"},{"id":"high"}]}],"modes":[{"id":"default"},{"id":"plan"}]}),
        ]);
        for (i, title) in [
            "Windows 客户端界面优化",
            "排查工作区连接问题",
            "整理项目文档",
            "审查最近的修改",
            "实现会话分享",
            "优化长会话滚动",
        ]
        .iter()
        .enumerate()
        {
            Arc::make_mut(&mut state.agents).push(json!({"id":format!("preview-{i}"),"title":title,"provider":"codex","model":"gpt-5.4","status":"idle","cwd":"C:/projects/paseo","workspaceId":"preview-workspace","currentModeId":"default","availableModes":[{"id":"default"},{"id":"plan"}],"thinkingOptionId":"high"}));
        }
        if std::env::args().any(|a| a == "--preview-running") {
            Arc::make_mut(&mut state.agents)[0]["status"] = json!("running");
        }
        let entries = vec![
            json!({"type":"user_message","messageId":"preview-user","text":"帮我整理一下桌面客户端的界面，让聊天更清晰，模型设置也更方便一些。"}),
            json!({"type":"assistant_message","messageId":"preview-assistant","text":"可以。我会先调整三个日常使用最多的区域：\n\n- **会话列表**：统一间距，用状态圆点代替大面积背景色。\n- **聊天内容**：限制阅读宽度，让正文、代码和工具结果有清楚的层级。\n- **输入区域**：把模型设置和发送操作放在一起。"}),
            json!({"type":"tool_call","callId":"preview-tool","name":"检查界面组件","status":"completed","text":"已读取界面与主题配置。"}),
            json!({"type":"assistant_message","messageId":"preview-code","text":"输入区使用独立的表面颜色，正文保持原有对比度：\n\n```rust\nlet composer = div()\n    .rounded(px(12.))\n    .bg(rgb(SURFACE));\n```\n\n模型、运行模式和思考强度可以从输入框下方的入口打开。"}),
        ];
        let mut timeline = paseo_native_protocol::Timeline::default();
        timeline.epoch = "preview-epoch".into();
        for (i, item) in entries.into_iter().enumerate() {
            timeline
                .entries
                .push(Arc::new(paseo_native_protocol::TimelineEntry {
                    item,
                    seq_start: i as u64 + 1,
                    seq_end: i as u64 + 1,
                    timestamp: [
                        "2026-12-18T04:00:00Z",
                        "2026-12-18T04:00:05Z",
                        "2026-12-18T04:00:12Z",
                        "2026-12-18T04:01:15Z",
                    ][i]
                        .into(),
                    turn_id: Some("preview-turn".into()),
                }));
        }
        timeline.revision = 1;
        if std::env::args().any(|a| a == "--preview-chat-settings") {
            timeline.entries.clear();
            for (i, (kind, body, turn)) in [
                ("user_message", "第一阶段：检查界面布局。", "one"),
                (
                    "reasoning",
                    "推理预览内容：先检查布局约束，再验证操作位置。",
                    "one",
                ),
                ("assistant_message", "正在检查设置页面。", "one"),
                ("tool_call", "工具详情预览内容：已读取设置组件。", "one"),
                ("assistant_message", "第一阶段检查完成。", "one"),
                ("user_message", "第二阶段：验证聊天与面板。", "two"),
                ("tool_call", "第二阶段工具详情。", "two"),
                ("assistant_message", "第二阶段检查完成。", "two"),
            ]
            .into_iter()
            .enumerate()
            {
                timeline.entries.push(Arc::new(paseo_native_protocol::TimelineEntry {item:json!({"type":kind,"text":body,"messageId":format!("chat-fixture-{i}"),"name":"检查设置","status":"completed"}),seq_start:i as u64+1,seq_end:i as u64+1,timestamp:"2026-12-18T04:00:00Z".into(),turn_id:Some(turn.into())}));
            }
        }
        let args: Vec<_> = std::env::args().collect();
        if let Some(path) = args
            .iter()
            .position(|a| a == "--preview-wallpaper")
            .and_then(|i| args.get(i + 1))
        {
            self.wallpaper = Some(path.into());
            self.wallpaper_display = self.wallpaper.clone();
            self.settings.appearance.wallpaper = Some(path.into());
        }
        state.timeline = Arc::new(timeline);
        self.receive(state, window, cx);
        self.settings_page = false;
        self.follow_latest();
        cx.notify();
    }
    pub(super) fn surface(&self, color: u32, alpha: f32) -> Hsla {
        rgb(color)
            .alpha(if self.wallpaper.is_some() { alpha } else { 1. })
            .into()
    }
    pub(super) fn close_surface(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.active_dialog.take() {
            window.close_dialog_by_id(id, cx);
        }
    }
    pub(super) fn open_surface(
        &mut self,
        kind: DialogKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let colors = *palette(cx);
        if kind == DialogKind::New {
            let id = self.new_workspace_hint.clone().or_else(|| {
                self.current_agent()["workspaceId"]
                    .as_str()
                    .map(str::to_string)
            });
            if let Some(workspace) = id.and_then(|id| {
                self.state
                    .workspaces
                    .iter()
                    .find(|w| text(w, "id") == id)
                    .cloned()
            }) {
                self.new_workspace_hint = None;
                self.new_session_draft(workspace, window, cx);
                return;
            }
        }
        if kind == DialogKind::New && self.active_fork_draft.is_some() {
            self.leave_fork_draft(window, cx);
        }
        self.close_surface(window, cx);
        self.local_error.clear();
        if kind == DialogKind::AddProject {
            self.project_path
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.project_access
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        if matches!(kind, DialogKind::Manage) {
            self.update_current_controls(window, cx);
        }
        if kind == DialogKind::New {
            let current = self.current_agent();
            let selected = chosen(&self.workspace, cx);
            let hint = self.new_workspace_hint.take();
            let workspace = hint
                .as_deref()
                .and_then(|id| self.state.workspaces.iter().find(|w| text(w, "id") == id))
                .or_else(|| {
                    self.state
                        .workspaces
                        .iter()
                        .find(|w| workspace_label(w) == selected)
                })
                .or_else(|| {
                    self.state
                        .workspaces
                        .iter()
                        .find(|w| w["id"] == current["workspaceId"])
                })
                .or_else(|| {
                    if self.state.workspaces.len() == 1 {
                        self.state.workspaces.first()
                    } else {
                        None
                    }
                })
                .cloned();
            self.new_workspace.update(cx, |s, cx| {
                s.set_selected_value(
                    &workspace.as_ref().map(workspace_label).unwrap_or_default(),
                    window,
                    cx,
                )
            });
            if let Some(workspace) = workspace {
                self.dispatch(
                    Command::Providers(text(&workspace, "workspaceDirectory").to_string()),
                    cx,
                );
            }
        }
        let view = cx.entity().downgrade();
        let on_close = view.clone();
        let dialog_identity = std::rc::Rc::new(std::cell::Cell::new(None::<DialogId>));
        let identity = dialog_identity.clone();
        let id = window.open_dialog(cx, move |dialog, window, cx| {
            let content = view
                .update(cx, |this, cx| this.dialog_content(kind, window, cx))
                .unwrap_or_else(|_| div().into_any_element());
            let title = match kind {
                DialogKind::SidebarArchive => "归档会话",
                DialogKind::AddProject => "添加项目",
                DialogKind::New => "新建会话",
                DialogKind::Manage => "管理会话",
                DialogKind::Share => "分享会话",
                DialogKind::Details => "会话详情",
                DialogKind::DraftContext => "聊天记录",
                DialogKind::Usage => "使用情况",
            };
            let view = on_close.clone();
            let identity = identity.clone();
            dialog
                .title(title)
                .bg(rgb(colors.surface))
                .text_color(rgb(colors.text))
                .text_size(rems(1.))
                .w(px(500.))
                .centered()
                .child(content)
                .on_close(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.active_dialog.map(|(id, _)| id) == identity.get() {
                            if kind == DialogKind::Share && this.state.share_busy {
                                this.dispatch(Command::CancelShare, cx);
                            }
                            this.active_dialog = None;
                        }
                        cx.notify();
                    });
                })
        });
        dialog_identity.set(Some(id));
        self.active_dialog = Some((id, kind));
        cx.notify();
    }
    fn dialog_content(
        &mut self,
        kind: DialogKind,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = *palette(cx);
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(rems(1.))
            .text_color(rgb(colors.text));
        let error = if !self.local_error.is_empty() {
            &self.local_error
        } else if kind == DialogKind::Share {
            &self.state.share_error
        } else {
            &self.state.error
        };
        if !error.is_empty() {
            body = body.child(
                div()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(colors.error_surface))
                    .text_sm()
                    .child(gpui_kit::component::label::Label::new(error.clone())),
            );
        }
        body.child(match kind {
            DialogKind::SidebarArchive => self.sidebar_archive_form(cx),
            DialogKind::AddProject => self.add_project_form(cx),
            DialogKind::New => self.new_form(cx),
            DialogKind::Manage => self.manage_form(cx),
            DialogKind::Share => self.share_form(cx),
            DialogKind::Details => self.details_form(colors),
            DialogKind::DraftContext => self.fork_context_view(cx),
            DialogKind::Usage => self.usage_form(cx),
        })
        .into_any_element()
    }
    fn usage_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .max_h(px(560.))
            .overflow_y_scrollbar()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(rgb(if self.state.usage_error.is_empty() {
                                colors.muted
                            } else {
                                colors.error
                            }))
                            .when(!self.state.usage_error.is_empty(), |el| {
                                el.child(self.state.usage_error.clone())
                            }),
                    )
                    .child(
                        Button::new("refresh-usage")
                            .label(if self.state.usage_loading {
                                "刷新中…"
                            } else {
                                "刷新额度"
                            })
                            .ghost()
                            .small()
                            .disabled(!self.state.ready || self.state.usage_loading)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dispatch(Command::RefreshUsage, cx);
                            })),
                    ),
            );
        for source in &self.state.usage.sources {
            let name = if source.label.is_empty() {
                source.id.clone()
            } else {
                source.label.clone()
            };
            let mut card = div()
                .w_full()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(rgb(colors.border))
                .bg(self.surface(colors.surface, 0.72))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::Network)
                                .size(px(15.))
                                .text_color(rgb(colors.muted)),
                        )
                        .child(div().font_weight(FontWeight::MEDIUM).child(name))
                        .when(!source.plan_label.is_empty(), |r| {
                            r.child(
                                div()
                                    .text_xs()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(rgb(colors.hover))
                                    .text_color(rgb(colors.muted))
                                    .child(source.plan_label.clone()),
                            )
                        })
                        .when(!source.account_label.is_empty(), |r| {
                            r.child(
                                div()
                                    .ml_auto()
                                    .text_xs()
                                    .text_color(rgb(colors.muted))
                                    .child(source.account_label.clone()),
                            )
                        }),
                );
            if source.has_error && source.detail_windows.is_empty() {
                let message = if source.error_message.is_empty() {
                    "额度暂时不可用，请检查 provider 登录状态。".to_string()
                } else {
                    source.error_message.clone()
                };
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(rgb(if source.needs_manual_refresh {
                            colors.muted
                        } else {
                            colors.error
                        }))
                        .child(message),
                );
            } else if source.has_error && !source.error_message.is_empty() {
                card = card.child(div().text_xs().text_color(rgb(colors.muted)).child(format!(
                    "上次更新失败（显示缓存数据）：{}",
                    source.error_message
                )));
            }
            for window in &source.detail_windows {
                let Some(percent) = window.used_pct else {
                    continue;
                };
                let clamped = percent.clamp(0.0, 100.0);
                let tone = if clamped >= 90.0 {
                    colors.error
                } else if clamped >= 70.0 {
                    colors.warning
                } else {
                    colors.green
                };
                let label = if window.label.is_empty() {
                    window.short_label.clone()
                } else {
                    window.label.clone()
                };
                let mut row = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(div().text_sm().child(label))
                            .child(
                                div()
                                    .ml_auto()
                                    .text_sm()
                                    .child(format!("已使用 {:.0}%", percent)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(5.))
                            .rounded_full()
                            .bg(rgb(colors.hover))
                            .overflow_hidden()
                            .child(
                                div()
                                    .w(relative((clamped as f32) / 100.0))
                                    .h_full()
                                    .rounded_full()
                                    .bg(rgb(tone)),
                            ),
                    );
                if !window.resets_at.is_empty() {
                    row = row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(colors.muted))
                            .child(format!("重置时间：{}", window.resets_at)),
                    );
                }
                card = card.child(row);
            }
            for balance in &source.balances {
                let value = balance
                    .remaining
                    .map(format_number)
                    .unwrap_or_else(|| "—".into());
                let unit = if balance.unit.is_empty() {
                    String::new()
                } else {
                    format!(" {}", balance.unit)
                };
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .text_sm()
                        .child(balance.label.clone())
                        .child(
                            div()
                                .ml_auto()
                                .font_weight(FontWeight::MEDIUM)
                                .child(format!("剩余 {value}{unit}")),
                        ),
                );
            }
            body = body.child(card);
        }
        body.into_any_element()
    }
    fn add_project_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let ready = self.state.ready && !self.state.busy && self.state.can_add_project;
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(colors.muted))
                    .child("添加主机上的已有目录。添加项目后，可在项目右侧 + 开始新的任务。"),
            )
            .child(field(
                "项目目录",
                Input::new(&self.project_path).disabled(self.adding_project),
            ))
            .child(field(
                "访问码（可选）",
                Input::new(&self.project_access).disabled(self.adding_project),
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-add-project")
                            .label("取消")
                            .ghost()
                            .disabled(self.adding_project)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_surface(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("confirm-add-project")
                            .label(if self.adding_project {
                                "正在添加…"
                            } else {
                                "添加项目"
                            })
                            .accessibility_label("确认添加项目")
                            .primary()
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let path = this.project_path.read(cx).value().to_string();
                                if path.trim().is_empty() {
                                    this.local_error = "请输入主机上的项目目录".into();
                                    cx.notify();
                                    return;
                                }
                                this.dispatch(
                                    Command::AddProject {
                                        path,
                                        access_code: this
                                            .project_access
                                            .read(cx)
                                            .value()
                                            .to_string(),
                                    },
                                    cx,
                                );
                                this.adding_project = this.state.busy;
                            })),
                    ),
            )
            .into_any_element()
    }
    fn new_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let ready = self.state.ready && !self.state.busy;
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(colors.muted))
                    .child("选择工作区和 Agent，开始新的任务。"),
            )
            .child(field(
                "工作区",
                Select::new(&self.new_workspace)
                    .placeholder("选择工作区")
                    .disabled(!ready),
            ))
            .child(field(
                "Provider",
                Select::new(&self.provider)
                    .placeholder("选择 Provider")
                    .disabled(!ready),
            ))
            .child(field(
                "模型",
                Select::new(&self.model)
                    .placeholder("使用默认模型")
                    .disabled(!ready)
                    .cleanable(true),
            ))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        div().flex_1().min_w_0().child(field(
                            "运行模式",
                            Select::new(&self.mode)
                                .placeholder("默认模式")
                                .disabled(!ready)
                                .cleanable(true),
                        )),
                    )
                    .child(
                        div().flex_1().min_w_0().child(field(
                            "思考强度",
                            Select::new(&self.thinking)
                                .placeholder("默认强度")
                                .disabled(!ready)
                                .cleanable(true),
                        )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(
                        Button::new("cancel-new")
                            .label("取消")
                            .ghost()
                            .disabled(self.creating)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_surface(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("confirm-new")
                            .label(if self.creating {
                                "正在创建…"
                            } else {
                                "创建会话"
                            })
                            .primary()
                            .disabled(
                                !ready
                                    || chosen(&self.new_workspace, cx).is_empty()
                                    || chosen(&self.provider, cx).is_empty(),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                let selected = chosen(&this.new_workspace, cx);
                                if let Some(workspace) = this
                                    .state
                                    .workspaces
                                    .iter()
                                    .find(|w| workspace_label(w) == selected)
                                    .cloned()
                                {
                                    this.dispatch(
                                        Command::Create {
                                            workspace,
                                            provider: chosen(&this.provider, cx),
                                            model: chosen(&this.model, cx),
                                            mode: chosen(&this.mode, cx),
                                            thinking: chosen(&this.thinking, cx),
                                        },
                                        cx,
                                    );
                                    this.creating = this.state.busy;
                                }
                            })),
                    ),
            )
            .into_any_element()
    }
    fn manage_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let agent = self.current_agent();
        let idle = self.state.ready
            && !self.state.busy
            && !matches!(text(&agent, "status"), "running" | "initializing");
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(field("会话名称", Input::new(&self.rename).disabled(!idle)))
            .child(
                div().flex().justify_end().child(
                    Button::new("rename-agent")
                        .label("保存名称")
                        .primary()
                        .disabled(!idle)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let name = this.rename.read(cx).value().trim().to_string();
                            if !name.is_empty() {
                                this.dispatch(
                                    Command::Rename {
                                        agent_id: this.state.active_agent.clone(),
                                        name,
                                    },
                                    cx,
                                );
                            }
                        })),
                ),
            )
            .child(
                div()
                    .pt_4()
                    .border_t_1()
                    .border_color(rgb(colors.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(rgb(colors.muted))
                            .child("归档后仍可从会话列表中找回。"),
                    )
                    .child(
                        Button::new("archive-agent")
                            .label(if agent["archivedAt"].is_string() {
                                "取消归档"
                            } else {
                                "归档会话"
                            })
                            .disabled(!idle)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let agent = this.current_agent();
                                this.dispatch(
                                    Command::Archive {
                                        agent_id: this.state.active_agent.clone(),
                                        archived: !agent["archivedAt"].is_string(),
                                    },
                                    cx,
                                );
                            })),
                    ),
            )
            .into_any_element()
    }
    fn details_form(&self, colors: Palette) -> AnyElement {
        let a = self.current_agent();
        let mut rows = div().flex().flex_col().gap_4();
        for (label, key) in [
            ("名称", "title"),
            ("Provider", "provider"),
            ("模型", "model"),
            ("工作目录", "cwd"),
            ("会话 ID", "id"),
        ] {
            rows = rows.child(field(
                label,
                div()
                    .text_sm()
                    .text_color(rgb(colors.muted))
                    .child(text(&a, key).to_string()),
            ));
        }
        rows.into_any_element()
    }
    fn share_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        if let Some(share) = &self.state.share
            && share.agent_id == self.state.active_agent
        {
            let link = share.url.clone();
            return div()
                .flex()
                .flex_col()
                .gap_4()
                .child(Input::new(&self.share_link).readonly(true))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(colors.muted))
                        .child(format!("到期时间：{}", share.expires_at)),
                )
                .child(
                    gpui_kit::component::label::Label::new("链接已复制")
                        .text_sm()
                        .text_color(rgb(colors.green)),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(Button::new("close-share").label("关闭").ghost().on_click(
                            cx.listener(|this, _, window, cx| this.close_surface(window, cx)),
                        ))
                        .child(
                            Button::new("copy-share")
                                .label("再次复制")
                                .primary()
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(link.clone()))
                                }),
                        ),
                )
                .into_any_element();
        }
        let ready = self.state.ready && !self.state.busy && !self.state.active_agent.is_empty();
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(colors.muted))
                    .child("分享加密后的会话记录。持有完整链接的人可以查看。"),
            )
            .child(field(
                "分享服务地址",
                Input::new(&self.share_base).disabled(self.state.share_busy),
            ))
            .child(
                Checkbox::new("share-collaboration")
                    .label("允许对方在网页继续会话")
                    .checked(self.allow_collaboration)
                    .disabled(
                        !ready || self.state.share_busy || !self.state.can_share_collaboratively,
                    )
                    .on_click(cx.listener(|this, value: &bool, _, cx| {
                        this.allow_collaboration = *value;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .when(self.state.share_busy, |row| {
                        row.child(
                            Button::new("cancel-share")
                                .label("取消等待")
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch(Command::CancelShare, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("create-share")
                            .label(if self.state.share_busy {
                                "正在读取并生成…"
                            } else {
                                "生成并复制链接"
                            })
                            .primary()
                            .disabled(!ready || self.state.share_busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let base_url = match paseo_native_client::sharing::normalize_base(
                                    &this.share_base.read(cx).value(),
                                ) {
                                    Ok(base) => base,
                                    Err(error) => {
                                        this.local_error = error.to_string();
                                        cx.notify();
                                        return;
                                    }
                                };
                                this.settings.host_mut().share_base = base_url.clone();
                                if !this.temporary_connection
                                    && let Err(e) = this.settings.save()
                                {
                                    this.local_error = e.to_string();
                                    cx.notify();
                                    return;
                                }
                                this.dispatch(
                                    Command::Share {
                                        base_url,
                                        allow_collaboration: this.allow_collaboration,
                                    },
                                    cx,
                                );
                            })),
                    ),
            );
        body.into_any_element()
    }
    fn header_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let a = self.current_agent();
        let active = self.active_draft().is_none() && !self.state.active_agent.is_empty();
        let workspace = self
            .state
            .workspaces
            .iter()
            .find(|w| w["id"] == a["workspaceId"]);
        let title = workspace
            .map(|w| format!("{}   {}", text(w, "name"), text(w, "projectDisplayName")))
            .unwrap_or_else(|| "Paseo".into());
        let ready = self.state.ready && !self.state.busy;
        let fork_ready = ready && self.state.can_fork;
        let view = cx.entity().downgrade();
        TitleBar::new()
            .h(px(36.))
            .when(self.wallpaper.is_none(), |bar| bar.bg(rgb(colors.page)))
            .pl_3()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(rgb(colors.border).alpha(if self.wallpaper.is_some() {
                0.3
            } else {
                0.65
            }))
            .child(
                tool("toggle-sidebar", IconName::PanelLeft, "切换侧栏")
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar_visible = !this.sidebar_visible;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(rems(1.))
                    .font_weight(FontWeight::NORMAL)
                    .child(title),
            )
            .when(
                matches!(text(&a, "status"), "running" | "initializing"),
                |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(colors.muted))
                            .child("正在运行"),
                    )
                },
            )
            .child(
                tool("session-menu", IconName::Ellipsis, "更多操作").dropdown_menu_with_anchor(
                    Anchor::TopRight,
                    move |menu, _, _| {
                        let fork_tab = view.clone();
                        let fork_workspace = view.clone();
                        let share = view.clone();
                        let manage = view.clone();
                        let details = view.clone();
                        let refresh = view.clone();
                        menu.item(
                            PopupMenuItem::new("分叉到新标签页")
                                .disabled(!fork_ready || !active)
                                .on_click(move |_, window, cx| {
                                    let _ = fork_tab.update(cx, |this, cx| {
                                        this.open_fork(false, None, window, cx)
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("分叉到新工作区")
                                .disabled(!fork_ready || !active)
                                .on_click(move |_, window, cx| {
                                    let _ = fork_workspace.update(cx, |this, cx| {
                                        this.open_fork(true, None, window, cx)
                                    });
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("分享会话")
                                .disabled(!ready || !active)
                                .on_click(move |_, window, cx| {
                                    let _ = share.update(cx, |this, cx| {
                                        this.open_surface(DialogKind::Share, window, cx)
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("重命名与归档")
                                .disabled(!active)
                                .on_click(move |_, window, cx| {
                                    let _ = manage.update(cx, |this, cx| {
                                        this.open_surface(DialogKind::Manage, window, cx)
                                    });
                                }),
                        )
                        .item(PopupMenuItem::new("会话详情").disabled(!active).on_click(
                            move |_, window, cx| {
                                let _ = details.update(cx, |this, cx| {
                                    this.open_surface(DialogKind::Details, window, cx)
                                });
                            },
                        ))
                        .separator()
                        .item(
                            PopupMenuItem::new("刷新").disabled(!ready).on_click(
                                move |_, _, cx| {
                                    let _ = refresh.update(cx, |this, cx| {
                                        this.responding.clear();
                                        this.dispatch(Command::Refresh, cx);
                                    });
                                },
                            ),
                        )
                    },
                ),
            )
            .into_any_element()
    }
    fn todo_track_view(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.active_draft().is_some() {
            return div().into_any_element();
        }
        let items = latest_todo_items(&self.state.timeline.entries);
        if items.is_empty() {
            return div().into_any_element();
        }
        let colors = *palette(cx);
        let completed = items.iter().filter(|i| i.completed).count();
        let total = items.len();
        let label = format!("{completed}/{total} 项任务");
        let open = self.todo_panel_open;
        let mut container = self
            .content_column()
            .mb_2()
            .flex()
            .flex_col()
            .items_start()
            .gap_2();
        if open {
            container = container.child(
                div()
                    .id("composer-todo-panel")
                    .min_w(px(280.))
                    .max_w(px(620.))
                    .max_h(px(440.))
                    .overflow_y_scroll()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(colors.border))
                    .bg(self.surface(colors.surface, 0.94))
                    .shadow_md()
                    .p_3()
                    .text_sm()
                    .line_height(relative(1.5))
                    .child(render_todo_list(&items, colors)),
            );
        }
        container
            .child(
                div().flex().items_center().child(
                    div()
                        .id("composer-todo-pill")
                        .px_3()
                        .py_1()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(if open { colors.accent } else { colors.border }))
                        .bg(self.surface(colors.surface, 0.92))
                        .hover(move |s| s.bg(rgb(colors.hover)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(rgb(colors.text))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.todo_panel_open = !this.todo_panel_open;
                            cx.notify();
                        }))
                        .child(label)
                        .child(
                            Icon::new(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronUp
                            })
                            .size(px(12.))
                            .text_color(rgb(colors.muted)),
                        ),
                ),
            )
            .into_any_element()
    }
    fn composer_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let a = self.current_agent();
        let active = !text(&a, "id").is_empty();
        let draft = self.active_draft();
        let running = draft.is_none()
            && (matches!(text(&a, "status"), "running" | "initializing")
                || !self.state.permissions.is_empty());
        let has_attachments =
            !self.current_attachments().is_empty() || self.attachments_uploading();
        let has_pasted = !self.current_pasted_texts().is_empty();
        let show_stop = composer_action::show_stop(
            running,
            &self.composer.read(cx).value(),
            !self.current_images().is_empty() || has_attachments || has_pasted,
            self.images_busy(),
        );
        let can_send = self.state.ready
            && !self.state.busy
            && active
            && self.state.view_error.is_empty()
            && self.draft_submitting.is_none()
            && draft.is_none_or(|d| {
                !text(&d.setup, "provider").is_empty()
                    && (!d.new_workspace || !d.path.trim().is_empty())
            })
            && self.pending_send.is_none()
            && !a["archivedAt"].is_string()
            && !self.images_busy()
            && !self.attachments_uploading()
            && (!self.composer.read(cx).value().trim().is_empty()
                || !self.current_images().is_empty()
                || has_attachments
                || has_pasted);
        div()
            .px(self.chat_gutter())
            .pt_2()
            .pb_4()
            .flex()
            .flex_col()
            .items_center()
            .child(self.completion_popup(cx))
            .child(self.todo_track_view(cx))
            .child(
                self.content_column()
                    .id("composer-box")
                    .p_3()
                    .border_1()
                    .border_color(rgb(colors.border))
                    .rounded(px(16.))
                    .bg(rgb(colors.surface).alpha(
                        self.settings
                            .appearance
                            .surface_overlay_opacity(self.wallpaper.is_some()),
                    ))
                    .drag_over::<ExternalPaths>(move |style, _, _, _| {
                        style
                            .border_color(rgb(colors.green))
                            .bg(rgb(colors.surface).alpha(0.98))
                    })
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.drop_images(paths, window, cx)
                    }))
                    .child(self.draft_attachment(cx))
                    .when(
                        self.queued_messages
                            .get(&self.image_key())
                            .is_some_and(|q| !q.is_empty()),
                        |row| row.child(self.queue_track(cx)),
                    )
                    .when(has_pasted, |row| row.child(self.pasted_text_chips(cx)))
                    .when(has_attachments, |row| row.child(self.attachment_chips(cx)))
                    .when(
                        !self.current_images().is_empty() || self.images_busy(),
                        |row| row.child(self.image_previews(cx)),
                    )
                    .when(self.state.providers_loading, |row| {
                        row.child(
                            gpui_kit::component::label::Label::new("正在加载模型选项…")
                                .text_xs()
                                .text_color(rgb(colors.muted)),
                        )
                    })
                    .when(!self.state.providers_error.is_empty(), |row| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    gpui_kit::component::label::Label::new(
                                        self.state.providers_error.clone(),
                                    )
                                    .text_xs()
                                    .text_color(rgb(colors.muted)),
                                )
                                .child(
                                    Button::new("retry-view-models")
                                        .label("重试模型选项")
                                        .ghost()
                                        .small()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let cwd =
                                                text(&this.current_agent(), "cwd").to_string();
                                            this.dispatch(Command::Providers(cwd), cx);
                                        })),
                                ),
                        )
                    })
                    .child(
                        Textarea::new(&self.composer)
                            .accessibility_id("composer-input")
                            .on_paste({
                                let view = cx.entity().downgrade();
                                move |item, window, cx| {
                                    view.update(cx, |this, cx| {
                                        this.paste_images(item, window, cx)
                                            || this.try_fold_long_paste(item, cx)
                                    })
                                    .unwrap_or(false)
                                }
                            })
                            .appearance(false)
                            .bordered(false)
                            .text_size(px(self.settings.appearance.fonts.content_font_size))
                            .disabled(
                                (!self.state.ready && draft.is_none())
                                    || !active
                                    || a["archivedAt"].is_string()
                                    || self.draft_submitting.is_some(),
                            ),
                    )
                    .child(
                        div()
                            .mt_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(self.toolbar_controls(cx))
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .when(show_stop, |row| row.child(self.stop_action(cx)))
                                    .when(!show_stop, |row| {
                                        row.child(
                                            Button::new("send")
                                                .icon(
                                                    if self.pending_send.is_some()
                                                        || self.draft_submitting.is_some()
                                                    {
                                                        IconName::LoaderCircle
                                                    } else {
                                                        IconName::ArrowUp
                                                    },
                                                )
                                                .primary()
                                                .small()
                                                .size(px(34.))
                                                .rounded_full()
                                                .accessibility_label("发送消息")
                                                .tooltip(
                                                    "发送消息（使用聊天与面板中的默认发送方式）",
                                                )
                                                .disabled(!can_send)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.send(window, cx)
                                                })),
                                        )
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .mt_2()
                    .text_size(rems(11. / 14.))
                    .text_color(rgb(colors.subtle))
                    .child(if a["archivedAt"].is_string() {
                        "会话已归档，可在更多操作中恢复"
                    } else {
                        match self.settings.send_shortcut() {
                            Some(crate::config::SendShortcut::Enter) => {
                                "Enter 发送 · Shift+Enter 换行 · Ctrl+Enter 切换发送方式"
                            }
                            Some(_) => "Enter 换行 · Ctrl+Enter 发送",
                            None => "Enter 换行",
                        }
                    }),
            )
            .into_any_element()
    }
    pub(super) fn chat_view(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let sidebar = self.sidebar_view(cx);
        let header = self.header_view(cx);
        let view = cx.entity().downgrade();
        let tabs = self.tabs_view(cx);
        let mut main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(tabs);
        let error = if self.local_error.is_empty() {
            &self.state.error
        } else {
            &self.local_error
        };
        if !error.is_empty() {
            main = main.child(
                div()
                    .mx_6()
                    .mt_3()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(colors.error_surface))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .child(gpui_kit::component::label::Label::new(error.clone())),
                    )
                    .child(tool("dismiss-error", IconName::Close, "关闭提示").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.local_error.clear();
                            this.state.error.clear();
                            cx.notify();
                        }),
                    )),
            );
        }
        if self.active_draft().is_some() {
            main = main.child(self.draft_page(cx));
        } else if !self.state.active_agent.is_empty() {
            if self.state.timeline.has_older {
                main = main.child(
                    div().flex().justify_center().py_2().child(
                        Button::new("older")
                            .label("加载更早消息")
                            .ghost()
                            .small()
                            .disabled(!self.state.ready || self.state.busy)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.dispatch(Command::Older, cx)),
                            ),
                    ),
                );
            }
            let transcript = list(self.list.clone(), {
                let view = view.clone();
                move |i, window, cx| {
                    view.update(cx, |this, cx| this.row(i, window, cx))
                        .unwrap_or_else(|_| div().into_any_element())
                }
            })
            .flex_1()
            .min_h_0();
            let transcript =
                gpui_kit::base::ScrollBounce::new("chat-transcript-scroll", &self.list, transcript)
                    .on_scroll({
                        let view = view.clone();
                        move |_, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.maybe_auto_load_older(cx);
                                cx.notify();
                            });
                        }
                    });
            main = main.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .pt(px(44.))
                    .child(transcript)
                    .child(
                        gpui_kit::component::scroll::Scrollbar::vertical(&self.list)
                            .id("chat-transcript-scrollbar"),
                    )
                    .child(self.chat_search_bar(cx))
                    .when(
                        self.active_draft().is_none()
                            && !self.state.active_agent.is_empty()
                            && self.list.max_offset_for_scrollbar().y > px(0.)
                            && !self.list.is_following_tail(),
                        |row| {
                            row.child(
                                div()
                                    .absolute()
                                    .bottom(px(16.))
                                    .left_0()
                                    .right_0()
                                    .flex()
                                    .justify_center()
                                    .child(
                                        // Use a styled interactive div directly: Button::ghost()
                                        // replaces caller hover styles with a translucent dark fill.
                                        div()
                                            .id("jump-to-latest")
                                            .size(px(40.))
                                            .rounded_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .bg(rgb(colors.surface).alpha(0.22))
                                            .border_1()
                                            .border_color(rgb(colors.border).alpha(0.4))
                                            .text_color(rgb(colors.text).alpha(0.7))
                                            .hover(|button| {
                                                button
                                                    .bg(rgb(colors.surface))
                                                    .border_color(rgb(colors.border))
                                                    .text_color(rgb(colors.text))
                                            })
                                            .active(|button| {
                                                button
                                                    .bg(rgb(colors.hover))
                                                    .border_color(rgb(colors.border))
                                                    .text_color(rgb(colors.text))
                                            })
                                            .tooltip(|window, cx| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    "回到最新消息",
                                                )
                                                .build(window, cx)
                                            })
                                            .child(Icon::new(IconName::ArrowDown).size(px(16.)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.follow_latest();
                                                cx.notify();
                                            })),
                                    ),
                            )
                        },
                    )
                    .child(self.outline_view(cx))
                    .when(self.state.view_loading, |row| {
                        row.child(
                            div().absolute().top(px(12.)).left(px(44.)).child(
                                gpui_kit::component::label::Label::new(
                                    if self.state.timeline.entries.is_empty() {
                                        "正在加载会话…"
                                    } else {
                                        "正在同步最新内容…"
                                    },
                                )
                                .text_sm()
                                .text_color(rgb(colors.muted)),
                            ),
                        )
                    })
                    .child(
                        div().absolute().top(px(6.)).right(px(12.)).child(
                            Button::new("share-conversation")
                                .icon(Icon::new(gpui_kit::assets::IconName::Share2).size(px(16.)))
                                .ghost()
                                .size(px(32.))
                                .rounded_md()
                                .bg(rgb(colors.surface).alpha(
                                    self.settings
                                        .appearance
                                        .surface_overlay_opacity(self.wallpaper.is_some()),
                                ))
                                .border_1()
                                .border_color(rgb(colors.border).alpha(if self.wallpaper.is_some() {
                                    0.45
                                } else {
                                    1.
                                }))
                                .accessibility_label("分享会话")
                                .tooltip("分享会话")
                                .disabled(
                                    !self.state.ready || self.state.busy || self.state.share_busy,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_surface(DialogKind::Share, window, cx)
                                })),
                        ),
                    ),
            );
        } else {
            main = main.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .px_6()
                    .child(
                        Icon::new(IconName::Bot)
                            .size(px(32.))
                            .text_color(rgb(colors.green)),
                    )
                    .child(
                        div()
                            .text_size(rems(20. / 14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("开始一个新会话"),
                    )
                    .child(div().text_sm().text_color(rgb(colors.muted)).child(
                        if self.state.ready {
                            "选择已有会话，或在工作区中开始新的任务。"
                        } else {
                            "先连接你的 Paseo 主机，即可查看和继续任务。"
                        },
                    ))
                    .child(
                        Button::new("empty-action")
                            .label(if self.state.ready {
                                "新建会话"
                            } else {
                                "连接主机"
                            })
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.state.ready {
                                    this.open_surface(DialogKind::New, window, cx);
                                } else {
                                    this.settings_page = true;
                                    this.settings_section = SettingsSection::Connection;
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }
        let mut permissions = div()
            .id("permissions")
            .max_h(px(420.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .px(self.chat_gutter());
        let showing_conversation = self.active_draft().is_none();
        for request in self
            .state
            .permissions
            .clone()
            .into_iter()
            .filter(|_| showing_conversation)
        {
            permissions = permissions.child(
                self.content_column()
                    .child(self.permission_card(request, cx)),
            );
        }
        if self.active_draft().is_none() && transcript::is_active(&self.state) {
            let elapsed = transcript::active_turn_elapsed_label(
                &self.state.timeline.entries,
                chrono::Utc::now().timestamp_millis(),
            )
            .unwrap_or_else(|| "正在工作…".into());
            main = main.child(
                div()
                    .px(self.chat_gutter())
                    .py_2()
                    .flex()
                    .justify_center()
                    .child(
                        self.content_column()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(rems(12. / 14.))
                            .text_color(rgb(colors.muted))
                            .child(
                                Icon::new(IconName::LoaderCircle)
                                    .size(px(14.))
                                    .text_color(rgb(colors.muted)),
                            )
                            .child(self.fork_trigger(
                                "running-fork".into(),
                                self.state.active_agent.clone(),
                                None,
                                cx,
                            ))
                            .child(elapsed),
                    ),
            );
        }
        main = main.child(permissions).child(self.composer_view(cx));
        let content = div()
            .size_full()
            .flex()
            .text_size(rems(1.))
            .text_color(rgb(colors.text))
            .when(self.sidebar_visible, |r| r.child(sidebar))
            .child(main);
        self.background_scene(colors, content)
    }
}
