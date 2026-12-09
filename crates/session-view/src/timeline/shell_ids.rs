//! Composer (`!`) shell echo detection for timeline notices (`echoesUserShell`,
//! `timeline-next/rules.ts`): the shell IDs a transcript slice carries, cached so streamed
//! tokens never rehash the whole shown transcript to answer one echo query.

use opencode_kit::model::{self, Message, Part};

/// The shell ID of a composer (`!`) shell command message (`Message::Note`).
fn user_shell_id(m: &Message) -> Option<&str> {
    let Message::Note { step, .. } = m else { return None };
    step.parts.iter().find_map(|p| match p {
        Part::Tool(t) => t.payload.summary().shell_id().filter(|id| !id.is_empty()),
        _ => None,
    })
}

/// The shell ID carried by a non-subagent finished shell notice.
fn finished_shell_id(n: &model::Notice) -> Option<&str> {
    match &n.kind {
        model::NoticeKind::Finished(f) if !f.subagent => f.shell.as_deref().filter(|id| !id.is_empty()),
        _ => None,
    }
}

/// Lazily indexed composer (`!`) shell IDs in a transcript slice, so shell completion notices
/// echoing a user shell message (`echoesUserShell`, `timeline-next/rules.ts`) are skipped in
/// O(1) without scanning transcripts that have no shell notices.
pub(crate) struct UserShells<'a> {
    messages: &'a [Message],
    ids: Option<std::rc::Rc<std::collections::HashSet<String>>>,
}

/// The shell-ID set for one transcript slice, kept in a single TLS slot keyed by
/// `(len, first_id, last_id)` — the same trust `TURN_OF` places in `(session, len, last)`:
/// message IDs are unique, and a slice that still matches on all three stands for the same
/// messages. Without it every `rows()` that meets a finished-shell notice rehashes the whole
/// shown transcript per streamed token.
type ShellIdsKey = (usize, Option<String>, Option<String>);
type ShellIds = std::rc::Rc<std::collections::HashSet<String>>;

thread_local! {
    static SHELL_IDS: std::cell::RefCell<(Option<ShellIdsKey>, Option<ShellIds>)> =
        const { std::cell::RefCell::new((None, None)) };
}

fn shell_ids(messages: &[Message]) -> ShellIds {
    SHELL_IDS.with(|c| {
        let mut g = c.borrow_mut();
        let hit = g.0.as_ref().is_some_and(|(n, f, l)| {
            *n == messages.len()
                && f.as_deref() == messages.first().map(|m| m.id())
                && l.as_deref() == messages.last().map(|m| m.id())
        });
        if !hit {
            let key: ShellIdsKey = (
                messages.len(),
                messages.first().map(|m| m.id().to_owned()),
                messages.last().map(|m| m.id().to_owned()),
            );
            g.1 = Some(std::rc::Rc::new(messages.iter().filter_map(user_shell_id).map(str::to_owned).collect()));
            g.0 = Some(key);
        }
        g.1.clone().unwrap_or_else(|| std::rc::Rc::new(std::collections::HashSet::new()))
    })
}

pub(super) fn rest_shell_ids() {
    SHELL_IDS.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            *g = (None, None);
        }
    });
}

pub(super) fn shell_ids_cache_bytes() -> usize {
    SHELL_IDS.with(|c| {
        c.try_borrow().map_or(0, |g| {
            let key = g.0.as_ref().map_or(0, |(_, f, l)| {
                (size_of::<usize>() + 16)
                    .saturating_add(f.as_ref().map_or(0, String::capacity))
                    .saturating_add(l.as_ref().map_or(0, String::capacity))
            });
            let set = g.1.as_ref().map_or(0, |s| {
                s.capacity()
                    .saturating_mul(size_of::<String>() + 1)
                    .saturating_add(s.iter().fold(0usize, |a, x| a.saturating_add(x.capacity())))
            });
            key.saturating_add(set)
        })
    })
}

impl<'a> UserShells<'a> {
    pub(crate) fn new(messages: &'a [Message]) -> Self {
        Self { messages, ids: None }
    }

    pub(crate) fn echoes(&mut self, n: &model::Notice) -> bool {
        let Some(shell_id) = finished_shell_id(n) else { return false };
        let ids = self.ids.get_or_insert_with(|| shell_ids(self.messages));
        ids.contains(shell_id)
    }
}

/// Whether `n` is a shell completion notice echoing a composer (`!`) shell command (`Message::Note`)
/// already present in `messages` (`echoesUserShell`, `timeline-next/rules.ts`).
pub(crate) fn echoes_user_shell(n: &model::Notice, messages: &[Message]) -> bool {
    UserShells::new(messages).echoes(n)
}

