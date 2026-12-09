#!/usr/bin/env bash
# Regression probe for the Running-shelf viewport collapse:
# Rune flex-grow viewport = 0pt in an auto-height parent caused the running
# rows to paint past the window bottom. This probe FAILs on that old
# behavior (shelf h=32, scroll h=0, rows past H) and PASSes on the fix.
#
# Evidence: --tree dumps have `elements[]` with `key`, `path`, and
# `rect` = [x, y, w, h]; the window rect is key `zoom`. Running rows are
# the `nav-row-*` elements under the `nav-running-shelf-scroll` branch.
#
# Usage: shelf-bounds-probe.sh [binary]
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../../.." && pwd)"
BIN="${1:-$REPO_ROOT/target/debug/opencode-desktop}"
OUT_DIR="${TMPDIR:-/tmp/opencode}/shelf-probe"

mkdir -p "$OUT_DIR"

if [[ ! -x "$BIN" ]]; then
  echo "FAIL: binary not executable: $BIN" >&2
  exit 1
fi

for H in 360 800; do
  TREE="$OUT_DIR/shelf-$H.json"
  timeout 240 "$BIN" --scene new-navigation-busy --size "1280x$H" --tree "$TREE" --settle

  python3 - "$TREE" "$H" <<'PY'
import json
import sys

path, want_h = sys.argv[1], float(sys.argv[2])


def fail(msg):
    print(f"FAIL H={want_h:g}: {msg}", file=sys.stderr)
    sys.exit(1)


with open(path) as fh:
    dump = json.load(fh)
els = dump.get("elements") or []


def by_key(key):
    hits = [e for e in els if e.get("key") == key]
    if not hits:
        fail(f"missing element key {key!r} in {path}")
    return hits[0]


def bottom(e):
    return e["rect"][1] + e["rect"][3]


# 1. Window height from the `zoom` rect equals the requested height.
zoom_h = by_key("zoom")["rect"][3]
if abs(zoom_h - want_h) > 0.5:
    fail(f"window height zoom h={zoom_h:g} != requested H={want_h:g}")

# 2. Shelf height <= 640 and its bottom <= H.
shelf = by_key("nav-running-shelf")
shelf_h = shelf["rect"][3]
if shelf_h > 640:
    fail(f"nav-running-shelf height {shelf_h:g} > 640")
if bottom(shelf) > want_h:
    fail(f"nav-running-shelf bottom {bottom(shelf):g} > H={want_h:g}")

# 3. Scroll viewport height > 0 (the regression: it collapsed to 0).
scroll = by_key("nav-running-shelf-scroll")
scroll_h = scroll["rect"][3]
if scroll_h <= 0:
    fail(f"nav-running-shelf-scroll height {scroll_h:g} <= 0 (collapsed viewport)")

# 4. Every running-row element bottom <= H. Running rows are the
#    nav-row-* elements on the nav-running-shelf-scroll branch.
rows = [
    e for e in els
    if "/nav-running-shelf-scroll/" in (e.get("path") or "")
    and (e.get("key") or "").startswith("nav-row-")
]
if not rows:
    fail("no running-row (nav-row-*) elements under nav-running-shelf-scroll")
for row in rows:
    if bottom(row) > want_h:
        fail(
            f"running-row {row.get('key')} bottom {bottom(row):g} > H={want_h:g}"
        )

# 5. Scroll viewport bottom <= H.
if bottom(scroll) > want_h:
    fail(f"nav-running-shelf-scroll bottom {bottom(scroll):g} > H={want_h:g}")

print(f"PASS H={want_h:g} shelf_h={shelf_h:g} viewport_h={scroll_h:g}")
PY
done

exit 0
