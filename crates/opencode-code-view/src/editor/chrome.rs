//! Editor chrome helpers: small buttons and caret/scroll geometry shared across the
//! editor build (extracted from `mod.rs` to keep it under the workspace file ceiling).

use opencode_ui::palette::Pal;
use rune::{Color, El, Tx, text};

use super::state::EditorState;

/// Scrolls the editor viewport so the caret's line tops the view (goto/find jumps, as the
/// file viewer's `scroll_to_line` does for its reads).
pub(crate) fn scroll_caret_into_view(st: &EditorState, tx: &mut Tx, scroll_key: &str) {
    let (line, _) = caret_line_col(&st.edit.text, st.edit.range().1);
    tx.scroll_to_y(scroll_key.to_owned(), (line.saturating_sub(1) as f32 * crate::LINE_H).max(0.0));
}

pub(crate) fn caret_line_col(text: &str, caret: usize) -> (usize, usize) {
    let before = &text[..caret.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let col = before
        .rsplit('\n')
        .next()
        .map(|s| s.chars().count() + 1)
        .unwrap_or(1);
    (line, col)
}

pub(crate) fn line_start(text: &str, line: usize) -> usize {
    let mut starts = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1));
    starts
        .nth(line.saturating_sub(1).min(text.matches('\n').count()))
        .unwrap_or(0)
}

pub(crate) fn el_button(p: &Pal, key: &'static str, label: &'static str, on: bool) -> El {
    rune::el()
        .key(key)
        .role("button")
        .label_static(label)
        .h(24.0)
        .px(8.0)
        .radius(6.0)
        .center()
        .fill(if on { p.row_active } else { Color::TRANSPARENT })
        .hover(p.hover)
        .child(
            text(label)
                .font(rune::TextStyle::new(11.5, 440.0))
                .color(if on { p.text } else { p.faint }),
        )
}
