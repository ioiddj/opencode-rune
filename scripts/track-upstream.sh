#!/usr/bin/env bash
# Track upstream (anomalyco/opencode-rune) without contributing.
#
# Branches: `dev` is a pure fast-forward mirror of origin/dev (never commit
# on it); `local/perf` carries our patch series on top.
#
#   scripts/track-upstream.sh           # report ahead/behind + conflict preview
#   scripts/track-upstream.sh --update  # ff the mirror, tag, rebase local/perf
#
# Exit codes: 0 up to date / clean preview, 1 conflicts predicted (check
# mode), 3 fetch failed, 4 mirror fast-forward failed, 5 rebase stopped on
# conflicts (resolve, then `git rebase --continue`; abort with
# `git rebase --abort` — the pre-rebase tag protects the known-good state).
set -u
cd "$(git rev-parse --show-toplevel)" || exit 3
MODE="${1:---check}"

git fetch --quiet origin || { echo "track-upstream: fetch failed" >&2; exit 3; }

BEHIND=$(git rev-list --count local/perf..origin/dev)
AHEAD=$(git rev-list --count origin/dev..local/perf)
echo "track-upstream: local/perf is $AHEAD ahead, $BEHIND behind origin/dev"

if [ "$BEHIND" = 0 ]; then
    echo "track-upstream: up to date"
    exit 0
fi

# Preview the rebase without touching the working tree.
if git merge-tree --write-tree origin/dev local/perf >/dev/null 2>&1; then
    echo "track-upstream: rebase preview clean"
    PREVIEW=clean
else
    echo "track-upstream: rebase preview predicts conflicts"
    PREVIEW=conflict
fi

if [ "$MODE" != "--update" ]; then
    [ "$PREVIEW" = clean ] && exit 0 || exit 1
fi

TAG="local/$(date +%F-%H%M)"
git tag "$TAG" local/perf 2>/dev/null && echo "track-upstream: tagged $TAG"

git checkout --quiet dev || exit 4
git merge --ff-only origin/dev || { echo "track-upstream: mirror fast-forward failed" >&2; exit 4; }
git checkout --quiet local/perf || exit 4

if git rebase origin/dev; then
    echo "track-upstream: rebased onto origin/dev; rebuild and sanity-run scenes"
    exit 0
fi
echo "track-upstream: rebase stopped on conflicts — resolve, then git rebase --continue" >&2
echo "track-upstream: abort anytime with git rebase --abort (state kept at $TAG)" >&2
exit 5
