#!/usr/bin/env bash
# B-team on-commit audit poll: deterministic consumer for the marker written by
# scripts/hooks/pre-commit after every commit. Run every 5 minutes by the
# "B-team audit: on-commit (hook poll)" automation (shell action, no model).
#
# Guarantees:
#   - Exactly-once consumption: the marker is moved (mv) to a timestamped
#     consumed file before any agent starts; concurrent polls lose the mv race
#     and see no marker.
#   - Single flight: an flock on .git/bteam-audit.lock held by the launched
#     audit process for its whole lifetime; a poll that finds it locked exits
#     quietly and leaves the marker pending (a second launch queues on the
#     flock rather than running concurrently).
#   - No loop: the audit agent is instructed never to commit, so its fixes
#     produce no new marker. A human/operator commit of B-team fixes produces
#     exactly one further marker + audit, then stops.
#   - The commit itself is never blocked: this script is detached from the hook.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 0
GIT_DIR="$(git rev-parse --git-dir 2>/dev/null || echo .git)"
MARKER="$GIT_DIR/bteam-audit.pending"
LOCKF="$GIT_DIR/bteam-audit.lock"
LOG="$GIT_DIR/bteam-audit.log"
[ -s "$MARKER" ] || { echo "no pending commit audit"; exit 0; }
# Single flight for the audit's whole lifetime: the launched opencode process
# holds this flock (via the flock wrapper below) until it exits. A poll that
# finds it locked leaves the marker pending for the next poll.
exec 9>"$LOCKF" 2>/dev/null || exit 0
flock -n 9 || { echo "audit already running (flock held); marker left pending"; exit 0; }
flock -u 9; exec 9>&- 2>/dev/null || true
STAMP="$(date -u +%Y%m%dT%H%M%S%N)"
CONSUMED="$GIT_DIR/bteam-audit.consumed.$STAMP"
mv "$MARKER" "$CONSUMED" 2>/dev/null || { echo "marker vanished (consumed elsewhere)"; exit 0; }
[ -s "$CONSUMED" ] || { echo "empty marker consumed"; exit 0; }
if ! command -v opencode >/dev/null 2>&1; then
    echo "consumed marker at $CONSUMED but opencode CLI not on PATH; audit not launched"
    exit 0
fi
PROMPT="You are a fresh-eyes B-team audit agent (no A-team session context) for $ROOT on branch local/perf, fired by scripts/bteam-audit-poll.sh consuming a commit-hook marker.
FIRST: read the consumed marker at $CONSUMED (commit timestamps + staged files from the commits that triggered this audit). It has already been atomically consumed (moved) exactly once - never recreate it.
AUDIT that commit range (git log/show for the listed files) plus the current dirty tree for performance issues, jank, visual AI-slop, and end-user usability issues. Never clobber files other agents are actively editing: snapshot git status first and pick disjoint fix slices.
DELEGATE a fleet (you are integrator; never delegate to another orchestrator): triage/debugger first, then parallel lanes (perf/jank explore, visual-slop/usability explore, task-reviewer + inspector/security for code quality, memory bounds, type safety, security, implementer fix lanes, tester). Every subagent prompt states scope, budget (at most 15 tool calls; implementers at most 20), acceptance criteria, and required proof (files changed, commands, exit codes). Reports hard-capped at 30 lines to you. De-duplicate findings by file:line at triage before fix lanes; fix lanes own disjoint files - serialize any shared file at the integrator.
FIX in the same pass: principled root-cause, smallest change, preserve rendered output unless fixing verified slop. This repo forbids automated tests; verify by building/running (cargo check affected crates, scripts/guardrails.sh, --scene/--snap/--tree equivalence with PNG inspection; repeat frame stats before claiming a perf win).
Do NOT commit, push, open PRs, or create branches - committing is what re-triggers this loop, and it must stay bounded. Leave fixes uncommitted and end with a findings-first report of at most 30 lines: gate lines (command + exit code), files changed, evidence, blockers."
nohup flock "$LOCKF" opencode run --agent orchestrator "$PROMPT" </dev/null >>"$LOG" 2>&1 &
echo "launched B-team audit pid=$! consumed=$CONSUMED log=$LOG"
exit 0
