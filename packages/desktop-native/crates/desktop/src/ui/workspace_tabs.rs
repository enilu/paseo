//! Tab discovery is a local projection. `open_tabs` remains the list of views
//! explicitly opened by the user, so discovery never expands subscriptions.
use crate::config::HostSettings;
use paseo_native_client::Snapshot;
use paseo_native_protocol::{Value, text};
use std::collections::{HashMap, HashSet};

fn archived(agent: &Value) -> bool {
    !text(agent, "archivedAt").is_empty()
}

pub(super) fn visible_ids(
    state: &Snapshot,
    opened: &[String],
    prefs: &HostSettings,
    workspace: &str,
) -> Vec<String> {
    let agents = state
        .agents
        .iter()
        .map(|a| (text(a, "id"), a))
        .collect::<HashMap<_, _>>();
    let opened_set = opened.iter().map(String::as_str).collect::<HashSet<_>>();
    let mut candidates = state
        .agents
        .iter()
        .filter(|agent| {
            let id = text(agent, "id");
            if id.is_empty()
                || text(agent, "workspaceId") != workspace
                || prefs.dismissed_tabs.contains(id)
            {
                return false;
            }
            if id == state.active_agent {
                return true; // An explicitly viewed archived conversation stays readable.
            }
            if archived(agent) {
                return false;
            }
            if opened_set.contains(id) {
                return true;
            }
            if workspace.is_empty() || agent["background"] == true {
                return false;
            }
            let parent = text(agent, "parentAgentId");
            parent.is_empty()
                || agents.get(parent).is_some_and(|parent| {
                    let owner = text(parent, "workspaceId");
                    !owner.is_empty() && owner != workspace
                })
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|a, b| {
        text(a, "createdAt")
            .cmp(text(b, "createdAt"))
            .then(text(a, "id").cmp(text(b, "id")))
    });
    let mut remaining = candidates
        .iter()
        .map(|a| text(a, "id"))
        .collect::<HashSet<_>>();
    let mut result = Vec::new();
    // Existing layout order wins; the old explicit-view order seeds first use.
    for id in prefs.tab_order.iter().chain(opened.iter()) {
        if remaining.remove(id.as_str()) {
            result.push(id.clone());
        }
    }
    for agent in candidates {
        let id = text(agent, "id");
        if remaining.remove(id) {
            result.push(id.into());
        }
    }
    result
}

pub(super) fn remember_order(prefs: &mut HostSettings, ids: &[String]) -> bool {
    let mut known = prefs.tab_order.iter().cloned().collect::<HashSet<_>>();
    let mut changed = false;
    for id in ids {
        if known.insert(id.clone()) {
            prefs.tab_order.push(id.clone());
            changed = true;
        }
    }
    changed
}

pub(super) fn explicitly_open(prefs: &mut HostSettings, id: &str) -> bool {
    let mut changed = prefs.dismissed_tabs.remove(id);
    if !prefs.tab_order.iter().any(|known| known == id) {
        prefs.tab_order.push(id.into());
        changed = true;
    }
    changed
}

pub(super) fn dismiss(prefs: &mut HostSettings, id: &str) {
    prefs.dismissed_tabs.insert(id.into());
    if prefs.active_agent == id {
        prefs.active_agent.clear();
    }
    prefs.workspace_agents.retain(|_, agent| agent != id);
}

pub(super) fn restore_candidate(
    state: &Snapshot,
    prefs: &HostSettings,
    workspace: &str,
) -> Option<String> {
    prefs
        .tab_order
        .iter()
        .rev()
        .find(|id| {
            prefs.dismissed_tabs.contains(*id)
                && state.agents.iter().any(|agent| {
                    text(agent, "id") == id.as_str() && text(agent, "workspaceId") == workspace
                })
        })
        .cloned()
}

pub(super) fn reorder(prefs: &mut HostSettings, visible: &[String], from: &str, to: &str) -> bool {
    let (Some(source), Some(target)) = (
        visible.iter().position(|id| id == from),
        visible.iter().position(|id| id == to),
    ) else {
        return false;
    };
    if source == target {
        return false;
    }
    let mut reordered = visible.to_vec();
    let item = reordered.remove(source);
    reordered.insert(target, item);
    let included = reordered.iter().cloned().collect::<HashSet<_>>();
    reordered.extend(
        prefs
            .tab_order
            .iter()
            .filter(|id| !included.contains(*id))
            .cloned(),
    );
    prefs.tab_order = reordered;
    true
}

#[cfg(test)]
mod tests {
    use super::{
        dismiss, explicitly_open, remember_order, reorder, restore_candidate, visible_ids,
    };
    use crate::config::HostSettings;
    use paseo_native_client::Snapshot;
    use paseo_native_protocol::json;
    use std::sync::Arc;

    fn directory() -> Snapshot {
        Snapshot { active_agent:"slot".into(), agents:vec![
            json!({"id":"review","workspaceId":"w","provider":"codex","createdAt":"2026-12-01"}),
            json!({"id":"fix","workspaceId":"w","provider":"antigravity","status":"closed","createdAt":"2026-12-02"}),
            json!({"id":"slot","workspaceId":"w","provider":"grok","createdAt":"2026-12-03"}),
            json!({"id":"archived","workspaceId":"w","archivedAt":"2026-12-20"}),
            json!({"id":"background","workspaceId":"w","background":true}),
            json!({"id":"child","workspaceId":"w","parentAgentId":"review"}),
            json!({"id":"unknown-parent","workspaceId":"w","parentAgentId":"missing"}),
            json!({"id":"foreign","workspaceId":"other"}),
        ].into(),..Default::default() }
    }
    #[test]
    fn existing_directory_restores_three_tabs_without_expanding_explicit_views() {
        let state = directory();
        let opened = vec!["slot".into()];
        let mut prefs = HostSettings {
            open_tabs: opened.clone(),
            ..Default::default()
        };
        let ids = visible_ids(&state, &opened, &prefs, "w");
        assert_eq!(ids, ["slot", "review", "fix"]);
        assert!(remember_order(&mut prefs, &ids));
        assert!(!remember_order(&mut prefs, &ids));
        assert_eq!(prefs.open_tabs, opened);
        assert_eq!(state.active_agent, "slot");
        let mut updated = state.clone();
        Arc::make_mut(&mut updated.agents).reverse();
        assert_eq!(visible_ids(&updated, &opened, &prefs, "w"), ids);
    }
    #[test]
    fn closes_survive_directory_refresh_restart_and_more_than_twenty_other_closes() {
        let state = directory();
        let opened = vec!["slot".into()];
        let mut prefs = HostSettings {
            open_tabs: opened.clone(),
            active_agent: "fix".into(),
            workspace_agents: std::collections::HashMap::from([("w".into(), "fix".into())]),
            ..Default::default()
        };
        dismiss(&mut prefs, "fix");
        for n in 0..25 {
            dismiss(&mut prefs, &format!("closed-{n}"));
        }
        let mut restored: HostSettings =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert_eq!(
            visible_ids(&state, &opened, &restored, "w"),
            ["slot", "review"]
        );
        assert!(restored.active_agent.is_empty());
        assert!(!restored.workspace_agents.contains_key("w"));
        assert!(explicitly_open(&mut restored, "fix"));
        assert_eq!(
            visible_ids(&state, &opened, &restored, "w"),
            ["fix", "slot", "review"]
        );
        assert_eq!(restored.open_tabs, opened);
    }
    #[test]
    fn order_and_bulk_close_targets_include_discovered_tabs_and_ignore_other_workspaces() {
        let state = directory();
        let opened = vec!["slot".into()];
        let mut prefs = HostSettings {
            open_tabs: opened.clone(),
            ..Default::default()
        };
        let ids = visible_ids(&state, &opened, &prefs, "w");
        remember_order(&mut prefs, &ids);
        assert!(reorder(&mut prefs, &ids, "fix", "slot"));
        let ids = visible_ids(&state, &opened, &prefs, "w");
        assert_eq!(ids, ["fix", "slot", "review"]);
        for id in ids.iter().skip(1) {
            dismiss(&mut prefs, id);
        }
        assert_eq!(visible_ids(&state, &opened, &prefs, "w"), ["fix"]);
        assert_eq!(visible_ids(&state, &opened, &prefs, "other"), ["foreign"]);
        assert_eq!(prefs.open_tabs, opened);
    }
    #[test]
    fn root_policy_matches_cross_workspace_children_and_explicit_background_views() {
        let mut state = directory();
        Arc::make_mut(&mut state.agents)
            .push(json!({"id":"cross","workspaceId":"w","parentAgentId":"foreign"}));
        let opened = vec!["slot".into(), "background".into()];
        let prefs = HostSettings {
            open_tabs: opened.clone(),
            ..Default::default()
        };
        assert_eq!(
            visible_ids(&state, &opened, &prefs, "w"),
            ["slot", "background", "cross", "review", "fix"]
        );
        let mut prefs = prefs;
        dismiss(&mut prefs, "slot");
        dismiss(&mut prefs, "review");
        dismiss(&mut prefs, "fix");
        dismiss(&mut prefs, "background");
        dismiss(&mut prefs, "cross");
        assert!(visible_ids(&state, &opened, &prefs, "w").is_empty());
        assert!(!prefs.dismissed_tabs.contains("foreign"));
    }
    #[test]
    fn persistent_closed_tabs_can_be_recovered_without_reopening_other_hosts_or_views() {
        let state = directory();
        let opened = vec!["slot".into()];
        let mut prefs = HostSettings {
            open_tabs: opened.clone(),
            ..Default::default()
        };
        let ids = visible_ids(&state, &opened, &prefs, "w");
        remember_order(&mut prefs, &ids);
        for id in &ids {
            dismiss(&mut prefs, id);
        }
        let mut restored: HostSettings =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert!(visible_ids(&state, &opened, &restored, "w").is_empty());
        let candidate = restore_candidate(&state, &restored, "w").unwrap();
        assert_eq!(candidate, "fix");
        explicitly_open(&mut restored, &candidate);
        assert_eq!(visible_ids(&state, &opened, &restored, "w"), ["fix"]);
        assert_eq!(
            restore_candidate(&state, &restored, "w").as_deref(),
            Some("review")
        );
        assert_eq!(restore_candidate(&state, &restored, "other"), None);
        let other_host = HostSettings::default();
        assert_eq!(visible_ids(&state, &[], &other_host, "w").len(), 3);
        assert_eq!(restored.open_tabs, opened);
    }
}
