//! Event delivery to plugins: picker-open signals (`Composer.PickerChanged`), server events
//! queued for listeners, and editor-field lifecycle (blur/focus, `KeyPressed`, `Submitted`,
//! `Changed`), plus the `--plugin-index` dump. Extracted from `mod.rs` (800-line ceiling);
//! `mod.rs` re-exports every name so callers keep using `crate::plugin_host::*`.

use std::collections::HashSet;

use rune::Tx;
use rune_psychoscript::{Data, Script};

use crate::App;

use super::{dormant, editors, fire_named, requests, runtime, services};

/// The composer picker `kind` is opening: wakes or adopts any built-in listening to
/// `Composer.PickerChanged` and fires it synchronously in this same turn so plugin-provided
/// picker annotations and refreshes run with zero frame delay.
pub fn notify_picker_opening(app: &mut App, kind: crate::pickers::Kind, tx: &mut Tx) {
    notify_picker_inner(app, kind, false, tx);
}

/// Completes picker notification after deferred boot finishes when a picker opened before
/// stage B storage was ready: fires only on plugins that just started, avoiding duplicate
/// delivery to plugins already notified by [`notify_picker_opening`].
pub(crate) fn notify_picker_after_boot(app: &mut App, kind: crate::pickers::Kind, tx: &mut Tx) {
    notify_picker_inner(app, kind, true, tx);
}

fn notify_picker_inner(app: &mut App, kind: crate::pickers::Kind, only_new: bool, tx: &mut Tx) {
    use std::hash::{Hash, Hasher};
    const SIGNAL: &str = "Composer.PickerChanged";
    let already_running: HashSet<String> = if only_new {
        app.plugins.running().map(|(_, p)| p.manifest.id.clone()).collect()
    } else {
        HashSet::new()
    };
    runtime::boot::doze_owed(app);
    runtime::boot::adopt_later_signal(app, SIGNAL);
    dormant::wake_signal(app, SIGNAL);
    let key = kind.key();
    let payload = Data::String(key.to_owned());
    let mut h = std::hash::DefaultHasher::new();
    Some(key).hash(&mut h);
    let seen_v = h.finish();
    let mut fired = false;
    for i in 0..app.plugins.list.len() {
        let Some(vm) = app.plugins.list[i].script().and_then(Script::vm_id) else { continue };
        if only_new && already_running.contains(&app.plugins.list[i].manifest.id) {
            continue;
        }
        let has_signal = app.plugins.list[i].half.signals.borrow().contains_key(&(vm, SIGNAL.to_owned()));
        if !has_signal {
            continue;
        }
        app.plugins.list[i].half.seen.borrow_mut().insert(SIGNAL.to_owned(), seen_v);
        fired |= fire_named(app, i, SIGNAL, payload.clone());
    }
    if fired {
        requests::carry_out(app, tx);
    }
}

/// Queues a server event for the plugins listening for its type, delivered on the next poll.
pub fn server_event(app: &mut App, ty: &str, data: &serde_json::Value) {
    let dormant_hit = dormant::listens(app, ty);
    let has_prefix_listener = app.plugins.running().any(|(_, p)| {
        p.half.events.borrow().iter().any(|(_, prefix, _, _)| ty.starts_with(prefix.as_str()))
    });
    if !dormant_hit && !has_prefix_listener {
        return;
    }
    let srv = services::session::server_id(crate::servers::runtime::active(app));
    if dormant_hit {
        dormant::buffer_event(app, &srv, ty, data);
    }
    if !has_prefix_listener {
        return;
    }
    let window_srv = services::session::server_id(&crate::servers::runtime::desired(app));
    let wanted = app.plugins.running().any(|(_, p)| {
        p.half.events.borrow().iter().any(|(_, prefix, server, _)| {
            ty.starts_with(prefix.as_str())
                && match server.as_deref() {
                    Some("*") => true,
                    Some(f) => f == srv,
                    None => srv == window_srv,
                }
        })
    });
    if wanted {
        app.plugins.events.borrow_mut().push((srv, ty.to_owned(), data.clone()));
    }
}

/// Every plugin field gives up the keyboard (the side region switched tabs).
pub fn blur_fields(app: &mut App) {
    for edit in app.plugins.editors.get_mut().values_mut() {
        edit.focused = false;
    }
}

/// Whether a plugin's field has the keyboard.
pub fn field_focused(app: &App) -> bool {
    editors::any_focused(app)
}

/// A key a plugin's field hands over (`UiFieldProps.keys`): its editor's `KeyPressed` fires with
/// the key's name.
pub fn key_pressed(app: &mut App, plugin: &str, index: usize, key: &str, tx: &mut Tx) {
    if let Some(i) = app.plugins.find(plugin) {
        fire_named(app, i, &format!("editor.{index}.KeyPressed"), Data::String(key.to_owned()));
    }
    requests::carry_out(app, tx);
}

/// Enter in a plugin's field: its editor's `Submitted` fires with the text.
pub fn submitted(app: &mut App, plugin: &str, index: usize, tx: &mut Tx) {
    let text = editors::text_in(app, plugin, index);
    if let Some(i) = app.plugins.find(plugin) {
        fire_named(app, i, &format!("editor.{index}.Submitted"), Data::String(text));
    }
    requests::carry_out(app, tx);
}

/// Text changed in a plugin's bare field: fires `editor.{index}.Changed` synchronously so
/// address-bar inline completion and suggestion rows update in the same frame as the keystroke,
/// then syncs the editor & address-selection watch stamps against the post-handler state.
pub fn input_changed(app: &mut App, plugin: &str, index: usize, tx: &mut Tx) {
    let text = editors::text_in(app, plugin, index);
    if let Some(i) = app.plugins.find(plugin) {
        let name = format!("editor.{index}.Changed");
        fire_named(app, i, &name, Data::String(text));
        let p = &app.plugins.list[i];
        services::sync_editor_watches(app, p, index);
    }
    requests::carry_out(app, tx);
}

/// `--plugin-index`: each plugin, where it runs from, its state, and what it contributed.
pub fn print_index(app: &App) {
    for p in &app.plugins.list {
        eprintln!(
            "plugin index: plugin: {} {} (contract {}, {}, {}) from {}",
            p.manifest.id,
            p.manifest.version,
            p.manifest.contract,
            p.tier.label(),
            p.life.label(),
            p.origin.describe()
        );
        if let Some(e) = p.life.why() {
            eprintln!("plugin index: error: {}: {e}", p.manifest.id);
        }
        let c = p.half.contribs.borrow();
        for x in &c.panels {
            eprintln!(
                "plugin index: panel: {} {}{}",
                x.key,
                x.spec.title,
                if x.spec.launcher == Some(false) { ", no launcher" } else { "" }
            );
        }
        for x in &c.commands {
            eprintln!(
                "plugin index: command: {} {} [{}] section {:?}{}",
                x.key,
                x.spec.title,
                x.spec.bind.as_deref().unwrap_or_default(),
                x.spec.section,
                if x.spec.hidden == Some(true) { ", hidden" } else { "" }
            );
        }
        for x in &c.slots {
            eprintln!("plugin index: slot: {} {} (order {})", x.key, x.spec.at, x.spec.order.unwrap_or(0));
        }
        for x in &c.popovers {
            eprintln!("plugin index: popover: {}", x.key);
        }
        for x in &c.settings {
            eprintln!("plugin index: setting: {} {}", x.key, x.spec.title);
        }
    }
}
