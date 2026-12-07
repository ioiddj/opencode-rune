//! PsychoScript plugins' panels in a session's side region. Each running plugin that adds panels
//! is a provider of its own (`App::all_panels`), keyed as Desktop keys a plugin's tabs: a panel
//! without `list` is one tab, `<plugin>:<panel>`; an instance panel's tabs are
//! `<plugin>:<instance>`, as its `list` names them, and share one mounted render.
//!
//! Its `session.panel` menu items are its entries in the `+` menu and the New tab view.

use opencode_plugin_spec::{PanelPane, PanelSpec, PanelTab};
use rune::{El, Tx, col};
use rune_psychoscript::{Data, JsFn};

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use super::panel_cache::{AnswerKeyRef, ListedKeyRef, deps_may_reenter};
pub(crate) use super::panel_cache::{AnswerEntry, AnswerKey, DepDeduper, Listed, ListedKey, answer_key_session, hash_cached_deps};
use super::surfaces::{render_lazy, stamp_surface_deps};
use crate::App;
use crate::palette::Pal;
use crate::panels::{ClosedPanelTab, ClosedTabInfo, PanelLauncherDesc, PanelRegistration, PanelSessionCtx, PanelTabDesc, PanelViewCtx, SessionPane};
use crate::plugin_host::icons::{intern, resolve};
use crate::plugin_host::services::map;
use crate::plugin_host::{Plugin, commands, cx, dormant, epoch};

/// One panel of a plugin: its spec and the functions it handed over.
struct Panel {
    spec: PanelSpec,
    list: Option<JsFn>,
    on_focus: Option<JsFn>,
    on_close: Option<JsFn>,
    is_wide: Option<JsFn>,
    tab_title: Option<JsFn>,
    enabled: Option<JsFn>,
    closed_tab: Option<JsFn>,
    restore: Option<JsFn>,
}

/// `f(args)` of plugin `i`, the last answer while nothing it read changed.
pub(crate) fn answer(app: &App, i: usize, key: &str, f: &JsFn, args: &[Data]) -> Option<Data> {
    let plugins = rune::Tracked::untracked(&app.plugins);
    let p = &plugins.list[i];
    let script = p.adopted_script()?;
    let base = |deps: &[cx::Dep]| {
        let mut h = std::hash::DefaultHasher::new();
        (p.half.surface_version(Some(script)), epoch(), stamp_surface_deps(app, plugins, deps)).hash(&mut h);
        h.finish()
    };
    let lookup: &(dyn AnswerKeyRef + '_) = &(&*p.half.id, key);
    let deferred = {
        let answers = plugins.panel_answers.borrow();
        match answers.get(lookup) {
            Some((v, d, deps)) if deps_may_reenter(deps) => Some((*v, d.clone(), deps.clone())),
            Some((v, d, deps)) if *v == base(deps) => return d.clone(),
            _ => None,
        }
    };
    if let Some((v, d, deps)) = deferred
        && v == base(&deps)
    {
        return d;
    }
    let t0 = crate::files::trace::on().then(rune::time::Instant::now);
    let (out, deps) = cx::recording(|| cx::enter(app, || script.eval_fn(f, args).ok()));
    if let Some(t0) = t0 {
        crate::files::trace::plugin(&p.half.id, "answer", &format!("{}:{key}", p.half.id), "", t0.elapsed().as_micros() as u64);
    }
    let v = base(&deps);
    let mut answers = plugins.panel_answers.borrow_mut();
    if let Some(slot) = answers.get_mut(lookup) {
        *slot = (v, out.clone(), deps);
    } else {
        answers.insert(AnswerKey { plugin: Rc::clone(&p.half.id), key: key.to_owned() }, (v, out.clone(), deps));
    }
    out
}

/// A provider per running plugin with panels or `session.panel` menu items, ordered by its
/// panels' lowest `order`.
pub fn providers(app: &App) -> Vec<PanelRegistration> {
    rune::Tracked::untracked(&app.plugins)
        .listed()
        .filter_map(|(_, p)| {
            let c = p.half.contribs.borrow();
            let items = c.menu_items.iter().any(|m| m.spec.menu == opencode_plugin_spec::MenuName::SessionPanel);
            if c.panels.is_empty() && !items {
                return None;
            }
            let order = c.panels.iter().filter_map(|c| c.spec.order).min().unwrap_or(40) as i32;
            // A transient panel's tabs leave the strip once its `list` no longer names them.
            let transient = c.panels.iter().any(|c| c.spec.transient == Some(true));
            Some(PanelRegistration::new(intern(&p.manifest.id), order, pane(c.panels.first().and_then(|f| f.spec.pane)), transient))
        })
        .collect()
}

fn pane(p: Option<PanelPane>) -> SessionPane {
    match p {
        Some(PanelPane::Bottom) => SessionPane::Bottom,
        _ => SessionPane::Side,
    }
}

/// Narrow lookup for one owner panel's `(plugin_idx, spec_id, is_instance, fn)` without
/// cloning every `PanelSpec` or unused `JsFn` on hot memo-hit frames.
fn find_panel_fn(app: &App, plugin: &str, tab: &str, name: &str) -> Option<(usize, String, bool, JsFn)> {
    let plugins = rune::Tracked::untracked(&app.plugins);
    let (i, p) = plugins.running().find(|(_, p)| p.manifest.id == plugin)?;
    let c = p.half.contribs.borrow();
    let k = c
        .panels
        .iter()
        .position(|q| q.f("list").is_none() && q.spec.id == tab)
        .or_else(|| c.panels.iter().position(|q| q.f("list").is_some()))?;
    let q = &c.panels[k];
    Some((i, q.spec.id.clone(), q.f("list").is_some(), q.f(name)?.clone()))
}

fn hash_json(v: &serde_json::Value, h: &mut impl Hasher) {
    match v {
        serde_json::Value::Null => 0u8.hash(h),
        serde_json::Value::Bool(b) => (1u8, b).hash(h),
        serde_json::Value::Number(n) => {
            2u8.hash(h);
            if let Some(i) = n.as_i64() {
                (0u8, i).hash(h);
            } else if let Some(u) = n.as_u64() {
                (1u8, u).hash(h);
            } else if let Some(f) = n.as_f64() {
                (2u8, if f == 0.0 { 0.0f64.to_bits() } else { f.to_bits() }).hash(h);
            }
        }
        serde_json::Value::String(s) => (3u8, s).hash(h),
        serde_json::Value::Array(items) => {
            (4u8, items.len()).hash(h);
            for item in items {
                hash_json(item, h);
            }
        }
        serde_json::Value::Object(fields) => {
            (5u8, fields.len()).hash(h);
            for (k, val) in fields {
                k.hash(h);
                hash_json(val, h);
            }
        }
    }
}

/// The running plugin `plugin` and its panels.
fn panels(app: &App, plugin: &str) -> Option<(usize, Vec<Panel>)> {
    let (i, p) = rune::Tracked::untracked(&app.plugins).running().find(|(_, p)| p.manifest.id == plugin)?;
    let c = p.half.contribs.borrow();
    let all = c
        .panels
        .iter()
        .map(|c| Panel {
            spec: c.spec.clone(),
            list: c.f("list").cloned(),
            on_focus: c.f("onFocus").cloned(),
            on_close: c.f("onClose").cloned(),
            is_wide: c.f("isWide").cloned(),
            tab_title: c.f("tabTitle").cloned(),
            enabled: c.f("enabled").cloned(),
            closed_tab: c.f("closedTab").cloned(),
            restore: c.f("restore").cloned(),
        })
        .collect();
    Some((i, all))
}

/// Whether plugin `i` offers panel `p` for `session` (`PanelSpec.enabled`): its function's
/// answer for the session ([`answer`]), else its value.
fn offered(app: &App, i: usize, p: &Panel, session: &str) -> bool {
    let Some(f) = &p.enabled else { return p.spec.enabled != Some(false) };
    answer(app, i, &format!("enabled:{}:{session}", p.spec.id), f, &[Data::String(session.to_owned())]) == Some(Data::Bool(true))
}

/// The panel that draws tab `tab`: the panel of that id, else the instance panel.
fn owner(all: &[Panel], tab: &str) -> Option<usize> {
    all.iter().position(|p| p.list.is_none() && p.spec.id == tab).or_else(|| all.iter().position(|p| p.list.is_some()))
}

fn icon_of(plugin: &str, spec: &PanelSpec) -> &'static rune::Icon {
    resolve(plugin, spec.icon.as_deref().unwrap_or("window-analytics"))
}

/// The plugin's tabs for the routed session: one per single panel, and the instance panels'
/// open tabs as their `list` names them.
pub fn list(app: &App, ctx: &PanelSessionCtx) -> Vec<PanelTabDesc> {
    let Some((i, all)) = panels(app, ctx.plugin) else { return Vec::new() };
    let mut out = Vec::new();
    for p in all.iter().filter(|p| offered(app, i, p, ctx.session_id)) {
        let Some(list) = &p.list else {
            let title = match p.tab_title.as_ref().and_then(|f| {
                answer(app, i, &format!("title:{}:{}", p.spec.id, ctx.session_id), f, &[Data::String(ctx.session_id.to_owned())])
            }) {
                Some(Data::String(t)) => t,
                _ => p.spec.title.clone(),
            };
            let mut tab = PanelTabDesc::new(p.spec.id.clone(), title).icon(icon_of(ctx.plugin, &p.spec));
            if p.spec.transient == Some(true) {
                tab = tab.transient();
            }
            if p.spec.first == Some(true) {
                tab = tab.first();
            }
            if p.spec.fallback == Some(true) {
                tab = tab.fallback();
            }
            out.push(tab);
            continue;
        };
        let open: Vec<String> = ctx.open_ids.iter().filter(|id| !all.iter().any(|q| q.list.is_none() && q.spec.id == **id)).cloned().collect();
        if open.is_empty() {
            continue;
        }
        let Some(tabs) = listed(app, &rune::Tracked::untracked(&app.plugins).list[i], list, ctx.plugin, &p.spec.id, ctx.session_id, &open) else {
            continue;
        };
        let group = intern(&p.spec.id);
        out.extend(tabs.iter().filter(|t| open.contains(&t.instance)).map(|t| instance_tab(ctx.plugin, &p.spec, group, t)));
    }
    out
}

/// `list(session, open)` of an instance panel, asked again only when the script ran, the open
/// tabs changed, or something the last call read did: the strip is built every frame, and an
/// unchanged frame enters no VM.
fn listed(app: &App, owner: &Plugin, list: &JsFn, plugin: &str, panel: &str, session: &str, open: &[String]) -> Option<Rc<[PanelTab]>> {
    let script = owner.adopted_script()?;
    let mut h = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&(owner.half.surface_version(Some(script)), open), &mut h);
    let asked = std::hash::Hasher::finish(&h);
    let plugins = rune::Tracked::untracked(&app.plugins);
    let lookup: &(dyn ListedKeyRef + '_) = &(plugin, panel, session);
    let deferred = {
        let map = plugins.panel_listed.borrow();
        match map.get(lookup) {
            Some(l) if l.asked != asked => None,
            Some(l) if deps_may_reenter(&l.reads) => Some((l.read, l.reads.clone(), Rc::clone(&l.tabs))),
            Some(l) if stamp_surface_deps(app, plugins, &l.reads) == l.read => return Some(Rc::clone(&l.tabs)),
            _ => None,
        }
    };
    if let Some((read, reads, tabs)) = deferred
        && stamp_surface_deps(app, plugins, &reads) == read
    {
        return Some(tabs);
    }
    let t0 = crate::files::trace::on().then(rune::time::Instant::now);
    let open_data = Data::List(open.iter().cloned().map(Data::String).collect());
    let (answer, reads) = cx::recording(|| cx::enter(app, || script.eval_fn(list, &[Data::String(session.to_owned()), open_data]).ok()));
    if let Some(t0) = t0 {
        crate::files::trace::plugin(plugin, "list", &format!("{panel}:{session}"), &format!("{open:?}"), t0.elapsed().as_micros() as u64);
    }
    let tabs: Rc<[PanelTab]> = answer.and_then(|d| d.decode::<Vec<PanelTab>>().ok()).unwrap_or_default().into();
    let read = stamp_surface_deps(app, plugins, &reads);
    let mut map = plugins.panel_listed.borrow_mut();
    if let Some(slot) = map.get_mut(lookup) {
        *slot = Listed { asked, reads, read, tabs: Rc::clone(&tabs) };
    } else {
        map.insert(
            ListedKey { plugin: plugin.to_owned(), panel: panel.to_owned(), session: session.to_owned() },
            Listed { asked, reads, read, tabs: Rc::clone(&tabs) },
        );
    }
    Some(tabs)
}

fn instance_tab(plugin: &str, spec: &PanelSpec, group: &'static str, t: &PanelTab) -> PanelTabDesc {
    let icon = match (&t.icon, &t.file) {
        (Some(name), _) => resolve(plugin, name),
        (None, Some(file)) => rune_theme_opencode::file_icons::file(opencode_kit::path::basename(file)),
        (None, None) => icon_of(plugin, spec),
    };
    let mut tab = PanelTabDesc::new(t.instance.clone(), t.title.clone()).icon(icon).group(group).missing(t.missing == Some(true));
    if let Some(file) = &t.file {
        tab = tab.file(file.clone());
    }
    if t.pinned == Some(true) {
        tab = tab.pinned();
    }
    if t.transient == Some(true) {
        tab = tab.transient();
    }
    if t.draggable == Some(false) {
        tab = tab.undraggable();
    }
    if t.fallback == Some(true) {
        tab = tab.fallback();
    }
    if t.hidden == Some(true) {
        tab = tab.hidden();
    }
    tab
}

/// What a panel's functions receive about tab `tab` of `session`.
fn props(app: &App, panel: &Panel, session: &str, tab: &str, active: bool, placement: &str, size: (f32, f32)) -> Data {
    let directory = app.session(session).map_or("", |s| s.directory.as_str()).to_owned();
    let instance = if panel.list.is_some() { Data::String(tab.to_owned()) } else { Data::Nil };
    map([
        ("sessionId", Data::String(session.to_owned())),
        ("directory", Data::String(directory)),
        ("instance", instance),
        ("active", Data::Bool(active)),
        ("placement", Data::String(placement.into())),
        ("width", Data::Integer(size.0.round() as i64)),
        ("height", Data::Integer(size.1.round() as i64)),
    ])
}

/// Coarse 32 px floor-bucket step for active divider drags (`512` is an exact multiple of 32).
/// Terminal cols/rows and container breakpoints update live per 32 px span, snapping exact on `Phase::Up`.
const RESIZE_BUCKET_PX: i64 = 32;
const MAX_DRAG_SIZES: usize = 128;

fn quantize_resize_px(v: i64) -> i64 {
    if v <= 0 { 0 } else { (v / RESIZE_BUCKET_PX * RESIZE_BUCKET_PX).max(1) }
}

fn quantize_resize_f32(v: f32) -> i64 {
    if !v.is_finite() || v <= 0.0 { 0 } else { quantize_resize_px(v.floor() as i64) }
}

fn is_sidebar_dragging(app: &App) -> bool {
    let dragging = matches!(rune::Tracked::untracked(&app.gestures.sidebar_drag), crate::view::sidebar::Resize::Dragging(_));
    if dragging { let _ = &*app.gestures.sidebar_drag; }
    dragging
}

fn store_drag_size(cache: &std::cell::RefCell<std::collections::HashMap<String, (i64, i64)>>, key: &str, value: (i64, i64)) {
    let mut map = cache.borrow_mut();
    if map.len() >= MAX_DRAG_SIZES && !map.contains_key(key) { map.clear(); }
    map.insert(key.to_owned(), value);
}

fn resolve_drag_axis(prev: Option<i64>, exact: i64, resizing: bool) -> i64 {
    if !resizing { return exact; }
    let q_exact = quantize_resize_px(exact);
    prev.filter(|&p| quantize_resize_px(p) == q_exact).unwrap_or(q_exact)
}

fn resolve_drag_size(cache: &std::cell::RefCell<std::collections::HashMap<String, (i64, i64)>>, surface: &str, exact: (i64, i64), resize_w: bool, resize_h: bool, compact: bool) -> (i64, i64) {
    let prev = cache.borrow().get(surface).copied();
    if compact {
        if prev.is_some() { cache.borrow_mut().remove(surface); }
        return exact;
    }
    let resolved = (resolve_drag_axis(prev.map(|(w, _)| w), exact.0, resize_w), resolve_drag_axis(prev.map(|(_, h)| h), exact.1, resize_h));
    if prev != Some(resolved) { store_drag_size(cache, surface, resolved); }
    resolved
}

/// `app.side_width(laid_w)` quantized to `RESIZE_BUCKET_PX` while a horizontal divider drag is
/// active (holding the starting idle width within its initial 32 px bucket and bypassing/clearing
/// while compact so compact-to-full promotion emits the promoted width), snapping exact on `Phase::Up`.
pub(crate) fn side_width_for_plugin(app: &App) -> f32 {
    let side = app.kernel.slots.get(&crate::panels::SIDE);
    let exact = app.side_width(side.laid_w.get());
    let plugins = rune::Tracked::untracked(&app.plugins);
    let is_compact = crate::panels::width::side_bar_hidden(app);
    if is_compact {
        plugins.drag_side_width.set(None);
        return exact;
    }
    let resizing = side.chat_resize.dragging() || is_sidebar_dragging(app);
    if !resizing {
        plugins.drag_side_width.set(Some(exact));
        return exact;
    }
    let q_exact = quantize_resize_f32(exact);
    if let Some(held) = plugins.drag_side_width.get()
        && quantize_resize_f32(held) == q_exact
    {
        return held;
    }
    let q = q_exact as f32;
    plugins.drag_side_width.set(Some(q));
    q
}

/// Returns `(resizing_width, resizing_height)` for `pane`.
///
/// `sidebar_drag` is probed untracked while idle so left-sidebar drags do not subscribe or
/// invalidate `side-region` when `side_width` is unchanged; once a resize frame enters `render`
/// mid-drag, a tracked read is registered so `Phase::Up` wakes the region once for exact pixels.
fn active_resize_axes(app: &App, pane: SessionPane, mobile: bool) -> (bool, bool) {
    if mobile {
        return (false, false);
    }
    let side = app.kernel.slots.get(&crate::panels::SIDE);
    let sidebar_dragging = is_sidebar_dragging(app);
}

/// The tab key of plugin `plugin`'s panel `panel`, or of its instance `instance`.
pub fn tab_key(plugin: &str, panel: &str, instance: Option<&str>) -> String {
    match instance {
        Some(i) if !i.is_empty() => crate::panels::panel_key(plugin, i),
        _ => crate::panels::panel_key(plugin, panel),
    }
}
