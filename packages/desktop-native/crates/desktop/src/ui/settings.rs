//! Settings is a view of the existing Desktop entity, not a second client/session.
//! Composer entities, history, list anchors and the network worker stay alive while it is shown.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SettingsSection {
    Connection,
    Appearance,
    Chat,
    Sharing,
    General,
    About,
}
impl SettingsSection {
    fn title(self) -> &'static str {
        match self {
            Self::Connection => "连接",
            Self::Appearance => "外观",
            Self::Chat => "聊天与面板",
            Self::Sharing => "分享",
            Self::General => "通用",
            Self::About => "关于",
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::Connection => "管理当前 daemon 的连接地址和认证。",
            Self::Appearance => "设置主题、字体、内容宽度，以及自定义背景与毛玻璃效果。",
            Self::Chat => "设置发送方式、聊天详细程度和提示词导航。",
            Self::Sharing => "为当前服务器保存分享服务地址。",
            Self::General => "启动恢复与本机偏好。",
            Self::About => "查看客户端版本和已验证的兼容范围。",
        }
    }
}

pub(super) fn setting_row(
    colors: Palette,
    label: &str,
    description: &str,
    control: impl IntoElement,
) -> AnyElement {
    div()
        .w_full()
        .py_4()
        .border_b_1()
        .border_color(rgb(colors.border).alpha(0.65))
        .flex()
        .items_center()
        .gap_5()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_size(rems(1.)).child(label.to_string()))
                .when(!description.is_empty(), |row| {
                    row.child(
                        div()
                            .text_size(rems(12. / 14.))
                            .text_color(rgb(colors.muted))
                            .child(description.to_string()),
                    )
                }),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}
impl Desktop {
    pub(super) fn settings_view(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = *palette(cx);
        let current = self.settings_section;
        let mut nav = div()
            .w(px(280.))
            .flex_none()
            .bg(rgb(colors.sidebar).alpha(
                self.settings
                    .appearance
                    .sidebar_overlay_opacity(self.wallpaper.is_some()),
            ))
            .border_r_1()
            .border_color(rgb(colors.border).alpha(0.65))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(56.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("back-to-conversation")
                            .icon(IconName::ArrowLeft)
                            .ghost()
                            .small()
                            .tooltip("返回会话")
                            .accessibility_label("返回会话")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.settings_page = false;
                                window.focus(&this.composer.read(cx).focus_handle(cx), cx);
                                cx.notify();
                            })),
                    )
                    .child(div().font_weight(FontWeight::MEDIUM).child("设置")),
            );
        for (id, section, icon) in [
            (
                "settings-general",
                SettingsSection::General,
                IconName::Settings2,
            ),
            (
                "settings-connection",
                SettingsSection::Connection,
                IconName::Network,
            ),
            (
                "settings-appearance",
                SettingsSection::Appearance,
                IconName::Palette,
            ),
            ("settings-chat", SettingsSection::Chat, IconName::PanelLeft),
            (
                "settings-sharing",
                SettingsSection::Sharing,
                IconName::ExternalLink,
            ),
            ("settings-about", SettingsSection::About, IconName::Info),
        ] {
            nav = nav.child(
                div().px_3().py_1().child(
                    Button::new(id)
                        .child(sidebar::nav_label(colors, Icon::new(icon), section.title()))
                        .accessibility_label(section.title())
                        .ghost()
                        .w_full()
                        .justify_start()
                        .when(current == section, |b| b.bg(rgb(colors.hover)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.settings_section = section;
                            this.notice.clear();
                            window.blur(cx);
                            cx.notify();
                        })),
                ),
            );
        }
        let mut body = div()
            .w_full()
            .max_w(px(760.))
            .mx_auto()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(rems(18. / 14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(current.title()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(colors.muted))
                    .mb_5()
                    .child(current.description()),
            );
        let error = if self.local_error.is_empty() {
            &self.state.error
        } else {
            &self.local_error
        };
        if !error.is_empty() {
            body = body.child(
                div()
                    .p_3()
                    .mb_3()
                    .rounded_md()
                    .bg(rgb(colors.error_surface))
                    .flex()
                    .gap_2()
                    .child(div().flex_1().text_sm().child(error.clone()))
                    .child(
                        Button::new("settings-dismiss-error")
                            .icon(IconName::Close)
                            .ghost()
                            .small()
                            .accessibility_label("关闭提示")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.local_error.clear();
                                this.state.error.clear();
                                cx.notify();
                            })),
                    ),
            );
        }
        if !self.notice.is_empty() {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(rgb(colors.green))
                    .mb_3()
                    .child(self.notice.clone()),
            );
        }
        body = body.child(match current {
            SettingsSection::Connection => self.connection_settings(cx),
            SettingsSection::Appearance => self.appearance_settings(cx),
            SettingsSection::Chat => self.chat_settings(cx),
            SettingsSection::Sharing => self.sharing_settings(cx),
            SettingsSection::General => self.general_settings(cx),
            SettingsSection::About => self.about_settings(colors),
        });
        let page = div()
            .size_full()
            .flex()
            .text_color(rgb(colors.text))
            .text_size(rems(1.))
            .child(nav)
            .child(
                div()
                    .id(("settings-content", current as usize))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px_8()
                    .py_8()
                    .child(body),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                TitleBar::new()
                    .bg(self.surface(colors.surface, 0.72))
                    .child(div().text_sm().child("设置")),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.background_scene(colors, page)),
            )
            .into_any_element()
    }
    fn connection_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let tls = self
            .endpoint
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase()
            .starts_with("wss://");
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(chrome::field("daemon 地址", Input::new(&self.endpoint)))
            .child(
                div().mt(-px(10.)).text_xs().text_color(rgb(colors.muted)).child(
                    if tls {"SSL/TLS 已启用（wss://）。安全连接已包含在地址中，无需额外开关。"}else{"SSL/TLS 未启用（ws://）。要使用安全连接，请把地址改成 wss://，并保留 /ws 路径。"},
                ),
            )
            .child(chrome::field("连接密码", Input::new(&self.password)))
            .child(
                div()
                    .mt(-px(10.))
                    .text_xs()
                    .text_color(rgb(colors.muted))
                    .child("密码保存在本机 Windows 凭据管理器中，按服务器分别保存。"),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .child(
                        Button::new("connect")
                            .label(if self.temporary_connection {
                                "连接（临时）"
                            } else {
                                "保存并连接"
                            })
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx))),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(colors.muted))
                            .child(if self.state.status.is_empty() {
                                "尚未连接".to_string()
                            } else {
                                self.state.status.clone()
                            }),
                    ),
            )
            .child(
                div()
                    .pt_5()
                    .border_t_1()
                    .border_color(rgb(colors.border).alpha(0.65))
                    .text_sm()
                    .text_color(rgb(colors.muted))
                    .child("客户端连接已有的 Paseo 主机。关闭窗口不会停止主机上的任务。"),
            )
            .into_any_element()
    }
    fn sharing_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        div().flex().flex_col().gap_4()
            .child(chrome::field("分享服务地址",Input::new(&self.share_base)))
            .child(div().text_sm().text_color(rgb(colors.muted)).child("填写 HTTP / HTTPS 主机地址，服务需要提供分享网页与 /api/shares。地址按当前服务器单独保存。"))
            .child(div().flex().justify_end().child(Button::new("save-sharing").label("保存").primary().on_click(cx.listener(|this,_,_,cx|{
                let base=this.share_base.read(cx).value().trim().to_string();
                match paseo_native_client::sharing::normalize_base(&base){Ok(base)=>this.settings.host_mut().share_base=base,Err(e)=>{this.local_error=e.to_string();cx.notify();return;}}
                if !this.temporary_connection {match this.settings.save(){Ok(())=>{this.local_error.clear();this.notice="分享设置已保存".into();},Err(e)=>this.local_error=e.to_string()}}
                cx.notify();
            })))).into_any_element()
    }
    fn general_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        div()
            .flex()
            .flex_col()
            .child(setting_row(
                colors,
                "启动恢复",
                "连接上次使用的服务器，并恢复选中的会话。",
                Checkbox::new("auto-connect")
                    .accessibility_label("启动时自动连接并恢复会话")
                    .label("启用")
                    .checked(self.settings.auto_connect)
                    .on_click(cx.listener(|this, value: &bool, _, cx| {
                        this.settings.auto_connect = *value;
                        this.save_appearance(cx);
                    })),
            ))
            .child(
                div()
                    .pt_5()
                    .text_sm()
                    .text_color(rgb(colors.muted))
                    .child("未发送草稿自动保存在本机 AppData，按服务器和会话隔离。"),
            )
            .into_any_element()
    }
    fn chat_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let card = || {
            div()
                .px_4()
                .rounded_lg()
                .bg(rgb(colors.surface).alpha(0.94))
                .border_1()
                .border_color(rgb(colors.border).alpha(0.75))
                .flex()
                .flex_col()
        };
        let hint = match self.settings.send_shortcut() {
            Some(crate::config::SendShortcut::Enter) => {
                "Agent 运行时按默认方式发送；Ctrl+Enter 使用另一种方式（排队与中断互换）。Shift+Enter 换行。"
            }
            Some(_) => "Ctrl+Enter 按默认方式发送，Enter 换行。",
            None => "发送快捷键已关闭，可选择 Enter 或 Ctrl+Enter。",
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                gpui_kit::component::label::Label::new("发送")
                    .text_sm()
                    .text_color(rgb(colors.muted)),
            )
            .child(
                card()
                    .child(setting_row(
                        colors,
                        "发送快捷键",
                        "",
                        Select::new(&self.chat_shortcut)
                            .w(px(190.))
                            .accessibility_label("发送快捷键"),
                    ))
                    .child(setting_row(
                        colors,
                        "默认发送",
                        hint,
                        Select::new(&self.chat_behavior)
                            .w(px(190.))
                            .accessibility_label("默认发送"),
                    )),
            )
            .child(
                div().mt_5().child(
                    gpui_kit::component::label::Label::new("详细程度")
                        .text_sm()
                        .text_color(rgb(colors.muted)),
                ),
            )
            .child(
                card()
                    .child(setting_row(
                        colors,
                        "始终展开推理过程",
                        "默认情况下完全展开 AI 的思考和推理过程。",
                        Checkbox::new("expand-reasoning")
                            .accessibility_label("始终展开推理过程")
                            .checked(self.settings.chat.auto_expand_reasoning)
                            .on_click(cx.listener(|this, value: &bool, _, cx| {
                                this.settings.chat.auto_expand_reasoning = *value;
                                this.detail_overrides.clear();
                                this.refresh_chat_layout(cx);
                                this.save_appearance(cx);
                            })),
                    ))
                    .child(setting_row(
                        colors,
                        "聊天显示",
                        "聊天中显示多少智能体的工作。",
                        Select::new(&self.chat_display)
                            .w(px(190.))
                            .accessibility_label("聊天显示"),
                    ))
                    .child(setting_row(
                        colors,
                        "聊天大纲",
                        "显示用于在提示词之间跳转的大纲。",
                        Checkbox::new("chat-outline-enabled")
                            .accessibility_label("聊天大纲")
                            .checked(self.settings.chat.outline)
                            .on_click(cx.listener(|this, value: &bool, window, cx| {
                                this.settings.chat.outline = *value;
                                this.remeasure_chat_views();
                                this.outline_jump = None;
                                this.outline_tick(window, cx);
                                this.save_appearance(cx);
                            })),
                    )),
            )
            .into_any_element()
    }
    fn about_settings(&self, colors: Palette) -> AnyElement {
        let mut rows = div().flex().flex_col().child(
            div()
                .pb_5()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Icon::new(IconName::Bot)
                        .size(px(28.))
                        .text_color(rgb(colors.green)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().font_weight(FontWeight::MEDIUM).child("Paseo Native"))
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(colors.muted))
                                .child("Rust + GPUI · Windows"),
                        ),
                ),
        );
        for (label, value) in [
            ("版本", env!("CARGO_PKG_VERSION").to_string()),
            (
                "平台",
                format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH),
            ),
            ("协议基线", "Paseo 0.18.2 · 协议版本 1".into()),
        ] {
            rows = rows.child(setting_row(
                colors,
                label,
                "",
                div().text_sm().text_color(rgb(colors.muted)).child(value),
            ));
        }
        rows.into_any_element()
    }
}
