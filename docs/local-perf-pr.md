# Merge packet: `local/perf` → `origin/dev` (ready-to-submit draft)

Status: **draft only — PR creation refused upstream.** Attempted 2026-12-09:
`CreatePullRequest` returned permission denied for `ioiddj` (fork→upstream PRs not
permitted for this account), so no PR and no PR checks exist. The fork branch has no CI
runs either. This packet remains the ready-to-submit text; a human with upstream
contribute access (or changed permissions) can file it as-is.

- Branch: `local/perf` (fork `ioiddj/opencode-rune`), pushed and verified by `ls-remote`
- HEAD at packet refresh: `fe6d9429b` (31 ahead / 0 behind `origin/dev`, plus this commit)
- Series was replayed onto upstream `5582c4624` by `ecfa84439` (rebase adaptation:
  `plugin_host/events.rs` and `surfaces/files/listed.rs` splits, `on_press` rename
  verified against pinned rune `ec8729e`); fork force-updated by lease against the
  previous tip `358bb6194`.

## Commits (oldest → newest over upstream)

1. `4123d9b04` perf(pickers): rebuild model search index in poll, not the view
2. `52264b695` perf(pickers): virtualize the model list, queue pointer events
3. `5867e19ed` fix(panels,context): tracked region inputs, pure tree widths, frame rows
4. `ca5653766` perf(pickers): stop the poll bumping tracked state every frame
5. `e5aeb8a00` perf(panels): hold resize-drag widths outside tracked state
6. `7afe8a0c5` perf(panels): drag widths outside tracked state, cap tree caches
7. `c6ba63f48` docs(pickers): document plugin API, perf playbook, bench scripts
8. `ec6f6c1f8` docs: deterministic upstream tracking cadence
9. `94cd6ccb5` bench(panels): a stable side-region scene and a cancelled resize drag script
10. `929348520` bench(pickers): exercise the effort flyout and its timing paths
11. `5020a436c` bench(pickers): gate the picker benches on flyout state and frame budgets
12. `dd5152659` feat(editor): an editable code surface and its native codeEditor node
13. `62b996bbb` feat(editor): the Editor launcher plugin
14. `fb2721a81` fix(editor): register the buffer slot and reseed highlights after replace-all
15. `4d528c01e` fix(editor): never refresh an open buffer from the frame's text
16. `70fbd3ed9` docs(workspace): record the residual TOCTOU in the confined write
17. `2ade7eacf` fix(contracts): never reuse a contract generation after withdraw
18. `1d0dc82fe` refactor(code-view): split the editor into find/highlight/state modules
19. `491f92461` i18n: add the editor command strings to every locale
20. `e334aa667` feat(editor): editor tools, chords and files-surface integration
21. `600bdc3cb` chore(dev): default CARGO_BUILD_JOBS=2 in dev-fast
22. `2945bb0de` fix(scripts): open the side panel before the resize-cancel drag
23. `13c385590` test(scripts): sidebar resize drag probe for the sidebar-grouped scene
24. `daded1de5` fix(panels): remove dead w_input and plugin_focus_version leftovers
25. `108b10bbb` test(scenes): bottom-dock and model-picker alias-twin harness scenes
26. `89fe27624` docs: merge packet and ready-to-submit PR draft for local/perf (superseded by this refresh)
27. `7074fd92b` feat(editor): file tree drives the editable editor, like diff drives diffView
28. `ecfa84439` fix(rebase): adapt picker/editor series to upstream 5582c4624
29. `4b1775445` feat(editor): inherit diff file, prev/next arrows and identity topbar
30. `0e997ecee` fix(editor): seed buffers at mount and fold fixture loads so editors never open blank
31. `fe6d9429b` fix(editor): fresh-text seeding, unconditional fixture fold, session-scoped find cache

## Draft PR description

**Title:** perf+fix: poll-side picker index, untracked drag widths, contract generation
monotonicity, editor surface

**Problem.** Three measured defects: (1) the model picker re-normalized and re-scored the
whole catalog inside region builds and bumped tracked state from poll every frame;
(2) divider drags wrote tracked session width per pointer move, invalidating the side
region per pixel; (3) a plugin contract withdrawn and re-provided reused generation 1, so
consumers' generation-keyed `Get()` caches served proxies pinned to a dead provider VM
(`contract provider VM is no longer running`).

**Changes.**
- Pickers: model search index (`PreparedField` rows) rebuilt in poll via `sync_search`,
  keyed by catalog `Tracked` version; scoring takes a pre-normalized `Query`. Merged with
  upstream's EXACT tier and alias dedup (`order.rs` is byte-identical to upstream).
- Panels: resize drags write `LiveDragSizes`/live sizes and commit tracked state on
  release or 8pt bucket crossing (`step_resize_drag`, upstream-identical except local
  `#[allow(dead_code)]` on the restore tracker); poll surfaces Guard keeps a cached
  `Ready`; timeline/side width inputs quantize per bucket while resizing; tree caches cap
  at 512 entries; diff roots keyed by path.
- Contracts: per-id `LAST_GENERATION` high-water mark so withdraw→re-provide never reuses
  a generation a consumer cache can match.
- Editor: editable code surface + native `codeEditor` node, Editor launcher plugin,
  buffer-slot registration, replace-all highlight reseed, no mid-edit refresh
  (`landed_text` in files poll), nine scoped editor chords + i18n strings in all locales,
  code-view editor split into find/highlight/state modules.
- Docs/scripts: plugin API + perf playbook docs, upstream tracking cadence, bench gating,
  `dev-fast` job cap, sanity/probe scripts (`picker-drag`, `panel-resize-cancel`,
  `sidebar-resize-drag`, `bottom-dock-drag`, `plugin-contract-toggle`).

**Verification** (no automated tests by repo policy; build + scripted runtime each time):
- Full desktop builds per merge stage; `cargo check` on affected crates exit 0.
- `scripts/guardrails.sh` 12/12 exit 0 at every stage (arch-check, file-size ratchet,
  tables, plugin-props, cursor-allow).
- Contract repro (`plugin-contract-toggle.json`): pre-fix 3×
  `contract provider VM is no longer running` at `panel.js:91` + panel failure (exit 2);
  post-fix clean, exit 0, Files panel renders change letters.
- Picker scenes: `picker-exercise` and `picker-drag` exit 0 (also under Xvfb real window).
- Alias preference (synthetic twins, `model-picker-alias-*` scenes, `--tree` row keys):
  favorite alias beats recent original; current original beats favorite alias; exact-id
  twin wins on score — all three tiers as upstream `row_pref` specifies.
- Drag cadence: `panel-resize-cancel` (adapted: open side panel first), `sidebar-side-full`
  (layout switch + side open + sidebar drag), `sidebar-resize-drag` (story scene),
  `bottom-dock-drag` (`bottom-dock` scene: bottom-resize then sidebar-resize with bottom
  open) — all exit 0, zero Rune region-reuse/poll warnings.

**Limitations.** Fixture catalog has no same-provider alias twins and cannot create a
bottom-pane candidate through scripted UI; both paths are covered instead by the
synthetic twin scenes and the `bottom-dock` scene above. Performance claims are per the
bench scripts in `apps/desktop/scripts/`; no before/after frame-time comparison is
attached to this packet.

## Verification section A — alias rows (EXACT tier, dedup, preference tiers)

Independent diff review: `crates/session-view/src/pickers/order.rs` is byte-identical to
`origin/dev` (`row_pref`, `collapse_aliases`, `dedup_aliases`, `newest_first`).
`score_prepared` preserves upstream tier order (exact > prefix > contains > scattered)
with local length/position tiebreakers. Runtime probes (fixture catalog):
- “opus” → one deduped Anthropic row, current checked.
- “claude” → Opus 5.5 above Sonnet 5.5, both listed, current checked.
- “gpt-6 astra” → GPT-6 Astra leads (EXACT field match).
Synthetic-twin scenes (`seed_alias_twins` in `dialogs/model_picker/story.rs`):
- `model-picker-alias-favorite` → surviving row `option-openai:gpt-6.1-terra-alias`.
- `model-picker-alias-current` → surviving row `option-openai:gpt-6.1-terra`.
- `model-picker-alias-score` → surviving row `option-openai:gpt-6.1-terra-alias`.
All exit 0. (In-tree unit tests are banned by arch-check; scenes are the runtime
equivalent and do not touch the production fixture.)

## Verification section B — drag-bucket cadence (step_resize_drag / LiveDragSizes / pending_w)

Independent diff review: `features/panels/src/resize.rs` differs from upstream only by two
`#[allow(dead_code)]` attributes; `step_resize_drag`, `LiveDragSizes`, `DragAxis`
(Chat/Split/Bottom) otherwise identical. Sidebar `Phase::Move` bucket logic identical
except the local `Resize::Dragging(f32, f32)` widening (consistent at all pattern sites;
`Release ⇒ Some(last)` is the one intended semantic extra). Probe results:
- `picker-drag` (chat divider): exit 0, incl. real-window Xvfb run.
- `panel-resize-cancel` (chat divider + Escape): exit 0 after opening the side panel
  first (adapted script, committed); width restored, no warnings.
- `sidebar-side-full` (side-tabs layout, side open, sidebar drag): exit 0, screenshot
  shows narrowed sidebar + side launcher intact.
- `sidebar-resize-drag` (sidebar-grouped story): exit 0.
- `bottom-dock-drag` (`bottom-dock` scene): exit 0 — bottom-resize then sidebar-resize
  with the bottom dock open; screenshot shows Review in the bottom pane at dragged
  height. Zero `region reused` / `poll blocked` warnings across all probe logs.

## Post-packet verification (2026-12-09, HEAD `fe6d9429b`)

- Independent 31-commit diff review: **SOUND, no blockers.** `on_press` exists on pinned
  rune `ec8729e` (`el/handlers.rs:62`), `on_press_tx` absent — rename forced, tx semantics
  preserved via `IntoPressHandler`. Rune pin unchanged vs upstream (series adds only a
  `regex` dep). Both file splits preserve exact function inventories (46=46, 84=84).
  Plugin-spec additions additive (`ui.codeEditor`); contract remains `"1.19"` — policy
  call for the submitter if a minor bump is preferred.
- Editor inheritance + arrows + topbar (commits 29–31): Editor tab inherits the diff
  viewer's active file (pinned per session); Files launcher inherits it live; prev/next
  arrows wrap over `Find("")` order in both surfaces with identity topbar (filetype icon,
  name, relative path). Probes: inheritance and switch/arrow runs exit 0 with inherited /
  stepped file content visible (blank-editor seeding bug fixed at mount-seed, edit-handler
  fresh-text, and fixture-load fold); zero Rune region warnings.
- Guardrails on final tree: **13/13 passed** (arch-check 93/94 App fields; both
  formerly over-ceiling files now under via splits). Picker/contract/editor-demo probes
  exit 0.

## Residual gaps

- Bottom-candidate creation through scripted UI remains impossible in the fixture
  (terminal opens as a side tab; bottom add-menu targeting needs a bottom strip that
  only exists once a candidate does). The `bottom-dock` scene is the harness-level
  substitute; a user-level click path creating the first bottom tab is unexercised.
- Twin preference tiers are verified via synthetic scenes, not unit tests (arch-check
  bans test code in this repo).
- Perf scenes (`perf-global-*`) were not rerun; they assert a stale fixture shape per
  AGENTS.md notes.
- Intended local deltas to note in review: flyout anchoring (`option-{flyout}` +
  offset, `effort-anchor` removed, no dangling refs), sidebar `Dragging(f32, f32)`
  widening, `#[allow(dead_code)]` on `ResizeTarget`/`record`, session/panels width
  quantization inputs.
