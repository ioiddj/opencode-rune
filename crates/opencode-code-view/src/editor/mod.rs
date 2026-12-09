//! An editable code surface: the file viewer's syntax highlighting over a `TextEdit`
//! buffer, with regex find / replace, a saved-baseline state machine, diagnostics
//! and word completion. See `state` (buffer lifecycle) and `find` (search).

pub mod find;
pub mod highlight;
pub mod state;
mod chrome;

use chrome::{caret_line_col, el_button, line_start, scroll_caret_into_view};

use std::rc::Rc;

use opencode_ui::keymap::Bind;
use opencode_ui::palette::Pal;
use rune::{col, row, text, text_input, Color, El, Key, KeyEvent, ScrollSpec, Tx};
use rune_kit::ScrollBar;

use crate::CodeLook;

pub use find::Find;
pub use highlight::{completion_prefix, completions, highlight, highlight_with};
pub use state::{step, word_at_caret, BufferEvent, BufferState, Diagnostic, EditorState, Severity};

type Get<S> = Rc<dyn Fn(&S) -> &EditorState>;
type GetMut<S> = Rc<dyn Fn(&mut S) -> &mut EditorState>;
type Save<S> = Rc<dyn Fn(&mut S, &str) -> Result<(), String>>;
type Format<S> = Rc<dyn Fn(&mut S, &str) -> Result<String, String>>;
type Lint<S> = Rc<dyn Fn(&mut S, &str) -> Result<Vec<Diagnostic>, String>>;

/// An editor over a host's [`EditorState`], built like [`CodeViewer`](crate::file::CodeViewer).
pub struct CodeEditor<S> {
    key: String,
    get: Get<S>,
    get_mut: GetMut<S>,
    save: Option<Save<S>>,
    format: Option<Format<S>>,
    lint: Option<Lint<S>>,
}

impl<S: 'static> CodeEditor<S> {
    pub fn new(
        key: impl Into<String>,
        get: impl Fn(&S) -> &EditorState + 'static,
        get_mut: impl Fn(&mut S) -> &mut EditorState + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            get: Rc::new(get),
            get_mut: Rc::new(get_mut),
            save: None,
            format: None,
            lint: None,
        }
    }

    /// Where primary-modifier S writes the buffer; without it, S is left to the host.
    pub fn save(mut self, save: impl Fn(&mut S, &str) -> Result<(), String> + 'static) -> Self {
        self.save = Some(Rc::new(save));
        self
    }

    pub fn format(
        mut self,
        format: impl Fn(&mut S, &str) -> Result<String, String> + 'static,
    ) -> Self {
        self.format = Some(Rc::new(format));
        self
    }

    pub fn lint(
        mut self,
        lint: impl Fn(&mut S, &str) -> Result<Vec<Diagnostic>, String> + 'static,
    ) -> Self {
        self.lint = Some(Rc::new(lint));
        self
    }

    pub fn build(self, s: &S, p: &Pal) -> El {
        let look = CodeLook::new(p);
        let pal = *p;
        let st = (self.get)(s);
        // Scroll like the file viewer: seeded viewport/rows geometry, 8px gutter reserved
        // only while the buffer overflows, both layout callbacks flipping a rebuild only
        // when overflow state actually changes.
        let scroll_key = format!("{}-scroll", self.key);
        let rows_key = format!("{scroll_key}/editor-body");
        if st.scroll.needs_seed() {
            st.scroll.seed_from_layout(&scroll_key, &rows_key);
        }
        let bar = crate::scroll_bar(p);
        let pad_r = if st.scroll.v_overflows() { bar.strip() } else { 0.0 };
        st.scroll.begin_build(0.0, pad_r, st.scroll.v_overflows(), false);
        let view_get = self.get.clone();
        let view_mut = self.get_mut.clone();
        let rows_get = self.get.clone();
        let rows_mut = self.get_mut.clone();
        let line_count = st.edit.text.split('\n').count().max(1);
        let digits = line_count.to_string().len() as u32;
        // Memoized by line count: the gutter is identical for every rebuild at the same
        // count, so keystrokes do not rebuild O(lines) of row elements each frame.
        let gutter = rune::memo(
            "editor-gutter",
            (p.theme, p.generation, p.dark, line_count, digits),
            || {
                col()
                    .key("editor-gutter")
                    .w(look.number_w(digits))
                    .shrink()
                    .children((1..=line_count).map(|n| {
                        row()
                            .h(crate::LINE_H)
                            .child(text(n.to_string()).font(look.mono_small).color(look.faint))
                    }))
            },
        );

        let toolbar = {
            let mut t = row().key("editor-toolbar").h(28.0).gap(6.0).center_y();
            let action = |key: &'static str, label: &'static str, kind: u8| {
                let gm = self.get_mut.clone();
                let (save, format, lint) =
                    (self.save.clone(), self.format.clone(), self.lint.clone());
                el_button(p, key, label, false).on_press(
                    move |s: &mut S, tx: &mut Tx| match kind {
                        0 => {
                            if let Some(f) = &save {
                                do_save(s, &gm, f, tx)
                            }
                        }
                        1 => {
                            if let Some(f) = &format {
                                do_format(s, &gm, f, tx)
                            }
                        }
                        _ => {
                            if let Some(f) = &lint {
                                do_lint(s, &gm, f, tx)
                            }
                        }
                    },
                )
            };
            if self.save.is_some() {
                t = t.child(action("editor-save", "Save", 0));
            }
            if self.format.is_some() {
                t = t.child(action("editor-format", "Format", 1));
            }
            if self.lint.is_some() {
                t = t.child(action("editor-lint", "Lint", 2));
            }
            let toggle_open = |key: &'static str, label: &'static str, replace: bool, on: bool| {
                let gm = self.get_mut.clone();
                el_button(p, key, label, on).on_press(move |s: &mut S, tx: &mut Tx| {
                    let st = (gm)(s);
                    if replace {
                        st.find.open = true;
                        st.find.replace_open = !st.find.replace_open;
                        if st.find.replace_open {
                            tx.focus("editor-find-replacement", true);
                        }
                    } else {
                        st.find.open = !st.find.open;
                        if st.find.open {
                            tx.focus("editor-find-query", true);
                        }
                    }
                    tx.instant();
                })
            };
            t = t.child(toggle_open(
                "editor-find-toggle",
                "Find",
                false,
                st.find.open,
            ));
            t.child(toggle_open(
                "editor-replace-toggle",
                "Replace",
                true,
                st.find.replace_open,
            ))
        };

        let find_row = st.find.open.then(|| {
            let gm_query = self.get_mut.clone();
            let gm_query_change = self.get_mut.clone();
            let gm_qkey = self.get_mut.clone();
            let gm_regex = self.get_mut.clone();
            let gm_case = self.get_mut.clone();
            let gm_word = self.get_mut.clone();
            let gm_prev = self.get_mut.clone();
            let gm_next = self.get_mut.clone();
            let count = match &st.find.error {
                Some(e) => e.clone(),
                None if st.find.matches.is_empty() => String::new(),
                None => format!("{}/{}", st.find.index + 1, st.find.matches.len()),
            };
            let (regex, case_sensitive, whole_word) =
                (st.find.regex, st.find.case_sensitive, st.find.whole_word);
            let toggle = |gm: GetMut<S>, which: u8| {
                move |s: &mut S, tx: &mut Tx| {
                    let st = (gm)(s);
                    match which {
                        0 => st.find.regex = !st.find.regex,
                        1 => st.find.case_sensitive = !st.find.case_sensitive,
                        _ => st.find.whole_word = !st.find.whole_word,
                    }
                    let text = st.edit.text.clone();
                    st.find.scan(&text);
                    tx.instant();
                }
            };
            row()
                .key("editor-find")
                .h(32.0)
                .gap(6.0)
                .center_y()
                .child(
                    text_input(&st.find.query, look.mono_small)
                        .key("editor-find-query")
                        .label("Find")
                        .single_line()
                        .grow(1.0)
                        .min_w(0.0)
                        .caret(p.text, look.selection)
                        .on_edit(move |s: &mut S| &mut (gm_query)(s).find.query)
                        .on_input_change(move |s: &mut S, tx: &mut Tx| {
                            let st = (gm_query_change)(s);
                            let text = st.edit.text.clone();
                            st.find.scan(&text);
                            tx.instant();
                        })
                        .on_input_key(move |s: &mut S, ev, tx| {
                            if ev.key == Key::Escape {
                                (gm_qkey)(s).find.open = false;
                                tx.focus("editor-input", true);
                                tx.instant();
                                return true;
                            }
                            if ev.key == Key::Enter {
                                let st = (gm_qkey)(s);
                                if ev.mods.shift {
                                    st.find.prev(&mut st.edit);
                                } else {
                                    st.find.next(&mut st.edit);
                                }
                                tx.instant();
                                return true;
                            }
                            false
                        }),
                )
                .child(text(count).font(look.mono_small).color(look.faint))
                .child(el_button(p, "editor-find-prev", "<", false).on_press({
                    let scroll_key = scroll_key.clone();
                    move |s: &mut S, tx: &mut Tx| {
                        let st = (gm_prev)(s);
                        st.find.prev(&mut st.edit);
                        scroll_caret_into_view(st, tx, &scroll_key);
                        tx.instant();
                    }
                }))
                .child(el_button(p, "editor-find-next", ">", false).on_press({
                    let scroll_key = scroll_key.clone();
                    move |s: &mut S, tx: &mut Tx| {
                        let st = (gm_next)(s);
                        st.find.next(&mut st.edit);
                        scroll_caret_into_view(st, tx, &scroll_key);
                        tx.instant();
                    }
                }))
                .child(
                    el_button(p, "editor-find-regex", ".*", regex).on_press(toggle(gm_regex, 0)),
                )
                .child(
                    el_button(p, "editor-find-case", "Aa", case_sensitive)
                        .on_press(toggle(gm_case, 1)),
                )
                .child(
                    el_button(p, "editor-find-word", "W", whole_word)
                        .on_press(toggle(gm_word, 2)),
                )
        });

        let replace_row = (st.find.open && st.find.replace_open).then(|| {
            let gm_repl = self.get_mut.clone();
            let gm_repl_key = self.get_mut.clone();
            let gm_one = self.get_mut.clone();
            let gm_all = self.get_mut.clone();
            row()
                .key("editor-replace")
                .h(32.0)
                .gap(6.0)
                .center_y()
                .child(
                    text_input(&st.find.replacement, look.mono_small)
                        .key("editor-find-replacement")
                        .label("Replace")
                        .single_line()
                        .grow(1.0)
                        .min_w(0.0)
                        .caret(p.text, look.selection)
                        .on_edit(move |s: &mut S| &mut (gm_repl)(s).find.replacement)
                        .on_input_key(move |s: &mut S, ev, tx| {
                            if ev.key == Key::Escape {
                                (gm_repl_key)(s).find.open = false;
                                tx.focus("editor-input", true);
                                tx.instant();
                                return true;
                            }
                            false
                        }),
                )
                .child(
                    el_button(p, "editor-replace-one", "Replace one", false).on_press(
                        move |s: &mut S, tx: &mut Tx| {
                            let st = (gm_one)(s);
                            st.find.replace_one(&mut st.edit);
                            let text = st.edit.text.clone();
                            st.buffer =
                                step(&st.buffer, &st.baseline, &text, BufferEvent::Edited).0;
                            tx.instant();
                        },
                    ),
                )
                .child(
                    el_button(p, "editor-replace-all", "Replace all", false).on_press(
                        move |s: &mut S, tx: &mut Tx| {
                            let st = (gm_all)(s);
                            match st.find.replace_all(&st.edit.text) {
                                Ok(new) => {
                                    st.set_text(new);
                                    let text = st.edit.text.clone();
                                    st.find.scan(&text);
                                }
                                Err(e) => st.find.error = Some(e),
                            }
                            tx.instant();
                        },
                    ),
                )
        });

        let goto_row = st.goto_open.then(|| {
            let gm_goto = self.get_mut.clone();
            let gm_key = self.get_mut.clone();
            let scroll_key_goto = scroll_key.clone();
            row()
                .key("editor-goto")
                .h(32.0)
                .gap(6.0)
                .center_y()
                .child(text("Line:").font(look.mono_small).color(look.faint))
                .child(
                    text_input(&st.goto, look.mono_small)
                        .key("editor-goto-input")
                        .label("Go to line")
                        .single_line()
                        .grow(1.0)
                        .min_w(0.0)
                        .caret(p.text, look.selection)
                        .on_edit(move |s: &mut S| &mut (gm_goto)(s).goto)
                        .on_input_key(move |s: &mut S, ev, tx| {
                            let st = (gm_key)(s);
                            if ev.key == Key::Escape {
                                st.goto_open = false;
                                tx.focus("editor-input", true);
                                tx.instant();
                                return true;
                            }
                            if ev.key == Key::Enter {
                                goto_line(st);
                                scroll_caret_into_view(st, tx, &scroll_key_goto);
                                st.goto_open = false;
                                tx.focus("editor-input", true);
                                tx.instant();
                                return true;
                            }
                            false
                        }),
                )
        });

        let gm_edit = self.get_mut.clone();
        let gm_change = self.get_mut.clone();
        let gm_key = self.get_mut.clone();
        let gm_save = self.get_mut.clone();
        let gm_format = self.get_mut.clone();
        let gm_lint = self.get_mut.clone();
        let save = self.save.clone();
        let format = self.format.clone();
        let lint = self.lint.clone();
        // The buffer keeps its marks between edits; only the first frame of a buffer clones
        // and lexes it. `on_input_change` rehighlights in place after every edit.
        let mut shown;
        let view_edit = if st.is_seeded() {
            &st.edit
        } else {
            // Not seeded here: the marks live on the clone, so mark the buffer seeded only
            // once `rehighlight` has written them onto the real buffer (after the first edit).
            shown = st.edit.clone();
            highlight_with(&mut shown, st.lang(), &look, &st.diagnostics);
            &shown
        };
        let wheel_key = scroll_key.clone();
        let scroll_key_key = scroll_key.clone();
        let input = text_input(view_edit, look.mono)
            .key("editor-input")
            // The textbox's own wheel handling moves the caret; the editor scrolls its
            // container instead (gutter and text travel together), so forward every wheel
            // over the buffer to the scroll viewport by key.
            .on_wheel(move |_: &mut S, _: rune::WheelEvent, tx: &mut Tx| {
                tx.forward_wheel_to(wheel_key.clone());
                true
            })
            .label("Code editor")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .caret(p.text, look.selection)
            .selection_style(p.field_selection)
            .on_edit(move |s: &mut S| &mut (gm_edit)(s).edit)
            .on_input_change(move |s: &mut S, tx: &mut Tx| {
                let st = (gm_change)(s);
                let text = st.edit.text.clone();
                st.buffer = step(&st.buffer, &st.baseline, &text, BufferEvent::Edited).0;
                if st.find.open {
                    st.find.scan(&text);
                }
                st.rehighlight(&CodeLook::new(&pal));
                tx.instant();
            })
            .on_input_key(move |s: &mut S, ev, tx| {
                if Bind::EditorSave.matches_tx(ev, tx) {
                    match &save {
                        Some(save) => {
                            do_save(s, &gm_save, save, tx);
                            return true;
                        }
                        None => return false,
                    }
                }
                if Bind::EditorFormat.matches_tx(ev, tx) {
                    match &format {
                        Some(format) => {
                            do_format(s, &gm_format, format, tx);
                            return true;
                        }
                        None => return false,
                    }
                }
                if Bind::EditorLint.matches_tx(ev, tx) {
                    match &lint {
                        Some(lint) => {
                            do_lint(s, &gm_lint, lint, tx);
                            return true;
                        }
                        None => return false,
                    }
                }
                let handled = editor_key((gm_key)(s), ev, tx);
                if handled && (Bind::FindNext.matches_tx(ev, tx) || Bind::FindPrev.matches_tx(ev, tx)) {
                    let st = (gm_key)(s);
                    scroll_caret_into_view(st, tx, &scroll_key_key);
                }
                handled
            });

        let completions_row = {
            let completions_now = {
                let (_, prefix) = completion_prefix(&st.edit);
                let caret = st.edit.range().1.min(st.edit.text.len());
                let mut cache = st.completions_cache.borrow_mut();
                match &*cache {
                    Some((p, l, c, words)) if *p == prefix && *l == st.edit.text.len() && *c == caret => words.clone(),
                    _ => {
                        let words = completions(&st.edit);
                        *cache = Some((prefix, st.edit.text.len(), caret, words.clone()));
                        words
                    }
                }
            };
            let items: Vec<El> = completions_now
                .into_iter()
                .enumerate()
                .map(|(i, word)| {
                    let gm = self.get_mut.clone();
                    chip_button(p, i, &word).on_press(move |s: &mut S, tx: &mut Tx| {
                        let st = (gm)(s);
                        let (start, _) = completion_prefix(&st.edit);
                        let caret = st.edit.range().1.min(st.edit.text.len());
                        let mut text = st.edit.text.clone();
                        text.replace_range(start..caret, &word);
                        let at = start + word.len();
                        st.set_text(text);
                        st.edit.set_caret(at);
                        let text = st.edit.text.clone();
                        st.find.scan(&text);
                        tx.instant();
                    })
                })
                .collect();
            (!items.is_empty()).then(|| {
                row()
                    .key("editor-completions")
                    .h(28.0)
                    .gap(6.0)
                    .center_y()
                    .children(items)
            })
        };

        let status = {
            let (line, colno) = caret_line_col(&st.edit.text, st.edit.range().1);
            let mut bar = row()
                .key("editor-status")
                .h(24.0)
                .gap(8.0)
                .center_y()
                .child(
                    text(st.path.clone())
                        .font(look.mono_small)
                        .color(look.faint),
                );
            match &st.buffer {
                BufferState::Clean => {}
                BufferState::Dirty => {
                    bar = bar.child(text("● Unsaved").font(look.mono_small).color(p.warning));
                }
                BufferState::Conflict(_) => {
                    let gm_keep = self.get_mut.clone();
                    let gm_reload = self.get_mut.clone();
                    bar = bar
                        .child(
                            text("⚠ Conflict — changed on disk")
                                .font(look.mono_small)
                                .color(p.danger),
                        )
                        .child(
                            el_button(p, "editor-keep-mine", "Keep mine", false).on_press(
                                move |s: &mut S, tx: &mut Tx| {
                                    (gm_keep)(s).keep_mine();
                                    tx.instant();
                                },
                            ),
                        )
                        .child(
                            el_button(p, "editor-reload-disk", "Reload from disk", false)
                                .on_press(move |s: &mut S, tx: &mut Tx| {
                                    (gm_reload)(s).reload_incoming();
                                    tx.instant();
                                }),
                        );
                }
            }
            if let Some(d) = st.diagnostics.first() {
                let label = format!(
                    "{} diagnostics: {} — {}",
                    st.diagnostics.len(),
                    d.source,
                    d.message
                );
                let color = match d.severity {
                    Severity::Error => p.danger,
                    Severity::Warning => p.warning,
                    Severity::Info => p.info,
                };
                bar = bar.child(text(label).font(look.mono_small).color(color));
            }
            bar = bar.child(
                text(format!("Ln {line}, Col {colno}"))
                    .font(look.mono_small)
                    .color(look.faint),
            );
            bar
        };

        col()
            .key(self.key)
            .w_full()
            .h_full()
            .fill(look.bg)
            .padding(8.0)
            .gap(6.0)
            .child(toolbar)
            .children(find_row)
            .children(replace_row)
            .children(goto_row)
            .children(st.find.error.as_ref().map(|e| {
                // Outside the find bar too: a failed save must be visible.
                row()
                    .key("editor-error")
                    .h(20.0)
                    .child(text(e.clone()).font(look.mono_small).color(p.warning))
            }))
            .children(st.hint.as_ref().map(|h| {
                row()
                    .key("editor-hint")
                    .h(20.0)
                    .child(text(h.clone()).font(look.mono_small).color(look.faint))
            }))
            .child(
                col()
                    .key(scroll_key)
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .on_layout_tx(move |s: &mut S, r, tx| {
                        let st = (view_get)(s);
                        if st.scroll.on_view_layout(r[2], r[3], false) {
                            let _ = (view_mut)(s);
                            tx.instant();
                        } else {
                            tx.live_only();
                        }
                    })
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(
                        row()
                            .key("editor-body")
                            .w_full()
                            .pr(pad_r)
                            .on_layout_tx(move |s: &mut S, r, tx| {
                                let st = (rows_get)(s);
                                if st.scroll.on_rows_layout(r[2], r[3], false) {
                                    let _ = (rows_mut)(s);
                                    tx.instant();
                                } else {
                                    tx.live_only();
                                }
                            })
                            .child(gutter)
                            .child(input),
                    )
                    .scroll_bar_styled(bar),
            )
            .children(completions_row)
            .child(status)
    }
}

fn do_save<S: 'static>(s: &mut S, get_mut: &GetMut<S>, save: &Save<S>, tx: &mut Tx) {
    let text = get_mut(s).edit.text.clone();
    match save(s, &text) {
        Ok(()) => {
            let st = get_mut(s);
            st.find.error = None;
            st.mark_saved(&text);
        }
        Err(e) => get_mut(s).find.error = Some(e),
    }
    tx.instant();
}

fn do_format<S: 'static>(s: &mut S, get_mut: &GetMut<S>, format: &Format<S>, tx: &mut Tx) {
    let text = get_mut(s).edit.text.clone();
    match format(s, &text) {
        Ok(new) => {
            let st = get_mut(s);
            st.find.error = None;
            st.set_text(new);
            let text = st.edit.text.clone();
            st.find.scan(&text);
        }
        Err(e) => get_mut(s).find.error = Some(e),
    }
    tx.instant();
}

fn do_lint<S: 'static>(s: &mut S, get_mut: &GetMut<S>, lint: &Lint<S>, tx: &mut Tx) {
    let text = get_mut(s).edit.text.clone();
    match lint(s, &text) {
        Ok(diags) => {
            let st = get_mut(s);
            st.find.error = None;
            st.set_diagnostics(diags);
        }
        Err(e) => get_mut(s).hint = Some(e),
    }
    tx.instant();
}

fn chip_button(p: &Pal, i: usize, label: &str) -> El {
    rune::el()
        .key(format!("editor-complete-{i}"))
        .role("button")
        .label(label.to_owned())
        .h(24.0)
        .px(8.0)
        .radius(6.0)
        .center()
        .fill(Color::TRANSPARENT)
        .hover(p.hover)
        .child(
            text(label.to_owned())
                .font(rune::TextStyle::new(11.5, 440.0))
                .color(p.faint),
        )
}

fn goto_line(st: &mut EditorState) {
    let Ok(n) = st.goto.text.trim().parse::<usize>() else {
        return;
    };
    let at = line_start(&st.edit.text, n.max(1));
    st.edit.set_caret(at);
}

/// Keys the editor consumes itself, via the shared keymap binds.
fn editor_key(st: &mut EditorState, ev: &KeyEvent, tx: &mut Tx) -> bool {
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
        tx.instant();
        return true;
    }
    if Bind::FindPrev.matches_tx(ev, tx) && st.find.open {
        st.find.prev(&mut st.edit);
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

