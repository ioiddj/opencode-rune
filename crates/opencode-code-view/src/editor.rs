//! An editable code surface: the file viewer's syntax highlighting over a `TextEdit`
//! buffer, with regex find / replace-all and word completion.
//!
//! This is the first slice of the editor: the buffer, its highlighting, find and replace.
//! Later layers (project-wide symbol replacement, a static checker, ranked completion) build
//! on [`Find`] and [`completion`].
//!
//! Highlighting is applied as inline [`Mark::Color`] marks on the editable buffer itself, so
//! the text stays a real `TextEdit` (caret, selection, undo) rather than a painted overlay.

use std::ops::Range;
use std::rc::Rc;

use opencode_ui::palette::Pal;
use rune::{Color, El, Key, KeyEvent, Mark, MarkRange, TextEdit, Tx, col, row, text, text_input};

use crate::{CodeLook, HighlightChunk, SourceLines, lang_for_path};

/// The find / replace fields over an editor's buffer.
#[derive(Default)]
pub struct Find {
    pub open: bool,
    /// Treat the query as a regular expression.
    pub regex: bool,
    pub query: TextEdit,
    pub replacement: TextEdit,
    /// Byte ranges of every match of `query`, in buffer order.
    pub matches: Vec<Range<usize>>,
    pub index: usize,
    pub error: Option<String>,
}

impl Find {
    /// Every match of the query in `text`, as byte ranges; a bad pattern sets `error`.
    pub fn scan(&mut self, text: &str) {
        self.matches.clear();
        self.error = None;
        let query = self.query.text.as_str();
        if query.is_empty() {
            self.index = 0;
            return;
        }
        if self.regex {
            match regex::Regex::new(query) {
                Ok(re) => self.matches = re.find_iter(text).map(|m| m.range()).collect(),
                Err(e) => {
                    self.error = Some(e.to_string());
                    self.index = 0;
                    return;
                }
            }
        } else {
            self.matches = text.match_indices(query).map(|(i, m)| i..i + m.len()).collect();
        }
        if self.index >= self.matches.len() {
            self.index = 0;
        }
    }

    /// `text` with every match replaced (`$1` groups expand in regex mode).
    pub fn replace_all(&self, text: &str) -> Result<String, String> {
        let query = self.query.text.as_str();
        if query.is_empty() {
            return Ok(text.to_owned());
        }
        if self.regex {
            let re = regex::Regex::new(query).map_err(|e| e.to_string())?;
            Ok(re.replace_all(text, self.replacement.text.as_str()).into_owned())
        } else {
            Ok(text.replace(query, self.replacement.text.as_str()))
        }
    }
}

/// An open document and its find state.
#[derive(Default)]
pub struct EditorState {
    pub edit: TextEdit,
    pub find: Find,
    pub path: String,
    /// Whether the buffer's inline colour marks were built for its current text.
    seeded: std::cell::Cell<bool>,
}

impl EditorState {
    pub fn open(path: impl Into<String>, text: impl Into<String>) -> Self {
        Self { edit: TextEdit::new(text), find: Find::default(), path: path.into(), seeded: Default::default() }
    }

    /// Replaces the buffer's text; the next frame rehighlights it.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.edit.replace_text(text);
        self.seeded.set(false);
    }

    pub fn lang(&self) -> Option<&'static str> {
        lang_for_path(&self.path)
    }

    /// Lexes the buffer and colours every token as an inline mark. Called after an edit;
    /// a large buffer is relexed whole in this slice.
    pub fn rehighlight(&mut self, look: &CodeLook) {
        let lang = self.lang();
        highlight(&mut self.edit, lang, look);
        self.seeded.set(true);
    }
}

/// Colours every token of `edit`'s buffer as `lang`, as inline marks.
pub fn highlight(edit: &mut TextEdit, lang: Option<&'static str>, look: &CodeLook) {
    let src = edit.text.clone();
    let starts: Vec<usize> = std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect();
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
                marks.push(MarkRange::new(base + r.start..base + r.end, Mark::Color(hex(look.syntax.paint(paint)))));
            }
        }
    }
    edit.set_marks(marks);
}

/// The words in the buffer that extend the word being typed at the caret, best first.
pub fn completions(edit: &TextEdit) -> Vec<String> {
    let caret = edit.range().1.min(edit.text.len());
    let before = &edit.text[..caret];
    let prefix: String = before.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>().chars().rev().collect();
    if prefix.len() < 2 {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for word in edit.text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| w.len() > prefix.len() && w.starts_with(&prefix)) {
        if !out.iter().any(|w| w == word) {
            out.push(word.to_owned());
        }
    }
    out.sort_by_key(|w| w.len());
    out.truncate(8);
    out
}

type Get<S> = Rc<dyn Fn(&S) -> &EditorState>;
type GetMut<S> = Rc<dyn Fn(&mut S) -> &mut EditorState>;

/// An editor over a host's [`EditorState`], built like [`CodeViewer`](crate::file::CodeViewer).
pub struct CodeEditor<S> {
    key: String,
    get: Get<S>,
    get_mut: GetMut<S>,
    save: Option<Rc<dyn Fn(&mut S, &str) -> Result<(), String>>>,
}

fn edit_mut<'a, S>(s: &'a mut S, get: &GetMut<S>) -> &'a mut TextEdit {
    &mut get(s).edit
}

fn query_mut<'a, S>(s: &'a mut S, get: &GetMut<S>) -> &'a mut TextEdit {
    &mut get(s).find.query
}

fn replacement_mut<'a, S>(s: &'a mut S, get: &GetMut<S>) -> &'a mut TextEdit {
    &mut get(s).find.replacement
}

impl<S: 'static> CodeEditor<S> {
    pub fn new(key: impl Into<String>, get: impl Fn(&S) -> &EditorState + 'static, get_mut: impl Fn(&mut S) -> &mut EditorState + 'static) -> Self {
        Self { key: key.into(), get: Rc::new(get), get_mut: Rc::new(get_mut), save: None }
    }

    /// Where primary-modifier S writes the buffer; without it, S is left to the host.
    pub fn save(mut self, save: impl Fn(&mut S, &str) -> Result<(), String> + 'static) -> Self {
        self.save = Some(Rc::new(save));
        self
    }

    pub fn build(self, s: &S, p: &Pal) -> El {
        let look = CodeLook::new(p);
        let pal = *p;
        let st = (self.get)(s);
        let line_count = st.edit.text.split('\n').count().max(1);
        let digits = line_count.to_string().len() as u32;
        let gutter = col()
            .key("editor-gutter")
            .w(look.number_w(digits))
            .shrink()
            .children((1..=line_count).map(|n| row().h(crate::LINE_H).child(text(n.to_string()).font(look.mono_small).color(look.faint))));

        let gm_edit = self.get_mut.clone();
        let gm_change = self.get_mut.clone();
        let gm_key = self.get_mut.clone();
        let gm_save = self.get_mut.clone();
        let save = self.save.clone();
        // The buffer keeps its marks between edits; only the first frame of a buffer clones
        // and lexes it. `on_input_change` rehighlights in place after every edit.
        let mut seeded = None;
        let view_edit = if st.seeded.get() {
            &st.edit
        } else {
            // Not seeded here: the marks live on the clone, so mark the buffer seeded only
            // once `rehighlight` has written them onto the real buffer (after the first edit).
            let mut shown = st.edit.clone();
            highlight(&mut shown, st.lang(), &look);
            seeded = Some(shown);
            seeded.as_ref().unwrap()
        };
        let input = text_input(view_edit, look.mono)
            .key("editor-input")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .caret(p.text, look.selection)
            .selection_style(p.field_selection)
            .on_edit(move |s: &mut S| edit_mut(s, &gm_edit))
            .on_input_change(move |s: &mut S, tx: &mut Tx| {
                let st = (gm_change)(s);
                let text = st.edit.text.clone();
                st.find.scan(&text);
                st.rehighlight(&CodeLook::new(&pal));
                tx.instant();
            })
            .on_input_key(move |s: &mut S, ev, tx| {
                if let Some(save) = &save
                    && (ev.mods.cmd || ev.mods.ctrl)
                    && matches!(&ev.key, Key::Text(t) if t.eq_ignore_ascii_case("s"))
                {
                    let text = (gm_save)(s).edit.text.clone();
                    match save(s, &text) {
                        Ok(()) => (gm_key)(s).find.error = None,
                        Err(e) => (gm_key)(s).find.error = Some(e),
                    }
                    tx.instant();
                    return true;
                }
                editor_key((gm_key)(s), ev, tx)
            });

        let find = st.find.open.then(|| {
            let gm_query = self.get_mut.clone();
            let gm_query_change = self.get_mut.clone();
            let gm_replace = self.get_mut.clone();
            let gm_replace_all = self.get_mut.clone();
            let gm_regex = self.get_mut.clone();
            let count = match &st.find.error {
                Some(e) => e.clone(),
                None if st.find.matches.is_empty() => String::new(),
                None => format!("{}/{}", st.find.index + 1, st.find.matches.len()),
            };
            let regex = st.find.regex;
            row()
                .key("editor-find")
                .h(32.0)
                .gap(6.0)
                .center_y()
                .child(
                    text_input(&st.find.query, look.mono_small)
                        .key("editor-find-query")
                        .single_line()
                        .grow(1.0)
                        .min_w(0.0)
                        .caret(p.text, look.selection)
                        .on_edit(move |s: &mut S| query_mut(s, &gm_query))
                        .on_input_change(move |s: &mut S, tx: &mut Tx| {
                            let st = (gm_query_change)(s);
                            let text = st.edit.text.clone();
                            st.find.scan(&text);
                            tx.instant();
                        }),
                )
                .child(
                    text_input(&st.find.replacement, look.mono_small)
                        .key("editor-find-replacement")
                        .single_line()
                        .grow(1.0)
                        .min_w(0.0)
                        .caret(p.text, look.selection)
                        .on_edit(move |s: &mut S| replacement_mut(s, &gm_replace)),
                )
                .child(text(count).font(look.mono_small).color(look.faint))
                .child(
                    el_button(p, "editor-find-regex", ".*", regex)
                        .on_press_tx(move |s: &mut S, tx: &mut Tx| {
                            let st = (gm_regex)(s);
                            st.find.regex = !st.find.regex;
                            let text = st.edit.text.clone();
                            st.find.scan(&text);
                            tx.instant();
                        }),
                )
                .child(el_button(p, "editor-find-replace-all", "Replace all", false).on_press_tx(move |s: &mut S, tx: &mut Tx| {
                    let st = (gm_replace_all)(s);
                    match st.find.replace_all(&st.edit.text) {
                        Ok(new) => {
                            st.edit.replace_text(new);
                            let text = st.edit.text.clone();
                            st.find.scan(&text);
                        }
                        Err(e) => st.find.error = Some(e),
                    }
                    tx.instant();
                }))
        });

        col()
            .key(self.key)
            .w_full()
            .h_full()
            .fill(look.bg)
            .padding(8.0)
            .gap(6.0)
            .children(find)
            .children(st.find.error.as_ref().map(|e| {
                // Outside the find bar too: a failed save must be visible.
                row().key("editor-error").h(20.0).child(text(e.clone()).font(look.mono_small).color(p.warning))
            }))
            .child(row().key("editor-body").grow(1.0).min_h(0.0).child(gutter).child(input))
    }
}

/// A small toolbar button, filled while `on`.
fn el_button(p: &Pal, key: &'static str, label: &'static str, on: bool) -> El {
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
        .child(text(label).font(rune::TextStyle::new(11.5, 440.0)).color(if on { p.text } else { p.faint }))
}

/// Keys the editor consumes itself: primary-modifier F opens find and focuses its query.
fn editor_key(st: &mut EditorState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if (ev.mods.cmd || ev.mods.ctrl) && matches!(&ev.key, Key::Text(t) if t.eq_ignore_ascii_case("f")) {
        st.find.open = true;
        tx.focus("editor-find-query", true);
        tx.instant();
        return true;
    }
    if st.find.open && ev.key == Key::Escape {
        st.find.open = false;
        tx.instant();
        return true;
    }
    false
}

fn hex(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}
