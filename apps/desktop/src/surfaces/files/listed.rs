//! Whether the active non-`file:` plugin tab is guaranteed listed in the side strip (so
//! `surfaces_version()` can skip recomputing its stamp). Extracted from `mod.rs`
//! (800-line ceiling).

use crate::App;

/// `true` when non-`file:` tab `plugin:tab_id` (present in `stored.all`) is guaranteed to appear
/// in `resolve_side_region().strip`, skipping `surfaces_version()`.
pub(super) fn active_non_file_tab_listed(
    app: &App, plugins: &crate::plugin_host::PluginHost, other: &crate::plugin_host::Plugin,
    plugin: &str, tab_id: &str, view_sid: &str, stored: &crate::panels::SessionTabs,
) -> bool {
    use std::hash::{Hash, Hasher};
    use crate::plugin_host::ui::{panel_cache::{ListedKeyRef, deps_may_reenter}, surfaces::stamp_surface_deps};
    #[cfg(not(target_arch = "wasm32"))]
    if other.half.is_builtin(crate::surfaces::browser::PLUGIN) && plugins.mcp_calls.borrow().is_empty()
        && other.adopted_script().is_some()
        && let Ok(id) = tab_id.parse::<u64>()
        && rune::Tracked::untracked(&app.workspace_panes.browser).host.tab(id).is_some()
        && !crate::plugin_host::native::embeds::is_embed_tab(app, id)
    { return true; }
    let (mut list_panels, mut list_len, mut open_buf, mut open_len) = ([([0u8; 64], 0usize); 4], 0usize, [""; 32], 0usize);
    {
        let c = other.half.contribs.borrow();
        if c.panels.iter().any(|p| p.spec.id == tab_id && p.f("list").is_none() && p.f("enabled").is_none() && p.spec.enabled != Some(false)) { return true; }
        if c.panels.iter().any(|p| p.f("list").is_none() && p.spec.id == tab_id) { return false; }
        for q in c.panels.iter().filter(|q| q.f("list").is_some() && q.f("enabled").is_none() && q.spec.enabled != Some(false)) {
            let b = q.spec.id.as_bytes();
            if list_len == list_panels.len() || b.len() > 64 { return false; }
            list_panels[list_len].0[..b.len()].copy_from_slice(b);
            list_panels[list_len].1 = b.len();
            list_len += 1;
        }
        if list_len == 0 { return false; }
        for k in &stored.all {
            let Some(kid) = k.strip_prefix(plugin).and_then(|r| r.strip_prefix(':')) else { continue };
            if c.panels.iter().any(|q| q.f("list").is_none() && q.spec.id == kid) { continue; }
            if open_len == open_buf.len() { return false; }
            open_buf[open_len] = kid;
            open_len += 1;
        }
    }
    let Some(script) = other.adopted_script() else { return false };
    let mut h = std::hash::DefaultHasher::new();
    (other.half.surface_version(Some(script)), &open_buf[..open_len]).hash(&mut h);
    let (asked, map) = (h.finish(), plugins.panel_listed.borrow());
    list_panels[..list_len].iter().any(|(buf, len)| {
        std::str::from_utf8(&buf[..*len]).ok().and_then(|pid| map.get(&(plugin, pid, view_sid) as &dyn ListedKeyRef)).is_some_and(|e| {
            e.asked == asked && !deps_may_reenter(&e.reads) && stamp_surface_deps(app, plugins, &e.reads) == e.read
                && e.tabs.iter().any(|t| t.instance == tab_id)
        })
    })
}
