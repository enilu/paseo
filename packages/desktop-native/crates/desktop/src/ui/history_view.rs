use super::*;
use gpui::FollowMode;
use std::collections::VecDeque;

pub(super) type HistoryViews = VecDeque<(String, SavedView)>;
pub(super) struct SavedView {
    epoch: String,
    reset_count: u64,
    style: (crate::config::ChatDisplay, bool),
    entries: Vec<Arc<paseo_native_protocol::TimelineEntry>>,
    folded_hidden: HashSet<usize>,
    list: ListState,
    markdown: HashMap<String, (String, Entity<TextViewState>)>,
    markdown_stamps: HashMap<String, u64>,
    markdown_clock: u64,
    details: HashMap<String, bool>,
    turns: HashSet<String>,
    bytes: usize,
}
pub(super) fn sync_list_entries(
    list: &ListState,
    old: &[Arc<paseo_native_protocol::TimelineEntry>],
    new: &[Arc<paseo_native_protocol::TimelineEntry>],
) {
    if list.item_count() != old.len() {
        let was_following = list.is_following_tail();
        list.reset(new.len());
        if was_following {
            list.set_follow_mode(FollowMode::Tail);
            list.scroll_to_end();
        }
        return;
    }
    let mut prefix = 0;
    while prefix < old.len().min(new.len())
        && (Arc::ptr_eq(&old[prefix], &new[prefix])
            || (old[prefix].seq_start == new[prefix].seq_start
                && old[prefix].seq_end == new[prefix].seq_end
                && old[prefix].item == new[prefix].item))
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old.len().min(new.len()) - prefix {
        let a = &old[old.len() - suffix - 1];
        let b = &new[new.len() - suffix - 1];
        if a.seq_start != b.seq_start || a.seq_end != b.seq_end || a.item != b.item {
            break;
        }
        suffix += 1;
    }
    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;
    if prefix == old_end && prefix == new_end {
        return;
    }
    // Preserve intra-item scroll offset when existing rows are updated in place
    // (for example, while streaming into a long reply the user scrolled partway down).
    if old_end - prefix == new_end - prefix
        && (prefix..old_end).all(|i| old[i].key() == new[i].key())
    {
        list.remeasure_items(prefix..old_end);
    } else {
        list.splice(prefix..old_end, new_end - prefix);
    }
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
    pub(super) fn remeasure_chat_views(&self) {
        self.list
            .remeasure_items(0..self.state.timeline.entries.len());
        for (_, saved) in &self.history_views {
            saved.list.remeasure_items(0..saved.entries.len());
        }
    }
    pub(super) fn remember_history_view(&mut self) {
        if self.state.active_agent.is_empty() || self.state.timeline.epoch.is_empty() {
            return;
        }
        let id = self.state.active_agent.clone();
        let style = (
            self.settings.chat.display,
            self.settings.chat.auto_expand_reasoning,
        );
        // Never overwrite an already-captured view cache with empty state.
        if self.markdown.is_empty()
            && self.detail_overrides.is_empty()
            && self.expanded_turns.is_empty()
            && self.history_views.iter().any(|(key, v)| {
                key == &id
                    && v.epoch == self.state.timeline.epoch
                    && v.reset_count == self.state.timeline.reset_count
                    && v.style == style
            })
        {
            return;
        }
        self.history_views.retain(|(key, _)| key != &id);
        let bytes = self
            .markdown
            .values()
            .map(|(body, _)| body.len() * 2 + 2048)
            .sum::<usize>()
            + self.state.timeline.entries.len() * 64;
        let saved = SavedView {
            epoch: self.state.timeline.epoch.clone(),
            reset_count: self.state.timeline.reset_count,
            style,
            entries: self.state.timeline.entries.clone(),
            folded_hidden: self.folded_turns.hidden.clone(),
            list: self.list.clone(),
            markdown: std::mem::take(&mut self.markdown),
            markdown_stamps: std::mem::take(&mut self.markdown_stamps),
            markdown_clock: self.markdown_clock,
            details: std::mem::take(&mut self.detail_overrides),
            turns: std::mem::take(&mut self.expanded_turns),
            bytes,
        };
        if bytes <= 24 * 1024 * 1024 {
            self.history_views.push_back((id, saved));
        }
        while self.history_views.len() > 8
            || self
                .history_views
                .iter()
                .map(|(_, v)| v.bytes)
                .sum::<usize>()
                > 24 * 1024 * 1024
        {
            self.history_views.pop_front();
        }
    }
    pub(super) fn restore_history_view(
        &mut self,
        state: &Snapshot,
        cx: &mut Context<Self>,
    ) -> bool {
        let saved = self
            .history_views
            .iter()
            .position(|(key, _)| key == &state.active_agent)
            .and_then(|i| self.history_views.remove(i))
            .map(|(_, v)| v);
        self.markdown.clear();
        self.markdown_stamps.clear();
        self.markdown_clock = 0;
        self.detail_overrides.clear();
        self.expanded_turns.clear();
        if let Some(saved) = saved.filter(|v| {
            v.epoch == state.timeline.epoch
                && v.reset_count == state.timeline.reset_count
                && v.style
                    == (
                        self.settings.chat.display,
                        self.settings.chat.auto_expand_reasoning,
                    )
        }) {
            self.list = saved.list;
            self.markdown = saved.markdown;
            self.markdown_stamps = saved.markdown_stamps;
            self.markdown_clock = saved.markdown_clock;
            self.detail_overrides = saved.details;
            self.expanded_turns = saved.turns;
            self.folded_turns.hidden = saved.folded_hidden;
            // Reuse the saved scroll owner and measured layout; incrementally apply
            // any background updates that arrived while viewing another session.
            sync_list_entries(&self.list, &saved.entries, &state.timeline.entries);
            true
        } else {
            self.list = list_state(cx);
            if !state.timeline.entries.is_empty() {
                self.list.reset(state.timeline.entries.len());
            }
            self.follow_latest();
            false
        }
    }
    pub(super) fn reset_history_view(&mut self, state: &Snapshot, cx: &mut Context<Self>) {
        self.history_views
            .retain(|(key, _)| key != &state.active_agent);
        self.markdown.clear();
        self.markdown_stamps.clear();
        self.markdown_clock = 0;
        self.detail_overrides.clear();
        self.expanded_turns.clear();
        self.list = list_state(cx);
        if !state.timeline.entries.is_empty() {
            self.list.reset(state.timeline.entries.len());
        }
        self.follow_latest();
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
            || self.list.is_following_tail()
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
