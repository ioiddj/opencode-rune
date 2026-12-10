//! The `Progress` window-half service (contract 1.20, `docs/progress-events.md`): plugins fold
//! standardized run events into the host's progress cards through the same store the NDJSON
//! tail feeds. Mutations ride the request queue (`ProgressReport`/`ProgressClear`); `Clear`'s
//! synchronous answer reads presence from the store *or* this half's pending reports (a report
//! posted earlier in the same tick has not landed yet), so `Report` then `Clear` in one turn
//! answers true and the drain order applies then removes.

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Mutex;

use opencode_feature_progress_events::ProgressHost as _;
use opencode_plugin_runtime::bindings::services::progress as binding;
use rune_psychoscript::bridge::HostCtx;

use super::{JsResult, Val, lazy_signals, spec_half, with_app};
use crate::plugin_host::cx::{self, Request};
use crate::plugin_host::vm::Vmx;

/// Pending-report cap per half (oldest forgotten first; the drain may lag a burst).
const PENDING_CAP: usize = 64;

/// Builds the `Progress` JS service object.
pub fn build(ctx: &mut HostCtx<'_>, vmx: &Rc<Vmx>, obj: Val) -> JsResult<()> {
    binding::register(
        ctx,
        obj,
        spec_half(vmx.half.kind),
        Rc::new(ProgressSvc { plugin: vmx.half.id.clone(), pending: Mutex::new(VecDeque::new()) }),
    )?;
    lazy_signals(ctx, vmx, obj, binding::SERVICE, binding::SIGNALS)
}

struct ProgressSvc {
    plugin: Rc<str>,
    /// Runs reported by this half whose drain may not have landed yet (see module doc).
    pending: Mutex<VecDeque<String>>,
}

impl ProgressSvc {
    fn note_reported(&self, run: &str) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.retain(|r| r != run);
        pending.push_back(run.to_owned());
        while pending.len() > PENDING_CAP {
            pending.pop_front();
        }
    }

    fn note_cleared(&self, run: &str) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.retain(|r| r != run);
    }

    fn was_reported(&self, run: &str) -> bool {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|r| r == run)
    }
}

impl binding::Service for ProgressSvc {
    fn report(&self, _ctx: &mut HostCtx<'_>, event: opencode_plugin_spec::ProgressEvent) -> JsResult<()> {
        let enabled = with_app("Progress.Report", |app| Ok(app.progress_enabled()))?;
        if enabled {
            self.note_reported(&event.run);
            cx::ask(&self.plugin, Request::ProgressReport(event));
        }
        Ok(())
    }

    fn clear(&self, _ctx: &mut HostCtx<'_>, run: String) -> JsResult<bool> {
        if !with_app("Progress.Clear", |app| Ok(app.progress_enabled()))? {
            self.note_cleared(&run);
            return Ok(false);
        }
        let present = with_app("Progress.Clear", |app| {
            Ok(app.kernel.slots.get(&crate::surfaces::progress::PROGRESS).runs.iter().any(|r| r.id == run))
        })? || self.was_reported(&run);
        if present {
            self.note_cleared(&run);
            cx::ask(&self.plugin, Request::ProgressClear { run });
        }
        Ok(present)
    }
}
