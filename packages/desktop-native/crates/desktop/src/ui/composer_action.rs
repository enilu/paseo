use super::*;

pub(super) fn show_stop(running: bool, text: &str, images: bool, reading_images: bool) -> bool {
    running && text.trim().is_empty() && !images && !reading_images
}
impl Desktop {
    pub(super) fn stop_action(&self, cx: &mut Context<Self>) -> AnyElement {
        let agent = self.state.active_agent.clone();
        let stopping = self
            .pending_stop
            .as_ref()
            .is_some_and(|(id, _)| id == &agent);
        Button::new("stop")
            .ghost()
            .size(px(34.))
            .rounded_full()
            .bg(rgb(0xdc2626))
            .text_color(rgb(0xffffff))
            .hover(|s| s.bg(rgb(0xb91c1c)))
            .accessibility_label(if stopping {
                "正在停止任务"
            } else {
                "停止任务"
            })
            .tooltip(if stopping {
                "正在停止任务…"
            } else {
                "停止当前任务"
            })
            .disabled(!self.state.ready || stopping)
            .child(if stopping {
                gpui_kit::component::spinner::Spinner::new()
                    .with_size(px(14.))
                    .color(rgb(0xffffff).into())
                    .into_any_element()
            } else {
                div()
                    .size(px(12.))
                    .rounded(px(1.))
                    .bg(rgb(0xffffff))
                    .into_any_element()
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if !this.state.ready
                    || this
                        .pending_stop
                        .as_ref()
                        .is_some_and(|(id, _)| id == &agent)
                {
                    return;
                }
                let Some(worker) = &this.worker else {
                    return;
                };
                match worker.priority.try_send(Command::Stop(agent.clone())) {
                    Ok(()) => this.pending_stop = Some((agent.clone(), this.state.stop_completed)),
                    Err(e) => this.local_error = format!("停止请求未发送：{e}"),
                }
                window.focus(&this.composer.read(cx).focus_handle(cx), cx);
                cx.notify();
            }))
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::show_stop;
    #[test]
    fn running_empty_composer_uses_stop_but_text_images_and_drafts_use_send() {
        assert!(show_stop(true, " \n", false, false));
        assert!(!show_stop(false, "", false, false));
        assert!(!show_stop(true, "继续", false, false));
        assert!(!show_stop(true, "", true, false));
        assert!(!show_stop(true, "", false, true));
    }
}
