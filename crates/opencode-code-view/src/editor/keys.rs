//! Editor-scoped keyboard shortcuts: the VS Code-default chords (undo/redo, find,
//! replace, F3 stepping, indent/outdent, delete/move/select line) on top of the
//! shared-keymap binds the editor consumes itself.

use opencode_ui::keymap::Bind;
use rune::{Key, KeyEvent, Tx};

use super::chrome::scroll_caret_into_view;
use super::state::{step, BufferEvent, EditorState};
use super::word_at_caret;
use crate::CodeLook;

const INDENT: &str = "    ";

/// Re-derives buffer/find/highlight state after a programmatic edit, then rebuilds.
fn resync(st: &mut EditorState, tx: &mut Tx, look: &CodeLook) {
    let text = st.edit.text.clone();
    st.buffer = step(&st.buffer, &st.baseline, &text, BufferEvent::Edited).0;
    if st.find.open {
        st.find.scan(&text);
    }
    st.rehighlight(look);
    tx.instant();
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect()
}

/// 0-based line containing byte `pos` (a line-start byte belongs to that line).
fn line_of(starts: &[usize], pos: usize) -> usize {
    starts.partition_point(|&s| s <= pos).saturating_sub(1)
}

/// `(line, byte-column)` of an endpoint; a non-empty selection's end at column 0
/// belongs to the previous line (its full length), not the line it starts.
fn endpoint(starts: &[usize], pos: usize, end_excludes_col0: bool) -> (usize, usize) {
    let ln = line_of(starts, pos);
    if end_excludes_col0 && pos == starts[ln] && ln > 0 {
        (ln - 1, starts[ln] - starts[ln - 1] - 1)
    } else {
        (ln, pos - starts[ln])
    }
}

/// First/last 0-based lines touched by `(a, b)`, excluding a trailing col-0 line.
fn touched_lines(starts: &[usize], a: usize, b: usize) -> (usize, usize) {
    let first = line_of(starts, a);
    let mut last = line_of(starts, b);
    if b > a && b == starts[last] && last > first {
        last -= 1;
    }
    (first, last)
}

/// Replaces the whole buffer as one undoable step, restores the selection, resyncs.
fn apply_lines(
    st: &mut EditorState,
    tx: &mut Tx,
    look: &CodeLook,
    text: String,
    anchor: usize,
    focus: usize,
) {
    // `replace_text_recorded`, not `replace_text`: the latter discards undo history.
    st.edit.undo_group(|e| {
        e.replace_text_recorded(text);
        e.set_selection(anchor, focus);
    });
    resync(st, tx, look);
}

fn indent_lines(st: &mut EditorState, tx: &mut Tx, look: &CodeLook, outdent: bool) {
    let text = st.edit.text.clone();
    let starts = line_starts(&text);
    let (a, b) = st.edit.range();
    let (first, last) = touched_lines(&starts, a, b);
    // Per touched line: (line, byte delta at its start, bytes removed for outdent).
    let mut deltas: Vec<(usize, isize, usize)> = Vec::new();
    let mut new_text = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for i in first..=last {
        let ls = starts[i];
        new_text.push_str(&text[cursor..ls]);
        if outdent {
            let removed = if text[ls..].starts_with('\t') {
                1
            } else {
                text[ls..]
                    .chars()
                    .take_while(|&c| c == ' ')
                    .take(4)
                    .map(char::len_utf8)
                    .sum()
            };
            deltas.push((i, -(removed as isize), removed));
            cursor = ls + removed;
        } else {
            deltas.push((i, INDENT.len() as isize, 0));
            new_text.push_str(INDENT);
            cursor = ls;
        }
    }
    new_text.push_str(&text[cursor..]);
    if new_text == text {
        return;
    }
    // Indent: endpoints at-or-after an indented line's start follow the text.
    // Outdent: subtract the removed count, clamped to the new line start.
    let shift = |pos: usize| -> usize {
        let ln = line_of(&starts, pos);
        let mut out = pos as isize;
        let mut before = 0isize;
        for &(line, delta, removed) in &deltas {
            if line < ln {
                out += delta;
                before += delta;
            } else if line == ln {
                if outdent {
                    if pos <= starts[line] + removed {
                        out = starts[line] as isize + before;
                    } else {
                        out -= removed as isize;
                    }
                } else {
                    out += delta;
                }
            }
        }
        out.max(0) as usize
    };
    let (na, nb) = (shift(a), shift(b));
    apply_lines(st, tx, look, new_text, na, nb);
}

fn delete_lines(st: &mut EditorState, tx: &mut Tx, look: &CodeLook) {
    let text = st.edit.text.clone();
    let starts = line_starts(&text);
    let (a, b) = st.edit.range();
    let (first, last) = touched_lines(&starts, a, b);
    let mut del_start = starts[first];
    let del_end = starts.get(last + 1).copied().unwrap_or(text.len());
    // Deleting through EOF without a trailing newline eats the preceding one,
    // so no empty last line is left behind.
    if del_end == text.len() && del_start > 0 && !text.ends_with('\n') {
        del_start -= 1;
    }
    let mut new_text = String::with_capacity(text.len());
    new_text.push_str(&text[..del_start]);
    new_text.push_str(&text[del_end..]);
    if new_text == text {
        return;
    }
    let caret = del_start.min(new_text.len());
    apply_lines(st, tx, look, new_text, caret, caret);
}

fn move_lines(st: &mut EditorState, tx: &mut Tx, look: &CodeLook, up: bool) -> bool {
    let text = st.edit.text.clone();
    let starts = line_starts(&text);
    let (a, b) = st.edit.range();
    let (first, last) = touched_lines(&starts, a, b);
    if up && first == 0 {
        return false;
    }
    if !up && last + 1 >= starts.len() {
        return false;
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    let block: Vec<&str> = lines.drain(first..=last).collect();
    let at = if up { first - 1 } else { first + 1 };
    for (i, l) in block.iter().enumerate() {
        lines.insert(at + i, l);
    }
    let new_text = lines.join("\n");
    let nstarts = line_starts(&new_text);
    let map = |pos: usize, is_end: bool| -> usize {
        let (ln, col) = endpoint(&starts, pos, is_end && b > a);
        let nl = if up { ln - 1 } else { ln + 1 };
        nstarts[nl] + col
    };
    let (na, nb) = (map(a, false), map(b, true));
    apply_lines(st, tx, look, new_text, na, nb);
    true
}

fn select_line(st: &mut EditorState, tx: &mut Tx) {
    let starts = line_starts(&st.edit.text);
    let len = st.edit.text.len();
    let (a, b) = st.edit.range();
    let (ln, _) = endpoint(&starts, b, b > a);
    let ls = starts[ln];
    let le = starts.get(ln + 1).copied().unwrap_or(len);
    if a == ls && b == le {
        // Already whole-line: VS Code expands to the next line (then the document).
        match starts.get(ln + 1) {
            Some(_) => {
                let ne = starts.get(ln + 2).copied().unwrap_or(len);
                st.edit.set_selection(ls, ne);
            }
            None => st.edit.set_selection(0, len),
        }
    } else {
        st.edit.set_selection(ls, le);
    }
    tx.instant();
}

/// Keys the editor consumes itself: VS Code-default chords first, then the shared
/// keymap binds. Returns true when the key was handled.
pub(super) fn editor_key(
    st: &mut EditorState,
    ev: &KeyEvent,
    tx: &mut Tx,
    look: &CodeLook,
    scroll_key: &str,
) -> bool {
    let primary = ev.mods.cmd || ev.mods.ctrl;
    if primary && !ev.mods.alt {
        match ev.key {
            Key::Command('z') if ev.mods.shift => {
                st.edit.redo();
                resync(st, tx, look);
                return true;
            }
            Key::Command('z') => {
                st.edit.undo();
                resync(st, tx, look);
                return true;
            }
            Key::Command('y') => {
                st.edit.redo();
                resync(st, tx, look);
                return true;
            }
            Key::Command('f') if !ev.mods.shift => {
                st.find.open = true;
                if !st.find.query.text.is_empty() {
                    let text = st.edit.text.clone();
                    st.find.scan(&text);
                }
                tx.focus("editor-find-query", true);
                tx.instant();
                return true;
            }
            Key::Command('h') if !ev.mods.shift => {
                st.find.open = true;
                st.find.replace_open = true;
                tx.focus("editor-find-replacement", true);
                tx.instant();
                return true;
            }
            Key::Command('k') if ev.mods.shift => {
                delete_lines(st, tx, look);
                return true;
            }
            Key::Command('l') if !ev.mods.shift => {
                select_line(st, tx);
                return true;
            }
            _ => {}
        }
    }
    if ev.key == Key::Function(3) && st.find.open {
        if ev.mods.shift {
            st.find.prev(&mut st.edit);
        } else {
            st.find.next(&mut st.edit);
        }
        scroll_caret_into_view(st, tx, scroll_key);
        tx.instant();
        return true;
    }
    if ev.key == Key::Tab && !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt {
        indent_lines(st, tx, look, ev.mods.shift);
        return true;
    }
    if ev.mods.alt && !ev.mods.cmd && !ev.mods.ctrl {
        match ev.key {
            Key::Up => return move_lines(st, tx, look, true),
            Key::Down => return move_lines(st, tx, look, false),
            _ => {}
        }
    }
    if Bind::Find.matches_tx(ev, tx) {
        st.find.open = true;
        tx.focus("editor-find-query", true);
        tx.instant();
        return true;
    }
    if Bind::EditorReplace.matches_tx(ev, tx) {
        st.find.open = true;
        st.find.replace_open = true;
        tx.focus("editor-find-replacement", true);
        tx.instant();
        return true;
    }
    if Bind::FindNext.matches_tx(ev, tx) && st.find.open {
        st.find.next(&mut st.edit);
        scroll_caret_into_view(st, tx, scroll_key);
        tx.instant();
        return true;
    }
    if Bind::FindPrev.matches_tx(ev, tx) && st.find.open {
        st.find.prev(&mut st.edit);
        scroll_caret_into_view(st, tx, scroll_key);
        tx.instant();
        return true;
    }
    if Bind::EditorAddNextOccurrence.matches_tx(ev, tx) {
        st.edit.add_next_occurrence();
        tx.instant();
        return true;
    }
    if Bind::EditorCaretAbove.matches_tx(ev, tx) {
        st.edit.add_caret_above(None);
        tx.instant();
        return true;
    }
    if Bind::EditorCaretBelow.matches_tx(ev, tx) {
        st.edit.add_caret_below(None);
        tx.instant();
        return true;
    }
    if Bind::EditorRenameSymbol.matches_tx(ev, tx) {
        let caret = st.edit.range().1;
        match word_at_caret(&st.edit.text, caret) {
            Some((_, _, word)) => {
                st.find.query.replace_text(word.clone());
                st.find.replacement.replace_text(word.clone());
                st.find.whole_word = true;
                st.find.open = true;
                st.find.replace_open = true;
                let text = st.edit.text.clone();
                st.find.scan(&text);
                st.hint = Some(format!(
                    "Rename {word}: edit the replacement, then Replace one / Replace all"
                ));
                tx.focus("editor-find-replacement", true);
            }
            None => st.hint = Some("No symbol at caret".to_owned()),
        }
        tx.instant();
        return true;
    }
    if Bind::EditorGoToLine.matches_tx(ev, tx) {
        st.goto_open = true;
        tx.focus("editor-goto-input", true);
        tx.instant();
        return true;
    }
    if ev.key == Key::Escape {
        if st.goto_open {
            st.goto_open = false;
            tx.instant();
            return true;
        }
        if st.find.open {
            st.find.open = false;
            st.find.replace_open = false;
            tx.instant();
            return true;
        }
    }
    false
}
