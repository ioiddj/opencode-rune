#!/usr/bin/env bash
# Runtime bounds probe for the Running shelf (SHELF_MAX=640 in
# shell/navigation/list.rs):
#   large (1280x1000): 25 running rows overflow the 608pt viewport cap; the
#     shelf must cap at 640 and rows past the viewport are scrolled content,
#     not paint past the shelf bottom.
#   small (1280x360): shelf + viewport stay within the window height.
#   drag (1280x1000): `--script` drags `nav-running-resize` down 300pt; the
#     committed shelf height shrinks and the grow viewport fills it
#     (viewport_h == shelf_h - 32), the committed-height path.
#
# Evidence: --tree dumps have `elements[]` with `key`, `path`, `rect`;
# window rect is key `zoom`. Shelf = `nav-running-shelf`, viewport =
# `nav-running-shelf-scroll`, rows are `nav-row-*` under its path branch.
# Each run gets isolated HOME/XDG dirs so no persisted scale/settings or
# committed shelf_height can leak between runs (shelf_height itself is
# in-memory NavState, reset per process).
#
# Usage: shelf-bounds-probe.sh [binary]
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../../.." && pwd)"
BIN="${1:-$REPO_ROOT/target/debug/opencode-desktop}"
OUT_DIR="${TMPDIR:-/tmp/opencode}/shelf-probe"
SCENE="new-navigation-busy-overflow"

mkdir -p "$OUT_DIR"

if [[ ! -x "$BIN" ]]; then
  echo "FAIL: binary not executable: $BIN" >&2
  exit 1
fi

# Drag the shelf's top edge DOWN 300pt (reversed axis: down shrinks).
# Mirrors bottom-dock-drag.json timing (drag t=0.5, dur 1.0, wait_s 3.0).
DRAG_JSON="$OUT_DIR/shelf-drag-shrink.json"
cat > "$DRAG_JSON" <<'JSON'
{
  "events": [
    { "t": 0.5, "type": "drag", "key": "nav-running-resize", "dy": 300, "dur": 1.0, "wait_s": 3.0 },
    { "t": 4.5, "type": "mark", "name": "end" }
  ]
}
JSON

run_tree() {
  # $1=tag $2=size $3...=extra args; tree lands at $OUT_DIR/shelf-$1.json
  local tag="$1" size="$2"
  shift 2
  local home="$OUT_DIR/home-$tag"
  mkdir -p "$home/config" "$home/state" "$home/data" "$home/cache"
  local tree="$OUT_DIR/shelf-$tag.json"
  echo "--- run $tag: --size $size $*" >&2
  timeout 300 env \
    HOME="$home" \
    XDG_CONFIG_HOME="$home/config" \
    XDG_STATE_HOME="$home/state" \
    XDG_DATA_HOME="$home/data" \
    XDG_CACHE_HOME="$home/cache" \
    "$BIN" --scene "$SCENE" --size "$size" --tree "$tree" "$@" \
      > "$OUT_DIR/shelf-$tag.log" 2>&1
  echo "$tree"
}

check() {
  # $1=mode(large|small|drag) $2=tree $3=want_h
  python3 - "$1" "$2" "$3" <<'PY'
import json
import sys

mode, path, want_h = sys.argv[1], sys.argv[2], float(sys.argv[3])


def fail(msg):
    print(f"FAIL[{mode}] H={want_h:g}: {msg}", file=sys.stderr)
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


# Window height from the `zoom` rect equals the requested height.
zoom_h = by_key("zoom")["rect"][3]
if abs(zoom_h - want_h) > 0.5:
    fail(f"window height zoom h={zoom_h:g} != requested H={want_h:g}")

shelf = by_key("nav-running-shelf")
shelf_h = shelf["rect"][3]
scroll = by_key("nav-running-shelf-scroll")
scroll_h = scroll["rect"][3]
scroll_y = scroll["rect"][1]

if shelf_h > 640:
    fail(f"nav-running-shelf height {shelf_h:g} > 640")
if scroll_h <= 0:
    fail(f"nav-running-shelf-scroll height {scroll_h:g} <= 0 (collapsed viewport)")

# Running rows on the shelf branch; scrolled-out rows are content, so we
# measure content height from them but never assert their bottoms <= H.
rows = [
    e for e in els
    if "/nav-running-shelf-scroll/" in (e.get("path") or "")
    and (e.get("key") or "").startswith("nav-row-")
]
distinct = {e.get("key") for e in rows}
if len(distinct) < 22:
    fail(f"expected >=22 running rows, found {len(distinct)}")
content_h = max(bottom(r) for r in rows) - scroll_y

if mode == "large":
    # Cap engaged under overflow: shelf at the 640 cap (or viewport exactly
    # filling it under the 32pt chrome), with content taller than viewport.
    overflow = content_h > scroll_h + 1
    if not overflow:
        fail(f"no overflow: content_h={content_h:g} <= viewport_h={scroll_h:g}")
    capped = abs(shelf_h - 640) <= 0.5 or abs(scroll_h - (shelf_h - 32)) <= 0.5
    if not capped:
        fail(f"640 cap not engaged: shelf_h={shelf_h:g} viewport_h={scroll_h:g}")
elif mode == "drag":
    # Committed-height path: drag shrank the shelf well below the 640 cap
    # and the grow viewport fills the committed height.
    if not (40 <= shelf_h <= 590):
        fail(f"drag did not shrink/commit shelf height: shelf_h={shelf_h:g}")
    if abs(scroll_h - (shelf_h - 32)) > 2:
        fail(f"viewport does not fill committed shelf: viewport_h={scroll_h:g} shelf_h={shelf_h:g}")
elif mode != "small":
    fail(f"unknown mode {mode!r}")

# Shelf and viewport (not scrolled rows) stay inside the window and the
# viewport inside the shelf, in every mode.
if bottom(shelf) > want_h:
    fail(f"nav-running-shelf bottom {bottom(shelf):g} > H={want_h:g}")
if bottom(scroll) > want_h:
    fail(f"nav-running-shelf-scroll bottom {bottom(scroll):g} > H={want_h:g}")
if bottom(scroll) > bottom(shelf) + 0.5:
    fail(f"viewport bottom {bottom(scroll):g} past shelf bottom {bottom(shelf):g}")

print(
    f"PASS[{mode}] H={want_h:g} shelf_h={shelf_h:g} viewport_h={scroll_h:g} "
    f"rows={len(distinct)} content_h={content_h:g}"
)
PY
}

TREE="$(run_tree large 1280x1000 --settle)"
check large "$TREE" 1000

TREE="$(run_tree small 1280x360 --settle)"
check small "$TREE" 360

TREE="$(run_tree drag 1280x1000 --script "$DRAG_JSON" --frames 900)"
check drag "$TREE" 1000

exit 0
