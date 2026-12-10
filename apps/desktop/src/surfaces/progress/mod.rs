//! Desktop host adapter for `opencode-feature-progress-events` (`features/progress-events`,
//! `docs/progress-events.md`): the NDJSON tail poll, the two mount strips' hooks, and the
//! feature registration. Everything is inert until Settings › Experimental enables it.

pub use opencode_feature_progress_events::*;

use std::path::PathBuf;

use opencode_kernel::{Feature, KernelBuilder, Slot};
use opencode_ui::palette::Pal;
use rune::{El, Tx, el};

use crate::App;

pub(crate) static PROGRESS: Slot<Store> = Slot::new();

impl ProgressHost for App {
    fn progress_enabled(&self) -> bool {
        self.settings.progress_events()
    }

    fn progress_mount_default(&self) -> Mount {
        Mount::parse(self.settings.progress_mount())
    }

    fn progress_events_path(&self) -> Option<PathBuf> {
        events_path()
    }

    fn progress_active_session(&self) -> Option<String> {
        self.active_session_id().map(str::to_owned)
    }

    fn progress_now_ms(&self) -> i64 {
        *self.now_ms
    }
}

/// `$XDG_RUNTIME_DIR/opencode-rune/progress.jsonl`, else under `~/.local/share`. The browser
/// build has no filesystem to tail.
#[cfg(not(target_arch = "wasm32"))]
fn events_path() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR")
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir).join("opencode-rune").join("progress.jsonl"));
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".local/share/opencode-rune/progress.jsonl"))
}

#[cfg(target_arch = "wasm32")]
fn events_path() -> Option<PathBuf> {
    None
}

/// The chat mount: cards above the composer in the session view.
pub fn chat_strip(s: &App, p: &Pal) -> El {
    strip_for(s, p, Mount::Chat)
}

/// The timeline mount: cards at the end of the session timeline (below the last turn).
pub fn timeline_strip(s: &App, p: &Pal) -> El {
    strip_for(s, p, Mount::Timeline)
}

/// The window-bottom mount: cards under the window content, above toasts.
pub fn window_bottom_strip(s: &App, p: &Pal) -> El {
    strip_for(s, p, Mount::WindowBottom)
}

/// Folds one plugin-reported event (`Progress:Report`) into the store — the same fold the
/// NDJSON tail feeds, gated by the same opt-in. The service is contract-versioned, so events
/// it carries are schema v1 by construction.
pub fn apply_report(s: &mut App, ev: opencode_plugin_spec::ProgressEvent, tx: &mut Tx) {
    if !s.progress_enabled() {
        return;
    }
    let mount = s.progress_mount_default();
    let now = s.progress_now_ms();
    let event = Event {
        v: 1,
        kind: ev.r#type,
        run: ev.run,
        ts: ev.ts,
        title: ev.title,
        mount: ev.mount,
        session_id: ev.session_id,
        percent: ev.percent,
        task: ev.task,
        detail: ev.detail,
        op: ev.op,
        src: ev.src,
        dst: ev.dst,
        level: ev.level,
        message: ev.message,
        status: ev.status,
        summary: ev.summary,
        eta_ms: ev.eta_ms,
        next_task: ev.next_task,
        queue: ev.queue,
    };
    if s.kernel.slots.get_mut(&PROGRESS).apply_event(&event, mount, now) {
        tx.instant();
    }
}

fn strip_for(s: &App, p: &Pal, mount: Mount) -> El {
    if !s.progress_enabled() {
        return el();
    }
    strip(s, s.kernel.slots.get(&PROGRESS), p, mount)
}

/// Tails the event file when enabled; a no-op (no reads) while it is off.
fn poll(s: &mut App, tx: &mut Tx) -> bool {
    if !s.progress_enabled() {
        return false;
    }
    let Some(path) = s.progress_events_path() else { return false };
    let mount = s.progress_mount_default();
    let now = s.progress_now_ms();
    let changed = s.kernel.slots.get_mut(&PROGRESS).ingest(&path, mount, now);
    if changed {
        tx.instant();
    }
    changed
}

pub struct ProgressFeature;

impl Feature<App> for ProgressFeature {
    fn id(&self) -> &'static str {
        "feature.progress-events"
    }

    fn register(&self, builder: &mut KernelBuilder<App>) {
        builder.register_slot(&PROGRESS);
        builder.schedule(crate::tick::stage::REACT_SHELL, "progress.poll", |s, _, tx| poll(s, tx));
    }
}
