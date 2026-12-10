// Built-in Calendar plugin: a month grid over the server's automations
// (`GET /api/experimental/automation`). Occurrences are expanded locally
// (linux core: cron via `expandCron`, at via the trigger date); one fetch
// loads the whole list, month navigation is pure local expansion.
// Settings UI (weekStart / editorSide) is deferred to the editor slice;
// `weekStart` is already persisted via Store (default Monday = 1).

const plugin = require("@opencode/plugin");
const ui = require("@opencode/ui");
const core = require("./lib/core.js");

module.exports = plugin.defineWindow((ctx) => {
    const I18n = ctx.GetService("I18n");
    const Server = ctx.GetService("Server");
    const Store = ctx.GetService("Store");
    const Contracts = ctx.GetService("Contracts");
    const changed = ctx.CreateSignal();

    function todayISO() {
        const d = new Date();
        return core.formatISO(d.getFullYear(), d.getMonth() + 1, d.getDate());
    }

    const state = {
        year: new Date().getFullYear(),
        month: new Date().getMonth() + 1,
        selectedDate: todayISO(),
        selectedItemId: null,
        items: [],
        loading: false,
        error: false,
    };
    const weekStartStore = Store.Value("weekStart", 1);

    function weekStart() {
        return weekStartStore.Get() === 0 ? 0 : 1;
    }

    // --- Editor slice (in-panel, beside the month grid) ---
    const Sessions = ctx.GetService("Sessions");
    const Composer = ctx.GetService("Composer");
    const Toast = ctx.GetService("Toast");
    const editorSideStore = Store.Value("editorSide", "below");
    function editorSide() {
        try {
            const v = editorSideStore.Get();
            return v === "right" || v === "left" || v === "below" ? v : "below";
        } catch {
            return "below";
        }
    }
    const edName = ctx.CreateEditor("");
    const edPrompt = ctx.CreateEditor("");
    const edTime = ctx.CreateEditor("09:00");
    const edFrom = ctx.CreateEditor(todayISO());
    const edUntil = ctx.CreateEditor("");
    const edAgent = ctx.CreateEditor("general");
    const edEditors = [edName, edPrompt, edTime, edFrom, edUntil, edAgent];
    for (const ed of edEditors) {
        try {
            if (ed && ed.Changed) {
                ed.Changed.Connect(() => refresh());
            }
        } catch {}
    }
    state.editorActive = false;
    state.edFreq = "daily";
    state.edWeekdays = [core.weekdayOf(todayISO())];
    state.edDeliver = "session";
    state.edError = null;
    state.edSaving = false;
    let anchorId = null;

    function tzName() {
        try {
            return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
        } catch {
            return "UTC";
        }
    }
    function setEditor(ed, v) {
        try {
            ed.SetText(v == null ? "" : String(v));
        } catch {}
    }
    function editorSpec() {
        const end = edUntil.Text().trim();
        return {
            freq: state.edFreq,
            weekdays: (state.edWeekdays || []).slice().sort((a, b) => a - b),
            start: edFrom.Text().trim(),
            end: end === "" ? null : end,
            time: edTime.Text().trim(),
        };
    }
    // The host JS engine's Date.toLocaleString ignores Intl options and
    // returns an ISO datetime string, so localized month/weekday names are
    // built via Intl.DateTimeFormat with an ISO-shaped result rejected, plus
    // a plain names-array fallback. No ISO strings ever reach UI text.
    const MONTHS_LONG = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const MONTHS_SHORT = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const WEEKDAYS_SHORT = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    function intlText(date, opts) {
        try {
            const s = new Intl.DateTimeFormat(localeId(), Object.assign({ timeZone: "UTC" }, opts)).format(date);
            if (s && !/^\d{4}-\d{2}-\d{2}T/.test(s) && !/T\d{2}:\d{2}:\d{2}/.test(s)) {
                return s;
            }
        } catch {}
        return null;
    }
    function weekdayShort(dow) {
        return intlText(new Date(Date.UTC(2024, 0, 7 + dow)), { weekday: "short" }) || WEEKDAYS_SHORT[dow];
    }
    function monthDayShort(p) {
        return intlText(new Date(Date.UTC(p.y, p.m - 1, p.d)), { month: "short", day: "numeric" }) || MONTHS_SHORT[p.m - 1] + " " + p.d;
    }
    function editorErrorKey(spec) {
        if (!core.parseISODate(spec.start)) {
            return "calendar.editor.error.badTime";
        }
        if (spec.end && (!core.parseISODate(spec.end) || core.cmpISO(spec.end, spec.start) < 0)) {
            return "calendar.editor.error.badTime";
        }
        if (spec.freq === "weekly" && (!spec.weekdays || spec.weekdays.length === 0)) {
            return "calendar.editor.error.noDays";
        }
        const c = core.toCron(spec);
        if (c.error === "bad-time" || c.error === "bad-freq") {
            return "calendar.editor.error.badTime";
        }
        if (c.error === "interval-unsupported") {
            return "calendar.editor.error.interval";
        }
        return null; // "use-at" (once) is handled via the At trigger
    }
    function previewText(spec) {
        if (editorErrorKey(spec)) {
            return "";
        }
        let summary = "";
        if (spec.freq === "once") {
            summary = weekdayShort(core.weekdayOf(spec.start));
        } else if (spec.freq === "weekly") {
            summary = spec.weekdays.map(weekdayShort).join(", ");
        } else {
            summary = I18n.T("calendar.editor.freq." + spec.freq);
        }
        const spanEnd = spec.end || core.addDays(spec.start, 366);
        let count = 0;
        try {
            count = core.expand(spec, spec.start, spanEnd).length;
        } catch {}
        const countText = count > 999 ? "999+" : String(count);
        return (
            "Runs " + summary + " " + spec.time + " \u00b7 " + spec.start + " \u2192 " +
            (spec.end || I18n.T("calendar.editor.noEnd")) + " \u00b7 " + countText + " times"
        );
    }
    function prefillDay(date) {
        setEditor(edFrom, date);
    }
    function loadItemIntoEditor(item) {
        let freq = "daily";
        let weekdays = [core.weekdayOf(state.selectedDate || todayISO())];
        let start = state.selectedDate || todayISO();
        let time = occTime(item) || "09:00";
        if (item.at) {
            freq = "once";
            start = String(item.at).slice(0, 10);
            const m = /T(\d{2}:\d{2})/.exec(String(item.at));
            if (m) {
                time = m[1];
            }
        } else if (item.cron) {
            const p = core.parseCronSimple(item.cron);
            if (p) {
                const allDow = p.dow.length === 7 && p.dow[0] === 0 && p.dow[6] === 6;
                if (p.dom.length === 1 && p.dom[0] < 32 && allDow) {
                    freq = "monthly";
                    const cur = core.parseISODate(start) || core.parseISODate(todayISO());
                    const dom = Math.min(p.dom[0], core.daysInMonth(cur.y, cur.m));
                    start = core.formatISO(cur.y, cur.m, dom);
                } else if (!allDow) {
                    freq = "weekly";
                    weekdays = p.dow.slice();
                }
            }
        }
        let end = "";
        if (item.expiresAtMs != null) {
            if (typeof item.expiresAtMs === "number") {
                const d = new Date(item.expiresAtMs);
                end = core.formatISO(d.getFullYear(), d.getMonth() + 1, d.getDate());
            } else {
                end = String(item.expiresAtMs).slice(0, 10);
            }
        }
        const to = item.raw && item.raw.action ? item.raw.action.to : null;
        if (to && to.subagent) {
            state.edDeliver = "subagent";
            setEditor(edAgent, to.subagent);
        } else {
            state.edDeliver = "session";
        }
        state.edFreq = freq;
        state.edWeekdays = weekdays;
        setEditor(edName, item.title || "");
        setEditor(edPrompt, item.prompt || "");
        setEditor(edTime, time);
        setEditor(edFrom, start);
        setEditor(edUntil, end);
        state.edError = null;
    }
    // ISO instant for a wall-clock date+time in tz, via the Intl zone offset.
    function zonedISO(isoDate, hhmm, tz, endOfDay) {
        const p = core.parseISODate(isoDate);
        const parts = endOfDay ? [23, 59, 59] : [Number(hhmm.slice(0, 2)) || 0, Number(hhmm.slice(3, 5)) || 0, 0];
        let utc = Date.UTC(p.y, p.m - 1, p.d, parts[0], parts[1], parts[2]);
        for (let i = 0; i < 2; i++) {
            const seen = {};
            for (const part of new Intl.DateTimeFormat("en-US", {
                timeZone: tz,
                year: "numeric",
                month: "2-digit",
                day: "2-digit",
                hour: "2-digit",
                minute: "2-digit",
                second: "2-digit",
                hourCycle: "h23",
            }).formatToParts(new Date(utc))) {
                seen[part.type] = part.value;
            }
            const asUTC = Date.UTC(
                Number(seen.year), Number(seen.month) - 1, Number(seen.day),
                Number(seen.hour), Number(seen.minute), Number(seen.second),
            );
            utc = Date.UTC(p.y, p.m - 1, p.d, parts[0], parts[1], parts[2]) - (asUTC - utc);
        }
        return new Date(utc).toISOString();
    }
    function resStatus(res) {
        return res && res.status != null ? String(res.status) + " " : "";
    }
    function excerpt(res) {
        try {
            const s = (res && (res.error || JSON.stringify(res.json || ""))) || "";
            return String(s).slice(0, 200);
        } catch {
            return "";
        }
    }
    async function ensureAnchor() {
        if (anchorId) {
            return anchorId;
        }
        try {
            const routed = Sessions && Sessions.Routed();
            if (routed && routed.id) {
                anchorId = String(routed.id);
                return anchorId;
            }
        } catch {}
        let dir = "";
        try {
            dir = Composer.Directory() || "";
        } catch {}
        const body = { title: "Calendar automation" };
        if (dir) {
            body.directory = dir;
        }
        const res = await Server.RequestAsync("POST", "/api/session", body);
        if (!res || !res.ok) {
            throw new Error("anchor");
        }
        const data = (res.json && res.json.data) || res.json || {};
        if (!data.id) {
            throw new Error("anchor");
        }
        anchorId = String(data.id);
        return anchorId;
    }
    function saveAutomation() {
        task.spawn(async () => {
            state.edSaving = true;
            state.edError = null;
            refresh();
            try {
                const name = edName.Text().trim();
                const prompt = edPrompt.Text().trim();
                const spec = editorSpec();
                const vErr = editorErrorKey(spec);
                if (!name || !prompt || vErr) {
                    state.edError = I18n.T(vErr || "calendar.editor.error.badTime");
                    return;
                }
                const tz = tzName();
                const anchor = await ensureAnchor();
                let trigger;
                if (spec.freq === "once") {
                    trigger = { type: "at", at: zonedISO(spec.start, spec.time, tz, false), tz: tz };
                } else {
                    trigger = { type: "cron", cron: core.toCron(spec).cron, tz: tz };
                }
                const to =
                    state.edDeliver === "subagent"
                        ? { subagent: edAgent.Text().trim() || "general" }
                        : { session: anchor };
                const body = {
                    name: name,
                    sessionID: anchor,
                    tz: tz,
                    trigger: trigger,
                    action: { type: "prompt", prompt: prompt, to: to },
                };
                if (spec.end) {
                    body.expires = zonedISO(spec.end, "23:59", tz, true);
                }
                const res = await Server.RequestAsync("POST", "/api/experimental/automation", body);
                if (!res || !res.ok) {
                    state.edError = I18n.T("calendar.editor.error.save") + " " + resStatus(res) + excerpt(res);
                    return;
                }
                const oldId = state.selectedItemId;
                const created = (res.json && (res.json.data || res.json)) || {};
                if (oldId && String(oldId) !== String(created.id || "")) {
                    const del = await Server.RequestAsync(
                        "DELETE", "/api/experimental/automation/" + encodeURIComponent(oldId), null,
                    );
                    if (!del || !del.ok) {
                        state.edError = I18n.T("calendar.editor.error.save") + " " + resStatus(del) + excerpt(del);
                    }
                }
                try {
                    Toast && Toast.Show({ variant: "success", title: I18n.T("calendar.editor.save") });
                } catch {}
                fetched = false;
                state.selectedItemId = null;
                state.editorActive = false;
                fetchItems(true);
            } catch (e) {
                state.edError =
                    e && e.message === "anchor"
                        ? I18n.T("calendar.editor.error.anchor")
                        : I18n.T("calendar.editor.error.save") + " " + String((e && e.message) || e).slice(0, 200);
            } finally {
                state.edSaving = false;
                refresh();
            }
        });
    }
    function actOnSelected(kind) {
        const id = state.selectedItemId;
        if (!id) {
            return;
        }
        task.spawn(async () => {
            try {
                let res;
                if (kind === "delete") {
                    res = await Server.RequestAsync(
                        "DELETE", "/api/experimental/automation/" + encodeURIComponent(id), null,
                    );
                } else {
                    res = await Server.RequestAsync(
                        "POST", "/api/experimental/automation/" + encodeURIComponent(id) + "/" + kind, null,
                    );
                }
                if (!res || !res.ok) {
                    state.edError = I18n.T("calendar.editor.error.save") + " " + resStatus(res) + excerpt(res);
                    return;
                }
                if (kind === "delete") {
                    state.selectedItemId = null;
                    state.editorActive = false;
                }
                fetched = false;
                fetchItems(true);
            } catch (e) {
                state.edError = I18n.T("calendar.editor.error.save") + " " + String((e && e.message) || e).slice(0, 200);
            } finally {
                refresh();
            }
        });
    }
    function fld(key, labelKey, editor, extra) {
        const props = { key: key, editor: editor, placeholder: I18n.T(labelKey), w: "full" };
        if (extra) {
            for (const k of Object.keys(extra)) {
                props[k] = extra[k];
            }
        }
        return ui.col({ key: key + "-col", w: "full", gap: 4 }, [
            ui.text(I18n.T(labelKey), { size: 12, weight: "medium", lineHeight: 16, color: "text-weak" }),
            ui.field(props),
        ]);
    }
    function renderEditor() {
        const widthProps = editorSide() === "below" ? { w: "full" } : { w: 280, minW: 280, shrink: false };
        const editing = state.selectedItemId
            ? state.items.find((i) => i.id === state.selectedItemId) || null
            : null;
        const title = ui.text(I18n.T(editing ? "calendar.editor.editTitle" : "calendar.editor.title"), {
            key: "cal-ed-title",
            size: 13,
            weight: "medium",
            lineHeight: 20,
            color: "text-base",
        });
        if (!state.editorActive) {
            return ui.col({ key: "cal-editor", ...widthProps, px: 12, py: 8, gap: 8 }, [
                title,
                ui.text(I18n.T("calendar.editor.hint"), {
                    key: "cal-ed-hint",
                    size: 13,
                    lineHeight: 20,
                    color: "text-muted",
                    wrap: true,
                }),
            ]);
        }
        const spec = editorSpec();
        const errKey = editorErrorKey(spec);
        const kids = [title, fld("cal-ed-name", "calendar.editor.name", edName), fld("cal-ed-prompt", "calendar.editor.prompt", edPrompt)];
        kids.push(fld("cal-ed-time", "calendar.editor.time", edTime, { dir: "ltr" }));
        kids.push(fld("cal-ed-from", "calendar.editor.from", edFrom, { dir: "ltr" }));
        kids.push(fld("cal-ed-until", "calendar.editor.until", edUntil, { dir: "ltr" }));
        const chip = (key, label, onPress) =>
            pressRow(key, label, onPress, [ui.text(label, { size: 11, lineHeight: 16, color: "text-base" })], { h: 24, px: 8 });
        kids.push(
            ui.row({ key: "cal-ed-until-chips", gap: 6, align: "center" }, [
                chip("cal-chip-1w", "+1w", () => { const f = edFrom.Text().trim(); if (core.parseISODate(f)) { setEditor(edUntil, core.addDays(f, 6)); } }),
                chip("cal-chip-2w", "+2w", () => { const f = edFrom.Text().trim(); if (core.parseISODate(f)) { setEditor(edUntil, core.addDays(f, 13)); } }),
                chip("cal-chip-4w", "+4w", () => { const f = edFrom.Text().trim(); if (core.parseISODate(f)) { setEditor(edUntil, core.addDays(f, 27)); } }),
                chip("cal-chip-none", I18n.T("calendar.editor.noEnd"), () => setEditor(edUntil, "")),
            ]),
        );
        kids.push(
            segPills("cal-ed-freq", state.edFreq, ["once", "daily", "weekly", "monthly"].map((f) => ({
                id: f,
                label: I18n.T("calendar.editor.freq." + f),
            })), (v) => {
                state.edFreq = v || "daily";
                if (state.edFreq === "weekly" && (!state.edWeekdays || state.edWeekdays.length === 0)) {
                    const s = editorSpec();
                    state.edWeekdays = [core.weekdayOf(core.parseISODate(s.start) ? s.start : todayISO())];
                }
                refresh();
            }),
        );
        if (state.edFreq === "weekly") {
            kids.push(ui.text(I18n.T("calendar.editor.weekdays"), { key: "cal-ed-weekdays-label", size: 12, weight: "medium", lineHeight: 16, color: "text-weak" }));
            kids.push(
                ui.row(
                    { key: "cal-ed-weekdays", gap: 4, align: "center" },
                    [0, 1, 2, 3, 4, 5, 6].map((dow) => {
                        const on = (state.edWeekdays || []).includes(dow);
                        const p = chip("cal-wd-pill-" + dow, weekdayShort(dow), () => {
                            const set = new Set(state.edWeekdays || []);
                            if (set.has(dow)) { set.delete(dow); } else { set.add(dow); }
                            state.edWeekdays = [...set].sort((a, b) => a - b);
                            refresh();
                        });
                        return p;
                    }),
                ),
            );
        }
        kids.push(
            segPills("cal-ed-deliver", state.edDeliver, [
                { id: "session", label: I18n.T("calendar.editor.deliver.session") },
                { id: "subagent", label: I18n.T("calendar.editor.deliver.subagent") },
            ], (v) => {
                state.edDeliver = v || "session";
                refresh();
            }),
        );
        if (state.edDeliver === "subagent") {
            kids.push(fld("cal-ed-agent", "calendar.editor.agent", edAgent, { dir: "ltr" }));
        }
        if (errKey) {
            kids.push(ui.text(I18n.T(errKey), { key: "cal-ed-err", size: 12, lineHeight: 16, wrap: true, color: "status-danger" }));
        } else {
            kids.push(ui.text(previewText(spec), { key: "cal-ed-preview", size: 12, lineHeight: 16, wrap: true, color: "text-muted" }));
        }
        kids.push(
            ui.button({
                key: "cal-ed-save",
                text: I18n.T(editing ? "calendar.editor.saveChanges" : "calendar.editor.save"),
                variant: "contrast",
                disabled: state.edSaving || !!errKey,
                onPress: () => saveAutomation(),
            }),
        );
        if (editing) {
            const paused = editing.status === "paused";
            kids.push(
                ui.row({ key: "cal-ed-actions", gap: 8, align: "center" }, [
                    ui.button({
                        key: "cal-ed-pause",
                        text: I18n.T(paused ? "calendar.editor.resume" : "calendar.editor.pause"),
                        variant: "neutral",
                        onPress: () => actOnSelected(paused ? "resume" : "pause"),
                    }),
                    ui.button({
                        key: "cal-ed-delete",
                        text: I18n.T("calendar.editor.delete"),
                        variant: "neutral",
                        onPress: () => actOnSelected("delete"),
                    }),
                ]),
            );
        }
        if (state.edError) {
            kids.push(ui.text(state.edError, { key: "cal-ed-save-error", size: 12, lineHeight: 16, wrap: true, color: "status-danger" }));
        }
        return ui.col({ key: "cal-editor", ...widthProps, px: 12, py: 8, gap: 8 }, kids);
    }
    function settingsRow() {
        const seg = (key, labelKey, value, items, onChange) => [
            ui.text(I18n.T(labelKey), { key: key + "-label", size: 12, weight: "medium", lineHeight: 16, color: "text-weak" }),
            segPills(key, value, items, (v) => onChange({ value: v })),
        ];
        return ui.col({ key: "cal-settings", w: "full", px: 16, py: 8, gap: 6 }, [
            ...seg("cal-set-weekstart", "calendar.settings.weekStart", weekStart() === 1 ? "mon" : "sun", [
                { id: "mon", label: I18n.T("calendar.settings.mon"), key: "cal-set-mon" },
                { id: "sun", label: I18n.T("calendar.settings.sun"), key: "cal-set-sun" },
            ], (e) => {
                try { weekStartStore.Set(e && e.value === "sun" ? 0 : 1); } catch {}
                refresh();
            }),
            ...seg("cal-set-side", "calendar.settings.editorSide", editorSide(), [
                { id: "right", label: I18n.T("calendar.settings.right"), key: "cal-set-right" },
                { id: "left", label: I18n.T("calendar.settings.left"), key: "cal-set-left" },
                { id: "below", label: I18n.T("calendar.settings.below"), key: "cal-set-below" },
            ], (e) => {
                try { editorSideStore.Set((e && e.value) || "below"); } catch {}
                refresh();
            }),
        ]);
    }
    function refresh() {
        changed.Fire();
    }
    function localeId() {
        try {
            const loc = I18n.Locale();
            return (loc && loc.id) || "en-US";
        } catch {
            return "en-US";
        }
    }
    function pad2(n) {
        return n < 10 ? "0" + n : String(n);
    }

    if (Contracts != null) {
        Contracts.Provide("calendar.items.v1", { kinds: ["automation"] });
    }

    function mapItems(json) {
        const data = json && Array.isArray(json.data) ? json.data : [];
        return data.map((rec) => {
            const trigger = rec.trigger || {};
            return {
                id: String(rec.id),
                kind: "automation",
                title: rec.name || "",
                status: rec.status || "",
                cron: trigger.type === "cron" ? trigger.cron || null : null,
                at: trigger.at || null,
                expiresAtMs: rec.expires != null ? rec.expires : null,
                nextDueAt: rec.next_due_at || null,
                tz: rec.tz || trigger.tz || null,
                prompt: (rec.action && rec.action.prompt) || null,
                raw: rec,
            };
        });
    }

    let fetched = false;
    let fetching = false;
    function fetchItems(force) {
        if (fetching || (fetched && !force)) {
            return;
        }
        fetching = true;
        state.loading = true;
        state.error = false;
        refresh();
        task.spawn(async () => {
            try {
                if (!Server.IsLive()) {
                    state.error = true;
                    return;
                }
                const res = await Server.RequestAsync("GET", "/api/experimental/automation", null);
                if (!res || !res.ok) {
                    state.error = true;
                    return;
                }
                state.items = mapItems(res.json);
                fetched = true;
            } catch {
                state.error = true;
            } finally {
                fetching = false;
                state.loading = false;
                refresh();
            }
        });
    }

    if (Server.Connected != null) {
        Server.Connected.Connect((up) => {
            if (up) {
                fetchItems(true);
            }
        });
    }

    function inRange(date, fromISO, toISO) {
        return (
            core.parseISODate(date) !== null &&
            core.cmpISO(date, fromISO) >= 0 &&
            core.cmpISO(date, toISO) <= 0
        );
    }

    // Cron items expand over the range; unparseable crons (expandCron -> null)
    // fall back to the next due date only. At-items land on their date.
    function itemDates(item, fromISO, toISO) {
        if (item.cron) {
            const dates = core.expandCron(item.cron, fromISO, toISO);
            if (dates !== null) {
                return dates;
            }
        }
        if (item.at) {
            const d = String(item.at).slice(0, 10);
            if (inRange(d, fromISO, toISO)) {
                return [d];
            }
        }
        if (item.nextDueAt) {
            const d = String(item.nextDueAt).slice(0, 10);
            return inRange(d, fromISO, toISO) ? [d] : [];
        }
        return [];
    }

    function dotColor(status) {
        if (status === "active") {
            return ui.hex("#7a7ff0");
        }
        if (status === "paused") {
            return "text-weak";
        }
        return "text-muted"; // done / expired / unknown
    }

    function occTime(item) {
        if (item.cron) {
            const parsed = core.parseCronSimple(item.cron);
            if (parsed && parsed.hour.length > 0 && parsed.min.length > 0) {
                return pad2(parsed.hour[0]) + ":" + pad2(parsed.min[0]);
            }
        }
        const src = item.nextDueAt || item.at;
        if (src) {
            const match = /T(\d{2}:\d{2})/.exec(String(src));
            if (match) {
                return match[1];
            }
        }
        return "";
    }

    function stepMonth(n) {
        state.month += n;
        if (state.month < 1) {
            state.month = 12;
            state.year -= 1;
        }
        if (state.month > 12) {
            state.month = 1;
            state.year += 1;
        }
        refresh();
    }

    function goToday() {
        const d = new Date();
        state.year = d.getFullYear();
        state.month = d.getMonth() + 1;
        state.selectedDate = todayISO();
        refresh();
    }

    function pressRow(key, label, onPress, children, extra) {
        const props = {
            key: key,
            role: "button",
            label: label,
            h: 28,
            px: 10,
            radius: 6,
            center: true,
            hover: "surface-hover",
            press: "surface-press",
            hoverTransition: "instant",
            onPress: onPress,
        };
        if (extra) {
            for (const k of Object.keys(extra)) {
                props[k] = extra[k];
            }
        }
        return ui.row(props, children);
    }

    // Text pill group replacing ui.segmented: the segmented node is icon-only
    // (crates/opencode-plugin-runtime/src/ui_nodes.rs `segmented` draws each
    // item's 16pt icon; `label` is only its accessible name/tooltip), so items
    // without an icon render the fallback folder glyph and text never shows.
    // Pills render the label text and pick by id, same as segmented onChange.
    function segPills(key, value, items, onPick) {
        return ui.row(
            { key: key, gap: 4, align: "center" },
            items.map((it) => {
                const on = it.id === value;
                return pressRow(key + "-" + it.id, it.label, () => onPick(it.id), [
                    ui.text(it.label, { size: 11, lineHeight: 16, color: "text-base" }),
                ], on ? { h: 26, px: 8, fill: "surface-2" } : { h: 26, px: 8 });
            }),
        );
    }

    function monthLabel() {
        const name = intlText(new Date(Date.UTC(state.year, state.month - 1, 1)), { month: "long" }) || MONTHS_LONG[state.month - 1];
        return name + " " + state.year;
    }

    function weekdayLabels() {
        const ws = weekStart();
        const labels = [];
        for (let i = 0; i < 7; i++) {
            labels.push(weekdayShort((ws + i) % 7));
        }
        return labels;
    }

    function render(view) {
        fetchItems(false);
        const look = `${localeId()}:${String(view.dark)}`;
        const itemsVer = state.items
            .map((i) => [i.id, i.status, i.cron || "", i.at || "", i.nextDueAt || ""].join(":"))
            .join("|");
        const edVer = edEditors.map((e) => { try { return e.Version(); } catch { return 0; } }).join(",");
        const version = `${state.year}-${state.month}:${state.selectedDate}:${state.selectedItemId || ""}:${state.loading}:${state.error}:${weekStart()}:${changed.Version()}:${itemsVer}:${look}:${state.editorActive}:${state.edFreq}:${(state.edWeekdays || []).join(",")}:${state.edDeliver}:${state.edError || ""}:${state.edSaving}:${editorSide()}:${edVer}`;
        return view.Memo("calendar-main", version, () => {
            const today = todayISO();
            const cells = core.monthGrid(state.year, state.month, weekStart());
            const gridStart = cells[0].date;
            const gridEnd = cells[cells.length - 1].date;
            const dotsByDate = {};
            for (const item of state.items) {
                for (const d of itemDates(item, gridStart, gridEnd)) {
                    if (!dotsByDate[d]) {
                        dotsByDate[d] = [];
                    }
                    dotsByDate[d].push(item);
                }
            }

            const header = ui.row({ key: "cal-header", w: "full", align: "center", gap: 8, px: 12, py: 8 }, [
                pressRow("cal-prev", "", () => stepMonth(-1), [
                    ui.icon("chevron-left", { size: 16, color: "icon-weak" }),
                ]),
                ui.row({ grow: 1, center: true }, [
                    ui.text(monthLabel(), { size: 14, weight: "medium", lineHeight: 20, color: "text-base" }),
                ]),
                pressRow("cal-next", "", () => stepMonth(1), [
                    ui.icon("chevron-right", { size: 16, color: "icon-weak" }),
                ]),
                pressRow("cal-today", I18n.T("calendar.today"), () => goToday(), [
                    ui.text(I18n.T("calendar.today"), { size: 13, weight: "medium", lineHeight: 20, color: "text-base" }),
                ]),
            ]);

            const weekdayRow = ui.row(
                { key: "cal-weekdays", w: "full", px: 4 },
                weekdayLabels().map((label, i) =>
                    ui.col({ key: `cal-wd-${i}`, grow: 1, align: "center" }, [
                        ui.text(label, { size: 11, lineHeight: 14, color: "text-muted" }),
                    ]),
                ),
            );

            const weeks = [];
            for (let r = 0; r < 6; r++) {
                const rowCells = cells.slice(r * 7, r * 7 + 7).map((cell) => {
                    const date = cell.date;
                    const dots = (dotsByDate[date] || []).slice(0, 3);
                    const selected = date === state.selectedDate;
                    const isToday = date === today;
                    const day = core.parseISODate(date);
                    const cellProps = {
                        key: `cal-day-${date}`,
                        role: "button",
                        label: date,
                        h: 44,
                        grow: 1,
                        center: true,
                        radius: 6,
                        hover: "surface-hover",
                        press: "surface-press",
                        hoverTransition: "instant",
                        onPress: () => {
                            state.selectedDate = date;
                            state.selectedItemId = null;
                            state.editorActive = true;
                            state.edError = null;
                            prefillDay(date);
                            refresh();
                        },
                    };
                    if (selected) {
                        cellProps.fill = "surface-2";
                    }
                    return ui.row(cellProps, [
                        ui.col({ align: "center", gap: 2 }, [
                            ui.text(String(day ? day.d : ""), {
                                size: 12,
                                lineHeight: 16,
                                weight: isToday || selected ? "medium" : "regular",
                                color: cell.inMonth ? "text-base" : "text-muted",
                            }),
                            ui.row(
                                { gap: 3, align: "center" },
                                dots.map((item, i) =>
                                    ui.text("●", { key: `cal-dot-${date}-${i}`, size: 6, lineHeight: 8, color: dotColor(item.status) }),
                                ),
                            ),
                        ]),
                    ]);
                });
                weeks.push(ui.row({ key: `cal-week-${r}`, w: "full", gap: 2 }, rowCells));
            }

            const body = [header, weekdayRow, ...weeks];

            if (state.error) {
                body.push(
                    ui.col({ key: "cal-error", w: "full", align: "center", gap: 8, px: 16, py: 12 }, [
                        ui.text(I18n.T("calendar.error"), { size: 13, lineHeight: 20, color: "text-muted", wrap: true }),
                        pressRow(
                            "cal-retry",
                            I18n.T("calendar.retry"),
                            () => fetchItems(true),
                            [ui.text(I18n.T("calendar.retry"), { size: 13, weight: "medium", lineHeight: 20, color: "text-base" })],
                            { fill: "surface-2" },
                        ),
                    ]),
                );
            } else if (!state.loading && state.items.length === 0) {
                body.push(
                    ui.text(I18n.T("calendar.empty"), {
                        key: "cal-empty",
                        size: 13,
                        lineHeight: 20,
                        color: "text-muted",
                        wrap: true,
                        px: 16,
                        py: 12,
                    }),
                );
            } else {
                const upTo = core.addDays(today, 60);
                const occ = [];
                for (const item of state.items) {
                    for (const d of itemDates(item, today, upTo)) {
                        occ.push({ date: d, time: occTime(item), item: item });
                    }
                }
                occ.sort((a, b) => {
                    if (a.date !== b.date) {
                        return a.date < b.date ? -1 : 1;
                    }
                    if (a.time !== b.time) {
                        return a.time < b.time ? -1 : 1;
                    }
                    return 0;
                });
                body.push(
                    ui.text(I18n.T("calendar.upcoming.title"), {
                        key: "cal-upcoming-title",
                        size: 12,
                        weight: "medium",
                        lineHeight: 16,
                        color: "text-weak",
                        px: 16,
                        pt: 12,
                        pb: 4,
                    }),
                );
                for (const o of occ.slice(0, 8)) {
                    const p = core.parseISODate(o.date);
                    const dayLabel = p ? monthDayShort(p) : o.date;
                    const text = `${dayLabel} · ${o.time} · ${o.item.title}`;
                    const itemId = o.item.id;
                    const occDate = o.date;
                    const rowProps = {
                        key: `cal-up-${itemId}-${occDate}`,
                        w: "full",
                        role: "button",
                        label: text,
                        h: 28,
                        px: 16,
                        align: "center",
                        radius: 6,
                        hover: "surface-hover",
                        press: "surface-press",
                        hoverTransition: "instant",
                        onPress: () => {
                            state.selectedDate = occDate;
                            state.selectedItemId = itemId;
                            const it = state.items.find((i) => i.id === itemId);
                            if (it) {
                                loadItemIntoEditor(it);
                            }
                            state.editorActive = true;
                            refresh();
                        },
                    };
                    if (state.selectedItemId === itemId) {
                        rowProps.fill = "surface-2";
                    }
                    body.push(
                        ui.row(rowProps, [
                            ui.text(text, {
                                size: 13,
                                lineHeight: 20,
                                color: "text-base",
                                fadeOut: true,
                                shrink: true,
                                minW: 0,
                            }),
                        ]),
                    );
                }
            }

            body.push(settingsRow());
            const monthCol = ui.col({ key: "cal-month-col", w: 300, minW: 300, shrink: false, grow: 1 }, body);
            const editorCol = renderEditor();
            if (editorSide() === "below") {
                return ui.col({ key: "calendar-panel", w: "full", h: "full", align: "start", gap: 12 }, [monthCol, editorCol]);
            }
            const cols = editorSide() === "left" ? [editorCol, monthCol] : [monthCol, editorCol];
            return ui.row({ key: "calendar-panel", w: "full", h: "full", align: "start", gap: 12 }, cols);
        });
    }

    ctx.AddPanel({
        id: "calendar",
        title: I18n.T("calendar.title"),
        icon: "grid-plus",
        // PanelSpec.width/wide are valid (api.md PanelSpec) but not reliably
        // honoured for the side pane; kept for right/left, default "below" fits.
        width: 680,
        wide: true,
        render: (view) => render(view),
    });
});
