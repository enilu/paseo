use super::*;
use gpui_kit::component::select::SelectItem;

#[derive(Clone)]
pub(super) struct Choice {
    pub id: String,
    pub label: String,
    pub description: String,
    pub unavailable: bool,
}
impl Choice {
    pub fn plain(id: String) -> Self {
        Self {
            label: id.clone(),
            id,
            description: String::new(),
            unavailable: false,
        }
    }
    pub fn from(value: &Value, key: &str) -> Self {
        let id = text(value, key).to_string();
        let label = text(value, "label");
        let description = text(value, "description");
        Self {
            unavailable: value["isSelectable"] == false
                || matches!(text(value, "status"), "error" | "unavailable" | "loading"),

            label: if label.is_empty() {
                id.clone()
            } else {
                label.into()
            },
            id,
            description: if value["isDefault"] == true {
                format!(
                    "默认推荐{}{}",
                    if description.is_empty() { "" } else { " · " },
                    description
                )
            } else {
                description.into()
            },
        }
    }
}
impl SelectItem for Choice {
    type Value = String;
    fn title(&self) -> SharedString {
        self.label.clone().into()
    }
    fn value(&self) -> &String {
        &self.id
    }
    fn disabled(&self) -> bool {
        self.unavailable
    }
    fn render_highlighted(&self, _: &str, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.render(window, cx)
    }
    fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        [&self.label, &self.id, &self.description]
            .iter()
            .any(|s| s.to_lowercase().contains(&query))
    }
    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = *palette(cx);
        div()
            .h(px(34.))
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .justify_center()
            .child(
                div()
                    .text_size(rems(13. / 14.))
                    .truncate()
                    .child(self.label.clone()),
            )
            .when(!self.description.is_empty(), |r| {
                r.child(
                    div()
                        .text_size(rems(11. / 14.))
                        .text_color(rgb(colors.muted))
                        .truncate()
                        .child(self.description.clone()),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::Choice;
    use gpui_kit::component::select::SelectItem;
    use paseo_native_protocol::json;
    #[test]
    fn display_labels_do_not_replace_wire_ids_and_search_matches_both() {
        let c = Choice::from(
            &json!({"id":"model-wire-id","label":"Friendly model","description":"Fast coding","isDefault":true}),
            "id",
        );
        assert_eq!(c.value(), "model-wire-id");
        assert_eq!(c.title().as_ref(), "Friendly model");
        assert!(c.matches("coding"));
        assert!(c.matches("wire-id"));
    }
}
