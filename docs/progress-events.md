# Progress events contract (experimental)

A standardized way for **any process** — a developer's app, a build script, a logging shim —
to show structured progress inside OpenCode (Rune): percent progress, the current task, file
operations with their source/targets, and lifecycle events, rendered at configurable **mount
points**. The default mount is the **chat conversation area** (a strip above the composer in
the session view).

This is an **experimental, opt-in** feature: nothing is ingested or rendered until it is
enabled in Settings › Experimental › *Progress events*. The wire format below is the contract;
emitters only ever append lines — they never call into the app.

## Transport (phase 1)

Append-only NDJSON file, one JSON object per line:

```
$XDG_RUNTIME_DIR/opencode-rune/progress.jsonl
```
falling back to `~/.local/share/opencode-rune/progress.jsonl` when `XDG_RUNTIME_DIR` is unset.
The app tails the file (bounded reads, see *Bounds*). Rotation/truncation by the emitter is
tolerated: an offset past EOF restarts at 0. Malformed lines are skipped (and counted in the
Experimental page footnote while enabled). There is no socket and no port in phase 1.

Phase 2 (contract 1.20): plugins emit the same events through the `Progress` service
(`Progress.Report(event)` / `Progress.Clear(run)`) and can mount their own surfaces at the
`session.timeline.end` slot. The event schema below is identical either way.

## Event schema (v1)

Envelope on every line:

| field | type | required | meaning |
|---|---|---|---|
| `v` | int | yes | schema version; must be `1` (other versions are skipped) |
| `type` | string | yes | one of the event types below |
| `run` | string | yes | run identifier; groups events into one progress card |
| `ts` | int (ms epoch) | no | emitter timestamp; the app's ingest time is used when absent |

### `run.started`

| field | type | meaning |
|---|---|---|
| `title` | string | card title (default: the run id) |
| `mount` | string | `chat` (default), `timeline`, `window-bottom` — where this run renders (see *Mounts*) |
| `sessionId` | string | pin the card to one session's chat/timeline; absent = whichever session is showing |

### `progress`

| field | type | meaning |
|---|---|---|
| `percent` | number 0–100 | completion; clamped; omit for indeterminate |
| `task` | string | current task label |
| `detail` | string | secondary line under the task |

### `task`

| field | type | meaning |
|---|---|---|
| `task` | string | current task label (replaces the previous one) |
| `status` | string | `running` (default), `done`, `failed` |

### `file.op`

| field | type | meaning |
|---|---|---|
| `op` | string | `copy`, `move`, `write`, `delete`, `read` |
| `src` | string | source path (required except for `write` to a new file) |
| `dst` | string | target path (absent for `read`/`delete`) |
| `percent` | number 0–100 | this operation's own completion, when it is long |

### `log`

| field | type | meaning |
|---|---|---|
| `level` | string | `info` (default), `warn`, `error` |
| `message` | string | one line of text, rendered in the card's log tail |

### `run.completed`

| field | type | meaning |
|---|---|---|
| `status` | string | `ok` (default), `failed`, `cancelled` |
| `summary` | string | final line shown on the card |

Events for an unknown `run` (no preceding `run.started`) implicitly start the run with the
run id as its title. Events after `run.completed` for the same id are ignored until the id is
started again.

Example — a build script:

```sh
emit() { echo "$1" >> "${XDG_RUNTIME_DIR:-$HOME/.local/share}/opencode-rune/progress.jsonl"; }
emit '{"v":1,"type":"run.started","run":"build-42","title":"Build app"}'
emit '{"v":1,"type":"progress","run":"build-42","percent":10,"task":"Compiling crates"}'
emit '{"v":1,"type":"file.op","run":"build-42","op":"copy","src":"target/app","dst":"dist/app","percent":50}'
emit '{"v":1,"type":"run.completed","run":"build-42","status":"ok","summary":"Built in 38s"}'
```

## Run lifecycle (host state machine)

One explicit machine per run, no flag soup:

```
        run.started / first event
   ──▶ Running ──run.completed(status=ok)──────▶ Completed
          │  └────run.completed(status=failed)─▶ Failed
          │  └────run.completed(status=cancelled)▶ Cancelled
          └────── (emitter died: no event for 10 min while Running) ──▶ Stalled
```

`Completed`/`Failed`/`Cancelled` are terminal; the card stays visible (collapsed) until
retention evicts it. `Stalled` cards render dimmed with their last task and can still be
completed by a late event.

## Mounts

Selected per run (`mount` on `run.started`), falling back to the Settings default:

- **`chat` (default)** — a card strip above the composer in the session view: only runs for
  the showing session (or unpinned runs) render there, newest first, at most three stacked.
- **`timeline`** — the same cards at the end of the session timeline, after the last turn
  (the `session.timeline.end` slot position), session-pinned like `chat`.
- **`window-bottom`** — a full-width strip under the window content (above toasts), visible
  on every page.

Later phases may add mounts (a side-panel tab, per-turn placement) instead of changing the
schema.

## Bounds (host-enforced, regardless of emitter behavior)

- Tail reads are capped per poll (64 KiB burst) and lines are capped at 8 KiB; longer lines
  are discarded whole.
- At most **8** active runs retained; completed runs retained for **10 minutes** and at most
  **16** terminal cards; oldest evicted first. The log tail per run keeps the last **50**
  entries.
- With the opt-in off, the file is not read at all and no cards render.

## Settings

Settings › Experimental:

- *Progress events* (switch, default **off**) — master opt-in.
- *Default mount* (select, visible while on): Chat strip / Timeline end / Window bottom. A
  run's own `mount` overrides it.
