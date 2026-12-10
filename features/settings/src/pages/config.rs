//! Settings › Servers › "OpenCode configuration" (`GET /api/config`, `PATCH /api/experimental/config`):
//! a writable Global form (server-writable `shell` + `agents.title.model`) beside the read-only
//! merged Effective view, per server (the Models page pattern). The Form/Text mode switch edits
//! the same Global document: Text embeds the host's code editor (see `SettingsHost::config_editor`)
//! over the pretty-printed global JSON, and only `shell` + `agents` ever save to the server.
//!
//! Scoped-write probe on an isolated server (throwaway `OPENCODE_SERVER_PASSWORD`, temp
//! HOME/XDG dirs, killed by PID, operator config sha256 verified unchanged): `PATCH
//! /api/experimental/config?directory=<proj>` returned 204 but wrote the *global* document — the
//! directory-scoped `GET /api/config` entry carried no `shell`. Verdict: GLOBAL-ONLY, so the
//! scope selector is Global | Effective only (no Project) and saves never append `?directory=`.

use std::collections::HashMap;

use opencode_i18n::t;
use opencode_kit::servers::ServerKey;
use opencode_ui::focus::FocusExt;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::popup::PopupHost;
use rune::{El, TextEdit, TextStyle, Tx, col, row, text};
use rune_kit::TextInput;
use serde_json::Value;

use crate::host::SettingsHost;
use crate::jobs::{SettingsJob, SettingsRequest};
use crate::pages::models_title;
use crate::{list, setting};

/// Mono block for the Effective JSON (`project.rs` STARTUP shape).
const MONO: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0).mono();

/// Which document the left pane shows. Project is omitted: the scoped-write probe above proved
/// `PATCH ?directory=` global-only, so a writable Project scope would silently write Global.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Global,
    Effective,
}

/// How the Global document is edited: the writable Form, or the raw-text editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlobalMode {
    #[default]
    Form,
    Text,
}

impl GlobalMode {
    fn name(self) -> &'static str {
        match self {
            GlobalMode::Form => "form",
            GlobalMode::Text => "text",
        }
    }
}

/// Per-server cached OpenCode config documents and the Global form's buffers.
#[derive(Default)]
pub struct State {
    /// Global document (entries before the first `directory` entry), freshly merged on load.
    pub global: HashMap<ServerKey, Value>,
    /// Effective document: every document entry merged in returned order.
    pub effective: HashMap<ServerKey, Value>,
    /// Directory-scoped documents (after the first `directory` entry), when a directory was given.
    /// Display is deferred with the GLOBAL-ONLY probe verdict; kept so the load carries it.
    pub scoped: HashMap<ServerKey, Value>,
    /// The Shell field as typed, per server.
    pub shell_edits: HashMap<ServerKey, TextEdit>,
    /// The title-model ref (`provider/model#variant`, `""` = Automatic) as picked, per server.
    /// Only written to the server by the Save button (unlike Models, which saves on pick).
    pub title_models: HashMap<ServerKey, String>,
    /// The scope selector's pick, per server.
    pub scopes: HashMap<ServerKey, Scope>,
    /// The Global Form/Text pick, per server (default Form).
    pub modes: HashMap<ServerKey, GlobalMode>,
    /// Inline error text from the last failed save, per server.
    pub errors: HashMap<ServerKey, String>,
}

impl State {
    pub fn scope(&self, key: &ServerKey) -> Scope {
        self.scopes.get(key).copied().unwrap_or_default()
    }

    pub fn mode(&self, key: &ServerKey) -> GlobalMode {
        self.modes.get(key).copied().unwrap_or_default()
    }

    pub fn blur(&mut self) {
        for edit in self.shell_edits.values_mut() {
            edit.focused = false;
        }
    }
}

/// Deep-merge `overlay` into `base`: objects merge recursively, every other value replaces.
pub fn deep_merge(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(bm), Value::Object(om)) => {
            for (k, v) in om {
                match bm.get_mut(k) {
                    Some(existing) => deep_merge(existing, v),
                    None => {
                        bm.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (b, o) => *b = o.clone(),
    }
}

fn merge_range(entries: &[Value]) -> Value {
    let mut out = Value::Object(Default::default());
    for entry in entries.iter().filter(|e| e["type"] == "document") {
        if let Some(info) = entry.get("info") {
            deep_merge(&mut out, info);
        }
    }
    out
}

/// Document entries in returned order, deep-merged. `global_only` stops before the first
/// `directory` entry (the `models_title.rs` global precedent: the last document before the
/// first folder); otherwise every document counts (the Effective view).
pub fn merged_document(entries: &[Value], global_only: bool) -> Value {
    let end = if global_only {
        entries.iter().position(|e| e["type"] == "directory").unwrap_or(entries.len())
    } else {
        entries.len()
    };
    merge_range(&entries[..end])
}

/// The directory-scoped documents: entries from the first `directory` entry on, deep-merged.
pub fn scoped_document(entries: &[Value]) -> Value {
    let start = entries.iter().position(|e| e["type"] == "directory").unwrap_or(entries.len());
    merge_range(&entries[start..])
}

/// Applies a loaded config document set: caches the documents and (re)seeds the Global form
/// buffers from the global document (shell text, title-model ref).
pub fn apply_loaded(state: &mut State, key: ServerKey, global: Value, scoped: Option<Value>, effective: Value) {
    let shell = global.get("shell").and_then(Value::as_str).unwrap_or_default().to_owned();
    let title = global
        .get("agents")
        .and_then(|a| a.get("title"))
        .and_then(|t| t.get("model"))
        .map(models_title::format_config_value)
        .unwrap_or_default();
    state.shell_edits.insert(key.clone(), TextEdit::new(&shell));
    state.title_models.insert(key.clone(), title);
    state.errors.remove(&key);
    state.global.insert(key.clone(), global);
    state.effective.insert(key.clone(), effective);
    match scoped {
        Some(value) => {
            state.scoped.insert(key, value);
        }
        None => {
            state.scoped.remove(&key);
        }
    }
}

/// Loads the selected server's config documents (`GET /api/config`, global and, when the
/// window's server directory is known, directory-scoped for the Effective merge).
pub fn load(s: &mut dyn SettingsHost) {
    let key = s.settings_pages().server.key.clone();
    let directory = s.server_directory().map(str::to_owned);
    s.spawn_job(SettingsJob::ForServer {
        server: key.clone(),
        request: SettingsRequest::LoadConfigDoc { key, directory },
    });
}

/// Buffer-only title-model pick for the Save-then-write form (the Models page's `select`
/// saves immediately; here the pick waits for the Save button).
fn buffer_title_model(s: &mut dyn SettingsHost, value: String) {
    let key = s.settings_pages().server.key.clone();
    s.settings_pages_mut().config.title_models.insert(key, value);
}

/// Spawns the save job with the form's shell + title-model ref. GLOBAL-ONLY per the probe:
/// `directory` travels with the request but the PATCH never appends `?directory=`.
fn save_pressed(s: &mut dyn SettingsHost, tx: &mut Tx) {
    tx.instant();
    let key = s.settings_pages().server.key.clone();
    let title_model = s.settings_pages().config.title_models.get(&key).cloned().unwrap_or_default();
    if !title_model.is_empty() && models_title::parse_title_model_ref(&title_model).is_none() {
        s.settings_pages_mut().config.errors.insert(key, t!("settings.config.invalid").to_owned());
        return;
    }
    let shell = s
        .settings_pages()
        .config
        .shell_edits
        .get(&key)
        .map_or_else(String::new, |e| e.text.trim().to_owned());
    let directory = s.server_directory().map(str::to_owned);
    s.settings_pages_mut().config.errors.remove(&key);
    s.spawn_job(SettingsJob::ForServer {
        server: key.clone(),
        request: SettingsRequest::SaveConfigDoc { key, directory, shell, title_model, agents: None },
    });
}

/// The scope segmented control (the General page's `terminal-placement` pattern).
fn scope_control<H: SettingsHost + 'static>(s: &H, p: &Pal, key: &ServerKey, current: Scope) -> El {
    let mut control = row()
        .key("settings-config-scope")
        .role("radiogroup")
        .label(t!("settings.config.title").to_owned())
        .focus_group()
        .gap(2.0)
        .padding(2.0)
        .radius(6.0)
        .fill(p.layer2);
    for (value, label) in [(Scope::Global, t!("settings.config.scope.global")), (Scope::Effective, t!("settings.config.scope.effective"))] {
        let on = current == value;
        let pick_key = key.clone();
        control = control.child(
            row()
                .key(format!("settings-config-scope-{}", value.name()))
                .role("radio")
                .focus_selected(on)
                .focus_default(p)
                .h(24.0)
                .px(10.0)
                .center()
                .radius(4.0)
                .fill(if on { p.bg_base } else { rune::Color::TRANSPARENT })
                .hover(if on { p.bg_base } else { p.hover })
                .on_press(move |s: &mut H, tx: &mut Tx| {
                    tx.instant();
                    s.settings_pages_mut().config.scopes.insert(pick_key.clone(), value);
                })
                .child(text(label.to_owned()).font(opencode_ui::style::UI).color(if on { p.text } else { p.muted })),
        );
    }
    let _ = s;
    control
}

impl Scope {
    fn name(self) -> &'static str {
        match self {
            Scope::Global => "global",
            Scope::Effective => "effective",
        }
    }
}

/// The Form/Text segmented control for the Global scope (the scope control's pattern).
fn mode_control<H: SettingsHost + 'static>(s: &H, p: &Pal, key: &ServerKey, current: GlobalMode) -> El {
    let mut control = row()
        .key("settings-config-mode")
        .role("radiogroup")
        .label(t!("settings.config.title").to_owned())
        .focus_group()
        .gap(2.0)
        .padding(2.0)
        .radius(6.0)
        .fill(p.layer2);
    for (value, label) in [(GlobalMode::Form, t!("settings.config.mode.form")), (GlobalMode::Text, t!("settings.config.mode.text"))] {
        let on = current == value;
        let pick_key = key.clone();
        control = control.child(
            row()
                .key(format!("settings-config-mode-{}", value.name()))
                .role("radio")
                .focus_selected(on)
                .focus_default(p)
                .h(24.0)
                .px(10.0)
                .center()
                .radius(4.0)
                .fill(if on { p.bg_base } else { rune::Color::TRANSPARENT })
                .hover(if on { p.bg_base } else { p.hover })
                .on_press(move |s: &mut H, tx: &mut Tx| {
                    tx.instant();
                    s.settings_pages_mut().config.modes.insert(pick_key.clone(), value);
                })
                .child(text(label.to_owned()).font(opencode_ui::style::UI).color(if on { p.text } else { p.muted })),
        );
    }
    let _ = s;
    control
}

/// The "OpenCode configuration" section for Settings › Servers: scope selector, the writable
/// Global form (Shell field, title-model menu reusing the Models helpers, server model and MCP
/// read-only rows, Save), and the read-only merged Effective JSON.
pub fn section<H: SettingsHost + PopupHost + 'static>(s: &H, p: &Pal) -> El {
    let key = s.settings_pages().server.key.clone();
    let pages = &s.settings_pages().config;
    let scope = pages.scope(&key);
    let mode = pages.mode(&key);
    let global = pages.global.get(&key).cloned().unwrap_or_else(|| Value::Object(Default::default()));
    let effective = pages.effective.get(&key).cloned().unwrap_or_else(|| Value::Object(Default::default()));
    let shell_edit = pages.shell_edits.get(&key).map_or_else(|| TextEdit::new(""), |e| TextEdit::new(&e.text));
    let title_current = pages.title_models.get(&key).cloned().unwrap_or_default();
    let error = pages.errors.get(&key).cloned();

    // Shell text field (`pages::text_field` shape, per-server buffer).
    let edit_key = key.clone();
    let change_key = key.clone();
    let shell_control = TextInput::new(&shell_edit)
        .placeholder("/bin/zsh".to_owned())
        .label(t!("settings.config.shell").to_owned())
        .width(if crate::rows_wrap() { None } else { Some(220.0) })
        .text_style(super::NAME_REGULAR)
        .height(28.0)
        .on_edit(move |s: &mut H| {
            s.settings_pages_mut()
                .config
                .shell_edits
                .entry(edit_key.clone())
                .or_insert_with(|| TextEdit::new(""))
        })
        .on_change(move |s: &mut H, tx: &mut Tx| {
            tx.instant();
            s.settings_pages_mut().config.errors.remove(&change_key);
        })
        .build(&kit(p))
        .key("settings-config-shell-input");
    let shell_row = setting(p, "settings-config-shell", t!("settings.config.shell"), t!("settings.config.shellDescription"), shell_control);

    // Title generation model, reusing the Models page card; the pick buffers until Save.
    let title_section = models_title::model_section(
        s,
        p,
        "settings-config-title-model",
        "settings-config-title-control",
        "settings-config-title-list",
        "config-title-model",
        t!("settings.models.titleModel.title").to_owned(),
        t!("settings.models.titleModel.description").to_owned(),
        t!("settings.models.titleModel.automatic").to_owned(),
        title_current,
        buffer_title_model,
    );

    // Server `model`: read-only here (the server PATCH drops it); the Rune-local default lives
    // under Models. MCP server names likewise read-only.
    let server_model = global
        .get("model")
        .map(models_title::format_config_value)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| t!("settings.models.defaultModel.automatic").to_owned());
    let server_model_row = setting(
        p,
        "settings-config-server-model",
        t!("settings.config.serverModel"),
        t!("settings.config.serverModelDescription"),
        text(server_model).font(super::NAME_REGULAR).color(p.muted).truncate(),
    );
    let mcp_names: Vec<String> = global
        .get("mcp")
        .and_then(|m| m.get("servers"))
        .and_then(Value::as_object)
        .map(|servers| servers.keys().cloned().collect())
        .unwrap_or_default();
    let mcp_text = if mcp_names.is_empty() { t!("settings.config.none").to_owned() } else { mcp_names.join(", ") };
    let mcp_row = setting(
        p,
        "settings-config-mcp",
        t!("settings.config.mcp"),
        "",
        text(mcp_text).font(super::NAME_REGULAR).color(p.muted).truncate(),
    );

    let save = super::ghost_button::<H>(p, "settings-config-save", t!("settings.config.save"), None, false, true, save_pressed);
    let form = col()
        .key("settings-config-form")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(16.0)
        .child(list(p, "settings-config-form-list", vec![shell_row, server_model_row, mcp_row]))
        .child(title_section)
        .child(row().key("settings-config-save-row").w_full().justify_end().child(save))
        .children(error.map(|e| text(e).font(super::BODY).color(p.danger).wrap()));

    // Text mode (Global only): the host's code editor over the pretty global document, in a
    // fixed-height frame. Without a host editor, Text falls back to the Form plus the caption.
    let caption = text(t!("settings.config.text.caption").to_owned()).key("settings-config-text-caption").font(super::BODY).color(p.muted).wrap();
    let global_body = if scope == Scope::Global && mode == GlobalMode::Text {
        let initial = serde_json::to_string_pretty(&global).unwrap_or_default();
        match s.config_editor(p, &key, &initial) {
            Some(editor) => col()
                .key("settings-config-text")
                .w_full()
                .gap(8.0)
                .child(
                    col()
                        .key("settings-config-text-frame")
                        .w_full()
                        .h(340.0)
                        .radius(8.0)
                        .fill(p.layer1)
                        .box_shadow(Pal::ring_in(p.border_muted))
                        .child(editor),
                )
                .child(caption)
                .children(s.config_save_note().map(|note| {
                    text(note).key("settings-config-text-note").font(super::BODY).color(p.danger).wrap()
                })),
            None => col().key("settings-config-text-fallback").w_full().gap(8.0).child(form).child(caption),
        }
    } else {
        form
    };

    // Effective: read-only pretty-printed merged JSON, one mono text block, never editable.
    let pretty = serde_json::to_string_pretty(&effective).unwrap_or_default();
    let effective_block = col()
        .key("settings-config-effective")
        .gap(8.0)
        .child(text(t!("settings.config.effectiveCaption").to_owned()).font(super::NAME).color(p.text))
        .child(
            col()
                .key("settings-config-effective-card")
                .w_full()
                .px(16.0)
                .py(12.0)
                .radius(8.0)
                .fill(p.layer1)
                .box_shadow(Pal::ring_in(p.border_muted))
                .child(text(pretty).key("settings-config-effective-json").font(MONO).color(p.text).wrap().w_full()),
        );

    let mut content = col()
        .key("settings-config-body")
        .w_full()
        .gap(16.0)
        .child(text(t!("settings.config.description").to_owned()).font(super::BODY).color(p.muted).wrap())
        .child(scope_control(s, p, &key, scope));
    if scope == Scope::Global {
        content = content.child(mode_control(s, p, &key, mode));
    }
    content = if scope == Scope::Effective {
        content.child(effective_block.w_full())
    } else if crate::compact() {
        content.child(global_body).child(effective_block.w_full())
    } else {
        content.child(
            row()
                .key("settings-config-columns")
                .w_full()
                .gap(16.0)
                .items_start()
                .child(global_body)
                .child(effective_block.w(360.0).shrink()),
        )
    };
    super::section(p, "settings-config-section", Some(t!("settings.config.title")), content)
}
