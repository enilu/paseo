use super::*;
use gpui_kit::component::menu::ContextMenuExt;

#[derive(Clone)]
struct TabDrag {
    id: String,
    endpoint: String,
    label: String,
}

impl Desktop {
    pub(super) fn visible_workspace_tabs(&self, workspace: &str) -> Vec<String> {
        workspace_tabs::visible_ids(
            &self.state,
            &self.open_tabs,
            &self.settings.host(),
            workspace,
        )
    }

    pub(super) fn reconcile_workspace_tab_order(&mut self) -> bool {
        let workspace = text(&self.current_agent(), "workspaceId").to_owned();
        let ids = self.visible_workspace_tabs(&workspace);
        workspace_tabs::remember_order(self.settings.host_mut(), &ids)
    }

    pub(super) fn tabs_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let current = self.current_agent();
        let visible_ids = self.visible_workspace_tabs(text(&current, "workspaceId"));
        if visible_ids.is_empty()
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
            .border_color(rgb(colors.border).alpha(if self.wallpaper.is_some() {
                0.3
            } else {
                0.65
            }))
            .px_3()
            .gap_1();
        let view = cx.entity().downgrade();
        for id in &visible_ids {
            let title = self
                .state
                .agents
                .iter()
                .find(|a| text(a, "id") == id)
                .map(|a| text(a, "title"))
                .filter(|s| !s.is_empty())
                .unwrap_or("会话");
            let active = *id == self.state.active_agent && self.active_fork_draft.is_none();
            let running = self
                .state
                .agents
                .iter()
                .find(|a| text(a, "id") == id)
                .is_some_and(|a| matches!(text(a, "status"), "running" | "initializing"));
            let select = id.clone();
            let close = id.clone();
            let drop_id = id.clone();
            let drag = TabDrag {
                id: id.clone(),
                endpoint: self.settings.endpoint.clone(),
                label: short_title(title, 20),
            };
            let menu_id = id.clone();
            let menu_view = view.clone();
            let menu_ids = visible_ids.clone();
            let tab_group = SharedString::from(format!("tab-group-{id}"));
            tabs = tabs.child(
                div()
                    .id(SharedString::from(format!("tab-slot-{id}")))
                    .group(tab_group.clone())
                    .flex_none()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .when(active, |r| {
                        r.bg(self.surface(colors.hover, 0.45))
                            .border_1()
                            .border_color(rgb(colors.border).alpha(0.4))
                    })
                    .drag_over::<TabDrag>(move |style, _, _, _| {
                        style.border_l_2().border_color(rgb(colors.green))
                    })
                    .on_drag(drag, |drag, _, _, cx| {
                        let label = drag.label.clone();
                        cx.new(move |_| TabDragPreview { label })
                    })
                    .on_drop(cx.listener(move |this, dragged: &TabDrag, _, cx| {
                        if dragged.endpoint != this.settings.endpoint || dragged.id == drop_id {
                            return;
                        }
                        this.reorder_tab(&dragged.id, &drop_id, cx);
                    }))
                    .context_menu(move |menu, _, _| {
                        let v_close = menu_view.clone();
                        let id_close = menu_id.clone();
                        let v_others = menu_view.clone();
                        let id_others = menu_id.clone();
                        let v_right = menu_view.clone();
                        let id_right = menu_id.clone();
                        let v_reopen = menu_view.clone();
                        let pos = menu_ids.iter().position(|x| x == &menu_id).unwrap_or(0);
                        let has_others = menu_ids.len() > 1;
                        let has_right = pos + 1 < menu_ids.len();
                        menu.item(PopupMenuItem::new("关闭标签页").on_click(move |_, _, cx| {
                            let _ = v_close.update(cx, |this, cx| this.close_tab(&id_close, cx));
                        }))
                        .item(
                            PopupMenuItem::new("关闭其他标签页")
                                .disabled(!has_others)
                                .on_click(move |_, _, cx| {
                                    let _ = v_others.update(cx, |this, cx| {
                                        this.close_other_tabs(&id_others, cx)
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("关闭右侧标签页")
                                .disabled(!has_right)
                                .on_click(move |_, _, cx| {
                                    let _ = v_right.update(cx, |this, cx| {
                                        this.close_tabs_to_right(&id_right, cx)
                                    });
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("恢复关闭的标签页").on_click(
                                move |_, window, cx| {
                                    let _ = v_reopen
                                        .update(cx, |this, cx| this.reopen_closed_tab(window, cx));
                                },
                            ),
                        )
                    })
                    .when(running, |r| {
                        r.child(
                            div()
                                .size(px(6.))
                                .mr_1()
                                .rounded_full()
                                .bg(rgb(colors.info)),
                        )
                    })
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
                            .label(short_title(title, 20))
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
                            .tooltip("关闭标签页，不停止任务 (Ctrl+W)")
                            .ghost()
                            .small()
                            .invisible()
                            .group_hover(tab_group, |s| s.visible())
                            .disabled(self.state.busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_tab(&close, cx);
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
                .tooltip("在当前工作区新建会话 (Ctrl+T)")
                .accessibility_label("在当前工作区新建会话")
                .disabled(!self.state.ready || self.state.busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.new_workspace_hint = this.current_agent()["workspaceId"]
                        .as_str()
                        .map(str::to_string);
                    this.open_surface(DialogKind::New, window, cx);
                })),
        );
        tabs.into_any_element()
    }
    fn reorder_tab(&mut self, from_id: &str, to_id: &str, cx: &mut Context<Self>) {
        let workspace = text(&self.current_agent(), "workspaceId").to_owned();
        let visible = self.visible_workspace_tabs(&workspace);
        if workspace_tabs::reorder(self.settings.host_mut(), &visible, from_id, to_id) {
            self.save_settings_async();
            cx.notify();
        }
    }
    pub(super) fn close_other_tabs(&mut self, keep_id: &str, cx: &mut Context<Self>) {
        let workspace = self
            .state
            .agents
            .iter()
            .find(|a| text(a, "id") == keep_id)
            .map(|a| a["workspaceId"].clone())
            .unwrap_or(Value::Null);
        let to_close = self
            .visible_workspace_tabs(workspace.as_str().unwrap_or_default())
            .into_iter()
            .filter(|id| id != keep_id)
            .collect::<Vec<_>>();
        let previous_len = self.open_tabs.len();
        for id in to_close {
            self.record_closed_tab(&id);
            self.open_tabs.retain(|t| t != &id);
        }
        self.settings.host_mut().open_tabs = self.open_tabs.clone();
        self.save_settings_async();
        if previous_len != self.open_tabs.len() {
            self.sync_open_tabs();
        }
        if self.state.active_agent != keep_id {
            self.dispatch(Command::Open(keep_id.to_string()), cx);
        }
        cx.notify();
    }
    pub(super) fn close_tabs_to_right(&mut self, from_id: &str, cx: &mut Context<Self>) {
        let workspace = self
            .state
            .agents
            .iter()
            .find(|a| text(a, "id") == from_id)
            .map(|a| a["workspaceId"].clone())
            .unwrap_or(Value::Null);
        let visible = self.visible_workspace_tabs(workspace.as_str().unwrap_or_default());
        let Some(pos) = visible.iter().position(|id| id == from_id) else {
            return;
        };
        let to_close: Vec<String> = visible.into_iter().skip(pos + 1).collect();
        if to_close.is_empty() {
            return;
        }
        let closing_active = to_close.iter().any(|id| id == &self.state.active_agent);
        let previous_len = self.open_tabs.len();
        for id in to_close {
            self.record_closed_tab(&id);
            self.open_tabs.retain(|t| t != &id);
        }
        self.settings.host_mut().open_tabs = self.open_tabs.clone();
        self.save_settings_async();
        if previous_len != self.open_tabs.len() {
            self.sync_open_tabs();
        }
        if closing_active {
            self.dispatch(Command::Open(from_id.to_string()), cx);
        }
        cx.notify();
    }
    fn record_closed_tab(&mut self, target: &str) {
        workspace_tabs::dismiss(self.settings.host_mut(), target);
        self.closed_tabs.retain(|id| id != target);
        self.closed_tabs.push(target.to_string());
        if self.closed_tabs.len() > 20 {
            self.closed_tabs.remove(0);
        }
    }
    pub(super) fn close_tab(&mut self, target: &str, cx: &mut Context<Self>) {
        if self.state.busy || target.is_empty() {
            return;
        }
        let workspace = self
            .state
            .agents
            .iter()
            .find(|a| text(a, "id") == target)
            .map(|a| text(a, "workspaceId"))
            .unwrap_or_default()
            .to_owned();
        let visible = self.visible_workspace_tabs(&workspace);
        let Some(index) = visible.iter().position(|id| id == target) else {
            return;
        };
        self.record_closed_tab(target);
        let previous_len = self.open_tabs.len();
        self.open_tabs.retain(|id| id != target);
        self.settings.host_mut().open_tabs = self.open_tabs.clone();
        self.save_settings_async();
        if previous_len != self.open_tabs.len() {
            self.sync_open_tabs();
        }
        if self.state.active_agent == target && self.active_fork_draft.is_none() {
            let remaining = self.visible_workspace_tabs(&workspace);
            let same_workspace = remaining
                .get(index.min(remaining.len().saturating_sub(1)))
                .cloned();
            if let Some(id) = same_workspace.or_else(|| {
                self.open_tabs
                    .get(index.min(self.open_tabs.len().saturating_sub(1)))
                    .cloned()
            }) {
                self.dispatch(Command::Open(id), cx);
            } else {
                self.dispatch(Command::CloseView, cx);
            }
        }
        cx.notify();
    }
    pub(super) fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.ready || (self.state.busy && !self.state.view_loading) {
            return;
        }
        loop {
            let restored = self.closed_tabs.pop().or_else(|| {
                let prefs = self.settings.host();
                let workspace = text(&self.current_agent(), "workspaceId").to_owned();
                workspace_tabs::restore_candidate(&self.state, &prefs, &workspace)
            });
            let Some(id) = restored else {
                return;
            };
            if self.state.agents.iter().any(|a| text(a, "id") == id) {
                workspace_tabs::explicitly_open(self.settings.host_mut(), &id);
                if !self.open_tabs.contains(&id) {
                    self.open_tabs.push(id.clone());
                    self.settings.host_mut().open_tabs = self.open_tabs.clone();
                    self.sync_open_tabs();
                }
                self.save_settings_async();
                if self.active_fork_draft.is_some() {
                    self.leave_fork_draft(window, cx);
                }
                self.dispatch(Command::Open(id), cx);
                cx.notify();
                return;
            }
        }
    }
}

struct TabDragPreview {
    label: String,
}

impl Render for TabDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = *palette(cx);
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.surface).alpha(0.95))
            .text_xs()
            .text_color(rgb(colors.text))
            .child(self.label.clone())
    }
}

fn short_title(title: &str, length: usize) -> String {
    if title.chars().count() > length {
        let visible = length.saturating_sub(1);
        format!("{}…", title.chars().take(visible).collect::<String>())
    } else {
        title.into()
    }
}

#[cfg(test)]
mod tests {
    use super::short_title;

    #[test]
    fn tab_title_is_limited_to_max_characters() {
        assert_eq!(short_title("abcdefghijk", 8), "abcdefg…");
        assert_eq!(
            short_title("上海言溯信息科技有限公司", 8),
            "上海言溯信息科…"
        );
        assert_eq!(short_title("短标题", 8), "短标题");
        assert_eq!(
            short_title("12345678901234567890", 20),
            "12345678901234567890"
        );
    }
}
