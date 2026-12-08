//! The code editor's per-tab buffers, keyed by session and path, and their save path.
//!
//! Buffers live in [`EDITOR`] (a kernel slot), not on `App`: one per open file, created from
//! the file engine's text on first use and kept while the tab is open.

use std::collections::HashMap;

use opencode_code_view::editor::EditorState;

pub(crate) static EDITOR: opencode_kernel::Slot<EditorPane> = opencode_kernel::Slot::new();

#[derive(Default)]
pub struct EditorPane {
    tabs: HashMap<String, EditorState>,
    empty: EditorState,
}

impl EditorPane {
    /// `sid`'s buffer for `path`, if it was opened.
    pub fn tab(&self, sid: &str, path: &str) -> &EditorState {
        self.tabs.get(&key(sid, path)).unwrap_or(&self.empty)
    }

    /// `sid`'s buffer for `path`, opened from `text` on first use. An open buffer is never
    /// refreshed from the frame's text: that would clobber what the user typed.
    pub fn tab_mut(&mut self, sid: &str, path: &str, text: &str) -> &mut EditorState {
        // Insert-only: refreshing an open buffer from the frame's captured text would
        // clobber what the user typed. Following a reloaded file is a follow-up.
        self.tabs.entry(key(sid, path)).or_insert_with(|| EditorState::open(path, text))
    }

    /// Folds externally-landed `text` into `sid`'s open buffer for `path` (never opens
    /// one). Returns whether a tab existed.
    pub fn external(&mut self, sid: &str, path: &str, text: &str) -> bool {
        match self.tabs.get_mut(&key(sid, path)) {
            Some(tab) => {
                tab.on_external(text);
                true
            }
            None => false,
        }
    }

    /// Marks `sid`'s open buffer for `path` saved with baseline `text`. Returns
    /// whether a tab existed.
    pub fn mark_saved(&mut self, sid: &str, path: &str, text: &str) -> bool {
        match self.tabs.get_mut(&key(sid, path)) {
            Some(tab) => {
                tab.mark_saved(text);
                true
            }
            None => false,
        }
    }
}

fn key(sid: &str, path: &str) -> String {
    // `\u{1}` cannot occur in either part, unlike `:` (a Windows drive or a scheme).
    format!("{sid}\u{1}{path}")
}
