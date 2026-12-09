//! Find / replace over an editor buffer: stepping selects the match in the
//! buffer, replace-one splices just the current match.

use std::ops::Range;

use rune::TextEdit;

/// The find / replace fields over an editor's buffer.
pub struct Find {
    pub open: bool,
    /// Show the replacement row (and its field).
    pub replace_open: bool,
    /// Treat the query as a regular expression.
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub query: TextEdit,
    pub replacement: TextEdit,
    /// Byte ranges of every match of `query`, in buffer order.
    pub matches: Vec<Range<usize>>,
    pub index: usize,
    pub error: Option<String>,
    /// Last compiled regex for `(pattern, case_sensitive, whole_word)`; rescans reuse it
    /// instead of recompiling the pattern on every keystroke.
    regex_cache: Option<(String, bool, bool, regex::Regex)>,
}

impl Default for Find {
    fn default() -> Self {
        // Case-sensitive preserves the pre-options behaviour of `scan`.
        Self {
            open: false,
            replace_open: false,
            regex: false,
            case_sensitive: true,
            whole_word: false,
            query: TextEdit::default(),
            replacement: TextEdit::default(),
            matches: Vec::new(),
            index: 0,
            error: None,
            regex_cache: None,
        }
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn whole_word_ok(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(is_word) && !after.is_some_and(is_word)
}

fn literal_matches(
    text: &str,
    query: &str,
    case_sensitive: bool,
    whole_word: bool,
) -> Vec<Range<usize>> {
    if case_sensitive && !whole_word {
        return text
            .match_indices(query)
            .map(|(i, m)| i..i + m.len())
            .collect();
    }
    let mut out = Vec::new();
    let qlen: usize = query.chars().map(char::len_utf8).sum();
    if qlen == 0 {
        return out;
    }
    for start in text.char_indices().map(|(i, _)| i) {
        let tail = &text[start..];
        if tail.len() < qlen {
            break;
        }
        let hit = tail
            .chars()
            .zip(query.chars())
            .all(|(a, b)| a == b || (!case_sensitive && a.to_lowercase().eq(b.to_lowercase())));
        if hit && (!whole_word || whole_word_ok(text, start, start + qlen)) {
            out.push(start..start + qlen);
        }
    }
    out
}

fn regex_pattern(query: &str, case_sensitive: bool, whole_word: bool) -> String {
    let core = if whole_word {
        format!(r"\b(?:{query})\b")
    } else {
        query.to_owned()
    };
    if case_sensitive {
        core
    } else {
        format!("(?i){core}")
    }
}

fn collect(
    text: &str,
    query: &str,
    regex: bool,
    case_sensitive: bool,
    whole_word: bool,
) -> Result<Vec<Range<usize>>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    if regex {
        let re = regex::Regex::new(&regex_pattern(query, case_sensitive, whole_word))
            .map_err(|e| e.to_string())?;
        Ok(re.find_iter(text).map(|m| m.range()).collect())
    } else {
        Ok(literal_matches(text, query, case_sensitive, whole_word))
    }
}

impl Find {
    /// Every match of the query in `text`, as byte ranges; a bad pattern sets `error`.
    pub fn scan(&mut self, text: &str) {
        self.matches.clear();
        self.error = None;
        let result = if self.regex && !self.query.text.is_empty() {
            let pattern = regex_pattern(&self.query.text, self.case_sensitive, self.whole_word);
            let hit = matches!(&self.regex_cache, Some((p, c, w, _)) if *p == pattern && *c == self.case_sensitive && *w == self.whole_word);
            if !hit {
                match regex::Regex::new(&pattern) {
                    Ok(re) => self.regex_cache = Some((pattern, self.case_sensitive, self.whole_word, re)),
                    Err(e) => {
                        self.error = Some(e.to_string());
                        self.index = 0;
                        return;
                    }
                }
            }
            match &self.regex_cache {
                Some((_, _, _, re)) => Ok(re.find_iter(text).map(|m| m.range()).collect()),
                None => Ok(Vec::new()),
            }
        } else {
            collect(text, &self.query.text, false, self.case_sensitive, self.whole_word)
        };
        match result {
            Ok(m) => self.matches = m,
            Err(e) => {
                self.error = Some(e);
                self.index = 0;
                return;
            }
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
            let re = regex::Regex::new(&regex_pattern(query, self.case_sensitive, self.whole_word))
                .map_err(|e| e.to_string())?;
            Ok(re
                .replace_all(text, self.replacement.text.as_str())
                .into_owned())
        } else {
            let mut out = String::with_capacity(text.len());
            let mut last = 0;
            for m in literal_matches(text, query, self.case_sensitive, self.whole_word) {
                out.push_str(&text[last..m.start]);
                out.push_str(self.replacement.text.as_str());
                last = m.end;
            }
            out.push_str(&text[last..]);
            Ok(out)
        }
    }

    /// Selects `matches[index]` in `edit`; false when there are no matches.
    fn select_current(&self, edit: &mut TextEdit) -> bool {
        match self.matches.get(self.index) {
            Some(m) => {
                edit.set_selection(m.start, m.end);
                true
            }
            None => false,
        }
    }

    fn selected_is_current(&self, edit: &TextEdit) -> bool {
        self.matches
            .get(self.index)
            .is_some_and(|m| edit.range() == (m.start, m.end))
    }

    /// Steps to the next match and selects it in `edit`.
    pub fn next(&mut self, edit: &mut TextEdit) -> bool {
        if self.matches.is_empty() {
            return false;
        }
        if !self.selected_is_current(edit) {
            return self.select_current(edit);
        }
        self.index = (self.index + 1) % self.matches.len();
        self.select_current(edit)
    }

    /// Steps to the previous match and selects it in `edit`.
    pub fn prev(&mut self, edit: &mut TextEdit) -> bool {
        if self.matches.is_empty() {
            return false;
        }
        if !self.selected_is_current(edit) {
            return self.select_current(edit);
        }
        self.index = (self.index + self.matches.len() - 1) % self.matches.len();
        self.select_current(edit)
    }

    /// Replaces the current match in `edit` (regex groups expand), rescans,
    /// and selects the match that takes its place, if any.
    pub fn replace_one(&mut self, edit: &mut TextEdit) -> bool {
        let Some(m) = self.matches.get(self.index).cloned() else {
            return false;
        };
        let repl = self.replacement.text.clone();
        let new = if self.regex {
            let pat = regex_pattern(
                self.query.text.as_str(),
                self.case_sensitive,
                self.whole_word,
            );
            match regex::Regex::new(&pat)
                .ok()
                .and_then(|re| re.captures_at(&edit.text, m.start))
            {
                Some(caps) => {
                    let mut s = String::new();
                    caps.expand(&repl, &mut s);
                    s
                }
                None => repl,
            }
        } else {
            repl
        };
        let mut text = edit.text.clone();
        text.replace_range(m.clone(), &new);
        edit.replace_text(text.clone());
        self.scan(&text);
        if self.index >= self.matches.len() {
            self.index = self.matches.len().saturating_sub(1);
        }
        self.select_current(edit)
    }
}
