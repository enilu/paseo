use super::*;
use paseo_native_client::typography::{FontField, FontSettings};

pub(super) fn create_inputs(
    fonts: &FontSettings,
    window: &mut Window,
    cx: &mut Context<Desktop>,
) -> [Entity<InputState>; 5] {
    FontField::ALL.map(|field| {
        cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(if field.is_family() {
                "系统默认"
            } else {
                "px"
            });
            state.set_value(fonts.value(field), window, cx);
            state
        })
    })
}

#[derive(Clone)]
pub(super) struct FontStyles {
    pub markdown: gpui_kit::component::text::TextViewStyle,
    pub code: StyleRefinement,
}
impl FontStyles {
    pub fn new(fonts: &FontSettings, cx: &App) -> Self {
        let code = StyleRefinement::default()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(fonts.code_font_size))
            .line_height(relative(1.5));
        Self {
            markdown: {
                let mut style =
                    gpui_kit::component::text::TextViewStyle::default().code_block(code.clone());
                style.is_dark = cx.theme().is_dark();
                style.highlight_theme = cx.theme().highlight_theme.clone();
                style
            },
            code,
        }
    }
}

impl Desktop {
    pub(super) fn commit_font_field(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = FontField::ALL[index];
        let value = self.font_inputs[index].read(cx).value().to_string();
        let previous = self.settings.appearance.fonts.clone();
        self.settings.appearance.fonts.edit(field, &value);
        let value = self.settings.appearance.fonts.value(field);
        self.font_inputs[index].update(cx, |state, cx| state.set_value(value, window, cx));
        if previous != self.settings.appearance.fonts {
            self.apply_font_settings(cx);
        }
        // Also permits retrying a failed local save without losing the applied preview.
        self.save_appearance(cx);
    }

    pub(super) fn apply_font_settings(&mut self, cx: &mut Context<Self>) {
        crate::theme::apply_fonts(&self.settings.appearance.fonts, cx);
        self.font_styles = FontStyles::new(&self.settings.appearance.fonts, cx);
        self.markdown.clear();
        self.markdown_stamps.clear();
        self.remeasure_chat_views();
        cx.notify();
    }

    pub(super) fn reset_font_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.appearance.fonts = FontSettings::default();
        self.sync_font_inputs(window, cx);
        self.apply_font_settings(cx);
        self.save_appearance(cx);
    }

    pub(super) fn sync_font_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (index, field) in FontField::ALL.iter().enumerate() {
            let value = self.settings.appearance.fonts.value(*field);
            self.font_inputs[index].update(cx, |state, cx| state.set_value(value, window, cx));
        }
    }

    pub(super) fn font_settings_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let mut rows = div()
            .px_4()
            .rounded_lg()
            .bg(self.surface(colors.surface, 0.94))
            .border_1()
            .border_color(rgb(colors.border).alpha(0.75))
            .flex()
            .flex_col();
        for (index, field) in FontField::ALL.iter().enumerate() {
            let control = div()
                .w(rems(if field.is_family() {
                    240. / 14.
                } else {
                    92. / 14.
                }))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&self.font_inputs[index])
                            .accessibility_id(format!("font-setting-{index}")),
                    ),
                )
                .when(!field.is_family(), |row| {
                    row.child(div().text_sm().text_color(rgb(colors.muted)).child("px"))
                });
            rows = rows.child(settings::setting_row(
                colors,
                field.label(),
                field.hint(),
                control,
            ));
        }
        let mut preview = self.settings.appearance.fonts.clone();
        for (index, field) in FontField::ALL.iter().enumerate() {
            preview.edit(*field, &self.font_inputs[index].read(cx).value());
        }
        let (ui, mono) = crate::theme::font_families(&preview, cx);
        div().flex().flex_col().gap_3()
            .child(div().flex().items_center().justify_between()
                .child(div().font_weight(FontWeight::MEDIUM).child("字体"))
                .child(Button::new("reset-fonts").label("恢复默认字体").ghost()
                    .on_click(cx.listener(|this,_,window,cx| this.reset_font_settings(window,cx)))))
            .child(rows)
            .child(div().id("font-preview").p_4().rounded_lg().bg(self.surface(colors.surface,0.94))
                .border_1().border_color(rgb(colors.border)).flex().flex_col().gap_3()
                .child(div().text_sm().text_color(rgb(colors.muted)).child("字体预览 · 回车或离开输入框后保存"))
                .child(div().font_family(ui.clone()).text_size(px(preview.ui_base_font_size))
                    .line_height(relative(1.5)).child("界面预览：会话 · 显示选项 · 设置"))
                .child(div().font_family(ui).text_size(px(preview.content_font_size))
                    .line_height(relative(1.65)).child("聊天内容预览：你好，Paseo！The quick brown fox jumps over the lazy dog. 0123456789"))
                .child(div().font_family(mono).text_size(px(preview.code_font_size))
                    .line_height(relative(1.5)).child("fn main() { println!(\"你好，Paseo!\"); }")))
            .into_any_element()
    }
}
