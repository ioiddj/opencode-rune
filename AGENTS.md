# OpenCode (Rune) (`opencode-rune`)

`anomalyco/opencode-rune` houses **OpenCode (Rune)** (`apps/desktop`, `apps/web`, `apps/installer`) and the shared Rust crates (`crates/*`) that any Rune app can embed by git dependency.

## Layout (Progressive Disclosure)

Start at the top and go deeper only when a feature needs lower-level control. See [`ARCHITECTURE.md`](ARCHITECTURE.md) for the complete crate inventory, dependency graph, and "Which file do I touch?" wiring guide.

- **`plugins/`** (Tier 1 — default): Psychoscript JS plugins (`plugins/*.js`, CommonJS, typed via `plugins/opencode.d.ts`) targeting `opencode-plugin-spec`, hot-reloaded in place with zero Rust edits.
- **`features/`** (Tier 2): decoupled Rust feature crates (`opencode-feature-*`) with zero cross-feature dependencies and non-generic `&mut dyn *Host` boundaries. Scaffold new plugins or features with `scripts/new-feature.sh` (or `pwsh scripts/new-feature.ps1`).
- **`crates/`** (Tier 3): shell kernel (`opencode-kernel`), bottom-layer UI design-system foundation (`opencode-ui`, zero `session-view` dependency), headless runtime (`opencode-runtime`), platform/storage/search/i18n/plugin-runtime libraries, and embeddable crates (`session-view` built on `opencode-ui`, `opencode-code-view`, `opencode-kit`, `rune-parts`, `terminal`, `browser-pane`, `office-preview`, `project-icon`, `hex-client`, `otlp-lite`). Keep `session-view` free of `opencode-desktop`-only window/tab/sidebar assumptions and `opencode-kit` free of app-specific concepts so other Rune apps can embed them directly.
- **`apps/`** (Tier 4):
  - `apps/desktop` (`opencode-desktop`): shared desktop library (`opencode_desktop`) plus thin native binary (`main.rs`), organized into root entry/wiring files and domain folders (`shell/`, `session/`, `workspace/`, `surfaces/`, `dialogs/`, `plugin_host/`, `stories/`). Legacy `App` fields are clustered in `shell/app_state.rs`; new feature state goes in `opencode_kernel::StateSlots` and modal dialogs, Escape layers, commands, and per-frame polls register in `Feature::register`.
  - `apps/web` (`opencode-web`): thin `wasm32`/WebGPU browser entrypoint depending directly on `opencode-desktop` with zero duplicated `features/*` dependencies.
  - `apps/installer` (`opencode-rune-setup`): Windows per-user setup bootstrapper.
  - `apps/desktop-thin` + `apps/desktop-library`: a packaged Windows build is a thin `opencode-desktop.exe` that loads the app from `opencode-desktop.dll` beside it (`apps/installer/scripts/package.ps1`); `cargo run -p opencode-desktop` and the other platforms build the one-file exe of `apps/desktop`.
  - `apps/browser-engine` (`opencode-browser-engine`): standalone out-of-process CEF sidecar bundle, excluded from the Cargo workspace in root `Cargo.toml`.
  - `apps/office-engine` (`opencode-office-engine`): standalone lazy-downloaded BetterOffice + Vello sidecar binary (using `crates/office-preview` and `crates/office-protocol`), excluded from the Cargo workspace in root `Cargo.toml`.

Rune comes from `anomalyco/rune` as a git dependency pinned in the root `Cargo.toml`. Keep every `anomalyco/rune` dependency and patch on the same rev (enforced by `scripts/arch-check.sh`); pin only revs on Rune's `dev` branch and land upstream fixes in `anomalyco/rune` first (convention).

## No tests

Application code only. This repo has no automated tests of any kind, and none get added back (Hona and Kit, Nov 10: "Application code is truth, tests are a poor replica"):

- No unit tests, `#[test]` or `#[cfg(test)]` code, `tests.rs` / `*_tests.rs` files, mocks, fuzzers, golden or snapshot files, motion audits, test benchmarks or CI test steps.
- Don't spend time writing, fixing or running tests. Verify a change by building and running the app (`--fixture`, a story, or live).
- Stories and `--fixture` are app features for looking at the app, not tests: don't turn them into assertions.

## Working here

- **Before pushing (cheap guardrails):** run `scripts/guardrails.sh` (macOS/Linux/Git Bash) or `pwsh scripts/guardrails.ps1` (Windows PowerShell). Requires Bun or Node.js 18+ (no Python) and exits non-zero on any failure. Full rule list and conventions live in [`ARCHITECTURE.md`](ARCHITECTURE.md):
  - `scripts/arch-check.sh`: enforces resolved transitive downward crate layers and zero cycles (`cargo metadata`), zero cross-feature deps, core-crate isolation (temporary exceptions in `scripts/arch-check-exceptions.txt`), core/feature `#![forbid(unsafe_code)]` (including `opencode-platform` and `opencode-plugin-spec`), `<= 10` root `.rs` files in `apps/desktop/src/`, `struct App` `<= 94` effective fields (counting through `shell/app_state.rs` and any `Tracked` wrappers), `apps/web` depending directly on `opencode-desktop` with zero duplicated `features/*` deps, zero automated tests (`#[test]`, `#[cfg(...test...)]`, `tests.rs`, `*_tests.rs`, `*_test.rs`, `tests/`), hard `<= 800`-line cap in `apps/desktop/`, `features/`, and hand-written workspace `crates/`, zero `use crate::*;` wildcards in `apps/desktop/src/`, `opencode-feature-*` naming, workspace manifest completeness, a single `anomalyco/rune` rev pin, and CommonJS built-in Psychoscript JS plugins (no ESM `import`/`export`).
  - `scripts/file-size.sh`: repo-wide line-count monitor and 1,500-line ratchet across every tracked `.rs` file under `apps/`, `crates/`, and `features/` (including `apps/web/`, `apps/installer/`, `apps/browser-engine/`, `crates/browser-pane/`, and generated files outside `arch-check.sh` Rule 8); warns `> 800`, errors `> 1500` unless ratcheted in `scripts/file-size-exceptions.txt`.
  - `scripts/folder-shape.sh`: enforces prefix-family subfolders and folder breadth (`> 40` warn, `> 60` error).
  - `scripts/dialog-size.sh`: every dialog takes an `opencode_ui::dialog::DialogSize` preset (re-exported as `session_view::dialog::DialogSize`; `Normal` 480 × 368, `Large` 680 × 600, `XLarge` 880 × 680; `opencode_ui::widgets::{sized, sized_modal}`, re-exported as `crate::widgets` in `apps/desktop`), never its own width or height.
  - `scripts/tables-check.sh`: checks `apps/desktop/src/stories/order.rs` against `STORY_LIST`, `apps/desktop/src/shell/commands/order.rs` against registered built-in commands, `crates/opencode-i18n/locales/rune/*.json` coverage and unknown keys against `en.json`, and `cargo run -q -p opencode-plugin-spec -- --check` against `contract.json`.
  - `scripts/guardrails/cursor-allow.mjs`: the pointer's cursor follows the official app element by element (the arrow on controls; another cursor only where official's source gives one). Every `.cursor(...)` call, text link (`.link`) and selectable text (`.selectable`) under `apps/`, `crates/` and `features/` is listed in `scripts/cursor-allow.txt` (`path | kind | count | the official line that justifies it`); a call that is not listed, a count that differs and a stale line all fail.
- **Slow / compile checks (run separately):**
  - `scripts/clippy.sh`: zero clippy diagnostics (`-D warnings`) across the workspace and each feature set that compiles different code.
  - `cargo check -p session-view --examples`: keep `session-view`'s standalone examples building.
  - `pwsh scripts/web.ps1 -Check`: checks the `wasm32` browser build (`opencode-web`) and runs `scripts/web-clock.ts` to keep `std::time::Instant` and `SystemTime::now` out of the browser build.
- Fast local loop & profiles: `scripts/dev-fast.sh` / `pwsh scripts/dev-fast.ps1` with Psychoscript JS `--plugin-hot` (see [`docs/fast-builds.md`](docs/fast-builds.md)); macOS `.app` install via `apps/desktop/scripts/dev.sh` (`apps/desktop/scripts/bundle.sh` / `scripts/mac-app`).
- **Tiered verification (multi-session hosts):** JS/plugin slices need no Rust build (hot reload via `--live --plugin-hot` — verify by running/probing, not compiling). Rust iteration: warm `cargo check -p <crate>` in the main target (fast local feedback only — never a substitute for the batch build). Full binary: **one** batch build per merged change via `scripts/build-verify.sh` (dev-fast profile, `knobs,stories`, jobs=2, flock-serialized so parallel sessions queue instead of contending). `scripts/dev-fast.sh` takes the same flock for its build step only (released before the app starts, so a running dev loop never blocks others). Both scripts warn (never block) when load/`rustc` count is already high — expect queueing, don't launch competing builds. Feature sets stay in separate target dirs (`target/dev-fast` knobs, `target/dev-fast-stories` knobs+stories, `target/dev-fast-office` knobs+office; plain `cargo build` keeps `target/debug`) so switching sets never re-invalidates fingerprints — tradeoff: ~10–40 GB disk per warmed dir and one cold build per dir. Never copy `target/` for a verification worktree — changed paths invalidate fingerprints into a cold rebuild; build the worktree against the main target instead (registry deps hit; only workspace crates recompile), or an isolated target only when the `dev-fast` binary is currently running (link would fail `ETXTBSY`).
- Convention: keep personal paths (`/Users/<real-name>`), tailnet hostnames (`*.ts.net`, except `*.example.ts.net`), real session IDs, and credentials out of code, scripts, and commits.

## Official app

The official OpenCode desktop app (`https://github.com/anomalyco/opencode`, mostly `packages/app`, `packages/ui`, and `packages/desktop`) is the reference for behaviour.

- **Match it:** when behaviour here differs from it, or a change here would alter what a user sees, read the official source, match it, and cite the file in a comment (e.g. `packages/app/...`).
- **Don't copy bugs:** keep a difference only where the official behaviour is plainly a bug; use judgement and say so in a comment at the site.

## Explicit state machines

No implicit state machines. Any behaviour with modes or phases is an explicit state machine. Examples: lifecycle, connection and reconnect, streaming, send/queue/steer, drag, popovers and menus, focus, dialogs, quit, update, animation, and request/retry.

- **No encoded state:** don't encode state in combinations of `bool`s, `Option`s, timestamps, counters, `dismissed`/`pending`/`loading` flags or high-water marks.
- **Shape:**
  - One `enum State` whose variants carry only the data valid in that state, so illegal states can't be represented.
  - One transition function, `step(&mut State, Event) -> Effects`. Effects (I/O, timers, redraws, focus moves) are returned for the caller to run, not performed inside the transition.
  - Timers and async completions arrive as events.
- **Official machines:** when the official app has a `*-machine.ts` for the same behaviour, match its states and transitions following the rule above.
- **Touched code:** if you touch code that contains an implicit state machine, convert it in the same change.

## Component completeness is ground floor, not follow-up

When a component or surface is implemented, its essential behaviors ship in the same change: scrolling (wheel, scrollbar, keyboard paging), focus and caret visibility, resize behavior, empty/loading/error states, and identity chrome (title/icon/path). Discovering a missing essential later is a bug in the original change, not a new feature request — an editor that cannot scroll, a list that cannot be keyboard-navigated, or a viewer with no scrollbar is an incomplete implementation, full stop. Reviewers: check the ground-floor list against the diff before approving; "we'll add scrolling later" is not an acceptable plan.

Agent shell work backgrounds by default (opt-out): launch long-running shell commands, builds, and subagent work in the background and act on their completion notifications instead of blocking the turn on output. Synchronous execution is for short checks whose output the very next step needs. Never wait by polling or sleeping; the config policy already bans sleep/timeout wrappers for this.

## Memory & performance guardrails

Keep live memory low (`<= 200 MB` active, `~100 MB` idle across Windows `Private WS`, Linux `RssAnon`, and macOS `phys_footprint`). Never fake wins with `EmptyWorkingSet`, throttle spinner or animation framerates, evict open sidebar tabs into loading spinners (`0 ms` switch — pack and deduplicate instead), or detach live `workspace_panes.browser` panes before tab close.

- **Allocators by OS:** Windows uses `std::alloc::System` (`SegmentHeap`, `~1.25×` `Private WS`/heap vs `mimalloc` `~2.07×`). Linux keeps patched `mimalloc` v3.3 (`MADV_DONTNEED`, `250 ms` purge delay, `MADV_NOHUGEPAGE`, `16 KiB` initial commit); do **not** switch Linux to glibc `System` (`malloc_trim` pauses break 180 Hz frames), and use `anonymous_resident` (`RssAnon`) rather than `VmRSS` for overhead triggers. On macOS, any allocator change must stay aligned across `apps/desktop/src/main.rs`, `apps/desktop/layers/base.rs`, `apps/desktop/layers/layers.txt`, and `apps/desktop/scripts/layers.py` (otherwise `code_layers` bundles fail to build).
- **Hot model struct sizes:** lock 64-bit `size_of` assertions on high-count structs (`ToolPayloadInner`, `ToolSummary`, `InputScanResult`, `SessionInfo`). Pack sparse per-tool fields into canonical tagged enums or `Option<Box<T>>` cold blocks instead of growing flat inline structs, and update `retained_bytes()` plus `apps/desktop/src/shell/perf/breakdown.rs` whenever you box or add heap fields.
- **Bound every cache and monotonic collection:** every map, `Vec`, or LRU (`ServerData::sessions`, `inboxes`, review `full_texts`, `TurnDiffs`, `TabDiagnostics`, `ParsedCache`, `MediaStore`, `PromptHistory`, `session-view` TLS caches, plugin JS caches, HTTP client buffers) needs an explicit entry and/or byte ceiling plus `shrink_to` hysteresis. Remove empty map keys when draining (for example `inboxes`). Keep `ureq` buffer sizes small and share `Server::agent` behind `Arc<OnceLock<...>>` (never clone an unshared `OnceLock`).
- **Do not rely solely on `App::on_rest`:** active sessions rarely hit 10 s of zero redraws while streaming, animating spinners, or showing the perf panel (`lastRestReclaim` stays `null`). Run bounded periodic active sweeps (and off-UI glibc `malloc_trim(0)` on Linux) for caches that grow over multi-hour runs without regressing steady-state frame times.
- **Avoid persistent `.backdrop_blur()`:** on macOS Metal, any rendered `backdrop_blur` flips `CAMetalLayer` to `framebufferOnly = false` (disabling AFBC lossless compression across all drawables) and opens `MTLBlitCommandEncoder` (reserving Apple Silicon's ~42–135 MiB AGX blit pool). Restrict `backdrop_blur` to transient overlays (such as the file-drag dropzone), never small persistent controls.
- **No coarse stamps or full-tree hover rebuilds on hot paths:** gate per-frame kernel systems (`working.sync`, `panels.poll`, `browser.poll`, `browser_rpc.poll`) on narrow structural version stamps — do not hash coarse `self.transcripts` or `self.sessions` on every streaming token or cost-only tick, and do not poll synchronous OS window geometry (`placement()`) at 2 Hz on stationary windows. In `plugins/*`, never call full-panel `handle.Refresh()` on mouse hover; use native hover props or memoize hover-independent subtrees and cache derived analysis.
- **Pre-merge verification checklist** (for refactors touching models, transcripts, caches, polls, GPU/surfaces, or plugins):
  1. Run `scripts/guardrails.sh` (or `pwsh scripts/guardrails.ps1`) and keep `struct App <= 94` effective fields via `opencode_kernel::StateSlots` and every `.rs` file `<= 800` lines.
  2. Confirm every new or edited cache has a byte cap, an active + rest eviction path, and an entry in `apps/desktop/src/shell/perf/breakdown.rs`.
  3. Confirm no hot struct gained unboxed cold fields, no coarse `Tracked` version stamp invalidates per token, and no persistent `.backdrop_blur()` was introduced.
  4. Compare OS-native private memory (`Private WS` on Windows, `RssAnon` on Linux, `phys_footprint` on macOS) alongside `heapLive` and `memory.breakdown` in exported `opencode-perf-*.json` traces. On Windows, never `ReadProcessMemory` untouched non-heap GPU spans during live scans (it faults demand-zero WDDM shadow pages into `Private WS`).
## Plugin API (contract 1.19)

Plugins are CommonJS JavaScript (Psychoscript) in a folder with a `plugin.toml`
manifest, hot-reloaded in place with zero Rust edits. Full reference:
`crates/opencode-plugin-spec/docs/api.md` (generated from `contract.json` — never
hand-edit; regenerate with `cargo run -p opencode-plugin-spec -- --write`),
types in `plugins/opencode.d.ts`, walkthrough in
`crates/opencode-plugin-spec/docs/writing-a-plugin.md`. Scaffold with
`scripts/new-plugin.sh`.

- **Manifest** (`plugin.toml`): required `id` (lowercase `[a-z][a-z0-9-]{0,63}`,
  prefixes commands/contracts), `name`, `version` (semver), `contract`
  (`MAJOR.MINOR`, e.g. `"1.0"`). Optional: `entry` (window half, default
  `init.js`), `app` (app half module), `os` allowlist, declared stores.
- **Two halves.** `plugin.defineWindow((ctx) => ...)` runs once per window
  (`init.js`); `plugin.defineApp((ctx) => ...)` runs once per process
  (`app.js`) with only process-wide services. Contract 1.x is additive-only:
  a 1.0 plugin runs unchanged on every 1.x host; unknown props warn, never throw.
- **Context.** `ctx.GetService("Name")` or lazy `const { Server } = ctx.services`
  — ~38 services (Sessions, Models, Server, Http, Process, Store, Toast,
  Popover, Dialog, Tabs, Menu, Layout, Commands, Theme, Workspace, Diff,
  Terminal, Browser, Composer, Timeline, I18n, WebSocket, Secrets, ...).
  `*Async` methods return Promises: `await` them from handlers/tasks, never
  from a render. `ctx.CreateSignal()` / `require("@rune/signal").new()` own
  reactivity; `Contribution.Refresh()` re-renders. `ctx.CreateEditor()` is the
  host-owned text field (the n-th editor survives hot reload);
  `ctx.BindHotState(save, load)` carries plain data across reloads. Signals:
  `ctx.Disposing`, `ctx.FocusChanged`. Global `task`: `spawn`, `defer`,
  `delay`, `wait` (Promise, never in a render), `cancel`.
- **Contributions.** Every `ctx.Add*` returns a handle withdrawn with the half:
  `AddCommand` (palette + keybind + slash), `AddPanel` (side-region tab),
  `AddSlot`, `AddMenuItem`, `AddMenubarItem` (app half), `AddTitlebarItem`,
  `AddComposerPill`, `AddCodeBlock`/`AddCodeBlockAction`, `AddFileViewer`,
  `AddTheme`, `AddSetting`/`AddSettingsPage`, `AddDialog`, `AddPopover`,
  `AddLinkHandler`, `AddServerSource`, `AddMcpTool`, `AddWindow`. Render
  callbacks (`render`, `label`, `show`, `match`) must be synchronous; handlers
  may be `async`. Callbacks run on the UI thread.
- **UI.** `require("@opencode/ui")` constructors build host elements: layout
  (`row`, `col`, `box`, `frame`, `spacer`, `divider`), content (`text`,
  `rich`, `icon`, `image`, `video`, `surface`, `shimmer`, `keybind`, `metric`), controls (`button`,
  `field`, `switch`, `select`, `segmented`, `loader`, `pill`, `badge`,
  `settingsRow`, `flyoutRow`, `dialogHeader`, `tooltip`, `dragItem`/`dropZone`),
  and native heavy nodes whose engines stay in Rust (`markdown`, `codeView`,
  `diffView`, `fileTree`, `virtualList`, `terminalSurface`, `browserSurface`,
  `officePages`/`officeSheet`, `surface`, `embed`, `genUi`, `perfChart`,
  `splitPane`). Colors are semantic tokens (`"bg-base"`, `"text-weak"`);
  `ui.hex("#RRGGBB")` for literals.
- **Prop discipline.** Props are validated against per-node tables in
  `crates/opencode-plugin-spec/src/generated/nodes.rs` (checked by
  `scripts/guardrails.sh` → plugin-props). `direction`, `borderSides`,
  `focusGroup` and `onKey` are frame-only (listbox/option inherit them from
  frame); `focusReturn`, `keys` and `onContextMenu` also exist on
  button/iconButton, field and fileTree respectively. None of the seven are
  on `row`/`col`/`box` — use `ui.frame` with `direction: "row"` for per-side
  borders.
- **Memos.** Wrap subtrees in `view.Memo(key, version, build)` (or `ui.each`
  per row) so unchanged frames call no JS. Put *everything* the subtree draws
  in the version — theme, locale, query, badges — or it serves stale frames.

Real examples to copy: `plugins/context/` (slot + popover + panel),
`plugins/review/` (panel + file tree + diff), `plugins/browser/`,
`plugins/terminal/`.

## Commands and skills: `opencode-rune` naming

Naming convention for this project in the OpenCode config repo
(`~/.config/opencode`): a command is `/opencode-rune` (the family entry) or
`/opencode-rune:<verb>` — the slug before `:` is one word; files live in
`config/commands/opencode-rune.md` and `config/commands/opencode-rune:<verb>.md`
(frontmatter + prompt, `$ARGUMENTS` forwarding). `@opencode-rune` mentions
route to the skill/agent of that name. A skill is `opencode-rune-<skill>`
(never `opencode-rune:<skill>`): a package at `config/skills/opencode-rune-<skill>/SKILL.md`
with frontmatter `name`/`description`, loaded on demand.

**Current inventory.** The family entry exists: `/opencode-rune`
(`config/commands/opencode-rune.md`, loads the `opencode-rune` skill) and the
`opencode-rune` skill (`config/skills/opencode-rune/SKILL.md`). Nearest other
surfaces, which new verbs should follow in shape:

- Commands: `/opencode-drive`, `/opencode-drive:run|start|stop|debug|send|test-extension|screenshot|record|init`;
  `/opencode:inference`, `/opencode:plugin`, `/opencode:tui`.
- Skills: `opencode-rune`, `opencode-drive` (+ `-extensions`, `-recordings`,
  `-scripts`, `-troubleshooting`), `opencode-inference`,
  `opencode-plugin-loop`, `opencode-tui` (the last three are symlinks into
  `~/.agents/skills/`).
- Manage all of these as ocx components (`/ocx` family; `ocx-skills`,
  `ocx-commands` skills): install/enable/disable/update/verify, dry-run first.

Verbs are added when needed, one per file (`opencode-rune:<verb>.md`):
candidates are `/opencode-rune:build` (build + scene checks),
`/opencode-rune:profile` (frame-stats capture and comparison) and
`/opencode-rune:plugin` (scaffold and validate a plugin), with matching
skills `opencode-rune-perf`, `opencode-rune-plugin`, `opencode-rune-display`
splitting the workflows below out of the entry skill. Until then, the entry
command + skill cover them.

## Developing here

- Layout: `plugins/` (Tier 1, JS), `features/` (Tier 2, Rust feature crates,
  zero cross-feature deps), `crates/` (Tier 3 shared libraries), `apps/`
  (Tier 4: `desktop`, `web`, `installer`). See `ARCHITECTURE.md`.
- Run: `cargo run -p opencode-desktop -- --live` (`--live` is a desktop-app
  flag, `apps/desktop/src/app.rs:297`, not a Rune tooling flag). Fast loop:
  `scripts/dev-fast.sh` (Psychoscript `--plugin-hot`), release profiles in
  `docs/fast-builds.md`.
- There are **no automated tests** in this repo (by design — see "No tests"
  above; `scripts/arch-check.sh` enforces it). Verify by building and by
  running the app: `--scene NAME` + `--snap out.png` (headless frame stats),
  `--script file.json` (headless input script), `--window-script file.json`
  (real window, e.g. under `xvfb-run -a`), `--tree out.json`, `--list-scenes`.
  Stories (`--playground`, ⌘⇧D) are for looking, never assertions.
- Before pushing: `scripts/guardrails.sh` (arch-check, file-size ratchet,
  folder-shape, dialog-size, tables-check, plugin-props, cursor-allow, ...).
  Slower, separate: `scripts/clippy.sh` (zero diagnostics, `-D warnings`),
  `cargo check -p session-view --examples`, `pwsh scripts/web.ps1 -Check`.
- Hard caps: hand-written files ≤ 800 lines in `apps/desktop/`, `features/`,
  `crates/` (1500-line ratchet repo-wide), `struct App` ≤ 94 effective
  fields, ≤ 10 root `.rs` files in `apps/desktop/src/`, no `use crate::*;`.
- Behaviour differences from the official app: match
  `anomalyco/opencode` (`packages/app`, `packages/ui`, `packages/desktop`)
  and cite the file in a comment; keep a difference only where official is
  plainly buggy, and say so at the site.
- State machines are explicit: one `enum State`, one
  `step(&mut State, Event) -> Effects`; never encode state in flag combos.

## Tracking upstream (no contribution)

This clone tracks `anomalyco/opencode-rune` without contributing (yet). Git
discipline, so upstream drift stays a mechanical chore instead of a surprise:

- `dev` is a pure mirror of `origin/dev`: fast-forward only, never commit on it.
- `local/perf` carries the local patch series on top. Small, logical commits
  keep rebases mechanical; expect conflicts in churned files (pickers, panels).
- Cadence (weekly, or whenever the pre-commit hook warns): run
  `scripts/track-upstream.sh` — it fetches, reports ahead/behind, and previews
  the rebase with `git merge-tree` without touching the tree (exit 1 =
  conflicts predicted). `scripts/track-upstream.sh --update` tags the current
  state (`local/YYYY-MM-DD-HHMM`), fast-forwards the mirror, and rebases
  `local/perf`, stopping on conflicts for manual resolution
  (`git rebase --continue` / `--abort`; the tag is the known-good state).
- Reminder hook (non-blocking): `git config core.hooksPath scripts/hooks`
  enables `scripts/hooks/pre-commit`, which warns at commit time when HEAD is
  behind `origin/dev`. The config is per-clone — redo it after a fresh clone.
- Rebuild and sanity-run after every rebase (`CARGO_BUILD_JOBS=4`, picker
  exercise + drag scripts in `apps/desktop/scripts/`). Upstream fixes some of
  our patches verbatim; drop superseded commits (`git rebase --skip`) instead
  of hand-merging duplicates.
- Never push (no fork). If contributing later: fork, push a branch there, PR
  against `dev`; per repo convention, Rune rev pins stay on Rune's `dev`
  branch and upstream fixes land in `anomalyco/rune` first.

## Performance, memory, and display fixes

The recurring failure mode is a **rebuild**, not a draw: Rune regions/memos
cache by tracked reads + declared inputs, so anything untracked read during a
build (a plain field, a `Cell`, a thread-local, a layout read) either goes
stale or forces a full-view commit. Before optimizing, profile:

- `--snap` prints frame CPU mean/p50/p95/p99 and instance counts. Run ≥20
  times and report median + 95% CI; single runs are noise. `--profile-tabs`
  (needs `--features frame-profile`) gives per-phase view/commit/layout/text/
  paint ms and allocations, but profiles the session-tab workload, not the
  picker — its harness asserts a stale 3-tab fixture shape.
- Rune debug warnings are the map: `region "..." was reused, but building it
  again gives something else` (untracked read during build — name the element
  and diff the differing field), `on_hover_change ... committed the view`
  (hover state written through tracked state), `poll returned true ...` /
  `poll blocked` (work or rebuilds in poll).

Proven fixes, in order of leverage:

1. **Don't write tracked state per pointer/input event.** Keep pointer data
   in `Cell`s/`RefCell`s, queue events with their input clock
   (`tx.clock()`), drain them in the poll, and call `tx.live_only()` in
   handlers that only set live values. A `&mut` borrow of a `Tracked` cell
   bumps its version on every call — even a read-only touch through
   `DerefMut` rebuilds the whole view. No-op events should skip the tracked
   write entirely (clone-step-compare in the machine step).
2. **Paint hover, don't state it.** `El::hover`/`hover_group`/`hover_alone`
   for visuals; promote to tracked state only when a timed action fires
   (e.g. a flyout opening). If hover drives layout or side effects, it is
   state by definition — keep it tracked but make the writes rare.
3. **Memoize by identity, version by content.** Cache expensive derivations
   (item lists, flattened rows, normalized search text) keyed on the inputs
   they read (query text, catalog `Tracked` id+version, prefs version,
   locale). Keep the source `Rc` alive in the cache entry — a bare pointer
   key can be reused by a freed allocation. Every value a memo draws must be
   in its version hash, theme and locale included.
4. **Virtualize long lists.** Flatten to header/option rows with known
   heights, render with `El::virtual_rows` (variable heights are measured
   per key) and a per-row `memo`; bake spacing into a `pt()` wrapper. Sticky
   headers cannot pin inside `virtual_rows` — use a one-row overlay driven
   by `on_scroll_offset` + a poll that rebuilds only when the group (or its
   fade zone) changes. Anchor overlays (flyouts) to the row element key,
   which is in the layout from the frame the row lights, not to a
   conditional anchor element that appears in the same commit.
5. **Precompute at parse/load time, never per keystroke.** Normalizing,
   tokenizing, sorting keys: do it when the catalog/version changes, in the
   poll or load path — never inside a region build (a build must be a pure
   read; mutating shared caches during build breaks reuse). Search scoring
   should take pre-normalized fields and a query normalized once.
6. **Memory:** unbounded caches keyed by session/catalog grow forever — key
   them by a version and replace, don't append; beware thread-local
   high-water maps (tree widths, scroll offsets) whose entries should reset
   when their version moves. Generation counters must bump on *every* state
   change (reset as well as widen), or readers serve stale widths.
7. **Display:** dialogs take `DialogSize` presets only (never own
   width/height); every `.cursor(...)` call must be listed in
   `scripts/cursor-allow.txt` with the official line justifying it; text
   fields need an accessible name (`label`/`labelled_by`). Region inputs
   must declare every non-`Tracked` value the closure reads — sizes via
   `.to_bits()`, service versions, plugin surface/tooltip versions, layout
   reads via `cx` are tracked automatically, thread-local snapshots need a
   fingerprint (stamp) in the inputs.

When a change claims a perf win, say how it was measured; if the intervals
overlap, say that instead of claiming victory.
