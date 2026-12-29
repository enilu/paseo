use super::*;
use chrome::tool;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::spinner::Spinner;
use navigation::{Kind, Row};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

fn pull_request_checks(pull_request: &Value) -> &str {
    if let Some(checks) = pull_request["checks"]
        .as_array()
        .filter(|checks| !checks.is_empty())
    {
        if checks.iter().any(|check| check["status"] == "failure") {
            return "failure";
        }
        if checks
            .iter()
            .any(|check| !matches!(text(check, "status"), "success" | "skipped" | "cancelled"))
        {
            return "pending";
        }
        return "success";
    }
    text(pull_request, "checksStatus")
}

fn workspace_metadata(
    colors: Palette,
    workspace: &Value,
    show_branch: bool,
) -> (Option<String>, Option<(&'static str, u32)>) {
    let branch = show_branch
        .then(|| text(&workspace["gitRuntime"], "currentBranch").to_owned())
        .filter(|branch| !branch.is_empty());
    let checks = match pull_request_checks(&workspace["githubRuntime"]["pullRequest"]) {
        "success" => Some(("PR 通过", status_color(colors, "attention"))),
        "failure" => Some(("PR 失败", status_color(colors, "failed"))),
        "pending" => Some(("PR 检查中", status_color(colors, "needs_input"))),
        _ => None,
    };
    (branch, checks)
}

fn initial(title: &str) -> String {
    let title: String = title.trim().nfc().collect();
    let first = title.graphemes(true).next().unwrap_or("?");
    if first.len() == 1 && first.as_bytes()[0].is_ascii_alphabetic() {
        first.to_uppercase()
    } else {
        first.into()
    }
}
fn status_color(colors: Palette, bucket: &str) -> u32 {
    match bucket {
        "needs_input" => colors.attention,
        "failed" => colors.danger,
        "running" => colors.info,
        "attention" => colors.success,
        _ => colors.subtle,
    }
}
pub(super) fn nav_label(colors: Palette, icon: Icon, label: &'static str) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(icon.size(px(16.)).text_color(rgb(colors.muted)))
        .child(label)
        .into_any_element()
}
fn identity(colors: Palette, row: &Row) -> AnyElement {
    let mut icon = div()
        .relative()
        .size(px(16.))
        .flex_none()
        .rounded(px(4.))
        .bg(rgb(navigation::identity_color(&row.id)))
        .flex()
        .items_center()
        .justify_center()
        .text_size(rems(10. / 14.))
        .text_color(rgb(0xffffff))
        .child(initial(&row.title));
    if !row.status.is_empty() && row.status != "done" {
        let badge = div()
            .absolute()
            .right(px(-3.))
            .bottom(px(-3.))
            .size(px(12.))
            .rounded_full()
            .border_2()
            .border_color(rgb(colors.sidebar));
        icon = icon.child(if row.status == "running" {
            badge.border_0().bg(rgb(colors.sidebar)).child(
                Spinner::new()
                    .with_size(px(12.))
                    .color(rgb(status_color(colors, &row.status)).into()),
            )
        } else if row.status == "needs_input" {
            badge.border_0().bg(rgb(colors.sidebar)).child(
                Icon::new(IconName::CircleAlert)
                    .size(px(12.))
                    .text_color(rgb(status_color(colors, &row.status))),
            )
        } else {
            badge.bg(rgb(status_color(colors, &row.status)))
        });
    }
    icon.into_any_element()
}
impl Desktop {
    pub(super) fn start_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_workspace_draft(window, cx);
    }
    pub(super) fn usage_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let mut row = div()
            .id("sidebar-usage")
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .px_3()
            .py(px(7.))
            .border_t_1()
            .border_color(rgb(colors.border).alpha(0.35))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_2()
            .gap_y_1()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_surface(DialogKind::Usage, window, cx);
            }));
        if self.state.usage.sources.is_empty() {
            return row
                .child(
                    Icon::new(IconName::Network)
                        .size(px(14.))
                        .text_color(rgb(colors.muted)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(colors.muted))
                        .child("使用情况"),
                )
                .into_any_element();
        }
        let total_windows: usize = self
            .state
            .usage
            .sources
            .iter()
            .flat_map(|source| source.windows.iter())
            .filter(|window| {
                window.used_pct.is_some()
                    && ![window.short_label.as_str(), window.label.as_str()]
                        .iter()
                        .any(|value| value.to_ascii_lowercase().contains("rolling"))
            })
            .count();
        let compact = total_windows >= 3;
        for source in &self.state.usage.sources {
            if source.has_error && source.windows.is_empty() {
                let (icon, color) = if source.needs_manual_refresh {
                    (IconName::Network, colors.muted)
                } else {
                    (IconName::CircleAlert, colors.error)
                };
                let tip = if source.error_message.is_empty() {
                    source.label.clone()
                } else {
                    format!("{}：{}", source.label, source.error_message)
                };
                let mut badge = div()
                    .id(SharedString::from(format!("usage-err-{}", source.id)))
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_none()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .child(Icon::new(icon).size(px(12.)).text_color(rgb(color)));
                if total_windows == 0 {
                    badge = badge.child(
                        div()
                            .text_xs()
                            .text_color(rgb(colors.muted))
                            .max_w(px(120.))
                            .truncate()
                            .child(source.label.clone()),
                    );
                }
                row = row.child(badge);
                continue;
            }
            for (window_index, window) in source.windows.iter().enumerate() {
                if [window.short_label.as_str(), window.label.as_str()]
                    .iter()
                    .any(|value| value.to_ascii_lowercase().contains("rolling"))
                {
                    continue;
                }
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
                let full_label = if window.short_label.is_empty() {
                    window.label.clone()
                } else {
                    window.short_label.clone()
                };
                let display_label = compact_usage_window_label(&full_label, compact);
                let indicator: AnyElement = if compact {
                    div()
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgb(tone))
                        .into_any_element()
                } else {
                    div()
                        .w(px(28.))
                        .h(px(4.))
                        .rounded_full()
                        .bg(rgb(colors.hover))
                        .overflow_hidden()
                        .child(
                            div()
                                .w(relative((clamped as f32) / 100.0))
                                .h_full()
                                .rounded_full()
                                .bg(rgb(tone)),
                        )
                        .into_any_element()
                };
                row = row.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .id(SharedString::from(format!(
                            "usage-{}-{}",
                            source.id, window_index
                        )))
                        .tooltip({
                            let source_label = source.label.clone();
                            let window_label = if full_label.is_empty() {
                                String::new()
                            } else {
                                format!(" · {}", full_label)
                            };
                            move |window, cx| {
                                let text =
                                    format!("{}：{:.0}%{}", source_label, percent, window_label);
                                gpui_kit::component::tooltip::Tooltip::new(text).build(window, cx)
                            }
                        })
                        .child(indicator)
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(colors.muted))
                                .flex_none()
                                .child(format!(
                                    "{:.0}%{}",
                                    percent,
                                    if display_label.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" {}", display_label)
                                    }
                                )),
                        ),
                );
            }
        }
        row.into_any_element()
    }
    pub(super) fn sidebar_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let prefs = self.settings.host();
        let rows = self.visible_sidebar(cx);
        let count = rows.len();
        let view = cx.entity().downgrade();
        let display_view = view.clone();
        let sidebar_width = self.settings.normalized_sidebar_width();
        let sidebar_body = div()
            .w(px(sidebar_width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(colors.sidebar).alpha(
                self.settings
                    .appearance
                    .sidebar_overlay_opacity(self.wallpaper.is_some()),
            ))
            .child(
                div()
                    .px(px(8.))
                    .pt(px(8.))
                    .pb(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        Button::new("new-workspace")
                            .child(nav_label(colors, Icon::new(IconName::Plus), "新建工作区"))
                            .accessibility_label("新建工作区")
                            .ghost()
                            .h(px(28.))
                            .w_full()
                            .justify_start()
                            .disabled(!self.state.ready)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.start_workspace(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("search-sidebar")
                            .child(nav_label(colors, Icon::new(IconName::Search), "搜索"))
                            .accessibility_label("搜索")
                            .ghost()
                            .h(px(28.))
                            .w_full()
                            .justify_start()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.search_visible = !this.search_visible;
                                if this.search_visible {
                                    this.search.update(cx, |s, cx| s.focus(window, cx));
                                } else {
                                    this.search.update(cx, |s, cx| s.set_value("", window, cx));
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("archived-sidebar")
                            .child(nav_label(
                                colors,
                                Icon::new(gpui_kit::assets::IconName::Archive),
                                "已归档会话",
                            ))
                            .accessibility_label("已归档会话")
                            .ghost()
                            .h(px(28.))
                            .w_full()
                            .justify_start()
                            .when(self.show_archived, |b| b.bg(rgb(colors.hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_archived = !this.show_archived;
                                cx.notify();
                            })),
                    )
                    .child(
                        div().flex().justify_end().child(
                            Button::new("sidebar-display")
                                .ghost()
                                .small()
                                .label("显示选项")
                                .icon(gpui_kit::assets::IconName::Settings2)
                                .accessibility_label("侧栏显示选项")
                                .dropdown_menu_with_anchor(
                                    Anchor::BottomRight,
                                    move |menu, _, _| {
                                        let mut menu = menu.label("分组方式");
                                        for mode in crate::config::SidebarGrouping::ALL {
                                            let view = display_view.clone();
                                            menu = menu.item(
                                                PopupMenuItem::new(mode.label())
                                                    .checked(prefs.sidebar_grouping == mode)
                                                    .on_click(move |_, _, cx| {
                                                        let _ = view.update(cx, |this, cx| {
                                                            this.settings
                                                                .host_mut()
                                                                .sidebar_grouping = mode;
                                                            this.save_settings_async();
                                                            cx.notify();
                                                        });
                                                    }),
                                            );
                                        }
                                        let view = display_view.clone();
                                        menu.separator().item(
                                            PopupMenuItem::new("显示分支")
                                                .checked(prefs.sidebar_show_branch)
                                                .on_click(move |_, _, cx| {
                                                    let _ = view.update(cx, |this, cx| {
                                                        let prefs = this.settings.host_mut();
                                                        prefs.sidebar_show_branch =
                                                            !prefs.sidebar_show_branch;
                                                        this.save_settings_async();
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                    },
                                ),
                        ),
                    )
                    .when(self.search_visible, |r| {
                        r.child(
                            Input::new(&self.search)
                                .prefix(Icon::new(IconName::Search).size_4())
                                .cleanable(true),
                        )
                    }),
            )
            .child(
                uniform_list("workspace-sidebar", count, move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        range
                            .map(|index| this.sidebar_row(rows[index].clone(), cx))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
                })
                .track_scroll(&self.sidebar_scroll)
                .on_drag_move(cx.listener(
                    |this, event: &DragMoveEvent<pinned_order::PinnedDrag>, _, cx| {
                        if event.drag(cx).endpoint != this.settings.endpoint {
                            return;
                        }
                        this.pinned_drag_bounds = Some(event.bounds);
                        this.update_pinned_drag(event.event.position, cx);
                    },
                ))
                .on_drag_move(cx.listener(
                    |this, event: &DragMoveEvent<pinned_order::ProjectDrag>, _, cx| {
                        if event.drag(cx).endpoint != this.settings.endpoint {
                            return;
                        }
                        this.project_drag_bounds = Some(event.bounds);
                        this.update_project_drag(event.event.position, cx);
                    },
                ))
                .flex_1()
                .min_h_0()
                .px_2(),
            )
            .when(
                self.state.can_undo_workspace_archive && self.state.archived_workspace.is_some(),
                |r| {
                    r.child(
                        div()
                            .mx_2()
                            .mb_2()
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(colors.border))
                            .bg(rgb(colors.hover))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(colors.text))
                                    .child("已归档会话"),
                            )
                            .child(
                                Button::new("undo-sidebar-archive")
                                    .label("撤销")
                                    .accessibility_label("撤销归档")
                                    .ghost()
                                    .small()
                                    .disabled(self.state.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(id) = this.state.archived_workspace.clone() {
                                            this.dispatch(Command::UndoWorkspaceArchive(id), cx);
                                        }
                                    })),
                            ),
                    )
                },
            )
            .when(self.state.ready, |column| column.child(self.usage_bar(cx)))
            .child(
                div()
                    .h(px(44.))
                    .px_3()
                    .border_t_1()
                    .border_color(rgb(colors.border).alpha(0.5))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        tool("add-project", IconName::Folder, "添加项目")
                            .disabled(
                                !self.state.ready || self.state.busy || !self.state.can_add_project,
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_surface(DialogKind::AddProject, window, cx)
                            })),
                    )
                    .child(
                        tool("connection-settings", IconName::Network, "连接设置").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.settings_section = SettingsSection::Connection;
                                this.settings_page = true;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(rgb(colors.muted))
                            .child(if self.stress {
                                "离线预览"
                            } else if self.state.ready {
                                "已连接"
                            } else if self.state.status.starts_with("正在连接")
                                || self.state.status.starts_with("连接中断")
                            {
                                "连接中"
                            } else {
                                "未连接"
                            }),
                    )
                    .child(
                        tool("settings", IconName::Settings, "设置").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.settings_page = true;
                                window.blur(cx);
                                cx.notify();
                            },
                        )),
                    ),
            );
        div()
            .h_full()
            .flex_none()
            .flex()
            .child(sidebar_body)
            .child(
                div()
                    .id("sidebar-resize-handle")
                    .w(px(5.))
                    .h_full()
                    .flex_none()
                    .cursor_col_resize()
                    .border_r_1()
                    .border_color(
                        rgb(if self.sidebar_resizing {
                            colors.green
                        } else {
                            colors.border
                        })
                        .alpha(0.5),
                    )
                    .hover(|s| s.border_color(rgb(colors.green)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            if event.click_count >= 2 {
                                this.settings.sidebar_width = crate::config::DEFAULT_SIDEBAR_WIDTH;
                                this.sidebar_resizing = false;
                                if !this.temporary_connection {
                                    let _ = this.settings.save();
                                }
                            } else {
                                this.sidebar_resizing = true;
                            }
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }
    fn sidebar_row(&self, row: Row, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        if row.kind == Kind::Section {
            if row.id == "pinned" {
                let collapsed = self.settings.host().pinned_collapsed;
                return Button::new("toggle-pinned-section")
                    .ghost()
                    .w_full()
                    .h(px(36.))
                    .px_3()
                    .justify_start()
                    .accessibility_label(if collapsed {
                        "展开置顶会话"
                    } else {
                        "收起置顶会话"
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(rems(12. / 14.))
                            .text_color(rgb(colors.muted))
                            .child("已置顶")
                            .child(
                                Icon::new(if collapsed {
                                    IconName::ChevronRight
                                } else {
                                    IconName::ChevronDown
                                })
                                .size(px(12.)),
                            ),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        let collapsed = this.settings.host().pinned_collapsed;
                        this.settings.host_mut().pinned_collapsed = !collapsed;
                        if !this.temporary_connection
                            && let Err(error) = this.settings.save()
                        {
                            this.local_error = format!("折叠状态保存失败：{error}");
                        }
                        cx.notify();
                    }))
                    .into_any_element();
            }
            return div()
                .h(px(36.))
                .px_3()
                .flex()
                .items_center()
                .text_size(rems(12. / 14.))
                .text_color(rgb(colors.muted))
                .child(row.title)
                .into_any_element();
        }
        let kind = row.kind;
        let metadata = (kind == Kind::Workspace)
            .then(|| {
                self.state
                    .workspaces
                    .iter()
                    .find(|workspace| workspace["id"] == row.id)
            })
            .flatten();
        let (branch, checks) = metadata
            .map(|workspace| {
                workspace_metadata(colors, workspace, self.settings.host().sidebar_show_branch)
            })
            .unwrap_or_default();
        let hover_group = SharedString::from(format!("sidebar-hover-{}", row.id));
        let id = row.id.clone();
        let active = if kind == Kind::Workspace {
            self.current_agent()["workspaceId"] == row.id
        } else {
            kind == Kind::Agent && self.state.active_agent == row.id
        };
        let mut leading = div()
            .w(px(20.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center();
        if kind == Kind::Project {
            leading = leading.child(
                div()
                    .relative()
                    .size(px(20.))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .group_hover(hover_group.clone(), |r| r.opacity(0.))
                            .child(identity(colors, &row)),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .invisible()
                            .group_hover("sidebar-row", |r| r.visible())
                            .child(
                                Icon::new(if row.open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .size(px(14.))
                                .text_color(rgb(colors.muted)),
                            ),
                    ),
            );
        } else if kind == Kind::Workspace && row.pinned {
            leading = leading.child(identity(colors, &row));
        } else if kind == Kind::Workspace || kind == Kind::Agent {
            leading = leading.child(if row.status == "needs_input" {
                Icon::new(IconName::CircleAlert)
                    .size(px(14.))
                    .text_color(rgb(status_color(colors, &row.status)))
                    .into_any_element()
            } else if row.status == "running" {
                Spinner::new()
                    .with_size(px(12.))
                    .color(rgb(status_color(colors, &row.status)).into())
                    .into_any_element()
            } else {
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(rgb(if row.status == "done" || row.status.is_empty() {
                        colors.subtle
                    } else {
                        status_color(colors, &row.status)
                    }))
                    .into_any_element()
            });
        }
        let button = Button::new(SharedString::from(format!("sidebar-{kind:?}-{id}")))
            .ghost()
            .flex_1()
            .min_w_0()
            .h(px(34.))
            .px_2()
            .py_0()
            .justify_start()
            .accessibility_label(format!(
                "{} {}",
                if kind == Kind::Project {
                    "展开项目"
                } else {
                    "打开"
                },
                row.title
            ))
            .when(kind == Kind::Project || kind == Kind::Hint, |button| {
                button.tooltip(row.detail.clone())
            })
            .disabled(kind == Kind::Hint)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .min_w_0()
                    .child(leading)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(rems(1.))
                                    .line_height(rems(18. / 14.))
                                    .text_color(rgb(if active {
                                        colors.text
                                    } else {
                                        colors.muted
                                    }))
                                    .child(row.title.clone()),
                            )
                            .when_some(branch, |column, branch| {
                                column.child(
                                    div()
                                        .truncate()
                                        .text_size(rems(11. / 14.))
                                        .line_height(rems(12. / 14.))
                                        .text_color(rgb(colors.muted))
                                        .child(branch),
                                )
                            }),
                    )
                    .when_some(checks, |line, (label, color)| {
                        line.child(
                            div()
                                .flex_none()
                                .text_size(rems(11. / 14.))
                                .text_color(rgb(color))
                                .child(label),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                match kind {
                    Kind::Project => {
                        if !this.projects_open.remove(&id) {
                            this.projects_open.insert(id.clone());
                        }
                    }
                    Kind::Workspace => {
                        if this.current_agent()["workspaceId"] == id {
                            return;
                        }
                        let prefs = this.settings.host();
                        let remembered = prefs.workspace_agents.get(&id).cloned();
                        if let Some(agent) = this
                            .state
                            .agents
                            .iter()
                            .filter(|a| {
                                text(a, "workspaceId") == id
                                    && (this.show_archived == a["archivedAt"].is_string())
                            })
                            .max_by(|a, b| {
                                let hidden = &prefs.dismissed_tabs;
                                (!hidden.contains(text(a, "id")))
                                    .cmp(&(!hidden.contains(text(b, "id"))))
                                    .then(
                                        (remembered.as_deref() == Some(text(a, "id")))
                                            .cmp(&(remembered.as_deref() == Some(text(b, "id")))),
                                    )
                                    .then(text(a, "lastActivityAt").cmp(text(b, "lastActivityAt")))
                            })
                        {
                            let agent_id = text(agent, "id").to_string();
                            this.dispatch(Command::Open(agent_id), cx);
                        } else {
                            this.new_workspace_hint = Some(id.clone());
                            this.open_surface(DialogKind::New, window, cx);
                        }
                    }
                    Kind::Agent => this.dispatch(Command::Open(id.clone()), cx),
                    _ => {}
                }
                cx.notify();
            }));
        let editing = self
            .sidebar_rename
            .as_ref()
            .filter(|r| r.workspace_id == row.id);
        let main = if let Some(rename) = editing {
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .child(Input::new(&self.sidebar_name).disabled(rename.submitted.is_some()))
                .into_any_element()
        } else {
            button.into_any_element()
        };
        let mut item = div()
            .id(SharedString::from(format!("sidebar-row-{}", row.id)))
            .h(px(36.))
            .group(hover_group.clone())
            .relative()
            .w_full()
            .flex()
            .items_center()
            .rounded(px(8.))
            .when(active, |r| r.bg(rgb(colors.hover)))
            .pl(px(row.depth as f32 * 12.))
            .child(main);
        if (kind == Kind::Workspace || kind == Kind::Agent) && self.sidebar_rename.is_none() {
            let card_status = row.status.clone();
            let card_branch = if kind == Kind::Workspace {
                self.state
                    .workspaces
                    .iter()
                    .find(|w| text(w, "id") == row.id)
                    .map(|w| text(&w["gitRuntime"], "currentBranch").to_string())
                    .unwrap_or_default()
            } else {
                self.state
                    .agents
                    .iter()
                    .find(|a| text(a, "id") == row.id)
                    .map(|a| text(a, "cwd").to_string())
                    .unwrap_or_default()
            };
            let card_detail = row.detail.clone();
            let hover_id = row.id.clone();
            let hover_id_move = row.id.clone();
            let hover_title = row.title.clone();
            let hover_status = card_status.clone();
            let hover_branch = card_branch.clone();
            let hover_detail = card_detail.clone();
            item = item
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        // y is filled in by the move handler before paint settles;
                        // default to first-row height when the pointer barely moved.
                        let y = this
                            .hover_card
                            .as_ref()
                            .filter(|c| c.row_id == hover_id)
                            .map(|c| c.y)
                            .unwrap_or(120.0);
                        this.hover_card = Some(super::HoverSummaryCard {
                            row_id: hover_id.clone(),
                            y,
                            title: hover_title.clone(),
                            status: hover_status.clone(),
                            branch: hover_branch.clone(),
                            detail: hover_detail.clone(),
                        });
                    } else if this
                        .hover_card
                        .as_ref()
                        .is_some_and(|c| c.row_id == hover_id)
                    {
                        this.hover_card = None;
                    }
                    cx.notify();
                }))
                .on_mouse_move(
                    cx.listener(move |this, event: &gpui::MouseMoveEvent, _, _cx| {
                        if let Some(card) = this.hover_card.as_mut()
                            && card.row_id == hover_id_move
                        {
                            card.y = event.position.y.as_f32();
                        }
                    }),
                );
        }
        if kind == Kind::Project && row.id != "unassigned" && !row.detail.is_empty() {
            let project = row.id.clone();
            item = item.child(
                tool(
                    SharedString::from(format!("project-new-{}", row.id)),
                    IconName::Plus,
                    "新建会话",
                )
                .accessibility_label(format!("在项目 {} 新建会话", row.title))
                .disabled(!self.state.ready || self.state.busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.new_project_task(&project, window, cx)
                })),
            );
        }
        if kind == Kind::Project && row.id != "unassigned" && self.sidebar_rename.is_none() {
            let view = cx.entity().downgrade();
            let target_id = row.id.clone();
            let drag = pinned_order::ProjectDrag {
                id: row.id.clone(),
                endpoint: self.settings.endpoint.clone(),
                title: row.title.clone(),
            };
            item = item
                .relative()
                .on_drag(drag, move |drag, _, window, cx| {
                    let _ = view.update(cx, |this, cx| this.begin_project_drag(window, cx));
                    cx.new(|_| drag.clone())
                })
                .on_drop(
                    cx.listener(move |this, drag: &pinned_order::ProjectDrag, _, cx| {
                        this.drop_project(drag, &target_id, cx)
                    }),
                );
            if let Some((id, before)) = &self.project_drop_target
                && id == &row.id
            {
                item = item.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(rgb(colors.green))
                        .when(*before, |line| line.top_0())
                        .when(!*before, |line| line.bottom_0()),
                );
            }
        }
        if kind == Kind::Workspace {
            if row.pinned && self.sidebar_rename.is_none() {
                let view = cx.entity().downgrade();
                let target_id = row.id.clone();
                let drag = pinned_order::PinnedDrag {
                    id: row.id.clone(),
                    endpoint: self.settings.endpoint.clone(),
                    title: row.title.clone(),
                };
                item = item
                    .relative()
                    .on_drag(drag, move |drag, _, window, cx| {
                        let _ = view.update(cx, |this, cx| this.begin_pinned_drag(window, cx));
                        cx.new(|_| drag.clone())
                    })
                    .on_drop(
                        cx.listener(move |this, drag: &pinned_order::PinnedDrag, _, cx| {
                            this.drop_pinned(drag, &target_id, cx)
                        }),
                    );
                if let Some((id, before)) = &self.pinned_drop_target
                    && id == &row.id
                {
                    item = item.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(rgb(colors.green))
                            .when(*before, |line| line.top_0())
                            .when(!*before, |line| line.bottom_0()),
                    );
                }
            }
            let view = cx.entity().downgrade();
            let target = row.clone();
            let context_target = row.clone();
            let can_unread = self.state.can_mark_unread;
            let enabled = self.state.ready && !self.state.busy;
            let branch = self
                .state
                .workspaces
                .iter()
                .find(|w| text(w, "id") == row.id)
                .map(|w| text(&w["gitRuntime"], "currentBranch").to_string())
                .unwrap_or_default();
            let context_branch = branch.clone();
            let open_id = row.id.clone();
            let cancel_id = row.id.clone();
            let context_view = view.clone();
            item = item.child(
                tool(
                    SharedString::from(format!(
                        "workspace-menu-{}-{}",
                        row.id, self.sidebar_menu_generation
                    )),
                    IconName::Ellipsis,
                    "会话操作",
                )
                .accessibility_label(format!("会话操作 {}", row.title))
                .disabled(!self.state.ready || self.state.busy)
                .when(
                    self.sidebar_menu_open.as_deref() != Some(row.id.as_str()),
                    |b| {
                        b.invisible()
                            .group_hover(hover_group.clone(), |r| r.visible())
                    },
                )
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    sidebar_actions::workspace_menu(
                        menu,
                        view.clone(),
                        target.clone(),
                        can_unread,
                        branch.clone(),
                        enabled,
                    )
                })
                .on_open_change({
                    let view = cx.entity().downgrade();
                    move |open, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if *open {
                                this.sidebar_menu_open = Some(open_id.clone());
                            } else if this.sidebar_menu_open.as_deref() == Some(open_id.as_str()) {
                                this.sidebar_menu_open = None;
                            }
                            cx.notify();
                        });
                    }
                }),
            );
            item = item.on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape"
                    && this
                        .sidebar_rename
                        .as_ref()
                        .is_some_and(|r| r.workspace_id == cancel_id && r.submitted.is_none())
                {
                    this.sidebar_rename = None;
                    window.blur(cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
            return item
                .context_menu(move |menu, _, _| {
                    sidebar_actions::workspace_menu(
                        menu,
                        context_view.clone(),
                        context_target.clone(),
                        can_unread,
                        context_branch.clone(),
                        enabled,
                    )
                })
                .into_any_element();
        }
        item.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::initial;
    use paseo_native_protocol::json;
    #[test]
    fn hiding_the_branch_keeps_pr_checks_visible_and_non_git_rows_stay_clean() {
        for (status, label) in [
            ("success", "PR 通过"),
            ("failure", "PR 失败"),
            ("pending", "PR 检查中"),
        ] {
            let workspace = json!({"gitRuntime":{"currentBranch":"feature/long-name"},"githubRuntime":{"pullRequest":{"checksStatus":status}}});
            let hidden = super::workspace_metadata(
                paseo_native_client::colors::Palette::for_theme(
                    paseo_native_client::appearance::ThemeChoice::Dark,
                ),
                &workspace,
                false,
            );
            let shown = super::workspace_metadata(
                paseo_native_client::colors::Palette::for_theme(
                    paseo_native_client::appearance::ThemeChoice::Dark,
                ),
                &workspace,
                true,
            );
            assert_eq!(hidden.0, None);
            assert_eq!(shown.0.as_deref(), Some("feature/long-name"));
            assert_eq!(hidden.1, shown.1);
            assert_eq!(hidden.1.unwrap().0, label);
        }
        assert_eq!(
            super::workspace_metadata(
                paseo_native_client::colors::Palette::for_theme(
                    paseo_native_client::appearance::ThemeChoice::Dark
                ),
                &json!({}),
                true
            ),
            (None, None)
        );
    }
    #[test]
    fn detailed_pr_checks_outrank_the_summary() {
        assert_eq!(
            super::pull_request_checks(
                &json!({"checks":[{"status":"pending"},{"status":"failure"}]})
            ),
            "failure"
        );
        assert_eq!(
            super::pull_request_checks(
                &json!({"checks":[{"status":"success"},{"status":"pending"}],"checksStatus":"success"})
            ),
            "pending"
        );
        assert_eq!(
            super::pull_request_checks(&json!({"checks":[],"checksStatus":"success"})),
            "success"
        );
    }

    #[test]
    fn initials_preserve_graphemes() {
        assert_eq!(initial(" paseo"), "P");
        assert_eq!(initial("看板"), "看");
        assert_eq!(initial("👩‍💻 work"), "👩‍💻");
        assert_eq!(initial(""), "?");
    }

    #[test]
    fn compact_usage_window_label_shortens_verbose_labels() {
        assert_eq!(
            super::compact_usage_window_label("Claude and GPT wk", true),
            "Claude wk"
        );
        assert_eq!(
            super::compact_usage_window_label("Gemini wk", true),
            "Gemini wk"
        );
        assert_eq!(super::compact_usage_window_label("wk", true), "wk");
        assert_eq!(
            super::compact_usage_window_label("Claude and GPT wk", false),
            "Claude and GPT wk"
        );
    }
}

fn compact_usage_window_label(label: &str, compact: bool) -> String {
    let trimmed = label.trim();
    if !compact || trimmed.len() <= 10 {
        return trimmed.to_string();
    }
    let shortened = trimmed.replace(" and GPT", "");
    if shortened.len() <= 12 {
        return shortened;
    }
    shortened
        .split_whitespace()
        .last()
        .unwrap_or(trimmed)
        .to_string()
}
