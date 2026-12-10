// Pure calendar core for the `calendar` plugin: civil-date arithmetic, month grids,
// recurrence expansion, and conversion between recurrence specs and the server's
// five-field cron strings (`min hour dom month dow`, dow 0=Sun..6). No server calls,
// no ctx, no state — every function is pure and kind-agnostic (automation / event /
// task / ticket schedules all reduce to the same shapes below).
//
// Recurrence spec shape:
//   {
//     freq: "once" | "daily" | "weekly" | "monthly",
//     intervalWeeks: int >= 1,          // weekly only; default 1
//     intervalDays: int >= 1,           // daily only; default 1
//     weekdays: [0..6] | null,          // weekly mask, 0=Sun..6=Sat; null = all days,
//                                       // [] = none (no occurrences)
//     start: "YYYY-MM-DD",              // first possible day (inclusive)
//     end: "YYYY-MM-DD" | null,         // span end (inclusive); null = open-ended
//     time: "HH:MM",                    // wall-clock time of day (for toCron)
//   }
//
// expand() weekly semantics: weeks are Sunday-start; the week containing `start` is
// week 0, and a date occurs only on weeks where weekIndex % intervalWeeks === 0.
// expand() monthly semantics: same day-of-month as `start` each month; months that
// lack that day (e.g. Feb 30, Apr 31) are SKIPPED — never clamped to month end.
//
// toCron() weekly dow field compresses consecutive runs ("1-5", "1,3,5-6").
// Server cron cannot express day/week intervals > 1, so those specs yield
// { error: "interval-unsupported" } (expand() still honors them for previews).
// "once" yields { error: "use-at" } (the caller uses an At trigger + expires).
//
// expandCron() semantics: dom AND month AND dow must ALL match (AND, not standard
// cron's dom/dow OR). Plugin-generated crons always emit dom=* month=* so the
// distinction never arises for them; AND is what makes existing server automations
// with restricted dom+month+dow expand predictably on the grid. Unsupported cron
// shapes (names, "a/n", out-of-range values, wrong field count) yield null.
// Dow value 7 is accepted as Sunday (0), matching common cron dialects.

const core = {};

const ISO_RE = /^(\d{4})-(\d{2})-(\d{2})$/;
const TIME_RE = /^(\d{1,2}):(\d{2})$/;
const DAY_MS = 86400000;

function isLeap(y) {
    return (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
}

function daysInMonth(y, m) {
    if (m === 2) {
        return isLeap(y) ? 29 : 28;
    }
    return [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][m - 1];
}

function pad2(n) {
    return n < 10 ? "0" + n : String(n);
}

function parseISODate(s) {
    if (typeof s !== "string") {
        return null;
    }
    const match = ISO_RE.exec(s);
    if (!match) {
        return null;
    }
    const y = Number(match[1]);
    const m = Number(match[2]);
    const d = Number(match[3]);
    if (m < 1 || m > 12 || d < 1 || d > daysInMonth(y, m)) {
        return null;
    }
    return { y: y, m: m, d: d };
}

function formatISO(y, m, d) {
    return String(y).padStart(4, "0") + "-" + pad2(m) + "-" + pad2(d);
}

function toDayNumber(iso) {
    const p = parseISODate(iso);
    if (!p) {
        return null;
    }
    return Math.round(Date.UTC(p.y, p.m - 1, p.d) / DAY_MS);
}

function fromDayNumber(n) {
    const dt = new Date(n * DAY_MS);
    return formatISO(dt.getUTCFullYear(), dt.getUTCMonth() + 1, dt.getUTCDate());
}

function addDays(iso, n) {
    const base = toDayNumber(iso);
    if (base === null || typeof n !== "number" || !Number.isFinite(n)) {
        return null;
    }
    return fromDayNumber(base + Math.trunc(n));
}

function weekdayOf(iso) {
    const p = parseISODate(iso);
    if (!p) {
        return null;
    }
    return new Date(Date.UTC(p.y, p.m - 1, p.d)).getUTCDay();
}

function cmpISO(a, b) {
    const pa = parseISODate(a);
    const pb = parseISODate(b);
    if (!pa || !pb) {
        return a < b ? -1 : a > b ? 1 : 0;
    }
    if (pa.y !== pb.y) {
        return pa.y < pb.y ? -1 : 1;
    }
    if (pa.m !== pb.m) {
        return pa.m < pb.m ? -1 : 1;
    }
    if (pa.d !== pb.d) {
        return pa.d < pb.d ? -1 : 1;
    }
    return 0;
}

function monthGrid(year, month, weekStart) {
    const startDow = weekStart === 1 ? 1 : 0;
    const first = formatISO(year, month, 1);
    const offset = (weekdayOf(first) - startDow + 7) % 7;
    const begin = addDays(first, -offset);
    const cells = [];
    for (let i = 0; i < 42; i++) {
        const date = addDays(begin, i);
        const p = parseISODate(date);
        cells.push({
            date: date,
            dow: weekdayOf(date),
            inMonth: p.y === year && p.m === month,
        });
    }
    return cells;
}

function positiveInt(v, dflt) {
    return typeof v === "number" && Number.isFinite(v) && Math.trunc(v) >= 1 ? Math.trunc(v) : dflt;
}

function sundayOf(iso) {
    return addDays(iso, -weekdayOf(iso));
}

function expand(spec, fromISO, toISO) {
    if (!spec || typeof spec !== "object" || !parseISODate(spec.start)) {
        return [];
    }
    if (!parseISODate(fromISO) || !parseISODate(toISO)) {
        return [];
    }
    const lo = cmpISO(spec.start, fromISO) > 0 ? spec.start : fromISO;
    const endCap = spec.end ? spec.end : toISO;
    const hi = cmpISO(endCap, toISO) < 0 ? endCap : toISO;
    if (cmpISO(lo, hi) > 0) {
        return [];
    }

    if (spec.freq === "once") {
        return cmpISO(spec.start, lo) >= 0 && cmpISO(spec.start, hi) <= 0 ? [spec.start] : [];
    }

    if (spec.freq === "daily") {
        const step = positiveInt(spec.intervalDays, 1);
        const diff = toDayNumber(lo) - toDayNumber(spec.start);
        const skip = (step - (diff % step)) % step;
        const out = [];
        let cur = addDays(lo, skip);
        while (cmpISO(cur, hi) <= 0) {
            out.push(cur);
            cur = addDays(cur, step);
        }
        return out;
    }

    if (spec.freq === "weekly") {
        if (Array.isArray(spec.weekdays) && spec.weekdays.length === 0) {
            return [];
        }
        const mask = new Set();
        if (!Array.isArray(spec.weekdays) || spec.weekdays === null) {
            for (let d = 0; d <= 6; d++) {
                mask.add(d);
            }
        } else {
            for (const w of spec.weekdays) {
                if (Number.isInteger(w) && w >= 0 && w <= 6) {
                    mask.add(w);
                }
            }
            if (mask.size === 0) {
                return [];
            }
        }
        const interval = positiveInt(spec.intervalWeeks, 1);
        const startSunday = toDayNumber(sundayOf(spec.start));
        const out = [];
        let cur = lo;
        while (cmpISO(cur, hi) <= 0) {
            if (mask.has(weekdayOf(cur))) {
                const weekIndex = Math.round((toDayNumber(sundayOf(cur)) - startSunday) / 7);
                if (weekIndex % interval === 0) {
                    out.push(cur);
                }
            }
            cur = addDays(cur, 1);
        }
        return out;
    }

    if (spec.freq === "monthly") {
        const dom = parseISODate(spec.start).d;
        const loP = parseISODate(lo);
        const hiP = parseISODate(hi);
        const out = [];
        let y = loP.y;
        let m = loP.m;
        while (y < hiP.y || (y === hiP.y && m <= hiP.m)) {
            if (dom <= daysInMonth(y, m)) {
                const date = formatISO(y, m, dom);
                if (cmpISO(date, lo) >= 0 && cmpISO(date, hi) <= 0) {
                    out.push(date);
                }
            }
            m++;
            if (m > 12) {
                m = 1;
                y++;
            }
        }
        return out;
    }

    return [];
}

function compressDow(values) {
    const sorted = [...new Set(values)].sort((a, b) => a - b);
    const parts = [];
    let i = 0;
    while (i < sorted.length) {
        let j = i;
        while (j + 1 < sorted.length && sorted[j + 1] === sorted[j] + 1) {
            j++;
        }
        parts.push(j > i ? sorted[i] + "-" + sorted[j] : String(sorted[i]));
        i = j + 1;
    }
    return parts.join(",");
}

function parseTime(spec) {
    if (!spec || typeof spec.time !== "string") {
        return null;
    }
    const match = TIME_RE.exec(spec.time);
    if (!match) {
        return null;
    }
    const h = Number(match[1]);
    const min = Number(match[2]);
    if (h < 0 || h > 23 || min < 0 || min > 59) {
        return null;
    }
    return { h: h, min: min };
}

function toCron(spec) {
    const t = parseTime(spec || {});
    if (!t) {
        return { error: "bad-time" };
    }
    const prefix = t.min + " " + t.h;
    if (spec.freq === "once") {
        return { error: "use-at" };
    }
    if (spec.freq === "daily") {
        if (positiveInt(spec.intervalDays, 1) > 1) {
            return { error: "interval-unsupported" };
        }
        return { cron: prefix + " * * *" };
    }
    if (spec.freq === "weekly") {
        if (positiveInt(spec.intervalWeeks, 1) > 1) {
            return { error: "interval-unsupported" };
        }
        let dow = "*";
        if (Array.isArray(spec.weekdays) && spec.weekdays.length > 0) {
            const valid = spec.weekdays.filter(
                (w) => Number.isInteger(w) && w >= 0 && w <= 6,
            );
            if (valid.length > 0) {
                dow = compressDow(valid);
            }
        }
        return { cron: prefix + " * * " + dow };
    }
    if (spec.freq === "monthly") {
        const p = parseISODate(spec.start);
        if (!p) {
            return { error: "bad-time" };
        }
        return { cron: prefix + " " + p.d + " * *" };
    }
    return { error: "bad-freq" };
}

function parseCronField(field, loBound, hiBound, isDow) {
    const effectiveHi = isDow ? 7 : hiBound;
    const values = new Set();
    const norm = (v) => (isDow && v === 7 ? 0 : v);
    const parts = field.split(",");
    for (const part of parts) {
        if (part === "") {
            return null;
        }
        const slash = part.split("/");
        if (slash.length > 2) {
            return null;
        }
        let step = 1;
        if (slash.length === 2) {
            if (!/^\d+$/.test(slash[1])) {
                return null;
            }
            step = Number(slash[1]);
            if (step < 1) {
                return null;
            }
        }
        const base = slash[0];
        let start;
        let end;
        if (base === "*") {
            start = loBound;
            end = isDow ? 6 : hiBound;
        } else if (/^\d+$/.test(base)) {
            if (slash.length === 2) {
                return null; // "a/n" is not a supported shape
            }
            const v = Number(base);
            if (v < loBound || v > effectiveHi) {
                return null;
            }
            values.add(norm(v));
            continue;
        } else {
            const range = /^(\d+)-(\d+)$/.exec(base);
            if (!range) {
                return null;
            }
            start = Number(range[1]);
            end = Number(range[2]);
            if (start < loBound || end > effectiveHi || start > end) {
                return null;
            }
        }
        for (let v = start; v <= end; v += step) {
            values.add(norm(v));
        }
    }
    if (values.size === 0) {
        return null;
    }
    return [...values].sort((a, b) => a - b);
}

function parseCronSimple(cron) {
    if (typeof cron !== "string") {
        return null;
    }
    const fields = cron.trim().split(/\s+/).filter((f) => f !== "");
    if (fields.length !== 5) {
        return null;
    }
    const min = parseCronField(fields[0], 0, 59, false);
    const hour = parseCronField(fields[1], 0, 23, false);
    const dom = parseCronField(fields[2], 1, 31, false);
    const month = parseCronField(fields[3], 1, 12, false);
    const dow = parseCronField(fields[4], 0, 6, true);
    if (!min || !hour || !dom || !month || !dow) {
        return null;
    }
    return { min: min, hour: hour, dom: dom, month: month, dow: dow };
}

function expandCron(cron, fromISO, toISO) {
    const parsed = parseCronSimple(cron);
    if (!parsed) {
        return null;
    }
    if (!parseISODate(fromISO) || !parseISODate(toISO) || cmpISO(fromISO, toISO) > 0) {
        return [];
    }
    const months = new Set(parsed.month);
    const doms = new Set(parsed.dom);
    const dows = new Set(parsed.dow);
    const out = [];
    let cur = fromISO;
    while (cmpISO(cur, toISO) <= 0) {
        const p = parseISODate(cur);
        if (months.has(p.m) && doms.has(p.d) && dows.has(weekdayOf(cur))) {
            out.push(cur);
        }
        cur = addDays(cur, 1);
    }
    return out;
}

function expiresOn(spec) {
    return spec && typeof spec.end === "string" && spec.end !== "" ? spec.end : null;
}

core.daysInMonth = daysInMonth;
core.parseISODate = parseISODate;
core.formatISO = formatISO;
core.addDays = addDays;
core.weekdayOf = weekdayOf;
core.cmpISO = cmpISO;
core.monthGrid = monthGrid;
core.expand = expand;
core.toCron = toCron;
core.parseCronSimple = parseCronSimple;
core.expandCron = expandCron;
core.expiresOn = expiresOn;

module.exports = core;
