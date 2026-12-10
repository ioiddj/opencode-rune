#!/usr/bin/env bash
# Detect shared cargo lock inodes across target dirs.
#
# Copies of target/ made with `cp -al` (hardlinks) share the .cargo-build-lock
# inode with the source target, so independent sessions' cargo builds lock
# each other out invisibly ("Blocking waiting for file lock on build
# directory" with no visible holder in the copy). This check fails fast with
# the inode evidence instead.
#
# Usage: scripts/check-target-locks.sh [target-dir ...]
# Defaults: <repo>/target plus sibling opencode-rune-target-verify{,2} if present.
# Exit: 0 = all lock inodes independent, 1 = shared inode found.
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PARENT="$(dirname "$ROOT")"

if [ "$#" -gt 0 ]; then
  DIRS=("$@")
else
  DIRS=("$ROOT/target" "$PARENT/opencode-rune-target-verify" "$PARENT/opencode-rune-target-verify2")
fi

fail=0
for rel in debug/.cargo-build-lock debug/.cargo-lock debug/.cargo-artifact-lock; do
  declare -A seen=()
  for d in "${DIRS[@]}"; do
    f="$d/$rel"
    [ -f "$f" ] || continue
    inode="$(stat -c %i "$f" 2>/dev/null || echo none)"
    if [ -n "${seen[$inode]:-}" ]; then
      echo "FAIL: $rel shared inode $inode: ${seen[$inode]} and $d"
      echo "  fix: rm \"$d/$rel\" && touch \"$d/$rel\" (breaks the hardlink; artifacts unaffected)"
      fail=1
    else
      seen[$inode]="$d"
      echo "OK: $rel inode $inode ($d)"
    fi
  done
  unset seen
done

exit $fail
