use super::*;
use gpui_kit::component::{label::Label, menu::PopupMenu};
use navigation::Row;

pub(super) struct RenameState {
    pub workspace_id: String,
    pub original: String,
    pub submitted: Option<String>,
}
#[derive(Clone, Copy)]
enum Action {
    CopyPath,
    CopyBranch,
    CopyId,
    OpenDir,
    Rename,
    Read,
    Unread,
    Pin,
    Archive,
}

fn menu_item(
    label: &str,
    view: &WeakEntity<Desktop>,
    row: &Row,
    action: Action,
    branch: &str,
) -> PopupMenuItem {
    let view = view.clone();
    let row = row.clone();
    let branch = branch.to_string();
    let icon = match action {
        Action::CopyPath | Action::CopyBranch | Action::CopyId => gpui_kit::assets::IconName::Copy,
        Action::OpenDir => gpui_kit::assets::IconName::Folder,
        Action::Rename => gpui_kit::assets::IconName::Pencil,
        Action::Read => gpui_kit::assets::IconName::Check,
        Action::Unread => gpui_kit::assets::IconName::Circle,
        Action::Pin => {
            if row.pinned {
                gpui_kit::assets::IconName::PinOff
            } else {
                gpui_kit::assets::IconName::Pin
            }
        }
        Action::Archive => gpui_kit::assets::IconName::Archive,
    };
    PopupMenuItem::new(label.to_string())
        .icon(Icon::new(icon))
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| {
                // A row can move to another virtual-list slot after these actions.
                // Give its next trigger fresh popup state before applying the mutation.
                if matches!(action, Action::Pin | Action::Archive | Action::Rename) {
                    this.sidebar_menu_generation += 1;
                    this.sidebar_menu_open = None;
                    cx.notify();
                }
                match action {
                    action
                        if !matches!(
                            action,
                            Action::CopyPath
                                | Action::CopyBranch
                                | Action::CopyId
                                | Action::OpenDir
                        ) && (!this.state.ready || this.state.busy) => {}
                    Action::CopyPath => {
                        cx.write_to_clipboard(ClipboardItem::new_string(row.detail.clone()))
                    }
                    Action::CopyBranch => {
                        cx.write_to_clipboard(ClipboardItem::new_string(branch.clone()))
                    }
                    Action::CopyId => {
                        cx.write_to_clipboard(ClipboardItem::new_string(row.id.clone()))
                    }
                    Action::OpenDir =>
                    {
                        #[cfg(target_os = "windows")]
                        if !row.detail.trim().is_empty() {
                            let _ = std::process::Command::new("explorer")
                                .arg(&row.detail)
                                .spawn();
                        }
                    }
                    Action::Rename => this.begin_sidebar_rename(&row, window, cx),
                    Action::Pin => this.dispatch(
                        Command::PinWorkspace {
                            workspace_id: row.id.clone(),
                            pinned: !row.pinned,
                        },
                        cx,
                    ),
                    Action::Read | Action::Unread => this.dispatch(
                        Command::WorkspaceRead {
                            workspace_id: row.id.clone(),
                            unread: matches!(action, Action::Unread),
                        },
                        cx,
                    ),
                    Action::Archive => {
                        this.sidebar_archive_target = this
                            .state
                            .workspaces
                            .iter()
                            .find(|w| text(w, "id") == row.id)
                            .cloned();
                        if this.sidebar_archive_target.is_some() {
                            this.sidebar_archive_pending = false;
                            this.open_surface(DialogKind::SidebarArchive, window, cx);
                        }
                    }
                }
            });
        })
}
pub(super) fn workspace_menu(
    mut menu: PopupMenu,
    view: WeakEntity<Desktop>,
    row: Row,
    can_unread: bool,
    branch: String,
    enabled: bool,
) -> PopupMenu {
    menu = menu.item(menu_item(
        "复制路径",
        &view,
        &row,
        Action::CopyPath,
        &branch,
    ));
    if !branch.is_empty() {
        menu = menu.item(menu_item(
            "复制分支名称",
            &view,
            &row,
            Action::CopyBranch,
            &branch,
        ));
    }
    menu = menu.item(menu_item(
        "复制会话/工作区 ID",
        &view,
        &row,
        Action::CopyId,
        &branch,
    ));
    if !row.detail.trim().is_empty() {
        menu = menu.item(menu_item(
            "在文件管理器中打开",
            &view,
            &row,
            Action::OpenDir,
            &branch,
        ));
    }
    menu = menu.item(menu_item("重命名", &view, &row, Action::Rename, &branch).disabled(!enabled));
    if matches!(row.status.as_str(), "attention" | "failed") {
        menu = menu
            .item(menu_item("标记为已读", &view, &row, Action::Read, &branch).disabled(!enabled));
    } else if can_unread && row.status == "done" {
        menu = menu
            .item(menu_item("标记为未读", &view, &row, Action::Unread, &branch).disabled(!enabled));
    }
    menu.item(
        menu_item(
            if row.pinned { "取消置顶" } else { "置顶" },
            &view,
            &row,
            Action::Pin,
            &branch,
        )
        .disabled(!enabled),
    )
    .separator()
    .item(menu_item("归档", &view, &row, Action::Archive, &branch).disabled(!enabled))
}
impl Desktop {
    fn begin_sidebar_rename(&mut self, row: &Row, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_name
            .update(cx, |s, cx| s.set_value(row.title.clone(), window, cx));
        self.sidebar_rename = Some(RenameState {
            workspace_id: row.id.clone(),
            original: row.title.clone(),
            submitted: None,
        });
        let view = cx.entity().downgrade();
        let id = row.id.clone();
        window.defer(cx, move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                if this
                    .sidebar_rename
                    .as_ref()
                    .is_some_and(|r| r.workspace_id == id)
                {
                    this.sidebar_name.update(cx, |s, cx| {
                        s.focus(window, cx);
                    });
                }
            });
        });
        cx.notify();
    }
    pub(super) fn commit_sidebar_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = &self.sidebar_rename else {
            return;
        };
        if rename.submitted.is_some() || !self.state.ready || self.state.busy {
            return;
        }
        let value = self.sidebar_name.read(cx).value().trim().to_string();
        if value.is_empty() || value == rename.original {
            self.sidebar_rename = None;
            cx.notify();
            return;
        }
        let id = rename.workspace_id.clone();
        if let Some(rename) = &mut self.sidebar_rename {
            rename.submitted = Some(value.clone());
        }
        self.dispatch(
            Command::WorkspaceTitle {
                workspace_id: id,
                title: value,
            },
            cx,
        );
        if !self.state.busy
            && let Some(rename) = &mut self.sidebar_rename
        {
            rename.submitted = None;
        }
        cx.notify();
    }
    pub(super) fn receive_sidebar_actions(
        &mut self,
        state: &Snapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(rename) = &mut self.sidebar_rename {
            let target = state
                .workspaces
                .iter()
                .find(|w| text(w, "id") == rename.workspace_id);
            if !state.busy && rename.submitted.is_some() {
                if !state.error.is_empty() || !state.connected {
                    rename.submitted = None;
                } else if target.is_some_and(|w| w["title"].as_str() == rename.submitted.as_deref())
                {
                    self.sidebar_rename = None;
                }
            } else if target.is_none() {
                self.sidebar_rename = None;
            }
        }
        if self.sidebar_archive_pending && !state.busy {
            let target = self.sidebar_archive_target.as_ref().map(|w| text(w, "id"));
            if let Some(target) =
                target.filter(|id| state.archived_workspace.as_deref() == Some(*id))
            {
                let target = target.to_string();
                let archived = self
                    .state
                    .agents
                    .iter()
                    .filter(|a| text(a, "workspaceId") == target)
                    .map(|a| text(a, "id"))
                    .collect::<HashSet<_>>();
                self.open_tabs.retain(|id| !archived.contains(id.as_str()));
                self.settings.host_mut().workspace_agents.remove(&target);
                self.settings.host_mut().open_tabs = self.open_tabs.clone();
                if !self.temporary_connection
                    && let Err(error) = self.settings.save()
                {
                    self.local_error = error.to_string();
                }
                self.sidebar_archive_pending = false;
                self.sidebar_archive_target = None;
                if self
                    .active_dialog
                    .is_some_and(|(_, kind)| kind == DialogKind::SidebarArchive)
                {
                    self.close_surface(window, cx);
                }
                self.notice = "会话已归档".into();
            } else if !state.error.is_empty() || !state.connected {
                self.sidebar_archive_pending = false;
            }
        }
    }
    pub(super) fn sidebar_archive_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let target = self.sidebar_archive_target.clone().unwrap_or(Value::Null);
        let name = text(&target, "name");
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(Label::new(format!(
                "归档“{name}”？其中正在运行的任务会停止。"
            )))
            .when(target["workspaceKind"] == "worktree", |r| {
                r.child(
                    Label::new("归档还会清理独立工作目录。存在未保存改动时，主机会拒绝归档。")
                        .text_sm()
                        .text_color(rgb(MUTED)),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-sidebar-archive")
                            .label("取消")
                            .ghost()
                            .disabled(self.sidebar_archive_pending)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_surface(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("confirm-sidebar-archive")
                            .label(if self.sidebar_archive_pending {
                                "正在归档…"
                            } else {
                                "归档会话"
                            })
                            .accessibility_label("确认归档会话")
                            .primary()
                            .disabled(
                                !self.state.ready
                                    || self.state.busy
                                    || self.sidebar_archive_pending,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(target) = &this.sidebar_archive_target {
                                    let id = text(target, "id").to_string();
                                    this.dispatch(Command::ArchiveWorkspace(id), cx);
                                    this.sidebar_archive_pending = this.state.busy;
                                }
                            })),
                    ),
            )
            .into_any_element()
    }
}
