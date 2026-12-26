use super::*;
use paseo_native_client::appearance::ContentWidth;

pub(super) const OUTLINE_LEFT: f32 = 6.;
pub(super) const OUTLINE_RAIL_WIDTH: f32 = 18.;
const MIN_OUTLINE_CONTENT_GAP: f32 = 16.;
const BASE_CHAT_GUTTER: f32 = 24.;

fn chat_gutter(outline: bool) -> f32 {
    if outline {
        BASE_CHAT_GUTTER.max(OUTLINE_LEFT + OUTLINE_RAIL_WIDTH + MIN_OUTLINE_CONTENT_GAP)
    } else {
        BASE_CHAT_GUTTER
    }
}

/// One responsive constraint for the transcript, composer and auxiliary chat surfaces.
/// Full width deliberately has no fixed pixel cap. The caller owns centering and gutters.
pub(super) fn content_column(width: ContentWidth) -> Div {
    div()
        .w_full()
        .min_w_0()
        .when_some(width.max_width(), |column, limit| column.max_w(px(limit)))
}

impl Desktop {
    pub(super) fn chat_gutter(&self) -> Pixels {
        // Reserve the rail lane before the second prompt arrives, avoiding a horizontal jump.
        px(chat_gutter(
            self.settings.chat.outline && self.active_draft().is_none(),
        ))
    }

    pub(super) fn content_column(&self) -> Div {
        content_column(self.settings.appearance.content_width)
    }

    pub(super) fn layout_settings_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let selected = self.settings.appearance.content_width;
        let choices = gpui_kit::component::button::ButtonGroup::new("content-width-options")
            .outline()
            .children(
                ContentWidth::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, width)| {
                        Button::new(("content-width", index))
                            .label(width.label())
                            .selected(selected == width)
                    }),
            )
            .on_click(cx.listener(|this, indices: &Vec<usize>, _, cx| {
                let Some(width) = indices
                    .first()
                    .and_then(|i| ContentWidth::ALL.get(*i))
                    .copied()
                else {
                    return;
                };
                if this.settings.appearance.content_width != width {
                    this.settings.appearance.content_width = width;
                    this.remeasure_chat_views();
                }
                this.save_appearance(cx);
            }));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_weight(FontWeight::MEDIUM).child("布局"))
            .child(
                div()
                    .px_4()
                    .rounded_lg()
                    .bg(self.surface(colors.surface, 0.94))
                    .border_1()
                    .border_color(rgb(colors.border).alpha(0.75))
                    .child(settings::setting_row(
                        colors,
                        "内容宽度",
                        "聊天、消息输入框和 Markdown 预览的宽度。",
                        choices,
                    )),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{MIN_OUTLINE_CONTENT_GAP, OUTLINE_LEFT, OUTLINE_RAIL_WIDTH, chat_gutter};
    use paseo_native_client::appearance::ContentWidth;

    #[test]
    fn content_keeps_a_minimum_gap_from_the_outline_at_every_width_preset() {
        let gutter = chat_gutter(true);
        for preset in ContentWidth::ALL {
            for viewport in [280_f32, 640., 1000., 1600., 2560.] {
                let available = (viewport - 2. * gutter).max(0.);
                let column = preset
                    .max_width()
                    .map_or(available, |max| max.min(available));
                let left = gutter + (available - column) / 2.;
                let right = viewport - left - column;
                assert!(
                    left - OUTLINE_LEFT - OUTLINE_RAIL_WIDTH >= MIN_OUTLINE_CONTENT_GAP,
                    "{preset:?} at {viewport}px touches the outline"
                );
                assert!((left - right).abs() < 0.01, "chat column is not centered");
                assert!(
                    column + 2. * gutter <= viewport,
                    "chat column exceeds its viewport"
                );
            }
        }
    }

    #[test]
    fn disabling_the_outline_restores_the_original_chat_gutters() {
        assert_eq!(chat_gutter(false), 24.);
        assert_eq!(chat_gutter(true), 40.);
    }
}
