# Merge packet: `local/perf` → `origin/dev` (ready-to-submit draft)

Status: **draft only — PR not opened.** Per repo policy (no contribution yet; PRs are
reputational and need operator approval of the complete draft first), this packet is the
ready-to-submit text. To submit: push is already done (`fork/local/perf`); open from
`ioiddj:local/perf` against `anomalyco/opencode-rune` base `dev` using the description below.

- Branch: `local/perf` (fork `ioiddj/opencode-rune`)
- HEAD at packet time: `6fa857629` (+ this packet commit)
- Ahead/behind vs `origin/dev`: 25 ahead / 0 behind (26 with this packet)
- Diff scope: 135 files, +3981/−201 vs `origin/dev` (62 are i18n locales)

## Commits (oldest → newest over upstream)

1. `700a2124f` perf(pickers): rebuild model search index in poll, not the view
2. `5f362d9c2` perf(pickers): virtualize the model list, queue pointer events
3. `237ed6c13` fix(panels,context): tracked region inputs, pure tree widths, frame rows
4. `f2d8acece` perf(pickers): stop the poll bumping tracked state every frame
5. `33ad148af` perf(panels): hold resize-drag widths outside tracked state
6. `eb497123f` perf(panels): drag widths outside tracked state, cap tree caches
7. `430ec3e7c` docs: document plugin API, perf playbook, bench scripts
8. `eb649c2d1` docs: deterministic upstream tracking cadence
9. `35ac30029` bench(panels): a stable side-region scene and a cancelled resize drag script
10. `3aea68a44` bench(pickers): exercise the effort flyout and its timing paths
11. `017dddb9c` bench(pickers): gate the picker benches on flyout state and frame budgets
12. `a13dffded` feat(editor): an editable code surface and its native codeEditor node
13. `6707bdefd` feat(editor): the Editor launcher plugin
14. `fa3983fa2` fix(editor): register the buffer slot and reseed highlights after replace-all
15. `a9051db09` fix(editor): never refresh an open buffer from the frame's text
16. `6e7717a24` docs(workspace): record the residual TOCTOU in the confined write
17. `1a506feb8` fix(contracts): never reuse a contract generation after withdraw
18. `8898bfc93` refactor(code-view): split the editor into find/highlight/state modules
19. `8eab338b8` i18n: add the editor command strings to every locale
20. `0f7a499d3` feat(editor): editor tools, chords and files-surface integration
21. `ad577d19f` chore(dev): default CARGO_BUILD_JOBS=2 in dev-fast
22. `e53653764` fix(scripts): open the side panel before the resize-cancel drag
23. `73c92b0bc` test(scripts): sidebar resize drag probe for the sidebar-grouped scene
24. `575065479` fix(panels): remove dead w_input and plugin_focus_version leftovers
25. `6fa857629` test(scenes): bottom-dock and model-picker alias-twin harness scenes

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
