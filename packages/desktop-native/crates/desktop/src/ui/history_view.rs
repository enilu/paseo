use super::*;
use gpui::FollowMode;
use std::collections::VecDeque;

pub(super) type HistoryViews = VecDeque<(String, SavedView)>;
pub(super) struct SavedView {
    epoch: String,
    style: (crate::config::ChatDisplay, bool),
    list: ListState,
    markdown: HashMap<String, (String, Entity<TextViewState>)>,
    details: HashMap<String, bool>,
    turns: HashSet<String>,
    bytes: usize,
}
pub(super) fn list_state(cx: &mut Context<Desktop>) -> ListState {
    let list = ListState::new(0, ListAlignment::Bottom, px(400.));
    list.set_follow_mode(FollowMode::Tail);
    let view = cx.entity().downgrade();
    list.set_scroll_handler(move |event, _, cx| {
        let _ = view.update(cx, |this, cx| {
            if this.settings.chat.outline
                && this.outline_viewport_start != event.visible_range.start
            {
                this.outline_viewport_start = event.visible_range.start;
            }
            cx.notify();
        });
    });
    list
}
impl Desktop {
    pub(super) fn remember_history_view(&mut self) {
        if self.state.active_agent.is_empty() || self.state.timeline.epoch.is_empty() {
            return;
        }
        let id = self.state.active_agent.clone();
        self.history_views.retain(|(key, _)| key != &id);
        let bytes = self
            .markdown
            .values()
            .map(|(body, _)| body.len() * 2 + 2048)
            .sum::<usize>()
            + self.state.timeline.entries.len() * 64;
        let saved = SavedView {
            epoch: self.state.timeline.epoch.clone(),
            style: (
                self.settings.chat.display,
                self.settings.chat.auto_expand_reasoning,
            ),
            list: self.list.clone(),
            markdown: std::mem::take(&mut self.markdown),
            details: std::mem::take(&mut self.detail_overrides),
            turns: std::mem::take(&mut self.expanded_turns),
            bytes,
        };
        if bytes <= 12 * 1024 * 1024 {
            self.history_views.push_back((id, saved));
        }
        while self.history_views.len() > 6
            || self
                .history_views
                .iter()
                .map(|(_, v)| v.bytes)
                .sum::<usize>()
                > 12 * 1024 * 1024
        {
            self.history_views.pop_front();
        }
    }
    pub(super) fn restore_history_view(&mut self, state: &Snapshot, cx: &mut Context<Self>) {
        let saved = self
            .history_views
            .iter()
            .position(|(key, _)| key == &state.active_agent)
            .and_then(|i| self.history_views.remove(i))
            .map(|(_, v)| v);
        self.markdown.clear();
        self.markdown_order.clear();
        self.detail_overrides.clear();
        self.expanded_turns.clear();
        if let Some(saved) = saved.filter(|v| {
            v.epoch == state.timeline.epoch
                && v.style
                    == (
                        self.settings.chat.display,
                        self.settings.chat.auto_expand_reasoning,
                    )
        }) {
            self.list = saved.list;
            self.markdown = saved.markdown;
            self.markdown_order = self.markdown.keys().cloned().collect();
            self.detail_overrides = saved.details;
            self.expanded_turns = saved.turns;
            // Reuse the saved scroll owner and layout; live catch-up splices into it below.
            if self.list.item_count() != state.timeline.entries.len() {
                self.list.reset(state.timeline.entries.len());
            }
        } else {
            self.list = list_state(cx);
            self.follow_latest();
        }
    }
    pub(super) fn follow_latest(&mut self) {
        self.list.set_follow_mode(FollowMode::Tail);
        self.list.scroll_to_end();
    }
    pub(super) fn maybe_auto_load_older(&mut self, cx: &mut Context<Self>) {
        if self.active_draft().is_some()
            || !self.state.ready
            || self.state.busy
            || self.state.view_loading
            || !self.state.timeline.has_older
            || self.state.active_agent.is_empty()
            || self.list.max_offset_for_scrollbar().y <= px(0.)
        {
            return;
        }
        if self.list.logical_scroll_top().item_ix > 1 {
            return;
        }
        let guard = (
            self.state.active_agent.clone(),
            self.state.timeline.revision,
        );
        if self.auto_older_key.as_ref() == Some(&guard) {
            return;
        }
        self.auto_older_key = Some(guard);
        self.dispatch(Command::Older, cx);
    }
}
