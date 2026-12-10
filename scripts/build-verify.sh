#!/usr/bin/env bash
# Serialized verification build: dev-fast profile, warm target cache, one Rust
# build at a time across sessions (flock), jobs capped for small hosts.
#
# Usage (from repo root, or anywhere — script cds to root):
#   scripts/build-verify.sh [extra cargo args...]
# Env:
#   CARGO_BUILD_JOBS   parallelism (default 2; one rustc peaks ~3.3 GiB)
#   CARGO_TARGET_DIR   target dir (default: target/dev-fast-stories — the knobs+stories
#                      dir, kept separate from dev-fast.sh's knobs-only target so switching
#                      feature sets never re-invalidates fingerprints; see AGENTS.md)
#   BUILD_LOCK         flock file (default ${TMPDIR:-/tmp/opencode}/opencode-rune-cargo.lock)
#   SCCACHE_CACHE_SIZE sccache disk cache cap (default 15G when sccache present)
#
# Stories feature stays on because headless probes drive --scene stories;
# office is dropped (dev-fast.sh convention). For app-only iteration without
# scenes, scripts/dev-fast.sh (knobs only) is faster still.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target/dev-fast-stories}"
# Optional sccache: only when installed; absent => behaviour unchanged.
# sccache requires non-incremental builds to cache workspace crates, so this
# trades incremental speed on the verify tree for cross-build cache hits.
if command -v sccache >/dev/null 2>&1; then
  export RUSTC_WRAPPER=sccache
  export CARGO_INCREMENTAL=0
  export SCCACHE_CACHE_SIZE="${SCCACHE_CACHE_SIZE:-15G}"
fi
LOCK="${BUILD_LOCK:-${TMPDIR:-/tmp/opencode}/opencode-rune-cargo.lock}"
mkdir -p "$(dirname "$LOCK")"

# Guard: a hardlinked target copy (cp -al) shares the .cargo-build-lock inode
# with the source target, so sessions lock each other out invisibly. Fail
# fast instead of blocking forever inside cargo. Full audit:
# scripts/check-target-locks.sh.
if [ -n "${CARGO_TARGET_DIR:-}" ] \
  && [ -f "$ROOT/target/debug/.cargo-build-lock" ] \
  && [ -f "$CARGO_TARGET_DIR/debug/.cargo-build-lock" ] \
  && [ "$(stat -c %i "$ROOT/target/debug/.cargo-build-lock" 2>/dev/null)" = "$(stat -c %i "$CARGO_TARGET_DIR/debug/.cargo-build-lock" 2>/dev/null)" ]; then
  echo "error: CARGO_TARGET_DIR ($CARGO_TARGET_DIR) shares debug/.cargo-build-lock inode with $ROOT/target (hardlinked copy)." >&2
  echo "fix: rm \"$CARGO_TARGET_DIR/debug/.cargo-build-lock\" && touch \"$CARGO_TARGET_DIR/debug/.cargo-build-lock\"" >&2
  exit 1
fi

# Preflight: warn (never block) when the host is already saturated, so a long queue
# reads as expected contention instead of a hang.
load1=$(awk '{print $1}' /proc/loadavg 2>/dev/null || echo 0)
nrustc=$(pgrep -c rustc 2>/dev/null || true); nrustc=${nrustc:-0}
if awk -v l="$load1" 'BEGIN { exit !(l > 24) }' || [ "$nrustc" -gt 8 ]; then
  echo "build-verify: WARNING load=$load1 rustc=$nrustc — builds will queue on the flock and run slowly" >&2
fi

if ! flock -n "$LOCK" true 2>/dev/null; then
  echo "build-verify: waiting for build lock ($LOCK) — another session is building..." >&2
fi

exec flock -x "$LOCK" cargo build \
  --profile dev-fast \
  -p opencode-desktop \
  --no-default-features \
  --features knobs,stories \
  "$@"
