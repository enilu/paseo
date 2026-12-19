use super::*;

impl Desktop {
    pub(super) fn tabs_view(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.open_tabs.is_empty()
            && !self
                .fork_drafts
                .iter()
                .any(|d| d.endpoint == self.settings.endpoint)
        {
            return div().into_any_element();
        }
        let mut tabs = div()
            .id("session-tabs")
            .h(px(36.))
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .overflow_x_scroll()
            .border_b_1()
            .border_color(rgb(BORDER).alpha(0.65))
            .px_3()
            .gap_1();
        let current = self.current_agent();
        for id in self.open_tabs.iter().filter(|id| {
            self.state
                .agents
                .iter()
                .any(|a| text(a, "id") == *id && a["workspaceId"] == current["workspaceId"])
        }) {
            let title = self
                .state
                .agents
                .iter()
                .find(|a| text(a, "id") == id)
                .map(|a| text(a, "title"))
                .filter(|s| !s.is_empty())
                .unwrap_or("会话");
            let active = *id == self.state.active_agent && self.active_fork_draft.is_none();
            let select = id.clone();
            let close = id.clone();
            tabs = tabs.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .when(active, |r| r.bg(rgb(HOVER)))
                    .child(
                        Button::new(SharedString::from(format!("tab-{id}")))
                            .icon(crate::assets::provider_icon(
                                self.state
                                    .agents
                                    .iter()
                                    .find(|a| text(a, "id") == id)
                                    .map(|a| text(a, "provider"))
                                    .unwrap_or(""),
                            ))
                            .label(short_title(title, 22))
                            .tooltip(title.to_string())
                            .ghost()
                            .small()
                            .disabled(self.state.busy && !self.state.view_loading)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.active_fork_draft.is_some() {
                                    this.leave_fork_draft(window, cx);
                                }
                                if this.state.active_agent != select {
                                    this.dispatch(Command::Open(select.clone()), cx);
                                }
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("close-tab-{id}")))
                            .icon(IconName::Close)
                            .accessibility_label(format!("关闭标签页 {title}"))
                            .tooltip("关闭标签页，不停止任务")
                            .ghost()
                            .small()
                            .disabled(self.state.busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let index = this
                                    .open_tabs
                                    .iter()
                                    .position(|id| *id == close)
                                    .unwrap_or(0);
                                this.open_tabs.retain(|id| *id != close);
                                this.settings.host_mut().open_tabs = this.open_tabs.clone();
                                if !this.temporary_connection {
                                    let _ = this.settings.save();
                                }
                                if this.state.active_agent == close
                                    && this.active_fork_draft.is_none()
                                {
                                    let workspace = this.current_agent()["workspaceId"].clone();
                                    let same_workspace = this
                                        .open_tabs
                                        .iter()
                                        .find(|id| {
                                            this.state.agents.iter().any(|a| {
                                                text(a, "id") == *id
                                                    && a["workspaceId"] == workspace
                                            })
                                        })
                                        .cloned();
                                    if let Some(id) = same_workspace.or_else(|| {
                                        this.open_tabs
                                            .get(index.min(this.open_tabs.len().saturating_sub(1)))
                                            .cloned()
                                    }) {
                                        this.dispatch(Command::Open(id), cx);
                                    } else {
                                        this.dispatch(Command::CloseView, cx);
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        tabs = tabs.child(self.draft_tabs_view(cx));
        tabs = tabs.child(
            Button::new("new-workspace-tab")
                .icon(IconName::Plus)
                .ghost()
                .small()
                .tooltip("在当前工作区新建会话")
                .accessibility_label("在当前工作区新建会话")
                .disabled(!self.state.ready || self.state.busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.new_workspace_hint = this.current_agent()["workspaceId"]
                        .as_str()
                        .map(str::to_string);
                    this.open_surface(DialogKind::New, window, cx);
                })),
        );
        let others = self
            .state
            .agents
            .iter()
            .filter(|a| {
                a["workspaceId"] == current["workspaceId"]
                    && text(a, "id") != self.state.active_agent
                    && (self.show_archived || !a["archivedAt"].is_string())
            })
            .cloned()
            .collect::<Vec<_>>();
        if !others.is_empty() {
            let view = cx.entity().downgrade();
            tabs = tabs.child(
                Button::new("other-session-tabs")
                    .icon(IconName::ChevronDown)
                    .ghost()
                    .small()
                    .tooltip("打开其他会话")
                    .accessibility_label("打开其他会话")
                    .disabled(!self.state.ready || self.state.busy)
                    .dropdown_menu(move |mut menu, _, _| {
                        for agent in &others {
                            let view = view.clone();
                            let id = text(agent, "id").to_string();
                            let title = text(agent, "title");
                            menu = menu.item(
                                PopupMenuItem::new(if title.is_empty() {
                                    "新会话"
                                } else {
                                    title
                                })
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.dispatch(Command::Open(id.clone()), cx)
                                    });
                                }),
                            );
                        }
                        menu
                    }),
            );
        }
        tabs.into_any_element()
    }
}
fn short_title(title: &str, length: usize) -> String {
    if title.chars().count() > length {
        format!("{}…", title.chars().take(length).collect::<String>())
    } else {
        title.into()
    }
}
