//! Text mode for Settings › Servers › "OpenCode configuration" (Global scope): the code
//! editor over the pretty-printed global config JSON, with JSONC-tolerant format/lint/save.
//!
//! Format/lint/save all run [`strip_jsonc`] first (comments and trailing commas made inert),
//! so Format rewrites the buffer as plain JSON (comments lost) and parse errors map back onto
//! the original buffer positions (stripping preserves byte offsets). Save writes only the
//! server-writable subset `{shell, agents}` through the existing `SaveConfigDoc` job; changed
//! keys outside that subset are reported back as the save's error, which the editor shows in
//! its own error row (`do_save` → `find.error`, `editor/mod.rs`), leaving the buffer dirty.

use opencode_code_view::editor::{CodeEditor, Diagnostic, Severity};
use opencode_feature_settings::{SettingsHost as _, SettingsJob, SettingsRequest};
use opencode_kit::servers::ServerKey;
use opencode_ui::palette::Pal;
use rune::{El, Tx};
use serde_json::{Map, Value};

use crate::App;

/// Editor-pane session id for config buffers. The Files editor keys its buffers by session
/// id + path (`crate::editor::EDITOR`, `sid\u{1}path`), so a dedicated sid namespace plus a
/// per-server `.json` path cannot collide with a file buffer (`ses_…` ids, real paths).
const SID: &str = "settings-config";
const SOURCE: &str = "config";
const NOT_WRITABLE: &str = "Not writable via the server API — saved only via config file";

fn editor_path(server: &ServerKey) -> String {
    format!("opencode-config-{}.json", server.as_str())
}

fn loaded_global(s: &App, server: &ServerKey) -> Value {
    s.settings_pages()
        .config
        .global
        .get(server)
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()))
}

fn pretty_global(s: &App, server: &ServerKey) -> String {
    serde_json::to_string_pretty(&loaded_global(s, server)).unwrap_or_default()
}

/// Builds the config editor for `server`, seeded with `text` (the pretty global document).
/// Mirrors `plugin_host/native/files.rs` `editor` wiring: a deferred seed (`later`, renders
/// hold only `&App`), a pure `tab` read for build, and `tab_mut_with` on every edit handler.
pub fn editor(app: &App, p: &Pal, server: &ServerKey, text: &str) -> El {
    let pal = *p;
    let sid = SID.to_owned();
    let path = editor_path(server);
    let (seed_sid, seed_path, seed_text) = (sid.clone(), path.clone(), text.to_owned());
    app.later(Box::new(move |s: &mut App, _tx: &mut Tx| {
        let look = opencode_code_view::CodeLook::new(&pal);
        s.kernel.slots.get_mut(&crate::editor::EDITOR).tab_mut_with(
            &seed_sid,
            &seed_path,
            &seed_text,
            Some(&look),
        );
    }));
    let (get_sid, get_path) = (sid.clone(), path.clone());
    let (mut_sid, mut_path, mut_server) = (sid.clone(), path.clone(), server.clone());
    let save_server = server.clone();
    let lint_server = server.clone();
    CodeEditor::new(
        "settings-config-editor",
        move |s: &App| {
            s.kernel
                .slots
                .get(&crate::editor::EDITOR)
                .tab(&get_sid, &get_path)
        },
        move |s: &mut App| {
            // Re-read the loaded global at handler time, not the render-time capture:
            // a keystroke racing the deferred seed must not seed from a stale snapshot.
            let current = pretty_global(s, &mut_server);
            let look = opencode_code_view::CodeLook::new(&pal);
            s.kernel.slots.get_mut(&crate::editor::EDITOR).tab_mut_with(
                &mut_sid,
                &mut_path,
                &current,
                Some(&look),
            )
        },
    )
    .save(move |s: &mut App, text: &str| save(s, &save_server, text))
    .format(|_s: &mut App, text: &str| format_config(text))
    .lint(move |s: &mut App, text: &str| Ok(lint_config(s, &lint_server, text)))
    .build(app, p)
}

/// Format: strip JSONC, parse, pretty-print as plain JSON (comments are lost).
fn format_config(text: &str) -> Result<String, String> {
    let parsed: Value = serde_json::from_str(&strip_jsonc(text)).map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&parsed).map_err(|e| e.to_string())
}

/// Save: strip + parse, spawn `SaveConfigDoc` with the writable subset (`shell` string,
/// `agents` object as-is), then report any changed non-writable keys as the save error so
/// the editor's error row shows them and the buffer stays dirty (never silently dropped).
fn save(s: &mut App, server: &ServerKey, text: &str) -> Result<(), String> {
    let parsed: Value = serde_json::from_str(&strip_jsonc(text)).map_err(|e| e.to_string())?;
    let Some(obj) = parsed.as_object() else {
        return Err("Top-level value must be a JSON object".to_owned());
    };
    let loaded = loaded_global(s, server);
    let dropped = dropped_keys(obj, &loaded);
    let shell = obj
        .get("shell")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let agents = obj.get("agents").filter(|a| a.is_object()).cloned();
    let directory = s.server_directory().map(str::to_owned);
    s.spawn_job(SettingsJob::ForServer {
        server: server.clone(),
        request: SettingsRequest::SaveConfigDoc {
            key: server.clone(),
            directory,
            shell,
            title_model: String::new(),
            agents,
        },
    });
    if dropped.is_empty() {
        Ok(())
    } else {
        Err(opencode_i18n::t!("settings.config.text.dropped")
            .to_owned()
            .replace("{{keys}}", &dropped.join(", ")))
    }
}

/// Lint: one error diagnostic on a parse failure (at the `serde_json` line/column), otherwise
/// warnings for a non-object top level, a non-string `shell`, a malformed
/// `agents.title.model`, and changed top-level keys outside the writable subset.
fn lint_config(s: &App, server: &ServerKey, text: &str) -> Vec<Diagnostic> {
    let parsed: Value = match serde_json::from_str(&strip_jsonc(text)) {
        Ok(value) => value,
        Err(e) => return vec![parse_diagnostic(text, &e)],
    };
    let Some(obj) = parsed.as_object() else {
        return vec![warn(
            first_range(text),
            "Top-level value must be a JSON object",
        )];
    };
    let mut out = Vec::new();
    if let Some(shell) = obj.get("shell")
        && !shell.is_string()
        && !shell.is_null()
    {
        out.push(warn(locate_key(text, "shell", 0), "shell must be a string"));
    }
    if let Some(model) = obj
        .get("agents")
        .and_then(|a| a.get("title"))
        .and_then(|t| t.get("model"))
        && !valid_title_model(model)
    {
        let after = locate_key(text, "title", 0).0;
        out.push(warn(
            locate_key(text, "model", after),
            "agents.title.model must be a string or {providerID, model}",
        ));
    }
    let loaded = loaded_global(s, server);
    for key in dropped_keys(obj, &loaded) {
        out.push(warn(locate_key(text, &key, 0), NOT_WRITABLE));
    }
    out
}

fn valid_title_model(model: &Value) -> bool {
    if model.is_string() || model.is_null() {
        return true;
    }
    let Some(o) = model.as_object() else {
        return false;
    };
    o.get("providerID")
        .and_then(Value::as_str)
        .is_some_and(|v| !v.is_empty())
        && o.get("model")
            .and_then(Value::as_str)
            .is_some_and(|v| !v.is_empty())
}

/// Top-level keys that would not be applied by a save: outside `{shell, agents}` and
/// different from (added/changed vs) or missing from (removed vs) the loaded global doc.
fn dropped_keys(obj: &Map<String, Value>, loaded: &Value) -> Vec<String> {
    let writable = |k: &str| k == "shell" || k == "agents";
    let mut out: Vec<String> = obj
        .iter()
        .filter(|(k, v)| !writable(k) && loaded.get(k.as_str()) != Some(v))
        .map(|(k, _)| k.clone())
        .collect();
    if let Some(loaded_obj) = loaded.as_object() {
        out.extend(
            loaded_obj
                .keys()
                .filter(|k| !writable(k) && !obj.contains_key(k.as_str()))
                .cloned(),
        );
    }
    out.sort();
    out.dedup();
    out
}

/// Strips JSONC comments and trailing commas. Byte-length preserving: comment bytes and
/// trailing commas become spaces (newlines kept), strings untouched, so every offset in the
/// result is the same offset in the input — what `serde_json` positions map back through.
pub fn strip_jsonc(text: &str) -> String {
    let mut b = text.as_bytes().to_vec();
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;
    while i < b.len() {
        if in_string {
            if escaped {
                escaped = false;
            } else if b[i] == b'\\' {
                escaped = true;
            } else if b[i] == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match b[i] {
            b'"' => {
                in_string = true;
                i += 1;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    b[i] = b' ';
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                b[i] = b' ';
                b[i + 1] = b' ';
                i += 2;
                while i < b.len() {
                    if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                        b[i] = b' ';
                        b[i + 1] = b' ';
                        i += 2;
                        break;
                    }
                    if b[i] != b'\n' {
                        b[i] = b' ';
                    }
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    // Trailing commas: a comma outside a string whose next non-space is `}` or `]`.
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;
    while i < b.len() {
        if in_string {
            if escaped {
                escaped = false;
            } else if b[i] == b'\\' {
                escaped = true;
            } else if b[i] == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            in_string = true;
        } else if b[i] == b',' {
            let mut j = i + 1;
            while j < b.len() && (b[j] as char).is_whitespace() {
                j += 1;
            }
            if j < b.len() && (b[j] == b'}' || b[j] == b']') {
                b[i] = b' ';
            }
        }
        i += 1;
    }
    String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

fn parse_diagnostic(text: &str, e: &serde_json::Error) -> Diagnostic {
    let start = byte_offset(text, e.line(), e.column());
    Diagnostic {
        start,
        end: range_end(text, start),
        severity: Severity::Error,
        message: e.to_string(),
        source: SOURCE.to_owned(),
    }
}

fn warn(range: (usize, usize), message: &str) -> Diagnostic {
    Diagnostic {
        start: range.0,
        end: range.1,
        severity: Severity::Warning,
        message: message.to_owned(),
        source: SOURCE.to_owned(),
    }
}

/// Byte range of the first non-whitespace char (line 1 fallback for unlocatable keys).
fn first_range(text: &str) -> (usize, usize) {
    let start = text.find(|c: char| !c.is_whitespace()).unwrap_or(0);
    (start, range_end(text, start))
}

fn range_end(text: &str, start: usize) -> usize {
    if start >= text.len() {
        start
    } else {
        start + text[start..].chars().next().map_or(0, char::len_utf8)
    }
}

/// Byte range of `"key"` at or after `after` (the first occurrence), else line 1.
fn locate_key(text: &str, key: &str, after: usize) -> (usize, usize) {
    let needle = format!("\"{key}\"");
    let after = after.min(text.len());
    match text[after..].find(&needle) {
        Some(pos) => (after + pos, after + pos + needle.len()),
        None => first_range(text),
    }
}

/// Byte offset of a 1-based (`line`, `column`) position; `serde_json` columns count chars.
fn byte_offset(text: &str, line: usize, column: usize) -> usize {
    let mut off = 0;
    for (i, l) in text.split_inclusive('\n').enumerate() {
        if i + 1 == line.max(1) {
            let mut at = off;
            let mut n = column.saturating_sub(1);
            for ch in text[off..off + l.len()].chars() {
                if n == 0 {
                    break;
                }
                at += ch.len_utf8();
                n -= 1;
            }
            return at.min(text.len());
        }
        off += l.len();
    }
    text.len()
}
