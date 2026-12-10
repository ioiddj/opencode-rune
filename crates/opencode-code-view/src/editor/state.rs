//! Buffer lifecycle state machine and diagnostics for the code editor.
//!
//! One explicit machine: [`BufferState`] variants carry only the data valid in
//! that state (a conflict carries the incoming text), and every transition goes
//! through [`step`], which returns the next state plus text the caller must
//! load (adopt/reload), if any. Effects (loading text, rescanning find) are
//! applied by the caller, never inside `step`.

use rune::TextEdit;

use super::Find;
use crate::lang_for_path;

/// How a diagnostic range is painted in the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// One linter diagnostic over a byte range of the buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub start: usize,
    pub end: usize,
    pub severity: Severity,
    pub message: String,
    pub source: String,
}

/// Buffer lifecycle: `Clean` matches the saved baseline, `Dirty` differs,
/// `Conflict` differs and an external change is waiting to be resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BufferState {
    Clean,
    Dirty,
    Conflict(String),
}

impl Default for BufferState {
    fn default() -> Self {
        BufferState::Clean
    }
}

/// Events fed to [`step`]. Timers/async completions (a file watch firing, a
/// save finishing) arrive as these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BufferEvent {
    Edited,
    Saved,
    External(String),
    KeepMine,
    Reload,
}

/// The one buffer transition function. `current` is the buffer text and
/// `baseline` the last saved text; neither is mutated here. The returned
/// `Option<String>` is text the caller must load into the buffer (adopting an
/// external change, or reloading on conflict resolution), if any.
pub fn step(
    state: &BufferState,
    baseline: &str,
    current: &str,
    ev: BufferEvent,
) -> (BufferState, Option<String>) {
    match ev {
        BufferEvent::Edited => match state {
            // A conflict stays in conflict whatever is typed until resolved.
            BufferState::Conflict(c) => (BufferState::Conflict(c.clone()), None),
            _ if current == baseline => (BufferState::Clean, None),
            _ => (BufferState::Dirty, None),
        },
        BufferEvent::Saved => (BufferState::Clean, None),
        BufferEvent::External(incoming) => {
            if incoming == current {
                (state.clone(), None)
            } else {
                match state {
                    BufferState::Clean => (BufferState::Clean, Some(incoming)),
                    BufferState::Dirty if incoming == baseline => (BufferState::Dirty, None),
                    BufferState::Dirty | BufferState::Conflict(_) => {
                        (BufferState::Conflict(incoming), None)
                    }
                }
            }
        }
        BufferEvent::KeepMine => match state {
            BufferState::Conflict(_) if current != baseline => (BufferState::Dirty, None),
            BufferState::Conflict(_) => (BufferState::Clean, None),
            other => (other.clone(), None),
        },
        BufferEvent::Reload => match state {
            BufferState::Conflict(incoming) => (BufferState::Clean, Some(incoming.clone())),
            _ => (BufferState::Clean, Some(baseline.to_owned())),
        },
    }
}

/// The identifier-ish word (`[A-Za-z0-9_]`, unicode alphanumerics) touching
/// byte `caret`, as `(start, end, word)`.
pub fn word_at_caret(text: &str, caret: usize) -> Option<(usize, usize, String)> {
    let caret = caret.min(text.len());
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut start = caret;
    for (i, c) in text[..caret].char_indices() {
        if !is_word(c) {
            start = i + c.len_utf8();
        }
    }
    let mut end = caret;
    for (i, c) in text[caret..].char_indices() {
        if !is_word(c) {
            end = caret + i;
            break;
        }
        end = caret + i + c.len_utf8();
    }
    (start < end).then(|| (start, end, text[start..end].to_owned()))
}

/// An open document, its buffer machine, find state and diagnostics.
pub struct EditorState {
    pub edit: TextEdit,
    pub find: Find,
    pub path: String,
    /// Last saved text; the buffer is dirty exactly when it differs and no
    /// conflict is pending.
    pub baseline: String,
    pub buffer: BufferState,
    pub diagnostics: Vec<Diagnostic>,
    /// Go-to-line field and whether its row is shown.
    pub goto: TextEdit,
    pub goto_open: bool,
    /// One-line status hint (rename guidance, lint failures); shown like an error.
    pub hint: Option<String>,
    /// Whether the buffer's inline colour marks were built for its current text.
    seeded: std::cell::Cell<bool>,
    /// Last completions word list keyed by `(prefix, text_len, caret)`; the scan is whole-text.
    pub completions_cache: std::cell::RefCell<Option<(String, usize, usize, Vec<String>)>>,
    /// Viewport/rows geometry for the editor's scroll container (see `crate::ScrollMetrics`).
    pub(crate) scroll: crate::ScrollMetrics,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            edit: TextEdit::new("").allow_color(true),
            find: Find::default(),
            path: String::new(),
            baseline: String::new(),
            buffer: BufferState::Clean,
            diagnostics: Vec::new(),
            goto: TextEdit::default(),
            goto_open: false,
            hint: None,
            seeded: std::cell::Cell::new(false),
            completions_cache: std::cell::RefCell::new(None),
            scroll: Default::default(),
        }
    }
}

impl EditorState {
    pub fn open(path: impl Into<String>, text: impl Into<String>) -> Self {
        Self::open_with(path, text, None)
    }

    /// [`Self::open`] with a look for callers that hold one (a render/poll
    /// context): re-highlights once at landing so the buffer is seeded and
    /// builds never clone-lex it. Without one it stays unseeded for `build`'s
    /// fallback until the first edit re-highlights.
    pub fn open_with(
        path: impl Into<String>,
        text: impl Into<String>,
        look: Option<&crate::CodeLook>,
    ) -> Self {
        let text = text.into();
        let mut state = Self {
            path: path.into(),
            baseline: text.clone(),
            // allow_color: set_marks drops Mark::Color unless the field opts in
            // (rune-edit's DEFAULT_ALLOWED_MARKS excludes it), which would leave syntax unpainted.
            edit: TextEdit::new(text).allow_color(true),
            ..Self::default()
        };
        if let Some(look) = look {
            state.rehighlight(look);
        }
        state
    }

    /// Replaces the buffer's text (a host load, a format, a replace), and the
    /// buffer follows the `Edited` transition. A caller holding a look
    /// re-highlights once at landing ([`Self::rehighlight`], as the editor's
    /// handlers do) so builds stay pure reads; a landing without one (host
    /// `open`/`on_external`) stays unseeded for `build`'s fallback until the
    /// first edit re-highlights. Host landings that do hold a look use
    /// [`Self::open_with`]/[`Self::on_external_with`] instead.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.buffer = step(&self.buffer, &self.baseline, &text, BufferEvent::Edited).0;
        self.edit.replace_text(text);
        self.seeded.set(false);
    }

    pub fn lang(&self) -> Option<&'static str> {
        lang_for_path(&self.path)
    }

    /// Lexes the buffer (syntax, then diagnostics over it) as inline marks.
    pub fn rehighlight(&mut self, look: &crate::CodeLook) {
        let lang = self.lang();
        super::highlight_with(&mut self.edit, lang, look, &self.diagnostics);
        self.seeded.set(true);
    }

    /// The buffer now matches `text` on disk: it becomes the baseline, clean.
    pub fn mark_saved(&mut self, text: &str) {
        self.baseline = text.to_owned();
        self.buffer = step(
            &self.buffer,
            &self.baseline,
            &self.edit.text,
            BufferEvent::Saved,
        )
        .0;
    }

    /// An external change arrived. Clean adopts it (and the baseline); dirty
    /// with a genuinely new text parks it in `Conflict` for the status bar.
    pub fn on_external(&mut self, text: &str) {
        self.on_external_with(text, None);
    }

    /// [`Self::on_external`] with a look for callers that hold one: an adopted
    /// landing re-highlights once onto the real buffer (seeded); a parked
    /// conflict leaves the text — and its seeded state — untouched.
    pub fn on_external_with(&mut self, text: &str, look: Option<&crate::CodeLook>) {
        let (next, load) = step(
            &self.buffer,
            &self.baseline,
            &self.edit.text,
            BufferEvent::External(text.to_owned()),
        );
        self.buffer = next;
        if let Some(t) = load {
            self.load_text(t, true);
            if let Some(look) = look {
                self.rehighlight(look);
            }
        }
    }

    /// Conflict resolution: keep the buffer, discard the incoming text.
    pub fn keep_mine(&mut self) {
        self.buffer = step(
            &self.buffer,
            &self.baseline,
            &self.edit.text,
            BufferEvent::KeepMine,
        )
        .0;
    }

    /// Conflict resolution: load the parked incoming text as the new baseline.
    pub fn reload_incoming(&mut self) {
        let (next, load) = step(
            &self.buffer,
            &self.baseline,
            &self.edit.text,
            BufferEvent::Reload,
        );
        self.buffer = next;
        if let Some(t) = load {
            self.load_text(t, true);
        }
    }

    pub fn buffer_state(&self) -> &BufferState {
        &self.buffer
    }

    pub fn is_dirty(&self) -> bool {
        self.buffer != BufferState::Clean
    }

    /// Whether the inline marks were built for the current text (see `build` in `mod`).
    pub(crate) fn is_seeded(&self) -> bool {
        self.seeded.get()
    }

    /// Replaces the diagnostics; the next highlight paints them over the syntax.
    pub fn set_diagnostics(&mut self, diagnostics: Vec<Diagnostic>) {
        self.diagnostics = diagnostics;
        self.seeded.set(false);
    }

    /// Loads text without an `Edited` transition (adopt/reload), then rescans find.
    fn load_text(&mut self, text: String, new_baseline: bool) {
        // Scan from the owned text before it moves; the only clone left is the
        // baseline's own copy when adopting/reloading (both owners need one).
        self.find.scan(&text);
        if new_baseline {
            self.baseline = text.clone();
        }
        self.edit.replace_text(text);
        self.seeded.set(false);
    }
}
