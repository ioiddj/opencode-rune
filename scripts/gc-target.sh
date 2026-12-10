#!/usr/bin/env bash
# Safe GC for the two shared-host target trees (main + hardlinked verify mirror).
#
# Deletes ONLY, and only with --apply:
#   1. incremental cache dirs older than 48h (debug/ and dev-fast/ in each tree)
#   2. libopencode_desktop-*.rlib in each profile's deps/ except the newest per profile
# Default is --dry-run: prints what would go and the per-tree reclaim estimate,
# deletes nothing.
#
# Safety gates (fail closed on --apply):
#   - flock on the same lock file build-verify.sh uses (non-blocking: if a
#     verify build holds it, refuse instead of queueing against it)
#   - refuse while any cargo/rustc process is active (pgrep); dry-run only
#     warns, since it is read-only
#
# Hardlink caveat: the verify tree shares inodes with the main tree. Deleting
# a path in one tree frees ~0; space is freed only when the last link goes.
# This script removes the matching path in BOTH trees, so --apply on both
# trees actually reclaims. Per-tree estimates below double-count hardlinked
# files; the true freed total is the union, not the sum.
#
# Usage:
#   scripts/gc-target.sh [--dry-run]   # default; read-only estimate
#   scripts/gc-target.sh --apply       # delete (between builds only!)
# Env:
#   GC_TARGET_DIRS   space-separated target trees
#                    (default: "$ROOT/target" + sibling opencode-rune-target-verify)
#   BUILD_LOCK       flock file (default ${TMPDIR:-/tmp/opencode}/opencode-rune-cargo.lock)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MODE="dry-run"
case "${1:---dry-run}" in
  --dry-run) MODE="dry-run" ;;
  --apply)   MODE="apply" ;;
  *) echo "usage: $0 [--dry-run|--apply]" >&2; exit 2 ;;
esac

LOCK="${BUILD_LOCK:-${TMPDIR:-/tmp/opencode}/opencode-rune-cargo.lock}"
mkdir -p "$(dirname "$LOCK")"
exec 9>"$LOCK"
if ! flock -n 9; then
  echo "gc-target: refused — build lock $LOCK is held (a verify build is running)" >&2
  exit 1
fi

# Fail closed while cargo/rustc is active: deleting incremental state or the
# newest-kept rlib set mid-build corrupts the in-flight build. Dry-run is
# read-only, so it warns and continues to produce the estimate.
ACTIVE="$(pgrep -x 'cargo|rustc' 2>/dev/null || true)"
if [[ -n "$ACTIVE" ]]; then
  if [[ "$MODE" == "apply" ]]; then
    echo "gc-target: refused — cargo/rustc active (pids: $(echo $ACTIVE | tr '\n' ' '))" >&2
    exit 1
  fi
  echo "gc-target: warning — cargo/rustc active; dry-run still runs (read-only), --apply would refuse" >&2
fi

TREES=()
if [[ -n "${GC_TARGET_DIRS:-}" ]]; then
  read -ra TREES <<< "$GC_TARGET_DIRS"
else
  TREES=("$ROOT/target" "$(dirname "$ROOT")/opencode-rune-target-verify")
fi

declare -a RECLAIM=()
declare -a TREES_SEEN=()
total_bytes=0
reclaim_start=0
for tree in "${TREES[@]}"; do
  [[ -d "$tree" ]] || { echo "gc-target: skip missing tree $tree" >&2; continue; }
  tree_bytes=0
  reclaim_start=${#RECLAIM[@]}
  # 1. Incremental dirs older than 48h (2880 minutes).
  while IFS= read -r -d '' d; do
    RECLAIM+=("$d")
  done < <(find "$tree/debug/incremental" "$tree/dev-fast/incremental" \
             -mindepth 1 -maxdepth 1 -type d -mmin +2880 -print0 2>/dev/null)
  # 2. Non-newest libopencode_desktop-*.rlib per profile deps dir.
  for profile in debug dev-fast release release-quick release-thin perf; do
    deps="$tree/$profile/deps"
    [[ -d "$deps" ]] || continue
    mapfile -t rlibs < <(ls -t "$deps"/libopencode_desktop-*.rlib 2>/dev/null || true)
    if (( ${#rlibs[@]} > 1 )); then
      RECLAIM+=("${rlibs[@]:1}")
    fi
  done
  # Estimate: apparent size per tree (du -sb follows neither hardlink dedupe
  # nor sparse semantics; treat as an upper bound per tree, see caveat above).
  while IFS= read -r p; do
    [[ -n "$p" ]] || continue
    sz="$(du -sb "$p" 2>/dev/null | cut -f1)"
    tree_bytes=$((tree_bytes + sz))
  done < <(printf '%s\n' "${RECLAIM[@]:reclaim_start:${#RECLAIM[@]}-reclaim_start}")
  echo "gc-target: $tree — reclaimable ≈ $((tree_bytes / 1048576)) MiB (apparent, hardlink-double-counted; see header)"
  total_bytes=$((total_bytes + tree_bytes))
  TREES_SEEN+=("$tree")
done

echo "gc-target: mode=$MODE paths=${#RECLAIM[@]} apparent_total≈$((total_bytes / 1048576)) MiB across ${#TREES_SEEN[@]} tree(s) (union freed will be less; hardlinks)"
if [[ "$MODE" == "dry-run" ]]; then
  echo "gc-target: dry-run — nothing deleted. Re-run with --apply between builds to reclaim."
  exit 0
fi

# --apply: every path above matched the two narrow patterns; delete verbatim.
for p in "${RECLAIM[@]}"; do
  rm -rf -- "$p"
done
echo "gc-target: applied — removed ${#RECLAIM[@]} path(s). Actual freed = union of inodes (see header)."
