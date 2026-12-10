#!/usr/bin/env bash
# Plugin-load smoke: run the desktop binary headless against the fixture
# (session scene, 240 frames, tree dump) from the repo root so dev plugin
# loading finds plugins/, then assert the watched plugins loaded cleanly.
#
# Watched: ctx-tools, introspect, plans (new) + review, editor (regression).
# PASS for a plugin = binary exit 0, tree dump parses with elements, and the
# log has no error/failure/panic/contract-provider line naming that plugin
# (e.g. "plugin index: error: ctx-tools: ...").
#
# Graceful degradation: fixture mode has NO live server, so ctx-tools /
# introspect Server calls would return {error} at tool-call time. This smoke
# proves registration/load only — it does NOT prove live tool success.
#
# Usage: plugin-load-smoke.sh [binary]
#   default: $REPO_ROOT/target/debug/opencode-desktop
# Outputs: $TMPDIR/plugin-load-smoke/{smoke.log,smoke-tree.json}
set -uo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../../.." && pwd)"
BIN="${1:-$REPO_ROOT/target/debug/opencode-desktop}"
OUT_DIR="${TMPDIR:-/tmp/opencode}/plugin-load-smoke"
FIXTURE="$REPO_ROOT/apps/desktop/assets/fixture.json"
TREE="$OUT_DIR/smoke-tree.json"
LOG="$OUT_DIR/smoke.log"
PLUGINS=(ctx-tools introspect plans review editor)

mkdir -p "$OUT_DIR"

if [[ ! -x "$BIN" ]]; then
  for p in "${PLUGINS[@]}"; do echo "FAIL $p: binary not executable: $BIN"; done
  echo "overall_exit=1"
  exit 1
fi
if [[ ! -f "$FIXTURE" ]]; then
  for p in "${PLUGINS[@]}"; do echo "FAIL $p: fixture missing: $FIXTURE"; done
  echo "overall_exit=1"
  exit 1
fi

# Isolated HOME/XDG so persisted settings cannot leak into the run
# (mirrors shelf-bounds-probe.sh); plugins are found via cwd = repo root.
HOME_DIR="$OUT_DIR/home"
mkdir -p "$HOME_DIR/config" "$HOME_DIR/state" "$HOME_DIR/data" "$HOME_DIR/cache"

echo "NOTE fixture mode: no live server; ctx-tools/introspect Server calls would return {error} at tool-call time — registration/load only, not live tool success."
echo "binary: $BIN"

(cd "$REPO_ROOT" && timeout 240 env \
  HOME="$HOME_DIR" \
  XDG_CONFIG_HOME="$HOME_DIR/config" \
  XDG_STATE_HOME="$HOME_DIR/state" \
  XDG_DATA_HOME="$HOME_DIR/data" \
  XDG_CACHE_HOME="$HOME_DIR/cache" \
  "$BIN" --fixture "$FIXTURE" --scene session --frames 240 --tree "$TREE" \
    > "$LOG" 2>&1)
BIN_EXIT=$?

python3 - "$LOG" "$TREE" "$BIN_EXIT" "${PLUGINS[@]}" <<'PY'
import json
import re
import sys

log_path, tree_path, bin_exit = sys.argv[1], sys.argv[2], int(sys.argv[3])
plugins = sys.argv[4:]

global_reasons = []
if bin_exit != 0:
    global_reasons.append(f"binary exit {bin_exit} != 0 (see {log_path})")

n_elements = 0
try:
    with open(tree_path) as fh:
        dump = json.load(fh)
    els = dump.get("elements") if isinstance(dump, dict) else None
    if not isinstance(els, list) or not els:
        global_reasons.append(f"tree dump has no non-empty elements[]: {tree_path}")
    else:
        n_elements = len(els)
except Exception as e:  # missing file, bad JSON, ...
    global_reasons.append(f"tree dump unparseable ({e}): {tree_path}")

ERR = r"(?:error|failed|failure|panic|panicked|refused|contract provider)"
bad = {p: [] for p in plugins}
try:
    lines = open(log_path, errors="replace").read().splitlines()
except Exception as e:
    lines = []
    global_reasons.append(f"log unreadable ({e}): {log_path}")

for line in lines:
    low = line.lower()
    if re.search(r"panicked at|thread '[^']*' panicked", line):
        global_reasons.append(f"panic line: {line.strip()[:200]}")
    for p in plugins:
        tok = re.compile(r"(?<![A-Za-z0-9-])" + re.escape(p) + r"(?![A-Za-z0-9-])")
        hit = (
            # "plugin index: error: <id>: ..." and friends
            re.search(r"plugin[^:\n]*:\s*" + ERR + r"\s*:\s*" + re.escape(p) + r"\b", low)
            # "<id>: error/failed ..." or "plugin <id> ... error/failed"
            or re.search(re.escape(p) + r"\s*[:#-]\s*" + ERR, low)
            or ("plugin" in low and tok.search(line) and re.search(ERR, low))
            # panic / contract-provider errors naming the plugin
            or (tok.search(line) and re.search(r"panic|contract provider", low))
        )
        if hit:
            bad[p].append(line.strip()[:200])

overall_ok = not global_reasons
for p in plugins:
    reasons = global_reasons + bad[p][:3]
    if reasons:
        overall_ok = False
        print(f"FAIL {p}: " + " | ".join(reasons))
    else:
        print(f"PASS {p}")
print(f"tree_elements={n_elements} log={log_path} tree={tree_path}")
sys.exit(0 if overall_ok else 1)
PY
RC=$?
echo "overall_exit=$RC"
exit $RC
