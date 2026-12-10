#!/usr/bin/env bash
# Probe: clicking an unchanged file in Review's full workspace tree opens it
# inline in the Review main pane (editor surface) WITHOUT creating a tab.
# Regression history: workspace row presses also opened a host tab behind the
# JS onSelect, jumping the user out of Review into a new editor tab.
#
# Drives review-unchanged.json (open Review, filter "cargo", tap ff:Cargo.toml)
# against the fixture, then asserts on the --tree dump:
#   1. `editor:Cargo.toml` element present (inline editor surface);
#   2. `side-tab-review-changes` present (Review still the active side panel);
#   3. no Cargo.toml-bearing tab element under the tab strips (no new tab);
#   4. every tab-strip-list tab key is a session tab (`t-ses_*`).
#
# Usage: review-unchanged-probe.sh [binary]
#
# Not drivable headlessly today (no run/assertions added for these; the panel
# gate `(hasRows || status === "no-vcs")` covers them by construction):
#   - no-vcs + active -> editor: `doc.Status()=="no-vcs"` needs
#     `SessionReview.load.no_git`, set only on the live fetch path when
#     `/api/vcs` lacks a provider and the diff count is 0
#     (crates/opencode-code-view/src/data/review.rs `fetch_live_diffs`); the
#     fixture fetch hardcodes `no_git: false` and fixture.json has
#     `vcs.provider=="git"`, so `--fixture --scene session` never enters
#     no-vcs. Missing primitive: a fixture/scene whose VCS lacks a provider
#     (or a story injecting `load.no_git`).
#   - ready + zero changes + stale active -> emptyChanges: fixture.json
#     diffs are git=4, branch=4, turn=1 files (all hasRows), and no
#     scene/session yields ready with `Totals().files==0` where a workspace
#     tap can set `active`. Missing primitive: a fixture session/mode with
#     an empty diff list (ready, zero files).
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../../.." && pwd)"
BIN="${1:-$REPO_ROOT/target/debug/opencode-desktop}"
OUT_DIR="${TMPDIR:-/tmp/opencode}/review-probe"
TREE="$OUT_DIR/review-unchanged-tree.json"

mkdir -p "$OUT_DIR"

if [[ ! -x "$BIN" ]]; then
  echo "FAIL: binary not executable: $BIN" >&2
  exit 1
fi

timeout 300 "$BIN" \
  --fixture "$REPO_ROOT/apps/desktop/assets/fixture.json" \
  --scene session \
  --script "$SCRIPT_DIR/review-unchanged.json" \
  --frames 520 \
  --tree "$TREE"

python3 - "$TREE" <<'PY'
import json, sys

d = json.load(open(sys.argv[1]))
els = d["elements"]
keys = [e.get("key") or "" for e in els]

def fail(msg):
    print(f"FAIL: {msg}")
    sys.exit(1)

if "editor:Cargo.toml" not in keys:
    fail("editor:Cargo.toml missing — unchanged file did not open inline in Review main pane")
if "side-tab-review-changes" not in keys:
    fail("side-tab-review-changes missing — Review is no longer the active side panel (tab jump?)")
for e in els:
    k, p = e.get("key") or "", e.get("path") or ""
    if "Cargo.toml" in k and ("tab-strip" in p or "side-tab" in p):
        fail(f"file tab created for Cargo.toml: key={k} path={p}")
tab_keys = {
    e.get("key") for e in els
    if e.get("key") and "tab-strip-list" in (e.get("path") or "") and (e.get("key") or "").startswith("t-")
}
bad = sorted(k for k in tab_keys if not k.startswith("t-ses_"))
if bad:
    fail(f"non-session tab(s) in tab strip: {bad}")
print(f"PASS inline editor:Cargo.toml present, Review side tab active, tabs={sorted(tab_keys)}")
PY
