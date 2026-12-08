use rune::{Color, Mark, MarkRange, TextEdit};

use crate::{CodeLook, HighlightChunk, SourceLines};

use super::state::{Diagnostic, Severity};

pub fn highlight(edit: &mut TextEdit, lang: Option<&'static str>, look: &CodeLook) {
    highlight_with(edit, lang, look, &[]);
}

pub fn highlight_with(
    edit: &mut TextEdit,
    lang: Option<&'static str>,
    look: &CodeLook,
    diagnostics: &[Diagnostic],
) {
    let src = edit.text.clone();
    let starts: Vec<usize> = std::iter::once(0)
        .chain(src.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let lines = SourceLines::from_string(src);
    let n = lines.len();
    if n == 0 {
        edit.set_marks(Vec::new());
        return;
    }
    let chunk = HighlightChunk::lines(lang, 1, n, |i| lines.line(i).unwrap_or(""));
    let mut marks = Vec::new();
    for offset in 0..n as usize {
        let base = starts.get(offset).copied().unwrap_or(0);
        for (r, paint) in chunk.line_highlights(offset) {
            if r.start < r.end {
                marks.push(MarkRange::new(
                    base + r.start..base + r.end,
                    Mark::Color(hex(look.syntax.paint(paint))),
                ));
            }
        }
    }
    for d in diagnostics {
        let (s, e) = (d.start.min(edit.text.len()), d.end.min(edit.text.len()));
        if s < e {
            marks.push(MarkRange::new(
                s..e,
                Mark::Color(hex(diag_color(d.severity, look))),
            ));
        }
    }
    edit.set_marks(marks);
}

fn diag_color(severity: Severity, look: &CodeLook) -> Color {
    match severity {
        Severity::Error => look.del.bar,
        Severity::Warning => look.accent,
        Severity::Info => look.muted,
    }
}

pub fn completion_prefix(edit: &TextEdit) -> (usize, String) {
    let caret = edit.range().1.min(edit.text.len());
    let before = &edit.text[..caret];
    let prefix: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    (caret - prefix.len(), prefix)
}

pub fn completions(edit: &TextEdit) -> Vec<String> {
    let (_, prefix) = completion_prefix(edit);
    if prefix.len() < 2 {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for word in edit
        .text
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| w.len() > prefix.len() && w.starts_with(&prefix))
    {
        if !out.iter().any(|w| w == word) {
            out.push(word.to_owned());
        }
    }
    out.sort_by_key(|w| w.len());
    out.truncate(8);
    out
}

fn hex(c: Color) -> String {
    // Mark::Color normalizes to #rrggbb only (rune-edit html/color.rs); Color::hex is #rrggbbaa.
    c.hex()[..7].to_owned()
}
