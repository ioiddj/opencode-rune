//! Settings > Models > Title generation model (`packages/app/src/settings/models/title-model.ts`,
//! `models.tsx`, `opencode#67747`): reads and writes global config `agents.title.model` via
//! `GET /api/config` and `PATCH /api/experimental/config`, letting the user choose any connected
//! model (including ones hidden from the primary coding picker) with an optional effort variant,
//! or reset back to Automatic (`null`).

use std::collections::HashMap;

use opencode_i18n::t;
use opencode_kit::model::Model;
use opencode_kit::servers::ServerKey;
use opencode_ui::focus::FocusExt;
use opencode_ui::palette::Pal;
use opencode_ui::popup::{self, Item, Menu, MenuButton as _, PopupHost};
use rune::{Align, Color, El, TextStyle, Tx, col, icon, row, text};
use rune_theme_opencode::icons as ic;
use serde_json::Value;

use crate::host::SettingsHost;
use crate::jobs::{SettingsJob, SettingsRequest};
use crate::pages::models::POPULAR;

const CTRL: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);

/// Parsed `providerID/modelID[#variant]` reference (`TitleModelRef`, `title-model.ts:16-20`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleModelRef {
    pub provider_id: String,
    pub model_id: String,
    pub variant: Option<String>,
}

/// Parses `provider/model` or `provider/model#variant` (`parseTitleModelRef`, `title-model.ts:38-56`).
pub fn parse_title_model_ref(raw: &str) -> Option<TitleModelRef> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (provider_id, rest) = trimmed.split_once('/')?;
    if provider_id.is_empty() || rest.is_empty() {
        return None;
    }
    let (model_id, variant) = match rest.split_once('#') {
        Some((m, v)) => (m, (!v.is_empty()).then(|| v.to_owned())),
        None => (rest, None),
    };
    if model_id.is_empty() {
        return None;
    }
    Some(TitleModelRef {
        provider_id: provider_id.to_owned(),
        model_id: model_id.to_owned(),
        variant,
    })
}

/// Formats a config `agents.title.model` value (string or `{ providerID, model, variant? }`)
/// into the canonical string form (`formatConfigModelSelection`, `title-model.ts:22-28`).
pub(crate) fn format_config_value(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.trim().to_owned();
    }
    let Some(obj) = v.as_object() else { return String::new() };
    let (Some(provider), Some(model)) = (obj.get("providerID").and_then(Value::as_str), obj.get("model").and_then(Value::as_str)) else {
        return String::new();
    };
    if provider.is_empty() || model.is_empty() {
        return String::new();
    }
    match obj.get("variant").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        Some(variant) => format!("{provider}/{model}#{variant}"),
        None => format!("{provider}/{model}"),
    }
}

/// Extracts the latest global-document `agents.title.model` from `GET /api/config` entries
/// (`extractGlobalTitleModel`, `title-model.ts:30-36`).
pub fn extract_global_title_model(entries: &[Value]) -> String {
    let end = entries.iter().position(|e| e["type"] == "directory").unwrap_or(entries.len());
    entries[..end]
        .iter()
        .filter(|e| e["type"] == "document")
        .filter_map(|e| e["info"]["agents"]["title"].get("model"))
        .next_back()
        .map(format_config_value)
        .unwrap_or_default()
}

/// Extracts the latest global-document `model` (the default) from `GET /api/config` entries.
pub fn extract_global_model(entries: &[Value]) -> String {
    let end = entries.iter().position(|e| e["type"] == "directory").unwrap_or(entries.len());
    entries[..end]
        .iter()
        .filter(|e| e["type"] == "document")
        .filter_map(|e| e["info"].get("model"))
        .next_back()
        .map(format_config_value)
        .unwrap_or_default()
}

/// Per-server cached value of `agents.title.model` for Settings > Models.
#[derive(Default)]
pub struct State {
    pub values: HashMap<ServerKey, String>,
}

impl State {
    pub fn current(&self, server: &ServerKey) -> &str {
        self.values.get(server).map_or("", String::as_str)
    }
}

/// Reads `GET /api/config` for the selected server to populate the Title generation model row.
pub fn load(s: &mut dyn SettingsHost) {
    let key = s.settings_pages().server.key.clone();
    s.spawn_job(SettingsJob::ForServer {
        server: key.clone(),
        request: SettingsRequest::LoadTitleModel { key },
    });
}

/// Optimistically sets `agents.title.model` on the selected server and writes `PATCH /api/experimental/config`.
pub fn select(s: &mut dyn SettingsHost, value: String) {
    let key = s.settings_pages().server.key.clone();
    let previous = s
        .settings_pages_mut()
        .title_model
        .values
        .insert(key.clone(), value.clone())
        .unwrap_or_default();
    if previous == value {
        return;
    }
    s.spawn_job(SettingsJob::ForServer {
        server: key.clone(),
        request: SettingsRequest::SetTitleModel { key, value, previous },
    });
}

/// Reads `GET /api/config` for the selected server to populate the Default model row.
pub fn load_default(s: &mut dyn SettingsHost) {
    let key = s.settings_pages().server.key.clone();
    s.spawn_job(SettingsJob::ForServer {
        server: key.clone(),
        request: SettingsRequest::LoadDefaultModel { key },
    });
}

/// Optimistically sets Rune's local default model. The server's `PATCH /api/experimental/config`
/// accepts only `{shell, agents}` and silently drops a top-level `model`, so the pick is kept
/// locally (`""` clears it ⇒ Automatic ⇒ the server-configured default applies in the picker).
pub fn select_default(s: &mut dyn SettingsHost, value: String) {
    let key = s.settings_pages().server.key.clone();
    let previous = s
        .settings_pages_mut()
        .default_model
        .values
        .insert(key.clone(), value.clone())
        .unwrap_or_default();
    if previous == value {
        return;
    }
    s.set_local_default_model(value);
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub(crate) fn build_menu(s: &dyn SettingsHost, current: &str, title: String, automatic: String, prefix: &str) -> Menu {
    let mut menu = Menu::new(title)
        .align(Align::End)
        .gap(4.0)
        .item(Item::new("", automatic.clone()).checked(current.is_empty()));

    // Allow picking any connected model, even ones hidden from the primary coding picker.
    let mut models: Vec<&Model> = s.models().iter().collect();
    let rank = |m: &Model| match POPULAR.iter().position(|p| *p == m.provider) {
        Some(at) => (at, String::new()),
        None => (POPULAR.len(), m.group.to_lowercase()),
    };
    models.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| rune::text::compare_names(&a.name, &b.name)));
    if models.is_empty() {
        return menu;
    }

    let mut groups: Vec<(String, Vec<&Model>)> = Vec::new();
    for m in models {
        match groups.last_mut() {
            Some((p, list)) if *p == m.provider => list.push(m),
            _ => groups.push((m.provider.clone(), vec![m])),
        }
    }

    for (provider, items) in groups {
        let group_label = items.first().map_or_else(|| provider.clone(), |m| m.group.to_string());
        let mut sub = Menu::new(group_label.clone());
        for m in items {
            let base = format!("{}/{}", m.provider, m.id);
            let exhausted = s.model_exhausted(m);
            let label = |name: &str| {
                if exhausted {
                    format!("{name} · {}", t!("usage.budget.reached"))
                } else {
                    name.to_owned()
                }
            };
            if m.variants.is_empty() {
                let checked = current == base;
                sub = sub.item(Item::new(base, label(&m.name)).checked(checked).enabled(!exhausted));
            } else {
                let display = label(&m.name);
                let base_label = capitalize(&automatic);
                let mut vsub = Menu::new(display.clone())
                    .item(Item::new(base.clone(), label(&base_label)).checked(current == base).enabled(!exhausted));
                for v in &m.variants {
                    let full = format!("{base}#{v}");
                    let checked = current == full;
                    let variant_label = capitalize(v);
                    vsub = vsub.item(Item::new(full, label(&variant_label)).checked(checked).enabled(!exhausted));
                }
                sub = sub.submenu(format!("{prefix}-sub-{base}"), display, vsub);
            }
        }
        menu = menu.submenu(format!("{prefix}-prov-{provider}"), group_label, sub);
    }
    menu
}

/// One model-choice card on Settings > Models (title generation, or the global default):
/// a trigger naming the current pick beside its reset, opening the grouped model menu.
pub(crate) fn model_section<H: SettingsHost + PopupHost + 'static>(
    s: &H,
    p: &Pal,
    anchor: &str,
    control_key: &str,
    list_key: &str,
    menu_prefix: &str,
    title: String,
    description: String,
    automatic: String,
    current: String,
    select: fn(&mut dyn SettingsHost, String),
) -> El {
    let parsed = parse_title_model_ref(&current);
    let selected = parsed.as_ref().and_then(|r| {
        s.models()
            .iter()
            .find(|m| m.provider == r.provider_id && m.id == r.model_id)
    });
    let label_text = if current.is_empty() {
        automatic.clone()
    } else if let Some(m) = selected {
        m.name.clone()
    } else {
        current.clone()
    };

    let menu_open = s.popup().open_at(anchor);
    let mut trigger_label = row().center_y().gap(4.0).shrink().min_w(0.0);
    if let Some(m) = selected {
        trigger_label = trigger_label
            .child(text(m.group.to_string()).font(CTRL).color(p.faint).truncate())
            .child(text("/").font(CTRL).color(p.faint));
    }
    trigger_label = trigger_label.child(text(label_text).font(CTRL).color(p.text).truncate());
    if let (Some(_), Some(variant)) = (selected, parsed.as_ref().and_then(|r| r.variant.as_deref())) {
        trigger_label = trigger_label.child(text(capitalize(variant)).font(CTRL).color(p.faint).ml(4.0));
    }

    let anchor_key = anchor.to_owned();
    let menu_title = title.clone();
    let menu_automatic = automatic.clone();
    let menu_prefix = menu_prefix.to_owned();
    let trigger = row()
        .key(anchor_key.clone())
        .role("button")
        .label(title.clone())
        .expanded(menu_open)
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .focus_default(p)
        .fill(if menu_open { p.pressed } else { Color::TRANSPARENT })
        .hover(if menu_open { p.pressed } else { p.layer2 })
        .press(p.pressed)
        .menu_button(anchor_key.clone(), {
            let menu_title = menu_title.clone();
            let menu_automatic = menu_automatic.clone();
            let menu_prefix = menu_prefix.clone();
            let current = current.clone();
            let anchor_key = anchor_key.clone();
            move |s: &mut H, tx: &mut Tx| {
                let menu = build_menu(s, &current, menu_title.clone(), menu_automatic.clone(), &menu_prefix);
                popup::open(s, menu, &anchor_key, tx, move |s: &mut H, picked, tx| {
                    if let Some(val) = picked {
                        tx.instant();
                        select(s, val.to_owned());
                    }
                });
            }
        })
        .child(trigger_label)
        .child(icon(&ic::CHEVRON_DOWN, 14.0).color(p.icon_muted));

    let reset = (!current.is_empty()).then(|| {
        row()
            .key(format!("{anchor}-reset"))
            .role("button")
            .label_static(t!("common.reset"))
            .h(28.0)
            .px(8.0)
            .center_y()
            .radius(6.0)
            .focus_default(p)
            .hover(p.layer2)
            .press(p.pressed)
            .on_press(move |s: &mut H, tx: &mut Tx| {
                tx.instant();
                select(s, String::new());
            })
            .child(text(t!("common.reset")).font(CTRL).color(p.muted))
    });

    let control = row()
        .key(control_key)
        .center_y()
        .gap(8.0)
        .children(reset)
        .child(trigger);

    let row_el = crate::setting(p, anchor, &title, &description, control);
    col()
        .key("settings-models-preferences")
        .w_full()
        .mb(12.0)
        .child(crate::list(p, list_key, vec![row_el]))
}

/// Top card on Settings > Models (`.settings-models-preferences`, `models.tsx:268-304`).
pub fn section<H: SettingsHost + PopupHost + 'static>(s: &H, p: &Pal) -> El {
    let server = &s.settings_pages().server.key;
    let current = s.settings_pages().title_model.current(server).to_owned();
    model_section(
        s,
        p,
        "settings-title-model",
        "settings-models-title-control",
        "settings-models-title-model-list",
        "title-model",
        t!("settings.models.titleModel.title").to_owned(),
        t!("settings.models.titleModel.description").to_owned(),
        t!("settings.models.titleModel.automatic").to_owned(),
        current,
        select,
    )
}

/// Default model card on Settings > Models: the global `model` new sessions start with
/// when no agent names one.
pub fn default_section<H: SettingsHost + PopupHost + 'static>(s: &H, p: &Pal) -> El {
    let server = &s.settings_pages().server.key;
    let current = s.settings_pages().default_model.current(server).to_owned();
    model_section(
        s,
        p,
        "settings-default-model",
        "settings-models-default-control",
        "settings-models-default-model-list",
        "default-model",
        t!("settings.models.defaultModel.title").to_owned(),
        t!("settings.models.defaultModel.description").to_owned(),
        t!("settings.models.defaultModel.automatic").to_owned(),
        current,
        select_default,
    )
}

fn select_swap_provider(s: &mut dyn SettingsHost, value: String) {
    s.set_exhausted_swap_provider(value);
}

fn select_swap_model(s: &mut dyn SettingsHost, value: String) {
    s.set_exhausted_swap_model(value);
}

/// Providers offered by the exhausted-swap provider menu: every distinct provider in the
/// catalog, Popular first then by group name (the title/default menu's rank), labelled by
/// its first model's group (that model's provider name, or the provider id).
fn swap_provider_menu(s: &dyn SettingsHost, current: &str, enabled: bool) -> Menu {
    let mut menu = Menu::new(t!("settings.models.exhausted.provider.title").to_owned()).align(Align::End).gap(4.0);
    let mut models: Vec<&Model> = s.models().iter().collect();
    let rank = |m: &Model| match POPULAR.iter().position(|p| *p == m.provider) {
        Some(at) => (at, String::new()),
        None => (POPULAR.len(), m.group.to_lowercase()),
    };
    models.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| rune::text::compare_names(&a.name, &b.name)));
    let mut seen: Vec<&str> = Vec::new();
    for m in models {
        if seen.contains(&m.provider.as_str()) {
            continue;
        }
        seen.push(m.provider.as_str());
        let label = if m.group.is_empty() { m.provider.clone() } else { m.group.to_string() };
        menu = menu.item(Item::new(m.provider.clone(), label).checked(m.provider.as_str() == current).enabled(enabled));
    }
    menu
}

/// Models offered by the exhausted-swap model menu: Automatic (empty value) first, then the
/// chosen provider's models, free first then by name; exhausted models are suffixed and
/// disabled. Values are bare model ids (the provider is the separate swap-provider setting).
fn swap_model_menu(s: &dyn SettingsHost, provider: &str, current: &str, enabled: bool) -> Menu {
    let mut menu = Menu::new(t!("settings.models.exhausted.model.title").to_owned())
        .align(Align::End)
        .gap(4.0)
        .item(
            Item::new(String::new(), t!("settings.models.defaultModel.automatic").to_owned())
                .checked(current.is_empty())
                .enabled(enabled),
        );
    let mut models: Vec<&Model> = s.models().iter().filter(|m| m.provider == provider).collect();
    models.sort_by(|a, b| b.free.cmp(&a.free).then_with(|| rune::text::compare_names(&a.name, &b.name)));
    for m in models {
        let exhausted = s.model_exhausted(m);
        let label = if exhausted {
            format!("{} · {}", m.name, t!("usage.budget.reached"))
        } else {
            m.name.clone()
        };
        menu = menu.item(Item::new(m.id.clone(), label).checked(m.id.as_str() == current).enabled(enabled && !exhausted));
    }
    menu
}

/// A menu-button trigger naming the current pick (`group / label`), opening `build`'s menu
/// and writing the pick through `select`; inert when `enabled` is off (the swap toggle).
fn choice_trigger<H: SettingsHost + PopupHost + 'static, F: Fn(&dyn SettingsHost) -> Menu + 'static>(
    s: &H,
    p: &Pal,
    anchor: &str,
    title: String,
    label_text: String,
    group: Option<String>,
    enabled: bool,
    build: F,
    select: fn(&mut dyn SettingsHost, String),
) -> El {
    let menu_open = s.popup().open_at(anchor);
    let mut label_row = row().center_y().gap(4.0).shrink().min_w(0.0);
    if let Some(group) = group {
        label_row = label_row
            .child(text(group).font(CTRL).color(p.faint).truncate())
            .child(text("/").font(CTRL).color(p.faint));
    }
    label_row = label_row.child(text(label_text).font(CTRL).color(p.text).truncate());

    let anchor_key = anchor.to_owned();
    let trigger = row()
        .key(anchor_key.clone())
        .role("button")
        .label(title)
        .expanded(menu_open)
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .focus_default(p)
        .fill(if menu_open { p.pressed } else { Color::TRANSPARENT })
        .hover(if menu_open { p.pressed } else { p.layer2 })
        .press(p.pressed)
        .child(label_row)
        .child(icon(&ic::CHEVRON_DOWN, 14.0).color(p.icon_muted));
    if enabled {
        let anchor_key = anchor_key.clone();
        trigger.menu_button(anchor_key.clone(), move |s: &mut H, tx: &mut Tx| {
            let menu = build(s);
            popup::open(s, menu, &anchor_key, tx, move |s: &mut H, picked, tx| {
                if let Some(val) = picked {
                    tx.instant();
                    select(s, val.to_owned());
                }
            });
        })
    } else {
        trigger.disabled(true)
    }
}

/// "When a model is exhausted" card on Settings > Models: swap automatically to a chosen
/// provider/model (or Automatic) instead of stopping on the blocking limit panel. Off keeps
/// today's blocking behaviour and disables the two menus below the toggle.
pub fn exhausted_section<H: SettingsHost + PopupHost + 'static>(s: &H, p: &Pal) -> El {
    let settings = s.settings();
    let on = settings.exhausted_model_swap;
    let provider = settings.exhausted_swap_provider.clone();
    let model_id = settings.exhausted_swap_model.clone();

    let toggle_title = t!("settings.models.exhausted.title").to_owned();
    let toggle_description = t!("settings.models.exhausted.description").to_owned();
    let toggle = crate::switch(p, "settings-exhausted-swap-switch", on).on_press(move |s: &mut H| s.set_exhausted_model_swap(!on));
    let toggle_row = crate::setting(p, "settings-exhausted-swap", &toggle_title, &toggle_description, toggle);

    let provider_label = match s.models().iter().find(|m| m.provider == provider) {
        Some(m) if !m.group.is_empty() => m.group.to_string(),
        _ => provider.clone(),
    };
    let provider_title = t!("settings.models.exhausted.provider.title").to_owned();
    let provider_description = t!("settings.models.exhausted.provider.description").to_owned();
    let provider_build_provider = provider.clone();
    let provider_trigger = choice_trigger(
        s,
        p,
        "settings-exhausted-provider",
        provider_title.clone(),
        provider_label.clone(),
        None,
        on,
        move |host: &dyn SettingsHost| swap_provider_menu(host, &provider_build_provider, on),
        select_swap_provider,
    );
    let provider_row = crate::setting(p, "settings-exhausted-swap-provider", &provider_title, &provider_description, provider_trigger);

    let automatic = t!("settings.models.defaultModel.automatic").to_owned();
    let model_label = if model_id.is_empty() {
        automatic
    } else {
        s.models()
            .iter()
            .find(|m| m.provider == provider && m.id == model_id)
            .map_or_else(|| model_id.clone(), |m| m.name.clone())
    };
    let model_title = t!("settings.models.exhausted.model.title").to_owned();
    let model_description = t!("settings.models.exhausted.model.description").to_owned();
    let model_build_provider = provider.clone();
    let model_build_model = model_id.clone();
    let model_trigger = choice_trigger(
        s,
        p,
        "settings-exhausted-model",
        model_title.clone(),
        model_label,
        Some(provider_label),
        on,
        move |host: &dyn SettingsHost| swap_model_menu(host, &model_build_provider, &model_build_model, on),
        select_swap_model,
    );
    let model_row = crate::setting(p, "settings-exhausted-swap-model", &model_title, &model_description, model_trigger);

    col()
        .key("settings-models-exhausted-preferences")
        .w_full()
        .mb(12.0)
        .child(crate::list(p, "settings-models-exhausted-list", vec![toggle_row, provider_row, model_row]))
}
