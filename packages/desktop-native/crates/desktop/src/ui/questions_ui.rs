use super::*;
use question_model::Primary;

impl Desktop {
    pub(super) fn rebuild_questions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.questions
            .retain(|form| form.agent_id == self.state.active_agent);
        self.questions
            .retain(|f| self.state.permissions.iter().any(|p| text(p, "id") == f.id));
        self.responding
            .retain(|id| self.state.permissions.iter().any(|p| text(p, "id") == id));
        for request in &self.state.permissions {
            let id = text(request, "id").to_string();
            if text(request, "kind") != "question" || self.questions.iter().any(|f| f.id == id) {
                continue;
            }
            let Some(model) = question_model::Model::new(&request["input"]) else {
                continue;
            };
            let mut inputs = Vec::new();
            let mut subscriptions = Vec::new();
            for (index, q) in model.questions.iter().enumerate() {
                let placeholder = q.data["placeholder"]
                    .as_str()
                    .unwrap_or(if q.data["options"].as_array().is_some_and(Vec::is_empty) {
                        "输入你的回答..."
                    } else {
                        "其他..."
                    })
                    .to_owned();
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
                let form_id = id.clone();
                let source_agent = self.state.active_agent.clone();
                subscriptions.push(cx.subscribe_in(
                    &input,
                    window,
                    move |view, input, event, window, cx| {
                        if view.responding.contains(&form_id)
                            || view.state.active_agent != source_agent
                        {
                            return;
                        }
                        match event {
                            InputEvent::Change => {
                                let value = input.read(cx).value().to_string();
                                if let Some(form) =
                                    view.questions.iter_mut().find(|f| f.id == form_id)
                                {
                                    form.model.set_text(index, value);
                                }
                                cx.notify();
                            }
                            InputEvent::PressEnter { shift: false, .. } => {
                                view.question_primary(&form_id, window, cx)
                            }
                            _ => {}
                        }
                    },
                ));
                inputs.push(input);
            }
            self.questions.push(QuestionForm {
                id,
                agent_id: self.state.active_agent.clone(),
                model,
                inputs,
                _subscriptions: subscriptions,
            });
        }
        let prefixes = self
            .questions
            .iter()
            .map(|f| format!("question:{}:", f.id))
            .collect::<Vec<_>>();
        self.markdown.retain(|key, _| {
            !key.starts_with("question:") || prefixes.iter().any(|prefix| key.starts_with(prefix))
        });
    }

    pub(super) fn question_select(&mut self, id: &str, index: usize, cx: &mut Context<Self>) {
        if self.responding.contains(id) {
            return;
        }
        if let Some(form) = self.questions.iter_mut().find(|f| f.id == id) {
            form.model.select(index);
        }
        cx.notify();
    }
    pub(super) fn question_toggle(
        &mut self,
        id: &str,
        index: usize,
        option: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.ready || self.responding.contains(id) {
            return;
        }
        let Some(form) = self.questions.iter_mut().find(|f| f.id == id) else {
            return;
        };
        form.model.toggle(index, option);
        if form.model.questions[index].data["multiSelect"] != true {
            form.inputs[index].update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }
    pub(super) fn question_primary(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.ready || self.responding.contains(id) {
            return;
        }
        let Some(form) = self.questions.iter_mut().find(|f| f.id == id) else {
            return;
        };
        match form.model.primary() {
            Some(Primary::Next) => {
                let index = form.model.active;
                if form.model.questions[index].data["options"]
                    .as_array()
                    .is_some_and(Vec::is_empty)
                {
                    window.focus(&form.inputs[index].read(cx).focus_handle(cx), cx);
                }
                cx.notify();
            }
            Some(Primary::Submit) => {
                let Ok(answers) = form.model.answers() else {
                    return;
                };
                if let Some(request) = self
                    .state
                    .permissions
                    .iter()
                    .find(|p| text(p, "id") == id)
                    .cloned()
                {
                    let mut input = request["input"].clone();
                    input["answers"] = answers;
                    self.respond(
                        &request,
                        json!({"behavior":"allow","updatedInput":input}),
                        cx,
                    );
                }
            }
            None => {}
        }
    }
    pub(super) fn question_dismiss(&mut self, request: &Value, cx: &mut Context<Self>) {
        if let Some(form) = self.questions.iter().find(|f| f.id == text(request, "id"))
            && form.model.empty_on_dismiss()
            && let Ok(answers) = form.model.answers()
        {
            let mut input = request["input"].clone();
            input["answers"] = answers;
            self.respond(
                request,
                json!({"behavior":"allow","updatedInput":input}),
                cx,
            );
            return;
        }
        self.respond(
            request,
            json!({"behavior":"deny","message":"Dismissed by user"}),
            cx,
        );
    }

    fn question_markdown(
        &mut self,
        key: String,
        body: &str,
        selectable: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cached = self.markdown.entry(key).or_insert_with(|| {
            (
                body.to_owned(),
                cx.new(|cx| TextViewState::markdown(body, cx)),
            )
        });
        if cached.0 != body {
            cached.1.update(cx, |state, cx| state.set_text(body, cx));
            cached.0 = body.to_owned();
        }
        TextView::new(&cached.1)
            .selectable(selectable)
            .scrollable(false)
            .into_any_element()
    }
    pub(super) fn question_card(&mut self, request: Value, cx: &mut Context<Self>) -> AnyElement {
        let colors = *palette(cx);
        let id = text(&request, "id").to_owned();
        let pending = self.responding.contains(&id);
        let disabled = pending || !self.state.ready;
        let mut card = div()
            .id(SharedString::from(format!("question-{id}")))
            .w_full()
            .flex_shrink_0()
            .min_w_0()
            .p_3()
            .mb_2()
            .border_1()
            .border_color(rgb(colors.border))
            .rounded_md()
            .bg(self.surface(colors.surface, 0.85))
            .flex()
            .flex_col()
            .gap_3()
            .text_size(rems(1.));
        let Some(form) = self.questions.iter().find(|f| f.id == id) else {
            let r = request.clone();
            return card
                .child("无法显示此问题，请关闭或使用其他客户端处理。")
                .child(
                    Button::new(SharedString::from(format!("question-invalid-{id}")))
                        .label("关闭")
                        .disabled(disabled)
                        .on_click(cx.listener(move |view, _, _, cx| view.question_dismiss(&r, cx))),
                )
                .into_any_element();
        };
        let model = form.model.clone();
        let active = model.active;
        let q = &model.questions[active];
        let input = form.inputs[active].clone();
        if model.questions.len() > 1 {
            let mut tabs = div().flex().flex_wrap().gap_1();
            for (index, question) in model.questions.iter().enumerate() {
                let form_id = id.clone();
                let header = text(&question.data, "header");
                let label = format!("{}{}", if question.answered() { "✓ " } else { "" }, header);
                tabs = tabs.child(
                    Button::new(SharedString::from(format!("question-tab-{id}-{index}")))
                        .label(label)
                        .small()
                        .secondary()
                        .disabled(disabled)
                        .when(index == active, |b| {
                            b.bg(self.surface(colors.hover, 0.95))
                                .border_color(rgb(colors.muted))
                        })
                        .accessibility_label(format!(
                            "问题 {} / {}：{}",
                            index + 1,
                            model.questions.len(),
                            header
                        ))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.question_select(&form_id, index, cx)
                        })),
                );
            }
            card = card.child(tabs);
        }
        let mut body = div()
            .id(SharedString::from(format!("question-body-{id}-{active}")))
            .max_h(px(260.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .min_w_0()
            .child(self.question_markdown(
                format!("question:{id}:{active}:text"),
                text(&q.data, "question"),
                true,
                cx,
            ));
        for (option_index, option) in q.data["options"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let selected = q.selected.contains(&option_index);
            let multi = q.data["multiSelect"] == true;
            let indicator = div()
                .mt(px(3.))
                .size(px(14.))
                .flex_shrink_0()
                .border_1()
                .border_color(rgb(if selected { colors.green } else { colors.muted }))
                .when(multi, |r| r.rounded(px(2.)))
                .when(!multi, |r| r.rounded_full())
                .flex()
                .items_center()
                .justify_center()
                .when(selected && multi, |r| {
                    r.bg(rgb(colors.green))
                        .child(Icon::new(IconName::Check).size(px(10.)))
                })
                .when(selected && !multi, |r| {
                    r.child(div().size(px(6.)).rounded_full().bg(rgb(colors.green)))
                });
            let mut labels =
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.question_markdown(
                        format!("question:{id}:{active}:{option_index}:label"),
                        text(option, "label"),
                        false,
                        cx,
                    ));
            if !text(option, "description").is_empty() {
                labels = labels.child(div().text_color(rgb(colors.muted)).child(
                    self.question_markdown(
                        format!("question:{id}:{active}:{option_index}:description"),
                        text(option, "description"),
                        false,
                        cx,
                    ),
                ));
            }
            if !text(option, "preview").is_empty() {
                labels = labels.child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .bg(self.surface(colors.page, 0.8))
                        .text_color(rgb(colors.muted))
                        .child(text(option, "preview").to_owned()),
                );
            }
            let form_id = id.clone();
            body = body.child(
                Button::new(SharedString::from(format!(
                    "question-option-{id}-{active}-{option_index}"
                )))
                .ghost()
                .w_full()
                .h_auto()
                .min_h(px(36.))
                .py_2()
                .px_3()
                .justify_start()
                .disabled(disabled)
                .when(selected, |b| b.bg(self.surface(colors.hover, 0.8)))
                .accessibility_label(text(option, "label").to_owned())
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(indicator)
                        .child(labels),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.question_toggle(&form_id, active, option_index, window, cx)
                })),
            );
        }
        if q.shows_text() {
            body = body.child(Input::new(&input).disabled(disabled));
        }
        card = card.child(body);
        let r = request.clone();
        let form_id = id.clone();
        card = card.child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new(SharedString::from(format!("question-dismiss-{id}")))
                        .label(model.dismiss_label().to_owned())
                        .secondary()
                        .disabled(disabled)
                        .on_click(cx.listener(move |view, _, _, cx| view.question_dismiss(&r, cx))),
                )
                .child(
                    Button::new(SharedString::from(format!("question-primary-{id}")))
                        .label(if pending {
                            "提交中…"
                        } else if model.is_last() {
                            "提交"
                        } else {
                            "下一步"
                        })
                        .primary()
                        .disabled(disabled || !model.can_primary())
                        .when(pending, |b| {
                            b.child(gpui_kit::component::spinner::Spinner::new().with_size(px(12.)))
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.question_primary(&form_id, window, cx)
                        })),
                ),
        );
        card.into_any_element()
    }
}
