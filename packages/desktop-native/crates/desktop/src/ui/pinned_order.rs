use super::*;

#[derive(Clone)]
pub(super) struct PinnedDrag {
    pub id: String,
    pub endpoint: String,
    pub title: String,
}
impl Render for PinnedDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = *palette(cx);
        div()
            .px_3()
            .py_2()
            .w(px(280.))
            .rounded_md()
            .bg(rgb(colors.surface))
            .border_1()
            .border_color(rgb(colors.border))
            .text_size(rems(1.))
            .text_color(rgb(colors.text))
            .child(self.title.clone())
    }
}
#[derive(Clone)]
pub(super) struct ProjectDrag {
    pub id: String,
    pub endpoint: String,
    pub title: String,
}
impl Render for ProjectDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = *palette(cx);
        div()
            .px_3()
            .py_2()
            .w(px(280.))
            .rounded_md()
            .bg(rgb(colors.surface))
            .border_1()
            .border_color(rgb(colors.border))
            .text_size(rems(1.))
            .text_color(rgb(colors.text))
            .child(self.title.clone())
    }
}
/// Substitute only remembered slots, so newly pinned items retain their recency position.
pub(super) fn apply(default: Vec<String>, stored: &[String]) -> Vec<String> {
    let live: HashSet<_> = default.iter().collect();
    let mut seen = HashSet::new();
    let remembered: Vec<_> = stored
        .iter()
        .filter(|id| live.contains(id) && seen.insert((*id).clone()))
        .cloned()
        .collect();
    let mut ordered = remembered.iter();
    default
        .iter()
        .map(|id| {
            if seen.contains(id) {
                ordered.next().unwrap().clone()
            } else {
                id.clone()
            }
        })
        .collect()
}
pub(super) fn moved(
    current: &[String],
    visible: &[String],
    source: &str,
    target: &str,
    before: bool,
) -> Option<Vec<String>> {
    if source == target
        || !current.iter().any(|id| id == source)
        || !current.iter().any(|id| id == target)
    {
        return None;
    }
    let mut reordered = visible.to_vec();
    let from = reordered.iter().position(|id| id == source)?;
    let source = reordered.remove(from);
    let at = reordered.iter().position(|id| id == target)? + usize::from(!before);
    reordered.insert(at, source);
    if reordered == visible {
        return None;
    }
    let included: HashSet<_> = reordered.iter().cloned().collect();
    reordered.extend(current.iter().filter(|id| !included.contains(*id)).cloned());
    Some(reordered)
}
impl Desktop {
    pub(super) fn visible_sidebar(&self, cx: &App) -> Vec<navigation::Row> {
        navigation::display_rows(
            &self.state,
            &self.search.read(cx).value(),
            self.show_archived,
            &self.projects_open,
            &self.settings.host(),
        )
    }
    pub(super) fn update_pinned_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let target = self.pinned_drag_bounds.and_then(|bounds| {
            if !bounds.contains(&position) {
                return None;
            }
            let offset = self.sidebar_scroll.0.borrow().base_handle.offset().y;
            let y = f32::from(position.y - bounds.top() - offset);
            if y < 0. {
                return None;
            }
            let rows = self.visible_sidebar(cx);
            rows.get((y / 36.).floor() as usize)
                .filter(|r| r.pinned)
                .map(|r| (r.id.clone(), y % 36. < 18.))
        });
        if self.pinned_drop_target != target {
            self.pinned_drop_target = target;
            cx.notify();
        }
    }
    pub(super) fn begin_pinned_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pinned_drop_target = None;
        let endpoint = self.settings.endpoint.clone();
        self.pinned_scroll_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(70))
                    .await;
                let keep = this
                    .update_in(cx, |this, window, cx| {
                        if !cx.has_active_drag()
                            || this.settings.endpoint != endpoint
                            || this.settings.host().pinned_collapsed
                        {
                            this.pinned_drop_target = None;
                            this.pinned_drag_bounds = None;
                            cx.notify();
                            return false;
                        }
                        if let Some(bounds) = this.pinned_drag_bounds {
                            let p = window.mouse_position();
                            if bounds.contains(&p) {
                                let step = if p.y < bounds.top() + px(28.) {
                                    18.
                                } else if p.y > bounds.bottom() - px(28.) {
                                    -18.
                                } else {
                                    0.
                                };
                                if step != 0. {
                                    let handle = this.sidebar_scroll.0.borrow().base_handle.clone();
                                    let offset = handle.offset();
                                    handle.set_offset(point(offset.x, offset.y + px(step)));
                                    cx.notify();
                                }
                            }
                            this.update_pinned_drag(p, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }
    pub(super) fn drop_pinned(&mut self, drag: &PinnedDrag, target: &str, cx: &mut Context<Self>) {
        let before = self
            .pinned_drop_target
            .take()
            .filter(|(id, _)| id == target)
            .map(|(_, before)| before);
        self.pinned_drag_bounds = None;
        if drag.endpoint != self.settings.endpoint || self.sidebar_rename.is_some() {
            cx.notify();
            return;
        }
        let Some(before) = before else {
            cx.notify();
            return;
        };
        let current = navigation::pinned_ids(&self.state, &self.settings.host().pinned_order);
        let visible = self
            .visible_sidebar(cx)
            .into_iter()
            .filter(|r| r.pinned)
            .map(|r| r.id)
            .collect::<Vec<_>>();
        if let Some(order) = moved(&current, &visible, &drag.id, target, before) {
            let previous = std::mem::replace(&mut self.settings.host_mut().pinned_order, order);
            if !self.temporary_connection
                && !self.stress
                && let Err(e) = self.settings.save()
            {
                self.settings.host_mut().pinned_order = previous;
                self.local_error = format!("置顶顺序保存失败：{e}");
            }
            self.sidebar_menu_generation += 1;
            self.sidebar_menu_open = None;
        }
        cx.notify();
    }
    pub(super) fn update_project_drag(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Desktop>,
    ) {
        let target = self.project_drag_bounds.and_then(|bounds| {
            if !bounds.contains(&position) {
                return None;
            }
            let offset = self.sidebar_scroll.0.borrow().base_handle.offset().y;
            let y = f32::from(position.y - bounds.top() - offset);
            if y < 0. {
                return None;
            }
            self.visible_sidebar(cx)
                .get((y / 36.).floor() as usize)
                .filter(|r| r.kind == navigation::Kind::Project && r.id != "unassigned")
                .map(|r| (r.id.clone(), y % 36. < 18.))
        });
        if self.project_drop_target != target {
            self.project_drop_target = target;
            cx.notify();
        }
    }
    pub(super) fn begin_project_drag(&mut self, window: &mut Window, cx: &mut Context<Desktop>) {
        self.project_drop_target = None;
        let endpoint = self.settings.endpoint.clone();
        self.project_scroll_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(70))
                    .await;
                let keep = this
                    .update_in(cx, |this, window, cx| {
                        if !cx.has_active_drag() || this.settings.endpoint != endpoint {
                            this.project_drop_target = None;
                            this.project_drag_bounds = None;
                            cx.notify();
                            return false;
                        }
                        if let Some(bounds) = this.project_drag_bounds {
                            let p = window.mouse_position();
                            if bounds.contains(&p) {
                                let step = if p.y < bounds.top() + px(28.) {
                                    18.
                                } else if p.y > bounds.bottom() - px(28.) {
                                    -18.
                                } else {
                                    0.
                                };
                                if step != 0. {
                                    let handle = this.sidebar_scroll.0.borrow().base_handle.clone();
                                    let offset = handle.offset();
                                    handle.set_offset(point(offset.x, offset.y + px(step)));
                                    cx.notify();
                                }
                            }
                            this.update_project_drag(p, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }
    pub(super) fn drop_project(
        &mut self,
        drag: &ProjectDrag,
        target: &str,
        cx: &mut Context<Desktop>,
    ) {
        let before = self
            .project_drop_target
            .take()
            .filter(|(id, _)| id == target)
            .map(|(_, b)| b);
        self.project_drag_bounds = None;
        if drag.endpoint != self.settings.endpoint || self.sidebar_rename.is_some() {
            cx.notify();
            return;
        }
        let Some(before) = before else {
            cx.notify();
            return;
        };
        let current = self
            .visible_sidebar(cx)
            .into_iter()
            .filter(|r| r.kind == navigation::Kind::Project && r.id != "unassigned")
            .map(|r| r.id)
            .collect::<Vec<_>>();
        if let Some(order) = moved(&current, &current, &drag.id, target, before) {
            let previous = std::mem::replace(&mut self.settings.host_mut().project_order, order);
            if !self.temporary_connection
                && !self.stress
                && let Err(e) = self.settings.save()
            {
                self.settings.host_mut().project_order = previous;
                self.local_error = format!("项目顺序保存失败：{e}");
            }
            self.sidebar_menu_generation += 1;
            self.sidebar_menu_open = None;
        }
        cx.notify();
    }
}
#[cfg(test)]
mod tests {
    use super::{apply, moved};
    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn ordering_keeps_new_pins_and_drops_stale_duplicate_keys() {
        assert_eq!(
            apply(ids(&["new", "b", "a"]), &ids(&["a", "gone", "b", "a"])),
            ids(&["new", "a", "b"])
        );
        assert_eq!(apply(ids(&["new", "b", "a"]), &[]), ids(&["new", "b", "a"]));
    }
    #[test]
    fn filtered_reorder_preserves_remainder_and_ignores_cancelled_or_stale_targets() {
        assert_eq!(
            moved(
                &ids(&["a", "b", "c", "d"]),
                &ids(&["a", "c"]),
                "c",
                "a",
                true
            ),
            Some(ids(&["c", "a", "b", "d"]))
        );
        assert_eq!(
            moved(
                &ids(&["a", "b", "c"]),
                &ids(&["a", "b", "c"]),
                "a",
                "c",
                false
            ),
            Some(ids(&["b", "c", "a"]))
        );
        assert!(moved(&ids(&["a", "b"]), &ids(&["a", "b"]), "a", "a", false).is_none());
        assert!(moved(&ids(&["a", "b"]), &ids(&["a", "b"]), "a", "gone", false).is_none());
    }
}
