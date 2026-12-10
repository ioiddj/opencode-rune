//! Progress events (`docs/progress-events.md`): any process appends NDJSON events to a file;
//! this crate tails it (bounded), folds events into run cards by an explicit state machine, and
//! draws the cards at the configured mount. Nothing reads the file or draws until the host
//! reports the experiment enabled.

#![forbid(unsafe_code)]

mod view;

pub use view::strip;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::Deserialize;

/// Per-poll read burst cap.
const READ_CAP: usize = 64 * 1024;
/// Lines longer than this are discarded whole.
const LINE_CAP: usize = 8 * 1024;
/// Active runs retained at most.
const MAX_ACTIVE: usize = 8;
/// Terminal runs retained at most.
const MAX_TERMINAL: usize = 16;
/// A running run with no event for this long stalls; terminal runs evict after it too.
const STALE_MS: i64 = 10 * 60 * 1000;
/// Log lines kept per run (the card shows the last).
const LOG_KEEP: usize = 50;
/// File operations kept per run (the card shows the last).
const FILES_KEEP: usize = 3;

/// Where a run's card renders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mount {
    /// A strip above the composer in the session view (the chat conversation area).
    #[default]
    Chat,
    /// At the end of the session timeline, after the last turn.
    Timeline,
    /// A full-width strip under the window content, above toasts.
    WindowBottom,
}

impl Mount {
    pub fn parse(s: &str) -> Mount {
        match s {
            "window-bottom" => Mount::WindowBottom,
            "timeline" => Mount::Timeline,
            _ => Mount::Chat,
        }
    }
}

/// What the host provides: the opt-in gate, the default mount, the event file, and what is
/// showing now. Implemented by the desktop adapter; nothing here touches the filesystem
/// policy or the app's settings storage directly.
pub trait ProgressHost {
    /// Whether the experiment is enabled (Settings › Experimental). Off: no reads, no cards.
    fn progress_enabled(&self) -> bool;
    /// The Settings default mount for runs that do not name their own.
    fn progress_mount_default(&self) -> Mount;
    /// The NDJSON event file to tail, or `None` on platforms without one.
    fn progress_events_path(&self) -> Option<std::path::PathBuf>;
    /// The session currently showing (for `chat`-mount session pins).
    fn progress_active_session(&self) -> Option<String>;
    fn progress_now_ms(&self) -> i64;
}

/// One run card's lifecycle (`docs/progress-events.md`, *Run lifecycle*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Running,
    /// No event for `STALE_MS` while running (the emitter likely died); a late event revives it.
    Stalled,
    Completed,
    Failed,
    Cancelled,
}

impl Phase {
    fn terminal(self) -> bool {
        matches!(self, Phase::Completed | Phase::Failed | Phase::Cancelled)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskStatus {
    #[default]
    Running,
    Done,
    Failed,
}

/// One file operation shown on a card.
pub struct FileOp {
    pub op: String,
    pub src: String,
    pub dst: Option<String>,
    pub percent: Option<f64>,
}

/// One run's folded state.
pub struct Run {
    pub id: String,
    pub title: String,
    pub mount: Mount,
    pub session_id: Option<String>,
    pub phase: Phase,
    pub percent: Option<f64>,
    pub task: Option<String>,
    pub task_status: TaskStatus,
    pub detail: Option<String>,
    /// Emitter-estimated remaining time (ms), shown while running; stale values are the
    /// emitter's problem, not ours — the card just stops advancing with the run.
    pub eta_ms: Option<i64>,
    /// The task after the current one, when the emitter names it.
    pub next_task: Option<String>,
    /// Tasks queued after that (bounded to the last 20 by the fold).
    pub queue: VecDeque<String>,
    pub files: VecDeque<FileOp>,
    pub log: VecDeque<(String, String)>,
    pub summary: Option<String>,
    pub updated_ms: i64,
}

impl Run {
    fn new(w: &Event, default: Mount, now: i64) -> Run {
        Run {
            id: w.run.clone(),
            title: w.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| w.run.clone()),
            mount: w.mount.as_deref().map(Mount::parse).unwrap_or(default),
            session_id: w.session_id.clone(),
            phase: Phase::Running,
            percent: None,
            task: None,
            task_status: TaskStatus::Running,
            detail: None,
            eta_ms: None,
            next_task: None,
            queue: VecDeque::new(),
            files: VecDeque::new(),
            log: VecDeque::new(),
            summary: None,
            updated_ms: now,
        }
    }
}

/// One progress event (`docs/progress-events.md`, *Event schema*), from the NDJSON tail or the
/// plugin `Progress` service. Unknown fields are ignored; unknown `type`s fold to nothing
/// (counted as dropped by the NDJSON caller).
#[derive(Deserialize)]
pub struct Event {
    pub v: u64,
    #[serde(rename = "type")]
    pub kind: String,
    pub run: String,
    pub ts: Option<i64>,
    pub title: Option<String>,
    pub mount: Option<String>,
    #[serde(rename = "sessionId")]
    pub session_id: Option<String>,
    pub percent: Option<f64>,
    pub task: Option<String>,
    pub detail: Option<String>,
    pub op: Option<String>,
    pub src: Option<String>,
    pub dst: Option<String>,
    pub level: Option<String>,
    pub message: Option<String>,
    pub status: Option<String>,
    pub summary: Option<String>,
    /// Remaining-time estimate in ms (additive; absent reads as `None`).
    #[serde(rename = "etaMs")]
    pub eta_ms: Option<f64>,
    #[serde(rename = "nextTask")]
    pub next_task: Option<String>,
    pub queue: Option<Vec<String>>,
}

/// The tailed file's cursor. Interior mutability so a poll that reads nothing new never
/// dirties the tracked store (the Automations `wake` pattern).
#[derive(Default)]
struct Tailer {
    offset: Cell<u64>,
    partial: RefCell<Vec<u8>>,
    discarding: Cell<bool>,
    /// (dev, inode) of the file last read: a same-or-larger replacement (rotation) restarts
    /// at zero instead of resuming mid-file and dropping events until EOF.
    #[cfg(unix)]
    ident: Cell<(u64, u64)>,
}

impl Tailer {
    /// Reads at most `READ_CAP` new bytes and returns whole lines (without newlines).
    /// A shrunk file (rotation/truncation) restarts from zero; a missing file reads nothing.
    fn read(&self, path: &Path) -> Vec<Vec<u8>> {
        let Ok(mut f) = std::fs::File::open(path) else {
            self.offset.set(0);
            self.partial.borrow_mut().clear();
            self.discarding.set(false);
            #[cfg(unix)]
            self.ident.set((0, 0));
            return Vec::new();
        };
        let Ok(meta) = f.metadata() else { return Vec::new() };
        let len = meta.len();
        let mut off = self.offset.get();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let ident = (meta.dev(), meta.ino());
            if self.ident.get() != (0, 0) && self.ident.get() != ident {
                off = 0;
                self.partial.borrow_mut().clear();
                self.discarding.set(false);
            }
            self.ident.set(ident);
        }
        if len < off {
            off = 0;
            self.partial.borrow_mut().clear();
            self.discarding.set(false);
        }
        if len == off {
            return Vec::new();
        }
        if f.seek(SeekFrom::Start(off)).is_err() {
            return Vec::new();
        }
        let want = ((len - off).min(READ_CAP as u64)) as usize;
        let mut buf = vec![0u8; want];
        let n = f.read(&mut buf).unwrap_or(0);
        buf.truncate(n);
        self.offset.set(off + n as u64);
        let mut lines = Vec::new();
        let mut partial = self.partial.borrow_mut();
        for &b in &buf {
            if self.discarding.get() {
                if b == b'\n' {
                    self.discarding.set(false);
                }
                continue;
            }
            if b == b'\n' {
                if !partial.is_empty() {
                    lines.push(std::mem::take(&mut *partial));
                }
            } else {
                partial.push(b);
                if partial.len() > LINE_CAP {
                    partial.clear();
                    self.discarding.set(true);
                }
            }
        }
        lines
    }
}

/// All runs, in start order (rendering reads newest first).
#[derive(Default)]
pub struct Store {
    pub runs: Vec<Run>,
    /// Lines skipped as malformed, wrong-version, or unknown-type since boot.
    pub dropped_lines: u64,
    tail: Tailer,
}

impl Store {
    /// Tails `path` once: folds new events, stalls quiet runs, evicts by age and cap.
    /// Returns whether anything visible changed (the caller rebuilds then, and only then).
    pub fn ingest(&mut self, path: &Path, default_mount: Mount, now_ms: i64) -> bool {
        let lines = self.tail.read(path);
        let mut changed = false;
        for line in &lines {
            match serde_json::from_slice::<Event>(line) {
                Ok(wire) if wire.v == 1 => {
                    if self.apply_event(&wire, default_mount, now_ms) {
                        changed = true;
                    } else {
                        self.dropped_lines += 1;
                    }
                }
                _ => self.dropped_lines += 1,
            }
        }
        changed |= self.housekeep(now_ms);
        changed
    }

    /// Runs to show at `mount` (newest first). At the chat mount, a run pinned to a session
    /// shows only while that session shows; unpinned runs always show.
    pub fn visible(&self, mount: Mount, session: Option<&str>) -> Vec<&Run> {
        self.runs
            .iter()
            .rev()
            .filter(|r| {
                r.mount == mount
                    && (mount == Mount::WindowBottom
                        || r.session_id.is_none()
                        || session.is_some_and(|s| r.session_id.as_deref() == Some(s)))
            })
            .collect()
    }

    /// Folds one event (from the NDJSON tail or the plugin `Progress` service). False when the
    /// event names nothing the contract folds (unknown type, or any event after a terminal
    /// one — a restarted id begins with `run.started`).
    pub fn apply_event(&mut self, w: &Event, default_mount: Mount, now_ms: i64) -> bool {
        const KINDS: [&str; 6] = ["run.started", "progress", "task", "file.op", "log", "run.completed"];
        if !KINDS.contains(&w.kind.as_str()) {
            return false;
        }
        let ts = w.ts.unwrap_or(now_ms);
        let found = self.runs.iter().position(|r| r.id == w.run);
        if let Some(i) = found
            && w.kind != "run.started"
            && self.runs[i].phase.terminal()
        {
            return false;
        }
        let i = match found {
            Some(i) if w.kind == "run.started" => {
                // A restarted id is a new run: move it to the newest end so `visible`'s
                // newest-first order holds.
                self.runs.remove(i);
                self.runs.push(Run::new(w, default_mount, ts));
                self.runs.len() - 1
            }
            Some(i) => i,
            None => {
                self.runs.push(Run::new(w, default_mount, ts));
                self.runs.len() - 1
            }
        };
        let run = &mut self.runs[i];
        if run.phase == Phase::Stalled {
            run.phase = Phase::Running;
        }
        run.updated_ms = ts;
        // Additive fields fold on any event type, so an emitter can refresh the estimate,
        // the next task, or the queue without sending a `progress` event.
        if let Some(eta) = w.eta_ms.filter(|v| v.is_finite() && *v >= 0.0) {
            run.eta_ms = Some(eta as i64);
        }
        if w.next_task.is_some() {
            run.next_task.clone_from(&w.next_task);
        }
        if let Some(queue) = &w.queue {
            run.queue = queue.iter().filter(|q| !q.is_empty()).take(20).cloned().collect();
        }
        match w.kind.as_str() {
            "run.started" => {
                if let Some(title) = &w.title
                    && !title.is_empty()
                {
                    run.title = title.clone();
                }
                if let Some(mount) = &w.mount {
                    run.mount = Mount::parse(mount);
                }
                if w.session_id.is_some() {
                    run.session_id.clone_from(&w.session_id);
                }
            }
            "progress" => {
                if let Some(p) = w.percent {
                    run.percent = Some(p.clamp(0.0, 100.0));
                }
                if let Some(task) = &w.task {
                    run.task = Some(task.clone());
                    run.task_status = TaskStatus::Running;
                }
                if w.detail.is_some() {
                    run.detail.clone_from(&w.detail);
                }
            }
            "task" => {
                if let Some(task) = &w.task {
                    run.task = Some(task.clone());
                }
                match w.status.as_deref() {
                    Some("done") => run.task_status = TaskStatus::Done,
                    Some("failed") => run.task_status = TaskStatus::Failed,
                    _ => run.task_status = TaskStatus::Running,
                }
            }
            "file.op" => {
                let src = w.src.clone().unwrap_or_default();
                if !src.is_empty() || w.dst.is_some() {
                    run.files.push_back(FileOp {
                        op: w.op.clone().unwrap_or_default(),
                        src,
                        dst: w.dst.clone(),
                        percent: w.percent.map(|p| p.clamp(0.0, 100.0)),
                    });
                    while run.files.len() > FILES_KEEP {
                        run.files.pop_front();
                    }
                }
            }
            "log" => {
                run.log.push_back((w.level.clone().unwrap_or_else(|| "info".into()), w.message.clone().unwrap_or_default()));
                while run.log.len() > LOG_KEEP {
                    run.log.pop_front();
                }
            }
            "run.completed" => {
                run.phase = match w.status.as_deref() {
                    Some("failed") => Phase::Failed,
                    Some("cancelled") => Phase::Cancelled,
                    _ => Phase::Completed,
                };
                if run.phase == Phase::Completed {
                    run.percent = Some(100.0);
                }
                if w.summary.is_some() {
                    run.summary.clone_from(&w.summary);
                }
                if run.task_status == TaskStatus::Running {
                    run.task_status = if run.phase == Phase::Failed { TaskStatus::Failed } else { TaskStatus::Done };
                }
            }
            _ => unreachable!("kind checked above"),
        }
        true
    }

    /// Removes one run's card (the plugin service's `Clear`); false when absent.
    pub fn clear(&mut self, run: &str) -> bool {
        let before = self.runs.len();
        self.runs.retain(|r| r.id != run);
        self.runs.len() != before
    }

    /// Stalls quiet running runs and evicts by age, then by the active/terminal caps.
    /// Returns whether any card visibly changed.
    fn housekeep(&mut self, now_ms: i64) -> bool {
        let mut changed = false;
        for run in &mut self.runs {
            if run.phase == Phase::Running && now_ms.saturating_sub(run.updated_ms) > STALE_MS {
                run.phase = Phase::Stalled;
                changed = true;
            }
        }
        let before = self.runs.len();
        self.runs.retain(|r| !(r.phase.terminal() && now_ms.saturating_sub(r.updated_ms) > STALE_MS));
        while self.runs.iter().filter(|r| !r.phase.terminal()).count() > MAX_ACTIVE {
            let Some(i) = self.runs.iter().position(|r| !r.phase.terminal()) else { break };
            self.runs.remove(i);
        }
        while self.runs.iter().filter(|r| r.phase.terminal()).count() > MAX_TERMINAL {
            let Some(i) = self.runs.iter().position(|r| r.phase.terminal()) else { break };
            self.runs.remove(i);
        }
        changed || self.runs.len() != before
    }
}
