use super::*;
use paseo_native_client::appearance::ThemeChoice;

impl Desktop {
    fn select_theme(&mut self, choice: ThemeChoice, cx: &mut Context<Self>) {
        if self.settings.appearance.theme != choice {
            self.settings.appearance.theme = choice;
            crate::theme::install(choice, cx);
            crate::theme::apply_fonts(&self.settings.appearance.fonts, cx);
            self.apply_surface_translucency(cx);
            self.font_styles = font_settings::FontStyles::new(&self.settings.appearance.fonts, cx);
            self.remeasure_chat_views();
        }
        // Choosing the selected theme again also retries a failed local save.
        self.save_appearance(cx);
    }

    pub(super) fn theme_settings_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let current = self.settings.appearance.theme;
        let choices = gpui_kit::component::button::ButtonGroup::new("appearance-theme-options")
            .outline()
            .children(
                ThemeChoice::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, choice)| {
                        Button::new(("appearance-theme", index))
                            .label(choice.label())
                            .selected(choice == current)
                    }),
            )
            .on_click(cx.listener(|this, indices: &Vec<usize>, _, cx| {
                if let Some(choice) = indices
                    .first()
                    .and_then(|index| ThemeChoice::ALL.get(*index))
                    .copied()
                {
                    this.select_theme(choice, cx);
                }
            }));
        div()
            .px_4()
            .rounded_lg()
            .bg(self.surface(colors.surface, 0.94))
            .border_1()
            .border_color(rgb(colors.border))
            .child(settings::setting_row(
                colors,
                "主题",
                "Light 或当前 Dark，立即生效并保存在本机。",
                choices,
            ))
            .into_any_element()
    }
}
