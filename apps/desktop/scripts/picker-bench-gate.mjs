#!/usr/bin/env node
// Runs the picker benches and fails on flyout-state or frame-budget regressions.
//
// The flyout's open indicator is the element itself: `flyout::view` returns `None`
// when closed, so keys under `effort-flyout` exist only while it is open. Its
// `rect`/`target` do not indicate open state (the rect stays parked off-window).
//
// Frame budgets are 1.5x the measured means on this host (flyout 5.30 ms,
// exercise 4.93 ms), over the median of 3 runs: single runs are noise on a busy
// host. The p95 ceiling is a catastrophic-tail tripwire only, over the same
// median, because p95 swings by 2x run to run here.
//
// Usage: node apps/desktop/scripts/picker-bench-gate.mjs [--bin PATH]
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const root = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim();
const binArg = process.argv.indexOf('--bin');
const bin = binArg > 0 ? process.argv[binArg + 1] : join(root, 'target/debug/opencode-desktop');
const out = mkdtempSync(join(tmpdir(), 'picker-gate-'));
const playground = ['--playground', 'Pickers/Model picker'];
const TIMEOUT_MS = 120_000;

function run(args) {
    const r = spawnSync(bin, args, { encoding: 'utf8', timeout: TIMEOUT_MS });
    const why = r.error ? `: ${r.error.message}` : '';
    return { status: r.status, log: `${r.stdout ?? ''}${r.stderr ?? ''}${why}` };
}

function tree(file) {
    return new Set(JSON.parse(readFileSync(file, 'utf8')).elements.map((e) => String(e.key)));
}

function stat(log, name) {
    const m = new RegExp(`${name} ([\\d.]+) ms`).exec(log);
    return m ? Number(m[1]) : undefined;
}

function script(name, events) {
    const file = join(out, `${name}.json`);
    writeFileSync(file, JSON.stringify({ events }));
    return file;
}

let failures = 0;
function check(name, ok, detail) {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` (${detail})` : ''}`);
    if (!ok) failures++;
}

// Positive control: the picker renders and the flyout is present before any query.
const positiveTree = join(out, 'positive-tree.json');
const positive = run([...playground, '--script', script('positive', [{ t: 0.2, type: 'tap', key: 'model' }]), '--tree', positiveTree]);
const positiveKeys = positive.status === 0 ? tree(positiveTree) : new Set();
check('picker tree is live', positiveKeys.size > 100, `${positiveKeys.size} keys`);
check('flyout is present before the query', positiveKeys.has('effort-flyout') && positiveKeys.has('effort-options'));

// A query with no results closes it (the indicator disappears), while the dialog stays.
const zeroTree = join(out, 'zero-tree.json');
const zero = run([...playground, '--script', script('zero', [
    { t: 0.2, type: 'tap', key: 'model' },
    { t: 0.6, type: 'type', text: 'zzz', every: 0.1 },
]), '--tree', zeroTree]);
const zeroKeys = zero.status === 0 ? tree(zeroTree) : new Set();
check('flyout is absent with zero results', zero.status === 0 && !zeroKeys.has('effort-flyout') && !zeroKeys.has('effort-options'), `exit ${zero.status}`);
check('zero-result tree is still the picker, with no rows', zeroKeys.has('picker-search') && ![...zeroKeys].some((k) => k.startsWith('option-')));

// Mutation proof: the same wait assertion fails when the flyout is absent, so it
// is a check that can fail rather than a check that always passes.
const mutation = run([...playground, '--script', script('mutation', [
    { t: 0.2, type: 'tap', key: 'model' },
    { t: 0.6, type: 'type', text: 'zzz', every: 0.1 },
    { t: 1.0, type: 'tap', key: 'effort-options', wait_s: 0.05 },
])]);
check('wait assertion fails when the flyout is absent', mutation.status !== 0 && /no element with key "effort-options"/.test(mutation.log), `exit ${mutation.status}`);

for (const [file, meanLimit, p95Limit] of [
    ['picker-flyout-timing.json', 8.0, 30.0],
    ['picker-exercise.json', 7.4, 30.0],
]) {
    const runs = [0, 1, 2].map(() => run([...playground, '--script', join(root, 'apps/desktop/scripts', file)]));
    const means = runs.map((r) => stat(r.log, 'frame cpu mean')).filter((v) => v !== undefined);
    const p95s = runs.map((r) => stat(r.log, 'p95')).filter((v) => v !== undefined);
    const ok = runs.every((r) => r.status === 0) && means.length === 3 && p95s.length === 3;
    const middle = (xs) => [...xs].sort((a, b) => a - b)[1];
    const mean = ok ? middle(means) : undefined;
    const p95 = ok ? middle(p95s) : undefined;
    check(`${file} frame cpu mean (3-run median) <= ${meanLimit} ms`, ok && mean <= meanLimit, mean === undefined ? 'missing frame stats' : `${mean} ms of [${means}]`);
    check(`${file} frame cpu p95 (3-run median) <= ${p95Limit} ms`, ok && p95 <= p95Limit, p95 === undefined ? 'missing frame stats' : `${p95} ms of [${p95s}]`);
}

process.exit(failures ? 1 : 0);
