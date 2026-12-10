//! The composer's agent, model and effort live in `session_view::pickers`, shared with other Rune apps.
//! This module is the app's side: where picks are kept, what the open session runs with, the
//! project picker, and the server's word on a switch.
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use opencode_kernel::Slot;
use opencode_kit::client::Prompt;
use rune::{El, KeyEvent, Tx};
use serde_json::Value;

use crate::palette::Pal;
use crate::send_failed::State;
use crate::{App, Route};
use opencode_kit::model::ModelRef;

pub use session_view::pickers::*;

impl PickerHost for App {
    fn pickers(&self) -> &Pickers {
        &self.composer_ext.pickers
    }
    fn pickers_mut(&mut self) -> &mut Pickers {
        &mut self.composer_ext.pickers
    }
    fn picker_provider_mark(&self, p: &crate::palette::Pal, provider: &str) -> Option<rune::El> {
        Some(crate::widgets::provider_mark(provider, p.icon))
    }
    fn picker_scope(&self) -> String {
        // Each draft tab has its own picks, as official's drafts do (`composer/persistence.tsx`,
        // `new-session/route.tsx`: a draft tab's own composer state and providers). Official
        // keeps a draft's model and effort but shows the first agent again whenever the draft
        // is shown again; here the draft keeps the agent it was given too, with its model.
        match &*self.route { Route::Session { id, .. } | Route::Draft(id) => id.clone(), _ => DRAFT.into() }
    }
    fn picker_draft(&self) -> bool {
        !matches!(*self.route, Route::Session { .. })
    }
    fn picker_running(&self) -> Option<Selection> {
        let Route::Session { id, .. } = &*self.route else { return None };
        self.session(id).map(|i| Selection {
            model: i.model.as_deref().cloned().unwrap_or_default(),
            agent: i.agent.as_str().to_owned(),
            effort: Effort::Chosen,
        })
    }
    fn picker_reverted(&self) -> bool {
        let Route::Session { id, .. } = &*self.route else { return false };
        self.session(id).is_some_and(opencode_kit::model::SessionInfo::has_revert)
    }
    /// Desktop's order, not another session's model: a server with no sessions still names one.
    fn picker_fallback_model(&self) -> Option<ModelRef> {
        // Effective default: Rune's local explicit default, else the server-configured one.
        let pickers = &self.composer_ext.pickers;
        let effective = pickers.prefs.default_model.as_deref().and_then(parse_model_ref)
            .or_else(|| pickers.catalog.configured.clone());
        if let Some(effective) = &effective
            && self.model_is_exhausted(effective)
            && let Some(swap) = self.swap_candidate()
        {
            return Some(swap);
        }
        self.composer_ext.pickers.fallback_model_excluding(&|m| self.model_exhausted(m))
    }
    fn picker_subagent(&self) -> Option<(String, Selection)> {
        self.subagent_page().map(|i| (
            i.id.to_string(),
            Selection {
                model: i.model.as_deref().cloned().unwrap_or_default(),
                agent: i.agent.as_str().to_owned(),
                effort: Effort::Chosen,
            },
        ))
    }
    fn picker_changed(&mut self, scope: &str) {
        saved::save(self, scope);
    }
    fn picker_agent_enabled(&self) -> bool {
        self.settings.show_agent || self.subagent_page().is_some()
    }
    fn picker_agent_default_model_on_switch(&self) -> bool {
        self.settings.agent_default_model_on_switch
    }
    fn picker_search_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        self.shortcut(ev, tx)
    }
    fn picker_model_opening(&mut self, tx: &mut Tx) {
        crate::plugin_host::notify_picker_opening(self, Kind::Model, tx);
        // Seed the exhaustion cache slot so the `&self` probe path can build/hit it.
        let _ = self.kernel.slots.get_or_default_untracked(&EXHAUSTED_CACHE);
        let dir = match &*self.route {
            Route::Session { id, .. } => self.session(id).map(|s| s.directory.clone()).filter(|d| !d.is_empty()),
            _ => Some(self.draft_dir().to_owned()).filter(|d| !d.is_empty()),
        };
        if self.live() && self.integrations(dir.as_deref()).is_none() {
            self.sync_catalogs(dir);
        }
        // A valid list can still be incomplete while a provider starts. Opening the picker is
        // a chance to ask again, without polling a genuinely empty server at rest.
        let selected = self.selection().model;
        if self.live() && (self.composer_ext.pickers.catalog.models.is_empty() || (!selected.id.is_empty()
            && !self.composer_ext.pickers.catalog.models.iter().any(|m| m.id == selected.id && m.provider == selected.provider))) {
            crate::connect::picker_reads::refresh(self);
        } else {
            crate::connect::picker_reads::ensure_active(
                self,
                &[
                    crate::connect::PickerList::Providers,
                    crate::connect::PickerList::Config,
                    crate::connect::PickerList::Models,
                ],
                true,
                tx,
            );
        }
    }
    fn picker_agent_opening(&mut self, tx: &mut Tx) {
        crate::connect::picker_reads::ensure_active_agents(self, true, tx);
    }
    /// `+` connects an integration (`select-dialog.tsx:1010-1034`), then the sliders.
    fn model_budget(&self, key: &str) -> Option<(String, bool)> {
        self.plugins.model_badge(key)
    }
    fn model_budget_left(&self, key: &str) -> Option<f64> {
        self.plugins.model_budget_left(key)
    }
    fn model_exhausted(&self, m: &opencode_kit::model::Model) -> bool {
        self.exhausted_check(&m.provider, &m.id)
    }
    fn model_is_exhausted(&self, m: &ModelRef) -> bool {
        !m.id.is_empty() && self.exhausted_check(&m.provider, &m.id)
    }
    fn model_exhaustion_version(&self) -> u64 {
        let go_limited = self.plugins.go_usage().is_some_and(|go| go.rolling.limited || go.weekly.limited || go.monthly.limited);
        self.plugins.model_badges_version().wrapping_mul(4) + go_limited as u64 * 2 + crate::free_limit::active(self) as u64
    }
    fn picker_workspace_header(&self) -> Option<WorkspaceHeaderInfo> {
        let group = session_view::pickers::workspace::console_provider_group(&self.composer_ext.pickers)?;
        let dir = match &*self.route {
            Route::Session { id, .. } => self.session(id).map(|s| s.directory.as_str()).filter(|d| !d.is_empty()),
            _ => Some(self.draft_dir()).filter(|d| !d.is_empty()),
        };
        let creds = self.integrations(dir)?.iter().find(|i| i.id == CONSOLE_INTEGRATION)?.accounts();
        let active = creds.first()?;
        let workspace = active.label.clone();
        let accounts = if active.method == "oauth" {
            creds
                .iter()
                .filter(|c| c.method == "oauth")
                .map(|c| WorkspaceAccount { id: c.id.clone(), label: c.label.clone() })
                .collect()
        } else {
            Vec::new()
        };
        Some(WorkspaceHeaderInfo {
            workspace,
            accounts,
            has_go: group.has_go(),
            go_usage: self.plugins.go_usage(),
        })
    }
    fn picker_activate_account(&mut self, account_id: &str, label: &str, _tx: &mut Tx) {
        self.activate_provider_account(opencode_i18n::t!("provider.connect.opencode.name"), account_id, label);
    }
    fn picker_connect_opencode(&mut self, accounts: bool, tx: &mut Tx) {
        self.close_picker(false);
        if accounts {
            self.open_connect_accounts(CONSOLE_INTEGRATION, false, tx);
        } else {
            self.open_connect(Some(CONSOLE_INTEGRATION), false, tx);
        }
    }
    fn picker_view_usage(&mut self, tx: &mut Tx) {
        self.close_picker(false);
        crate::plugin_host::run_command(self, "usage.view", tx);
    }
    fn picker_now_ms(&self) -> i64 {
        self.now_minute_ms()
    }

    fn picker_model_actions(&self) -> Vec<ModelAction> {
        vec![ModelAction::Connect, ModelAction::Manage]
    }
    fn picker_model_action(&mut self, action: ModelAction, tx: &mut Tx) {
        if action == ModelAction::Connect {
            self.open_connect(None, false, tx);
        }
    }
    fn picker_open_unpaid(&mut self, tx: &mut Tx) -> bool {
        crate::connect::unpaid::open(self, tx);
        true
    }
    fn picker_projects(&self) -> Vec<Item> {
        self.projects.iter().map(|p| Item::new(p.id.clone(), p.name.clone()))
            .chain(std::iter::once(Item::new(ADD_PROJECT_KEY, opencode_i18n::t!("session.new.project.add"))))
            .collect()
    }
    fn picker_project_current(&self) -> String {
        self.draft_project().map_or_else(String::new, |p| p.id.clone())
    }
    fn picker_choose_project(&mut self, key: &str, tx: &mut Tx) {
        if key == ADD_PROJECT_KEY {
            self.open_project_dialog(tx);
            return;
        }
        if let Some(p) = self.projects.iter().find(|p| p.id == key).cloned() {
            self.set_draft_dir(p.directory);
            self.touch_project(&p.id);
        }
    }
    fn picker_project_lead(&self, p: &Pal, key: &str, label: &str) -> Option<El> {
        Some(crate::icons::badge(self, p, self.project(key), label))
    }
}

/// The picker edit each prompt went out with, by message id, until the server has it. This
/// window's alone: another window's send carries an edit this one doesn't hold, and an edit is
/// never replayed from disk.
#[derive(Default)]
struct SentPicks(HashMap<String, (String, Arc<Selection>)>);

/// Where a window keeps them: not a pick by session, so not `Pickers`' map.
static SENT_PICKS: Slot<SentPicks> = Slot::new();

impl SentPicks {
    /// Prompt `id` goes to `scope` carrying `pick`, which goes once the server has it.
    fn record(&mut self, id: &str, scope: &str, pick: Option<Arc<Selection>>) {
        match pick {
            Some(pick) => self.0.insert(id.to_owned(), (scope.to_owned(), pick)),
            None => self.0.remove(id),
        };
    }

    /// The edit prompt `id` carried.
    fn release(&mut self, id: &str) -> Option<(String, Arc<Selection>)> {
        self.0.remove(id)
    }

    /// Prompt `id` never reached the outbox: there is nothing to release.
    fn forget(&mut self, id: &str) {
        self.0.remove(id);
    }
}

/// Memo for [`App::swap_candidate`]: the scan walks every catalog model with a
/// per-model exhaustion probe (each formatting a `provider:id` key), but its inputs
/// are only the exhaustion version, the catalog's model/provider lists, and the swap
/// settings — so one keyed entry skips the scan on every picker render that changes
/// none of them. Reached through a shared slot so the `&self` render path can hit it.
#[derive(Default)]
struct SwapCache {
    key: u64,
    value: Option<ModelRef>,
}

static SWAP_CACHE: Slot<RefCell<SwapCache>> = Slot::new();

/// Memo for exhaustion probes: provider -> exhausted ids, rebuilt once per
/// (catalog Tracked id+version, `model_exhaustion_version()`) key. The nested map
/// lets a probe look up borrowed `&str`s with no per-call allocation; ids/provider
/// strings are cloned once per rebuild. Seeded from `picker_model_opening` (the
/// one `&mut` entry on the picker path) so the `&self` render path can hit it;
/// unseeded windows fall back to a direct catalog probe in `exhausted_check`.
#[derive(Default)]
struct ExhaustedCache {
    key: (u64, u64, u64),
    set: HashMap<String, std::collections::HashSet<String>>,
}

static EXHAUSTED_CACHE: Slot<RefCell<ExhaustedCache>> = Slot::new();

impl App {
    /// The uncached probe behind the exhaustion cache: budget reached/left, free allowance,
    /// Go caps. The `provider:id` `format!` lives here only — once per catalog model per
    /// rebuild (or per unseeded fallback probe), never on the cached hot path.
    fn exhausted_direct(&self, m: &opencode_kit::model::Model) -> bool {
        let key = format!("{}:{}", m.provider, m.id);
        self.model_budget(&key).is_some_and(|(_, reached)| reached)
            || self.model_budget_left(&key).is_some_and(|left| left <= 0.0)
            || (m.free && crate::free_limit::active(self))
            || (m.provider == "opencode-go" && self.plugins.go_usage().is_some_and(|go| go.rolling.limited || go.weekly.limited || go.monthly.limited))
    }

    /// provider -> exhausted ids for the whole catalog, strings cloned once.
    fn exhausted_rebuild(&self) -> HashMap<String, std::collections::HashSet<String>> {
        let mut set = HashMap::new();
        for m in &self.composer_ext.pickers.catalog.models {
            if self.exhausted_direct(m) {
                set.entry(m.provider.clone()).or_default().insert(m.id.clone());
            }
        }
        set
    }

    /// Cached exhaustion for (provider, id). The set is built from catalog models only, so a
    /// model the catalog does not list is never in it and reads false — the trait default's
    /// semantics (`model_is_exhausted`: empty id or unlisted -> false).
    fn exhausted_check(&self, provider: &str, id: &str) -> bool {
        let key = (
            rune::Tracked::id(&self.composer_ext.pickers.catalog),
            rune::Tracked::version(&self.composer_ext.pickers.catalog),
            self.model_exhaustion_version(),
        );
        if let Some(cache) = self.kernel.slots.try_untracked(&EXHAUSTED_CACHE) {
            {
                let cached = cache.borrow();
                if cached.key == key {
                    return cached.set.get(provider).is_some_and(|ids| ids.contains(id));
                }
            }
            let set = self.exhausted_rebuild();
            let hit = set.get(provider).is_some_and(|ids| ids.contains(id));
            let mut cached = cache.borrow_mut();
            cached.key = key;
            cached.set = set;
            return hit;
        }
        self.composer_ext.pickers.catalog.models.iter()
            .find(|x| x.provider == provider && x.id == id)
            .is_some_and(|x| self.exhausted_direct(x))
    }

    /// `session.agent.selected` and `session.model.selected`: what the session runs with now,
    /// in the server's copy (`App::apply_shared`).
    pub fn apply_selected(&mut self, ty: &str, data: &Value, sid: &str) -> Option<Box<Selection>> {
        if !matches!(ty, "session.agent.selected" | "session.model.selected") { return None; }
        let info = self.sessions.iter_mut().find(|s| s.id == sid)?;
        if ty == "session.agent.selected" {
            info.agent = opencode_kit::model::intern_agent_opt(data["agent"].as_str().unwrap_or(""));
        } else {
            let m = &data["model"];
            let s = |v: &Value| v.as_str().unwrap_or("").to_owned();
            info.model = opencode_kit::model::intern_model_opt(ModelRef { id: s(&m["id"]), provider: s(&m["providerID"]), variant: s(&m["variant"]) });
        }
        Some(Box::new(Selection {
            model: info.model.as_deref().cloned().unwrap_or_default(),
            agent: info.agent.as_str().to_owned(),
            effort: Effort::Chosen,
        }))
    }

    /// After `apply_selected`, in each window: a pick it now runs with is forgotten, so the
    /// session follows changes made elsewhere. A picker records the agent a session leaves
    /// unnamed, so both sides compare through the same default.
    pub fn selected_landed(&mut self, sid: &str, confirmed: &Selection) {
        if !confirmed.model.id.is_empty() {
            self.composer_ext.pickers.confirm_switched(sid, &confirmed.model);
        }
        let agent_enabled = self.settings.show_agent || self.session(sid).is_some_and(|s| s.parent.is_some());
        let pickers = &self.composer_ext.pickers;
        let agent = pickers.effective_agent(&confirmed.agent, agent_enabled);
        let landed = pickers.selections.get(sid).is_some_and(|held| {
            let resolved = pickers.resolve_selection(held.clone());
            resolved.agent == agent && same_model(&resolved.model, &confirmed.model)
        });
        if landed {
            self.composer_ext.pickers.selections.remove(sid);
            saved::save(self, sid);
        }
    }

    /// Notes the pick prompt `id` goes out with. A queued prompt is left out: it only records a
    /// choice, without switching the running session, so its pick stays held.
    pub(crate) fn note_pick(&mut self, id: &str, prompt: &Prompt) {
        let scope = self.picker_scope();
        let pick = self.composer_ext.pickers.selections.submitted(&scope, prompt.agent.as_deref(), prompt.model.as_ref());
        self.kernel.slots.get_or_default(&SENT_PICKS).record(id, &scope, pick);
        self.note_switched(&scope, prompt);
    }

    /// Records a non-queued model switch sent for `session` so rapid sends ahead of SSE echo still
    /// re-switch when the user picks back to the previously confirmed model (`submit.ts` `switched`).
    pub(crate) fn note_switched(&mut self, session: &str, prompt: &Prompt) {
        if prompt.delivery == Some(opencode_kit::model::Delivery::Queue) && !prompt.switch_on_queue {
            return;
        }
        if let Some(model) = &prompt.model
            && matches!(*self.route, Route::Session { .. })
        {
            self.composer_ext.pickers.note_switched(session, model.clone());
        }
    }

    /// The server has a prompt this window sent with a pick: the session runs with that edit, so
    /// it goes and the session follows changes made elsewhere. The outbox is every window's, so
    /// the release lands in the window holding the pick whichever one heard back first; a failed
    /// prompt keeps its edit for the retry.
    pub(crate) fn settle_picks(&mut self) -> bool {
        let waiting: Vec<String> = match self.kernel.slots.try_untracked(&SENT_PICKS) {
            Some(picks) if !picks.0.is_empty() => picks.0.keys().cloned().collect(),
            _ => return false,
        };
        let mut landed = false;
        for id in waiting {
            match self.unsent.get(&id).map(|sent| sent.state()) {
                Some(State::Accepted) => {
                    let released = self.kernel.slots.get_or_default(&SENT_PICKS).release(&id);
                    if let Some((scope, pick)) = released
                        && self.composer_ext.pickers.selections.admitted(&scope, &pick)
                    {
                        saved::save(self, &scope);
                        landed = true;
                    }
                }
                // A refused send, a story's, or another server's: nothing to release here.
                None => self.kernel.slots.get_or_default(&SENT_PICKS).forget(&id),
                // Still on its way, or failed and waiting on its retry: the edit stays.
                Some(_) => {}
            }
        }
        landed
    }

    /// The fixture's server: a prompt that switches the session says so in its stream, before
    /// its reply, as a live server does.
    pub fn serve_choice(&mut self, session: &str, prompt: &opencode_kit::client::Prompt, at: f64) {
        if let Some(agent) = &prompt.agent {
            self.schedule(at, "session.agent.selected", serde_json::json!({ "sessionID": session, "agent": agent }));
        }
        if let Some(m) = &prompt.model {
            let model = serde_json::json!({ "id": m.id, "providerID": m.provider, "variant": m.variant });
            self.schedule(at, "session.model.selected", serde_json::json!({ "sessionID": session, "model": model }));
        }
    }

    /// The project a new session would start in: the one whose folder holds the draft's.
    pub fn draft_project(&self) -> Option<&opencode_kit::model::Project> {
        self.project_at(self.draft_dir())
    }

    /// The model to swap to when the configured model is exhausted: the configured swap model
    /// on the configured swap provider, or in automatic mode (`""`) that provider's first free
    /// model, else its first listed — never an exhausted or disconnected one. `None` when
    /// swapping is off, or when the configured swap model is not among those candidates.
    pub(crate) fn swap_candidate(&self) -> Option<ModelRef> {
        if !self.settings.exhausted_model_swap {
            return None;
        }
        // Everything the scan reads: the exhaustion probes, the model/provider
        // lists (allocation-free string hashes, no per-model `format!`), and the
        // swap settings. A hit skips the O(models) probe walk.
        let key = {
            let mut h = DefaultHasher::new();
            self.model_exhaustion_version().hash(&mut h);
            self.settings.exhausted_swap_provider.hash(&mut h);
            self.settings.exhausted_swap_model.hash(&mut h);
            let catalog = &self.composer_ext.pickers.catalog;
            catalog.models.len().hash(&mut h);
            for m in &catalog.models {
                m.provider.hash(&mut h);
                m.id.hash(&mut h);
            }
            catalog.provider_order.len().hash(&mut h);
            for p in catalog.provider_order.iter() {
                p.hash(&mut h);
            }
            h.finish()
        };
        if let Some(cached) = self.kernel.slots.try_untracked(&SWAP_CACHE) {
            let cached = cached.borrow();
            if cached.key == key {
                return cached.value.clone();
            }
        }
        let found = self.swap_candidate_uncached();
        if let Some(cached) = self.kernel.slots.try_untracked(&SWAP_CACHE) {
            let mut cached = cached.borrow_mut();
            cached.key = key;
            cached.value = found.clone();
        }
        found
    }

    /// The uncached scan behind [`App::swap_candidate`]: the configured swap model
    /// on the configured swap provider, or in automatic mode (`""`) that provider's
    /// first free model, else its first listed — never an exhausted or disconnected
    /// one. `None` when swapping is off, or when the configured swap model is not
    /// among those candidates.
    fn swap_candidate_uncached(&self) -> Option<ModelRef> {
        let provider = if self.settings.exhausted_swap_provider.is_empty() {
            "opencode-go"
        } else {
            self.settings.exhausted_swap_provider.as_str()
        };
        let catalog = &self.composer_ext.pickers.catalog;
        let connected = catalog.provider_order.is_empty() || catalog.provider_order.iter().any(|p| p == provider);
        let available = |m: &Model| connected && m.provider == provider && !self.model_exhausted(m);
        let pick = |m: &Model| ModelRef { provider: m.provider.clone(), id: m.id.clone(), variant: String::new() };
        if !self.settings.exhausted_swap_model.is_empty() {
            return catalog.models.iter().find(|m| available(m) && m.id == self.settings.exhausted_swap_model).map(pick);
        }
        catalog
            .models
            .iter()
            .find(|m| available(m) && m.free)
            .or_else(|| catalog.models.iter().find(|m| available(m)))
            .map(pick)
    }
}

pub(crate) mod saved;
mod stories;
