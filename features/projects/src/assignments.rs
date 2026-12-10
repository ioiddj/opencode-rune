//! Manual session-to-project assignments: a user override of the detection funnel in
//! [`crate::project_for_session_in`], persisted like `server.usedProjectIDs`.
//!
//! Key choice: server-scoped (`<scope>:<sessionId>`). `SessionInfo` carries no server identity,
//! but the host funnel always runs checked out on the session's server (`active_server()` /
//! `live_server()`), so the scope at lookup time is the session's own server.

use opencode_kit::client::DEFAULT_SERVER;
use rune::Tx;
use serde_json::{Map, Value, json};

use crate::host::storage_update_host;
use crate::{ProjectsHost, home, used_projects_scope};

/// Field under the `server` doc of `opencode.global.dat` holding `{ "<scope>": { "<sessionId>": "<projectId>" } }`.
const MANUAL_FIELD: &str = "manualProjectAssignments";

/// Same doc, `{ "<scope>": { "<groupKey>": "<projectId>" } }` for tab groups (`model::Group::key`).
const MANUAL_GROUP_FIELD: &str = "manualGroupAssignments";

/// The scope manual assignments are stored under for the host's current server, computed exactly
/// like `server.usedProjectIDs` scopes.
fn manual_scope(host: &dyn ProjectsHost) -> String {
    let base = host.live_server().map(|s| s.base.clone()).unwrap_or_else(|| DEFAULT_SERVER.to_owned());
    used_projects_scope(host, &base)
}

fn session_key(scope: &str, session_id: &str) -> String {
    format!("{scope}:{session_id}")
}

/// The manually assigned project ID for `session_id` on the current server, if any.
pub fn manual_assignment_id<'a>(host: &'a dyn ProjectsHost, session_id: &str) -> Option<&'a str> {
    let key = session_key(&manual_scope(host), session_id);
    host.project_state().manual_assignments.get(&key).map(String::as_str)
}

/// Assigns `session_id` to `project_id` (or clears the override when `None`/empty, returning the
/// session to automatic detection) and persists the scoped map.
pub fn assign_session_to_project(host: &mut dyn ProjectsHost, session_id: &str, project_id: Option<&str>, tx: &mut Tx) {
    tx.instant();
    let scope = manual_scope(host);
    let key = session_key(&scope, session_id);
    {
        let st = host.project_state_mut();
        match project_id {
            Some(pid) if !pid.is_empty() => { st.manual_assignments.insert(key, pid.to_owned()); }
            _ => { st.manual_assignments.remove(&key); }
        }
    }
    save_manual_assignments(host, &scope);
}

/// Loads this server's saved manual assignments into `project_state`, replacing its scoped slice.
pub fn load_manual_assignments(host: &mut dyn ProjectsHost) {
    let scope = manual_scope(host);
    let Some(v) = host.storage_read_json(home::GLOBAL, "server") else { return };
    let Some(obj) = v[MANUAL_FIELD][&scope].as_object() else { return };
    let prefix = format!("{scope}:");
    let st = host.project_state_mut();
    st.manual_assignments.retain(|k, _| !k.starts_with(&prefix));
    for (sid, pid) in obj {
        if let Some(pid) = pid.as_str() {
            if !pid.is_empty() {
                let key = session_key(&scope, sid);
                st.manual_assignments.insert(key, pid.to_owned());
            }
        }
    }
}

fn save_manual_assignments(host: &mut dyn ProjectsHost, scope: &str) {
    if !host.persists() {
        return;
    }
    let prefix = format!("{scope}:");
    let entries: Map<String, Value> = host
        .project_state()
        .manual_assignments
        .iter()
        .filter_map(|(k, pid)| k.strip_prefix(&prefix).map(|sid| (sid.to_owned(), json!(pid))))
        .collect();
    storage_update_host(host, home::GLOBAL, "server", |m| {
        let scoped = m.entry(MANUAL_FIELD).or_insert_with(|| Value::Object(Map::new()));
        if let Some(scoped) = scoped.as_object_mut() {
            scoped.insert(scope.to_owned(), Value::Object(entries));
        }
    });
}

/// The manually assigned project ID for tab group `group_key` on the current server, if any.
pub fn manual_group_assignment_id<'a>(host: &'a dyn ProjectsHost, group_key: &str) -> Option<&'a str> {
    let key = session_key(&manual_scope(host), group_key);
    host.project_state().manual_group_assignments.get(&key).map(String::as_str)
}

/// Assigns tab group `group_key` to `project_id` (or clears the override when `None`/empty) and
/// persists the scoped map, beside the session assignments in the same `server` doc.
pub fn assign_group_to_project(host: &mut dyn ProjectsHost, group_key: &str, project_id: Option<&str>, tx: &mut Tx) {
    tx.instant();
    let scope = manual_scope(host);
    let key = session_key(&scope, group_key);
    {
        let st = host.project_state_mut();
        match project_id {
            Some(pid) if !pid.is_empty() => { st.manual_group_assignments.insert(key, pid.to_owned()); }
            _ => { st.manual_group_assignments.remove(&key); }
        }
    }
    let assignments = host.project_state().manual_group_assignments.clone();
    save_scoped(host, &scope, MANUAL_GROUP_FIELD, &assignments);
}

/// Loads this server's saved manual group assignments into `project_state`, replacing its scoped slice.
pub fn load_manual_group_assignments(host: &mut dyn ProjectsHost) {
    let scope = manual_scope(host);
    let Some(v) = host.storage_read_json(home::GLOBAL, "server") else { return };
    let Some(obj) = v[MANUAL_GROUP_FIELD][&scope].as_object() else { return };
    let prefix = format!("{scope}:");
    let st = host.project_state_mut();
    st.manual_group_assignments.retain(|k, _| !k.starts_with(&prefix));
    for (gid, pid) in obj {
        if let Some(pid) = pid.as_str() {
            if !pid.is_empty() {
                let key = session_key(&scope, gid);
                st.manual_group_assignments.insert(key, pid.to_owned());
            }
        }
    }
}

fn save_scoped(host: &mut dyn ProjectsHost, scope: &str, field: &str, map: &std::collections::BTreeMap<String, String>) {
    if !host.persists() {
        return;
    }
    let prefix = format!("{scope}:");
    let entries: Map<String, Value> = map
        .iter()
        .filter_map(|(k, pid)| k.strip_prefix(&prefix).map(|id| (id.to_owned(), json!(pid))))
        .collect();
    storage_update_host(host, home::GLOBAL, "server", |m| {
        let scoped = m.entry(field).or_insert_with(|| Value::Object(Map::new()));
        if let Some(scoped) = scoped.as_object_mut() {
            scoped.insert(scope.to_owned(), Value::Object(entries));
        }
    });
}
