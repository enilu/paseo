//! Project/workspace navigation is independent of the currently open conversation.
use crate::config::{HostSettings, SidebarGrouping};
use paseo_native_client::Snapshot;
use paseo_native_protocol::{Value, text};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Project,
    Workspace,
    Agent,
    Hint,
    Section,
}
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    pub detail: String,
    pub depth: usize,
    pub open: bool,
    pub count: usize,
    pub status: String,
    pub pinned: bool,
}
impl Row {
    fn new(kind: Kind, id: &str, title: &str, detail: &str, depth: usize) -> Self {
        Self {
            kind,
            id: id.into(),
            title: title.into(),
            detail: detail.into(),
            depth,
            open: false,
            count: 0,
            status: String::new(),
            pinned: false,
        }
    }
}

// Same identity palette and 31-based hash as app/styles/identity-colors.ts.
pub(super) fn identity_color(id: &str) -> u32 {
    let palette = [
        0x7a6aa8, 0x3d7ea6, 0x388068, 0xa4673a, 0xb05c80, 0x6a70b8, 0x368080, 0xb06260, 0x8f7838,
        0x5179b0,
    ];
    let hash = id.chars().fold(0_u32, |h, c| {
        h.wrapping_mul(31)
            .wrapping_add(c.encode_utf16(&mut [0; 2])[0] as u32)
    });
    palette[hash as usize % palette.len()]
}
pub(super) fn bucket(agent: &Value) -> &'static str {
    if agent["pendingPermissionCount"].as_u64().unwrap_or(0) > 0
        || agent["attentionReason"] == "permission"
    {
        "needs_input"
    } else if agent["requiresAttention"] == true && agent["attentionReason"] == "error" {
        "failed"
    } else if agent["status"] == "running"
        || agent["status"] == "initializing"
        || agent["backgroundWork"]["runningCount"]
            .as_u64()
            .or_else(|| agent["backgroundWork"]["count"].as_u64())
            .unwrap_or(0)
            > 0
    {
        "running"
    } else if agent["requiresAttention"] == true {
        "attention"
    } else {
        "done"
    }
}
fn workspace_status(state: &Snapshot, id: &str) -> String {
    if let Some(status) = state
        .workspaces
        .iter()
        .find(|w| text(w, "id") == id)
        .map(|w| text(w, "status"))
        && ["needs_input", "failed", "running", "attention", "done"].contains(&status)
    {
        return status.into();
    }
    let priority = ["needs_input", "failed", "running", "attention", "done"];
    state
        .agents
        .iter()
        .filter(|a| text(a, "workspaceId") == id && !a["archivedAt"].is_string())
        .map(bucket)
        .min_by_key(|b| priority.iter().position(|x| x == b).unwrap_or(4))
        .unwrap_or("done")
        .into()
}
pub(super) fn pinned_ids(state: &Snapshot, stored: &[String]) -> Vec<String> {
    let mut pins = state
        .workspaces
        .iter()
        .filter(|w| w["pinnedAt"].is_string() && !state.workspace_is_hidden(text(w, "id")))
        .collect::<Vec<_>>();
    pins.sort_by(|a, b| {
        text(b, "pinnedAt")
            .cmp(text(a, "pinnedAt"))
            .then(text(a, "id").cmp(text(b, "id")))
    });
    super::pinned_order::apply(
        pins.iter().map(|w| text(w, "id").to_string()).collect(),
        stored,
    )
}
pub(super) fn sidebar_rows(
    state: &Snapshot,
    query: &str,
    archived: bool,
    projects_open: &HashSet<String>,
    pinned_collapsed: bool,
    pinned_order: &[String],
    project_order: &[String],
) -> Vec<Row> {
    let mut result = Vec::new();
    let mut pinned = state
        .workspaces
        .iter()
        .filter(|w| {
            w["pinnedAt"].is_string()
                && !state.workspace_is_hidden(text(w, "id"))
                && (!archived
                    || state
                        .agents
                        .iter()
                        .any(|a| a["workspaceId"] == w["id"] && a["archivedAt"].is_string()))
        })
        .collect::<Vec<_>>();
    let order = pinned_ids(state, pinned_order);
    let ranks: HashMap<_, _> = order
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    pinned.sort_by_key(|w| ranks.get(text(w, "id")).copied().unwrap_or(usize::MAX));
    let query = query.trim().to_lowercase();
    for w in pinned {
        let id = text(w, "id");
        let agents = state
            .agents
            .iter()
            .filter(|a| text(a, "workspaceId") == id && a["archivedAt"].is_string() == archived)
            .collect::<Vec<_>>();
        if !query.is_empty()
            && !contains(text(w, "name"), &query)
            && !contains(text(w, "projectDisplayName"), &query)
            && !contains(text(w, "workspaceDirectory"), &query)
            && !contains(text(&w["gitRuntime"], "currentBranch"), &query)
            && !agents.iter().any(|a| agent_matches(a, &query))
        {
            continue;
        }
        if result.is_empty() {
            result.push(Row::new(Kind::Section, "pinned", "已置顶", "", 0));
        }
        if pinned_collapsed {
            continue;
        }
        let mut row = Row::new(
            Kind::Workspace,
            id,
            text(w, "name"),
            text(w, "workspaceDirectory"),
            0,
        );
        row.pinned = true;
        row.count = agents.len();
        row.status = workspace_status(state, id);
        result.push(row);
    }
    let filter = RowFilter {
        excluded: state
            .workspaces
            .iter()
            .filter(|w| w["pinnedAt"].is_string())
            .map(|w| text(w, "id").to_string())
            .collect(),
        archived_only: archived,
        flat: true,
    };
    result.push(Row::new(Kind::Section, "projects", "项目", "", 0));
    let mut rest = filtered_rows(
        state,
        &query,
        None,
        archived,
        projects_open,
        &HashSet::new(),
        &filter,
        project_order,
    );
    for row in &mut rest {
        if row.kind == Kind::Workspace {
            row.status = workspace_status(state, &row.id);
        }
    }
    result.extend(rest);
    if !result
        .iter()
        .any(|r| r.kind != Kind::Section || r.id == "pinned")
    {
        result.push(Row::new(
            Kind::Hint,
            "empty",
            if query.is_empty() {
                "暂无工作区"
            } else {
                "没有匹配的工作区或会话"
            },
            "",
            0,
        ));
    }
    result
}
/// Pure presentation over the current directory snapshot: no requests or view changes.
pub(super) fn display_rows(
    state: &Snapshot,
    query: &str,
    archived: bool,
    projects_open: &HashSet<String>,
    prefs: &HostSettings,
) -> Vec<Row> {
    let all_projects = (prefs.sidebar_grouping != SidebarGrouping::Project).then(|| {
        state
            .projects
            .iter()
            .map(|p| text(p, "projectId").to_owned())
            .chain(
                state
                    .workspaces
                    .iter()
                    .map(|w| text(w, "projectId").to_owned()),
            )
            .chain(std::iter::once("unassigned".into()))
            .collect::<HashSet<_>>()
    });
    let rows = sidebar_rows(
        state,
        query,
        archived,
        all_projects.as_ref().unwrap_or(projects_open),
        prefs.pinned_collapsed,
        &prefs.pinned_order,
        &prefs.project_order,
    );
    if prefs.sidebar_grouping == SidebarGrouping::Project {
        return rows;
    }
    let (mut pinned, rest): (Vec<_>, Vec<_>) =
        rows.into_iter().partition(|r| r.pinned || r.id == "pinned");
    let mut rest = rest
        .into_iter()
        .filter(|r| matches!(r.kind, Kind::Workspace | Kind::Agent))
        .collect::<Vec<_>>();
    let timestamp = |value: &Value, fields: &[&str]| {
        fields
            .iter()
            .filter_map(|field| chrono::DateTime::parse_from_rfc3339(text(value, field)).ok())
            .map(|t| t.timestamp_millis())
            .max()
            .unwrap_or(i64::MIN)
    };
    let mut activity = state
        .workspaces
        .iter()
        .map(|w| {
            (
                text(w, "id"),
                timestamp(w, &["activityAt", "lastUserMessageAt", "createdAt"]),
            )
        })
        .collect::<HashMap<_, _>>();
    let mut agent_activity = HashMap::new();
    for agent in state
        .agents
        .iter()
        .filter(|a| a["archivedAt"].is_string() == archived)
    {
        let at = timestamp(agent, &["lastActivityAt"]);
        agent_activity.insert(text(agent, "id"), at);
        activity
            .entry(text(agent, "workspaceId"))
            .and_modify(|t| *t = (*t).max(at))
            .or_insert(at);
    }
    let at = |row: &Row| {
        if row.kind == Kind::Workspace {
            activity.get(row.id.as_str())
        } else {
            agent_activity.get(row.id.as_str())
        }
        .copied()
        .unwrap_or(i64::MIN)
    };
    rest.sort_by(|a, b| at(b).cmp(&at(a)).then(a.id.cmp(&b.id)));
    if prefs.sidebar_grouping == SidebarGrouping::Status {
        pinned.extend(rest);
        return group_sidebar_by_status(pinned);
    }
    if !rest.is_empty() {
        pinned.push(Row::new(Kind::Section, "recent", "最近活动", "", 0));
        pinned.extend(rest.into_iter().map(|mut row| {
            row.depth = 0;
            row
        }));
    } else if pinned.is_empty() {
        pinned.push(Row::new(
            Kind::Hint,
            "empty-recent",
            if query.trim().is_empty() {
                "暂无工作区"
            } else {
                "没有匹配的工作区或会话"
            },
            "",
            0,
        ));
    }
    pinned
}

pub(super) fn group_sidebar_by_status(rows: Vec<Row>) -> Vec<Row> {
    let (mut grouped, rest): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .partition(|row| row.pinned || row.id == "pinned");
    for (status, title) in [
        ("needs_input", "待处理"),
        ("failed", "出错"),
        ("running", "运行中"),
        ("attention", "待查看"),
        ("done", "空闲"),
    ] {
        let section = rest.iter().filter(|row| {
            matches!(row.kind, Kind::Workspace | Kind::Agent) && row.status == status
        });
        let mut section = section.peekable();
        if section.peek().is_none() {
            continue;
        }
        grouped.push(Row::new(Kind::Section, status, title, "", 0));
        grouped.extend(section.map(|row| {
            let mut row = row.clone();
            row.depth = 0;
            row
        }));
    }
    grouped.extend(rest.into_iter().filter(|row| row.kind == Kind::Hint));
    if grouped.is_empty() {
        grouped.push(Row::new(
            Kind::Hint,
            "empty-status",
            "没有匹配的工作区或会话",
            "",
            0,
        ));
    }
    grouped
}

struct Project<'a> {
    id: &'a str,
    title: &'a str,
    path: &'a str,
    workspaces: Vec<&'a Value>,
}
fn contains(value: &str, query: &str) -> bool {
    value.to_lowercase().contains(query)
}
fn agent_matches(agent: &Value, query: &str) -> bool {
    ["title", "provider", "model", "cwd"]
        .iter()
        .any(|key| contains(text(agent, key), query))
}
fn agent_row(a: &Value, depth: usize) -> Row {
    let title = text(a, "title");
    let mut row = Row::new(
        Kind::Agent,
        text(a, "id"),
        if title.is_empty() { "新会话" } else { title },
        text(a, "provider"),
        depth,
    );
    row.status = bucket(a).into();
    row
}
#[cfg(test)]
pub(super) fn rows(
    state: &Snapshot,
    query: &str,
    selected: Option<&str>,
    archived: bool,
    projects_open: &HashSet<String>,
    workspaces_open: &HashSet<String>,
) -> Vec<Row> {
    filtered_rows(
        state,
        query,
        selected,
        archived,
        projects_open,
        workspaces_open,
        &RowFilter::default(),
        &[],
    )
}
#[derive(Default)]
struct RowFilter {
    excluded: HashSet<String>,
    archived_only: bool,
    flat: bool,
}
#[allow(clippy::too_many_arguments)]
fn filtered_rows(
    state: &Snapshot,
    query: &str,
    selected: Option<&str>,
    archived: bool,
    projects_open: &HashSet<String>,
    workspaces_open: &HashSet<String>,
    filter: &RowFilter,
    project_order: &[String],
) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    let mut projects = HashMap::new();
    for p in state.projects.iter() {
        let id = text(p, "projectId");
        if id.is_empty() {
            continue;
        }
        projects.insert(
            id,
            Project {
                id,
                title: text(p, "projectDisplayName"),
                path: text(p, "projectRootPath"),
                workspaces: Vec::new(),
            },
        );
    }
    let mut by_workspace: HashMap<&str, Vec<&Value>> = HashMap::new();
    let workspace_ids = state
        .workspaces
        .iter()
        .map(|w| text(w, "id"))
        .collect::<HashSet<_>>();
    let mut other = Vec::new();
    for a in state.agents.iter() {
        if state.archiving_workspaces.contains(text(a, "workspaceId"))
            || (!archived && state.workspace_is_hidden(text(a, "workspaceId")))
            || filter.excluded.contains(text(a, "workspaceId"))
            || (filter.archived_only && !a["archivedAt"].is_string())
        {
            continue;
        }
        if !archived && a["archivedAt"].is_string() {
            continue;
        }
        let id = text(a, "workspaceId");
        if workspace_ids.contains(id) {
            by_workspace.entry(id).or_default().push(a);
        } else if selected.is_none() && agent_matches(a, &query) {
            other.push(a);
        }
    }
    for w in state.workspaces.iter() {
        if state.workspace_is_hidden(text(w, "id"))
            || filter.excluded.contains(text(w, "id"))
            || (filter.archived_only && !by_workspace.contains_key(text(w, "id")))
        {
            continue;
        }
        if selected.is_some_and(|id| id != text(w, "id")) {
            continue;
        }
        let id = text(w, "projectId");
        projects
            .entry(id)
            .or_insert_with(|| Project {
                id,
                title: text(w, "projectDisplayName"),
                path: text(w, "projectRootPath"),
                workspaces: Vec::new(),
            })
            .workspaces
            .push(w);
    }
    let mut projects = projects.into_values().collect::<Vec<_>>();
    projects.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then(a.id.cmp(b.id))
    });
    let default_ids = projects
        .iter()
        .map(|p| p.id.to_string())
        .collect::<Vec<_>>();
    let order = super::pinned_order::apply(default_ids, project_order);
    let ranks: HashMap<_, _> = order
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    projects.sort_by_key(|p| ranks.get(p.id).copied().unwrap_or(usize::MAX));
    let mut result = Vec::new();
    for mut p in projects {
        if p.workspaces.is_empty()
            && state
                .workspaces
                .iter()
                .any(|w| text(w, "projectId") == p.id && filter.excluded.contains(text(w, "id")))
        {
            continue;
        }
        if filter.archived_only && p.workspaces.is_empty() {
            continue;
        }
        if selected.is_some() && p.workspaces.is_empty() {
            continue;
        }
        p.workspaces.sort_by(|a, b| {
            text(b, "createdAt")
                .cmp(text(a, "createdAt"))
                .then_with(|| {
                    text(a, "name")
                        .to_lowercase()
                        .cmp(&text(b, "name").to_lowercase())
                })
                .then(text(a, "id").cmp(text(b, "id")))
        });
        let project_match = contains(p.title, &query) || contains(p.path, &query);
        let mut children = Vec::new();
        for w in &p.workspaces {
            let id = text(w, "id");
            let name = text(w, "name");
            let workspace_match = project_match
                || contains(name, &query)
                || contains(text(w, "workspaceDirectory"), &query)
                || contains(text(&w["gitRuntime"], "currentBranch"), &query);
            let agents = by_workspace
                .get(id)
                .into_iter()
                .flatten()
                .copied()
                .filter(|a| workspace_match || agent_matches(a, &query))
                .collect::<Vec<_>>();
            if !workspace_match && agents.is_empty() {
                continue;
            }
            let mut row = Row::new(
                Kind::Workspace,
                id,
                if name.is_empty() { "工作区" } else { name },
                text(w, "workspaceDirectory"),
                1,
            );
            row.open = !filter.flat
                && (!query.is_empty() || selected == Some(id) || workspaces_open.contains(id));
            row.count = agents.len();
            let open = row.open;
            children.push(row);
            if open {
                if agents.is_empty() {
                    children.push(Row::new(Kind::Hint, id, "暂无会话", "", 2));
                }
                children.extend(agents.into_iter().map(|a| agent_row(a, 2)));
            }
        }
        if !project_match && children.is_empty() {
            continue;
        }
        let mut row = Row::new(
            Kind::Project,
            p.id,
            if p.title.is_empty() {
                "未命名项目"
            } else {
                p.title
            },
            p.path,
            0,
        );
        row.open = !query.is_empty() || selected.is_some() || projects_open.contains(p.id);
        row.count = p.workspaces.len();
        let open = row.open;
        result.push(row);
        if open {
            if children.is_empty() {
                result.push(Row::new(Kind::Hint, p.id, "暂无工作区", "", 1));
            }
            result.extend(children);
        }
    }
    if !other.is_empty() {
        let mut row = Row::new(
            Kind::Project,
            "unassigned",
            "其他会话",
            "未关联到当前项目工作区的会话",
            0,
        );
        row.open = !query.is_empty() || projects_open.contains("unassigned");
        row.count = other.len();
        let open = row.open;
        result.push(row);
        if open {
            result.extend(other.into_iter().map(|a| agent_row(a, 1)));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use paseo_native_protocol::json;
    use std::sync::Arc;
    fn recent_directory() -> Snapshot {
        Snapshot {
            active_agent:"unchanged".into(),
            projects:vec![json!({"projectId":"p","projectDisplayName":"Alpha"}),json!({"projectId":"q","projectDisplayName":"Beta"})].into(),
            workspaces:vec![
                json!({"id":"pin-a","name":"Pin A","projectId":"p","pinnedAt":"2026-12-25T00:00:00Z"}),
                json!({"id":"pin-b","name":"Pin B","projectId":"q","pinnedAt":"2026-12-24T00:00:00Z"}),
                json!({"id":"old","name":"needle","projectId":"p","createdAt":"2026-12-01T00:00:00Z","activityAt":"2026-12-25T10:00:00+08:00","status":"needs_input"}),
                json!({"id":"new","name":"New","projectId":"q","createdAt":"2026-12-20T00:00:00Z","activityAt":"2026-12-25T03:00:00Z","status":"running"}),
                json!({"id":"idle","name":"No activity","projectId":"p","activityAt":"invalid"}),
            ].into(),
            agents:vec![
                json!({"id":"a","workspaceId":"old","lastActivityAt":"2026-12-25T02:00:00Z","status":"idle"}),
                json!({"id":"archived","workspaceId":"old","lastActivityAt":"2099-01-01T00:00:00Z","archivedAt":"2026-12-25"}),
            ].into(),
            ..Default::default()
        }
    }
    fn workspace_ids(rows: &[Row]) -> Vec<&str> {
        rows.iter()
            .filter(|r| r.kind == Kind::Workspace)
            .map(|r| r.id.as_str())
            .collect()
    }
    #[test]
    fn recent_activity_keeps_pin_order_and_reacts_to_existing_directory_updates() {
        let mut state = recent_directory();
        let prefs = HostSettings {
            pinned_order: vec!["pin-b".into(), "pin-a".into()],
            ..Default::default()
        };
        let rows = display_rows(&state, "", false, &HashSet::new(), &prefs);
        assert_eq!(
            workspace_ids(&rows),
            ["pin-b", "pin-a", "new", "old", "idle"]
        );
        assert!(rows.iter().all(|r| r.kind != Kind::Project && r.depth == 0));
        assert_eq!(
            rows.iter()
                .filter(|r| r.kind == Kind::Section)
                .map(|r| r.title.as_str())
                .collect::<Vec<_>>(),
            ["已置顶", "最近活动"]
        );
        assert_eq!(state.active_agent, "unchanged");
        Arc::make_mut(&mut state.agents)[0]["lastActivityAt"] = json!("2026-12-25T04:00:00Z");
        let updated = display_rows(&state, "", false, &HashSet::new(), &prefs);
        assert_eq!(
            workspace_ids(&updated),
            ["pin-b", "pin-a", "old", "new", "idle"]
        );
        assert_eq!(state.active_agent, "unchanged");
    }
    #[test]
    fn display_modes_keep_search_archives_collapsed_pins_and_project_expansion() {
        let state = recent_directory();
        let mut prefs = HostSettings::default();
        assert_eq!(
            workspace_ids(&display_rows(
                &state,
                "needle",
                false,
                &HashSet::new(),
                &prefs
            )),
            ["old"]
        );
        assert_eq!(
            workspace_ids(&display_rows(&state, "", true, &HashSet::new(), &prefs)),
            ["old"]
        );
        prefs.pinned_collapsed = true;
        let collapsed = display_rows(&state, "", false, &HashSet::new(), &prefs);
        assert_eq!(workspace_ids(&collapsed), ["new", "old", "idle"]);
        assert_eq!(collapsed[0].id, "pinned");
        prefs.pinned_collapsed = false;
        prefs.sidebar_grouping = SidebarGrouping::Project;
        let projects = display_rows(&state, "", false, &HashSet::from(["p".into()]), &prefs);
        assert!(
            projects
                .iter()
                .any(|r| r.kind == Kind::Project && r.id == "p" && r.open)
        );
        assert_eq!(workspace_ids(&projects), ["pin-a", "pin-b", "old", "idle"]);
        prefs.sidebar_grouping = SidebarGrouping::Status;
        let status = display_rows(&state, "", false, &HashSet::new(), &prefs);
        assert_eq!(
            workspace_ids(&status),
            ["pin-a", "pin-b", "old", "new", "idle"]
        );
        assert_eq!(
            status
                .iter()
                .filter(|r| r.kind == Kind::Section)
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            ["pinned", "needs_input", "running", "done"]
        );
        assert!(
            display_rows(&state, "not-found", false, &HashSet::new(), &prefs)
                .iter()
                .any(|r| r.kind == Kind::Hint)
        );
    }
    #[test]
    fn pending_archive_hides_pinned_and_search_rows_then_failure_restores_the_same_order() {
        let mut state = Snapshot {
            projects: vec![json!({"projectId":"p","projectDisplayName":"Project"})].into(),
            workspaces: vec![
                json!({"id":"w","name":"needle","projectId":"p","pinnedAt":"2026-12-25"}),
                json!({"id":"other","name":"Other","projectId":"p"}),
            ]
            .into(),
            agents: vec![json!({"id":"a","title":"needle","workspaceId":"w"})].into(),
            ..Default::default()
        };
        let rows = |state: &Snapshot, query| {
            sidebar_rows(
                state,
                query,
                false,
                &HashSet::from(["p".into()]),
                false,
                &[],
                &[],
            )
        };
        let before = rows(&state, "")
            .iter()
            .map(|row| row.id.clone())
            .collect::<Vec<_>>();
        Arc::make_mut(&mut state.archiving_workspaces).insert("w".into());
        assert!(
            !rows(&state, "")
                .iter()
                .any(|row| row.id == "w" || row.id == "a")
        );
        assert!(
            !rows(&state, "needle")
                .iter()
                .any(|row| row.id == "w" || row.id == "a")
        );
        assert!(rows(&state, "").iter().any(|row| row.id == "other"));
        Arc::make_mut(&mut state.archiving_workspaces).clear();
        assert_eq!(
            rows(&state, "")
                .iter()
                .map(|row| row.id.clone())
                .collect::<Vec<_>>(),
            before
        );
        assert_eq!(state.agents[0]["id"], "a");
        Arc::make_mut(&mut state.workspaces).retain(|w| text(w, "id") != "w");
        Arc::make_mut(&mut state.archive_results).push(paseo_native_client::ArchiveResult {
            sequence: 1,
            workspace_id: "w".into(),
            agent_ids: vec!["a".into()],
            outcome: paseo_native_client::ArchiveOutcome::Archived,
            notice: None,
        });
        assert!(!rows(&state, "needle").iter().any(|row| row.id == "a"));
        Arc::make_mut(&mut state.agents)[0]["archivedAt"] = json!("2026-12-25T00:00:00Z");
        assert!(
            sidebar_rows(&state, "needle", true, &HashSet::new(), false, &[], &[])
                .iter()
                .any(|row| row.id == "a")
        );
    }
    #[test]
    fn pinned_workspaces_are_not_duplicated_and_search_keeps_matching_chats() {
        let state = Snapshot {
            projects: vec![json!({"projectId":"p","projectDisplayName":"Project"})].into(),
            workspaces: vec![
                json!({"id":"pin","name":"置顶任务","projectId":"p","pinnedAt":"2026-12-18","status":"needs_input"}),
                json!({"id":"regular","name":"Other","projectId":"p"}),
            ].into(),
            agents: vec![json!({"id":"a","title":"needle","workspaceId":"pin"})].into(),
            ..Default::default()
        };
        let all = sidebar_rows(
            &state,
            "",
            false,
            &HashSet::from(["p".into()]),
            false,
            &[],
            &[],
        );
        assert_eq!(all.iter().filter(|r| r.id == "pin").count(), 1);
        assert_eq!(
            all.iter().find(|r| r.id == "pin").unwrap().status,
            "needs_input"
        );
        assert!(
            all.iter().position(|r| r.id == "pin").unwrap()
                < all.iter().position(|r| r.id == "regular").unwrap()
        );
        let searched = sidebar_rows(&state, "needle", false, &HashSet::new(), false, &[], &[]);
        assert!(
            searched
                .iter()
                .any(|r| r.kind == Kind::Workspace && r.id == "pin")
        );
        assert!(!searched.iter().any(|r| r.kind == Kind::Agent));
        assert!(!searched.iter().any(|r| r.id == "regular"));
        let collapsed = sidebar_rows(
            &state,
            "",
            false,
            &HashSet::from(["p".into()]),
            true,
            &[],
            &[],
        );
        assert!(
            collapsed
                .iter()
                .any(|r| r.id == "pinned" && r.kind == Kind::Section)
        );
        assert!(!collapsed.iter().any(|r| r.pinned || r.id == "a"));
        assert!(collapsed.iter().any(|r| r.id == "regular"));
        let expanded = sidebar_rows(
            &state,
            "",
            false,
            &HashSet::from(["p".into()]),
            false,
            &[],
            &[],
        );
        assert!(
            expanded
                .iter()
                .filter(|r| r.kind == Kind::Workspace)
                .all(|r| !r.open)
        );
        assert!(state.agents.iter().any(|a| a["id"] == "a"));
    }
    #[test]
    fn status_groups_keep_pins_and_prioritize_actionable_workspaces() {
        let mut pinned = Row::new(Kind::Workspace, "pin", "Pinned", "", 0);
        pinned.pinned = true;
        pinned.status = "failed".into();
        let mut running = Row::new(Kind::Workspace, "run", "Running", "", 1);
        running.status = "running".into();
        let mut waiting = Row::new(Kind::Workspace, "wait", "Waiting", "", 1);
        waiting.status = "needs_input".into();
        let grouped = group_sidebar_by_status(vec![pinned, running, waiting]);
        let ids = grouped
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["pin", "needs_input", "wait", "running", "run"]);
        assert!(grouped.iter().all(|row| row.depth == 0));
    }

    #[test]
    fn stored_project_order_is_applied_before_rendering() {
        let state = Snapshot {
            projects: vec![
                json!({"projectId":"a","projectDisplayName":"Alpha"}),
                json!({"projectId":"b","projectDisplayName":"Beta"}),
            ]
            .into(),
            ..Default::default()
        };
        let rows = sidebar_rows(
            &state,
            "",
            false,
            &HashSet::new(),
            false,
            &[],
            &["b".into(), "a".into()],
        );
        let projects = rows
            .into_iter()
            .filter(|r| r.kind == Kind::Project)
            .map(|r| r.id)
            .collect::<Vec<_>>();
        assert_eq!(projects, vec!["b", "a"]);
    }
    #[test]
    fn read_errors_are_idle_and_permission_outranks_running() {
        assert_eq!(
            bucket(&json!({"status":"error","requiresAttention":false})),
            "done"
        );
        assert_eq!(
            bucket(&json!({"status":"running","pendingPermissionCount":1})),
            "needs_input"
        );
        assert_eq!(
            bucket(&json!({"status":"idle","requiresAttention":true,"attentionReason":"error"})),
            "failed"
        );
        assert_eq!(identity_color("wks_abc"), 0x7a6aa8);
    }
    fn sample() -> Snapshot {
        Snapshot {
            projects: vec![
                json!({"projectId":"p","projectDisplayName":"Paseo","projectRootPath":"/paseo"}),
                json!({"projectId":"empty","projectDisplayName":"Empty"}),
            ].into(),
            workspaces: vec![
                json!({"id":"w","projectId":"p","name":"main","projectDisplayName":"Paseo","workspaceDirectory":"/paseo"}),
            ].into(),
            agents: vec![
                json!({"id":"a","workspaceId":"w","title":"Review client","provider":"codex"}),
            ].into(),
            ..Default::default()
        }
    }
    #[test]
    fn project_roots_are_visible_before_expansion_including_empty_projects() {
        let state = sample();
        let rows = rows(&state, "", None, false, &HashSet::new(), &HashSet::new());
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["empty", "p"]
        );
        assert!(rows.iter().all(|r| r.kind == Kind::Project));
    }
    #[test]
    fn expanding_projects_and_workspaces_reveals_their_own_conversations() {
        let mut state = sample();
        Arc::make_mut(&mut state.projects)
            .push(json!({"projectId":"other","projectDisplayName":"Paseo"}));
        let rows = rows(
            &state,
            "",
            Some("w"),
            false,
            &HashSet::from(["p".into()]),
            &HashSet::from(["w".into()]),
        );
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["p", "w", "a"]
        );
        assert_eq!(
            rows.iter().map(|r| r.depth).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
    }
    #[test]
    fn search_reveals_matching_descendants_even_with_collapsed_parents() {
        let state = sample();
        let rows = rows(
            &state,
            "review",
            None,
            false,
            &HashSet::new(),
            &HashSet::new(),
        );
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["p", "w", "a"]
        );
        assert!(rows[0].open && rows[1].open);
    }
    #[test]
    fn orphaned_and_archived_conversations_remain_reachable_when_requested() {
        let mut state = sample();
        Arc::make_mut(&mut state.agents)
            .push(json!({"id":"old","title":"Old conversation","archivedAt":"2026-12-17"}));
        let open = HashSet::from(["unassigned".into()]);
        assert!(
            !rows(&state, "", None, false, &open, &HashSet::new())
                .iter()
                .any(|r| r.id == "old")
        );
        assert!(
            rows(&state, "", None, true, &open, &HashSet::new())
                .iter()
                .any(|r| r.id == "old")
        );
    }
}
