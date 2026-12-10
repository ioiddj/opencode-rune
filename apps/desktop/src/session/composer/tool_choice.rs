//! Automatic recovery from a provider `tool_choice` refusal on `session.step.failed`: the
//! server sends `toolChoice: "none"` on a helper path and the endpoint rejects every
//! non-`"auto"` choice, so the step fails before inference and no tool has run. When the
//! Experimental opt-in is on, the failed turn's prompt is recalled into the composer once
//! (the `recall_on_tool_choice` machinery, as `recall_on_limit` does for limit refusals)
//! and, when the session is idle, resent once through the normal submit path. The recalled
//! set caps this at one attempt per session + error message; a busy session keeps the
//! recalled draft for a manual resend instead of queueing behind a dying execution, and a
//! step that already answered (text or a tool call) is never resent.

use opencode_kit::model::{Message, Part};
use serde_json::Value;

use crate::App;

/// FNV-1a hash of the error message, for the once-only fingerprint.
fn fingerprint(session: &str, message: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in message.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{session}:tool-choice:{hash:016x}")
}

/// Whether the failed assistant step already answered anything (text or a tool call). A
/// `tool_choice` refusal is a pre-inference validation error, so a step with parts must
/// never be resent: its tools may already have run. An unknown step counts as answered.
fn already_answered(s: &App, session: &str, data: &Value) -> bool {
    let (Some(transcript), Some(mid)) = (s.transcripts.get(session), data["assistantMessageID"].as_str()) else {
        return true;
    };
    transcript.messages.iter().any(|m| {
        matches!(m, Message::Assistant(a) if a.id == mid && a.parts.iter().any(|p| match p {
            Part::Tool(_) => true,
            Part::Text { text } => !text.trim().is_empty(),
            Part::Reasoning { .. } => false,
        }))
    })
}

pub(crate) fn on_step_failed(s: &mut App, sid: &str, data: &Value) -> bool {
    if !s.settings.new_navigation.recover_tool_choice {
        return false;
    }
    let message = data["error"]["message"].as_str().or_else(|| data["error"].as_str()).unwrap_or("");
    if !opencode_kit::wire_error::is_tool_choice_error(message) || already_answered(s, sid, data) {
        return false;
    }
    let restored = crate::rewind::take_back::recall_on_tool_choice(s, sid, data, &fingerprint(sid, message));
    if restored && !s.busy(sid) {
        s.submit(false, &mut rune::Tx::default());
        crate::status_toast::say(s, opencode_i18n::t!("session.toolChoiceRecovered"), "");
    }
    restored
}
