//! External format/lint commands for the code editor.
//!
//! Honest scope: there is no LSP. Formatting runs an external command over stdin;
//! linting runs an external command and parses `path:line:col: message`-style lines
//! (plus, for Rust without an env override, `rustfmt --check` diff headers) into
//! byte-range [`Diagnostic`]s. Both are overridable:
//! `OPENCODE_EDITOR_FORMAT_CMD` / `OPENCODE_EDITOR_LINT_CMD` (whitespace-split, no shell).

use std::io::Write;
use std::process::{Command, Output, Stdio};

use opencode_code_view::editor::{Diagnostic, Severity};

const FORMAT_ENV: &str = "OPENCODE_EDITOR_FORMAT_CMD";
const LINT_ENV: &str = "OPENCODE_EDITOR_LINT_CMD";
const MAX_DIAGNOSTICS: usize = 200;
const STDERR_CHARS: usize = 300;

/// shortcut: synchronous on UI thread (full stdin write + wait); upgrade to a poll job
/// if a configured formatter/linter exceeds ~200ms in practice.
fn run_raw(bin: &str, args: &[String], input: &str) -> Result<Output, String> {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{bin}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .map_err(|e| format!("{bin}: writing stdin: {e}"))?;
    }
    child.wait_with_output().map_err(|e| format!("{bin}: {e}"))
}

fn run_text(bin: &str, args: &[String], input: &str) -> Result<String, String> {
    let out = run_raw(bin, args, input)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err: String = String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(STDERR_CHARS)
            .collect();
        Err(if err.trim().is_empty() {
            format!("{bin} exited with {}", out.status)
        } else {
            err
        })
    }
}

fn env_cmd(var: &str) -> Option<Vec<String>> {
    let v = std::env::var(var).ok()?;
    let parts: Vec<String> = v.split_whitespace().map(str::to_owned).collect();
    (!parts.is_empty()).then_some(parts)
}

fn ext_of(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    base.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Formats `text` (the file at `path`) via `OPENCODE_EDITOR_FORMAT_CMD` or a builtin.
pub fn format_text(path: &str, text: &str) -> Result<String, String> {
    if let Some(cmd) = env_cmd(FORMAT_ENV) {
        return run_text(&cmd[0], &cmd[1..], text);
    }
    let ext = ext_of(path);
    match ext.as_str() {
        "rs" => run_text("rustfmt", &["--edition".into(), "2021".into()], text),
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "json" | "css" | "html" | "md" | "yaml"
        | "yml" => run_text(
            "prettier",
            &["--stdin-filepath".into(), path.to_owned()],
            text,
        ),
        _ => Err(format!(
            "no formatter configured for .{ext} — set {FORMAT_ENV}"
        )),
    }
}

/// Lints `text` (the file at `path`) via `OPENCODE_EDITOR_LINT_CMD` or, for Rust,
/// `rustfmt --check` diff headers (one whole-file warning per `Diff in` line).
pub fn lint_text(path: &str, text: &str) -> Result<Vec<Diagnostic>, String> {
    if let Some(cmd) = env_cmd(LINT_ENV) {
        let out = run_raw(&cmd[0], &cmd[1..], text)?;
        // Linters exit non-zero when they find problems; parse whatever they printed.
        let mut both = String::from_utf8_lossy(&out.stdout).into_owned();
        both.push_str(&String::from_utf8_lossy(&out.stderr));
        let source = cmd[0].rsplit('/').next().unwrap_or(&cmd[0]).to_owned();
        let mut diags = Vec::new();
        for line in both.lines() {
            if diags.len() >= MAX_DIAGNOSTICS {
                break;
            }
            if let Some(d) = parse_line(path, text, line, &source) {
                diags.push(d);
            }
        }
        return Ok(diags);
    }
    match ext_of(path).as_str() {
        "rs" => {
            let out = run_raw(
                "rustfmt",
                &["--edition".into(), "2021".into(), "--check".into()],
                text,
            )?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            Ok(stdout
                .lines()
                .filter(|l| l.starts_with("Diff in "))
                .take(MAX_DIAGNOSTICS)
                .map(|l| Diagnostic {
                    start: 0,
                    end: text.len(),
                    severity: Severity::Warning,
                    message: l.trim().to_owned(),
                    source: "rustfmt".to_owned(),
                })
                .collect())
        }
        ext => Err(format!("no linter configured for .{ext} — set {LINT_ENV}")),
    }
}

/// Parses `path:line:col: message` or `line:col: message` into a byte-range diagnostic.
fn parse_line(_path: &str, text: &str, line: &str, source: &str) -> Option<Diagnostic> {
    let (lineno, colno, msg) = parse_pos(line)?;
    let start = line_offset(text, lineno, colno);
    let line_len = text.split('\n').nth(lineno - 1).map(str::len).unwrap_or(0);
    let severity = if line.to_ascii_lowercase().contains("error") {
        Severity::Error
    } else {
        Severity::Warning
    };
    Some(Diagnostic {
        start,
        end: (start + line_len).min(text.len()),
        severity,
        message: msg.trim().to_owned(),
        source: source.to_owned(),
    })
}

/// `(line, col, message)` from the start of `s`, expecting `<digits>:<digits>:<rest>`.
fn parse_two(s: &str) -> Option<(usize, usize, &str)> {
    let (a, rest) = s.split_once(':')?;
    let line: usize = a.parse().ok()?;
    let (b, rest) = rest.split_once(':')?;
    let col: usize = b.parse().ok()?;
    Some((line, col, rest))
}

fn parse_pos(line: &str) -> Option<(usize, usize, &str)> {
    if let Some(p) = parse_two(line) {
        return Some(p);
    }
    // `path:line:col: message`: the first `:digits:digits:` segment wins.
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b':' {
            if let Some(p) = parse_two(&line[i + 1..]) {
                return Some(p);
            }
        }
    }
    None
}

/// Byte offset of 1-based (`line`, `col`) in `text`, clamped to a char boundary.
fn line_offset(text: &str, line: usize, col: usize) -> usize {
    let mut off = 0;
    for (i, l) in text.split_inclusive('\n').enumerate() {
        if i + 1 == line {
            let mut at = (off + col.saturating_sub(1)).min(text.len());
            while at > 0 && !text.is_char_boundary(at) {
                at -= 1;
            }
            return at;
        }
        off += l.len();
    }
    text.len()
}
