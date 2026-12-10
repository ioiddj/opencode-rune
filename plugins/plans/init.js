// Plans plugin: persisted plans/tasks, explicit lifecycle machine, MCP tools,
// side-region board panel, deterministic session observer, settings page.

const plugin = require("@opencode/plugin");
const ui = require("@opencode/ui");

const STATES = ["pending", "running", "paused", "needs_review", "error", "cancelled", "completed", "archived"];
const HISTORY_CAP = 20;

function clone(value) {
    return value == null ? value : JSON.parse(JSON.stringify(value));
}
function nowMs(system) {
    try { const n = system && system.Now ? system.Now() : 0; if (n) return n; } catch (e) { /* fall through */ }
    return Date.now();
}
function defaultData() {
    return {
        plans: [],
        tasks: [],
        config: { observer: true, tripwires: { stepFailed: true, shellFailed: false }, llmSummary: false },
    };
}
function normalize(raw) {
    const d = defaultData();
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) return d;
    if (Array.isArray(raw.plans)) d.plans = raw.plans;
    if (Array.isArray(raw.tasks)) d.tasks = raw.tasks;
    if (raw.config && typeof raw.config === "object") {
        d.config.observer = raw.config.observer !== false;
        const tw = raw.config.tripwires && typeof raw.config.tripwires === "object" ? raw.config.tripwires : {};
        d.config.tripwires.stepFailed = tw.stepFailed !== false;
        d.config.tripwires.shellFailed = tw.shellFailed === true;
        d.config.llmSummary = raw.config.llmSummary === true;
    }
    return d;
}

// Pure lifecycle machine: step(task, event) -> { task, error }.
// Never mutates input; illegal transitions return an error string and the original task.
function stepTask(task, event, system) {
    const at = nowMs(system);
    const ev = event && event.type ? String(event.type) : "";
    const from = task.state;
    const illegal = "illegal transition: " + ev + " from " + from;
    let to = null;
    let isProgress = false;
    if (ev === "start" && from === "pending") to = "running";
    else if (ev === "pause" && from === "running") to = "paused";
    else if (ev === "resume" && from === "paused") to = "running";
    else if (ev === "cancel" && (from === "pending" || from === "running" || from === "paused")) to = "cancelled";
    else if (ev === "fail" && (from === "pending" || from === "running" || from === "paused" || from === "needs_review")) to = "error";
    else if (ev === "review" && (from === "running" || from === "paused")) to = "needs_review";
    else if (ev === "approve" && from === "needs_review") to = "completed";
    else if (ev === "complete" && from === "running") to = "completed";
    else if (ev === "archive") to = "archived";
    else if (ev === "progress" && (from === "pending" || from === "running" || from === "paused" || from === "needs_review")) {
        isProgress = true; to = from;
    }
    if (to == null) return { task: task, error: illegal };
    const next = clone(task);
    next.state = to;
    next.updatedAt = at;
    if (isProgress) {
        if (typeof event.percent === "number" && isFinite(event.percent)) next.percent = event.percent;
        if (typeof event.etaMs === "number" && isFinite(event.etaMs)) next.etaMs = event.etaMs;
    }
    if (ev === "fail") {
        next.tombstone = {
            message: typeof event.message === "string" && event.message ? event.message : "failed",
            stack: typeof event.stack === "string" && event.stack ? event.stack : null,
            logRefs: Array.isArray(event.logRefs) ? event.logRefs.slice() : [],
            at: at,
            isError: true,
        };
    }
    const hist = { at: at, event: ev };
    if (typeof event.message === "string" && event.message) hist.message = event.message;
    next.history = Array.isArray(next.history) ? next.history : [];
    next.history.push(hist);
    if (next.history.length > HISTORY_CAP) next.history = next.history.slice(next.history.length - HISTORY_CAP);
    return { task: next, error: null };
}

// Deterministic per-plan rollup. Denominator excludes archived tasks.
// etaMs = sum of etaMs over pending/running/paused/needs_review tasks (missing = 0);
// etaMax = max single etaMs over the same set (0 when none).
function summarize(data, plan) {
    const tasks = data.tasks.filter((t) => t.planId === plan.id);
    const active = tasks.filter((t) => t.state !== "archived");
    const completed = active.filter((t) => t.state === "completed").length;
    const percent = active.length === 0 ? 0 : Math.round((completed / active.length) * 10000) / 10000;
    const nextTaskObj = tasks.find((t) => t.state === "pending" || t.state === "running") || null;
    const queue = tasks.filter((t) => t.state === "pending").map((t) => t.title);
    const etaSet = tasks.filter((t) => t.state === "pending" || t.state === "running" || t.state === "paused" || t.state === "needs_review");
    let etaMs = 0; let etaMax = 0;
    for (const t of etaSet) {
        const v = typeof t.etaMs === "number" && isFinite(t.etaMs) ? t.etaMs : 0;
        etaMs += v; if (v > etaMax) etaMax = v;
    }
    return {
        planId: plan.id,
        title: plan.title,
        percent: percent,
        completed: completed,
        total: active.length,
        nextTask: nextTaskObj ? nextTaskObj.title : null,
        nextTaskId: nextTaskObj ? nextTaskObj.id : null,
        queue: queue,
        etaMs: etaMs,
        etaMax: etaMax,
    };
}

// Calendar item mapping for kind "task" (calendar lib/core.js generalizes
// automation/event/task/ticket; calendar init.js itemDates() lands items on
// cron | at | nextDueAt). Deterministic due date: base = updatedAt for
// running/paused/needs_review/error, else createdAt, plus etaMs when set and
// the task is not completed. Cancelled/archived tasks are excluded; completed
// tasks stay with status "done" so the dot lands on their completion date.
function calendarItemsOf(data) {
    const out = [];
    for (const t of data.tasks) {
        if (!t || t.state === "cancelled" || t.state === "archived") continue;
        const live = t.state === "running" || t.state === "paused" || t.state === "needs_review" || t.state === "error";
        const base = live ? t.updatedAt : t.createdAt;
        if (typeof base !== "number" || !isFinite(base)) continue;
        const eta = t.state !== "completed" && typeof t.etaMs === "number" && isFinite(t.etaMs) && t.etaMs > 0 ? t.etaMs : 0;
        const due = new Date(base + eta);
        if (isNaN(due.getTime())) continue;
        const iso = due.toISOString();
        const status = t.state === "paused" ? "paused" : t.state === "completed" ? "done" : t.state === "error" ? "error" : "active";
        out.push({
            id: String(t.id),
            kind: "task",
            title: t.title || String(t.id),
            status: status,
            state: t.state,
            cron: null,
            at: iso,
            nextDueAt: iso,
            expiresAtMs: null,
            tz: null,
            prompt: null,
            planId: t.planId || null,
            linkedSessionId: t.linkedSessionId || null,
            percent: typeof t.percent === "number" ? t.percent : null,
            raw: t,
        });
    }
    return out;
}

module.exports = plugin.defineWindow((ctx) => {
    const Store = ctx.GetService("Store");
    const Server = ctx.GetService("Server");
    const Process = ctx.GetService("Process");
    const System = ctx.GetService("System");
    const store = Store.Value("data", defaultData());
    const changed = ctx.CreateSignal();
    let selectedPlanId = null;
    let panelHandle = null;
    let seq = 0;

    function load() { return normalize(clone(store.Get())); }
    function save(data) {
        store.Set(normalize(data));
        changed.Fire();
        if (panelHandle && typeof panelHandle.Refresh === "function") {
            try { panelHandle.Refresh(); } catch (e) { /* signal redraw suffices */ }
        }
    }
    function newId(prefix) {
        seq += 1;
        let rand = "";
        try { rand = System && System.RandomId ? String(System.RandomId()).slice(0, 8) : ""; } catch (e) { rand = ""; }
        return prefix + "-" + nowMs(System) + "-" + seq + (rand ? "-" + rand : "");
    }
    function configOf(data) { return normalize(data).config; }

    // ---- NDJSON progress line (observer only). Line travels on stdin; the shell
    // script is a constant with no interpolated data. ----
    function appendProgressLine(obj) {
        let line = "";
        try { line = JSON.stringify(obj) + "\n"; } catch (e) { return; }
        const script = 'd=${XDG_RUNTIME_DIR:-/tmp}; mkdir -p "$d/opencode-rune"; cat >> "$d/opencode-rune/progress.jsonl"';
        try {
            task.spawn(async () => {
                try {
                    await Process.RunAsync({ program: "/bin/sh", args: ["-c", script], stdin: line, timeout: 10 });
                } catch (e) { /* observer is best-effort; store remains source of truth */ }
            });
        } catch (e) { /* no task runtime: skip */ }
    }

    function emitProgress(data, task, sessionId) {
        const plan = data.plans.find((p) => p.id === task.planId) || null;
        const s = plan ? summarize(data, plan) : null;
        appendProgressLine({
            v: 2,
            type: "progress",
            run: sessionId,
            task: task.id,
            status: task.state,
            percent: s ? s.percent : null,
            nextTask: s ? s.nextTask : null,
            queue: s ? s.queue : [],
            etaMs: s ? s.etaMs : (typeof task.etaMs === "number" ? task.etaMs : null),
            summary: s ? s.title + ": " + Math.round(s.percent * 100) + "% (" + s.completed + "/" + s.total + ")" : null,
        });
    }

    function applyTransition(data, taskId, event) {
        const idx = data.tasks.findIndex((t) => t.id === taskId);
        if (idx < 0) return { error: "task not found: " + taskId, task: null };
        const res = stepTask(data.tasks[idx], event, System);
        if (res.error) return { error: res.error, task: data.tasks[idx] };
        data.tasks[idx] = res.task;
        return { error: null, task: res.task };
    }

    // ---- Panel ----
    function formatEta(ms) {
        if (typeof ms !== "number" || !isFinite(ms)) return "";
        if (ms < 60000) return Math.round(ms / 1000) + "s";
        if (ms < 3600000) return Math.round(ms / 60000) + "m";
        return (Math.round((ms / 3600000) * 10) / 10) + "h";
    }
    function taskCard(task) {
        const kids = [
            ui.row({ key: "card-top-" + task.id, gap: 6, align: "center" }, [
                ui.text(task.title || task.id, { key: "card-title-" + task.id, size: 13, weight: "medium", lineHeight: 18, color: "text-base", wrap: true }),
                ui.badge({ key: "card-state-" + task.id, text: task.state }),
                ...(typeof task.etaMs === "number" && task.etaMs ? [ui.text(formatEta(task.etaMs), { key: "card-eta-" + task.id, size: 11, lineHeight: 14, color: "text-muted" })] : []),
            ]),
        ];
        if (task.detail) kids.push(ui.text(task.detail, { key: "card-detail-" + task.id, size: 12, lineHeight: 16, color: "text-muted", wrap: true }));
        if (task.state === "error" && task.tombstone) {
            kids.push(ui.text(task.tombstone.message || "failed", { key: "card-err-" + task.id, size: 12, lineHeight: 16, color: "status-danger", wrap: true }));
            if (task.tombstone.stack) kids.push(ui.text(task.tombstone.stack, { key: "card-stack-" + task.id, size: 11, lineHeight: 14, color: "text-muted", wrap: true }));
        }
        return ui.col({ key: "card-" + task.id, gap: 4, pad: 8 }, kids);
    }
    function renderPanel(view, props) {
        const data = load();
        const version = String(store.Version()) + ":" + changed.Version() + ":" + (selectedPlanId || "");
        return view.Memo("plans-panel", version, () => {
            const kids = [];
            if (data.plans.length > 0) {
                const options = data.plans.map((p) => ({ value: p.id, label: p.title }));
                let current = selectedPlanId && data.plans.some((p) => p.id === selectedPlanId) ? selectedPlanId : data.plans[0].id;
                kids.push(ui.select({
                    key: "plan-selector",
                    label: "Plan",
                    value: current,
                    options: options,
                    onChange: (ev) => {
                        if (ev && typeof ev.value === "string") { selectedPlanId = ev.value; changed.Fire(); }
                    },
                }));
                const plan = data.plans.find((p) => p.id === current);
                const tasks = data.tasks.filter((t) => t.planId === plan.id);
                for (const state of STATES) {
                    const group = tasks.filter((t) => t.state === state);
                    if (group.length === 0) continue;
                    kids.push(ui.text(state, { key: "col-" + state, size: 12, weight: "medium", lineHeight: 16, color: "text-muted" }));
                    for (const t of group) kids.push(taskCard(t));
                }
                if (plan.markdown) kids.push(ui.markdown({ key: "plan-md-" + plan.id, source: plan.markdown, lineHeight: 20, w: "full" }));
            } else {
                kids.push(ui.text("No plans yet. Create one with plan_create.", { key: "plans-empty", size: 13, lineHeight: 18, color: "text-muted", wrap: true }));
            }
            return ui.col({ key: "plans-root", gap: 8, pad: 12, w: "full" }, kids);
        });
    }

    panelHandle = ctx.AddPanel({
        id: "board",
        title: "Plans",
        icon: "status",
        render: (view, props) => renderPanel(view, props),
    });

    // Redraw on store writes from any window/half.
    try {
        store.Changed.Connect(() => {
            changed.Fire();
            if (panelHandle && typeof panelHandle.Refresh === "function") {
                try { panelHandle.Refresh(); } catch (e) { /* ignore */ }
            }
        });
    } catch (e) { /* Changed optional */ }

    // Calendar provision: calendar owns "calendar.items.v1" (its init.js:550,
    // kinds:["automation"] only, and it never Use()s an items contract — its
    // items come from GET /api/experimental/automation). Contract ids must be
    // under the provider's own id (opencode.d.ts ContractsService), so plans
    // provides "plans.items.v1"; calendar-side consumption is the remaining
    // step (see integrator report). items() reads the store fresh on every
    // call and `changed` fires on every save(), so a consumer keying on
    // changed.Version() always re-reads current items.
    try {
        const Contracts = ctx.GetService("Contracts");
        if (Contracts != null) {
            Contracts.Provide("plans.items.v1", {
                kinds: ["task"],
                changed: changed,
                items() { return calendarItemsOf(load()); },
                version() { return String(store.Version()) + ":" + changed.Version(); },
            });
        }
    } catch (e) { /* Contracts optional in this host half */ }

    // ---- MCP tools ----
    const str = (desc) => ({ type: "string", description: desc });
    ctx.AddMcpTool({
        name: "plan_create",
        description: "Create a plan with an optional markdown body. Returns the created plan.",
        inputSchema: { type: "object", properties: { title: str("Plan title (required)"), markdown: str("Optional markdown body") }, required: ["title"], additionalProperties: false },
        call(args) {
            if (!args || typeof args.title !== "string" || !args.title.trim()) throw new Error("plan_create requires a non-empty title");
            const data = load();
            const plan = { id: newId("plan"), title: args.title, markdown: typeof args.markdown === "string" ? args.markdown : "", createdAt: nowMs(System) };
            data.plans.push(plan);
            save(data);
            return { plan: plan };
        },
    });
    ctx.AddMcpTool({
        name: "plan_list",
        description: "List all plans with per-plan task counts and percent complete.",
        inputSchema: { type: "object", properties: {}, additionalProperties: false },
        call() {
            const data = load();
            return { plans: data.plans.map((p) => { const s = summarize(data, p); return { id: p.id, title: p.title, createdAt: p.createdAt, percent: s.percent, completed: s.completed, total: s.total, taskCount: data.tasks.filter((t) => t.planId === p.id).length }; }) };
        },
    });
    ctx.AddMcpTool({
        name: "plan_task_add",
        description: "Add a pending task to a plan. Returns the created task.",
        inputSchema: {
            type: "object",
            properties: {
                planId: str("Plan id (required)"),
                title: str("Task title (required)"),
                detail: str("Optional detail"),
                linkedSessionId: str("Optional session id the observer watches"),
                etaMs: { type: "number", description: "Optional ETA in milliseconds" },
            },
            required: ["planId", "title"], additionalProperties: false,
        },
        call(args) {
            if (!args || typeof args.planId !== "string" || typeof args.title !== "string" || !args.title.trim()) throw new Error("plan_task_add requires planId and title");
            const data = load();
            if (!data.plans.some((p) => p.id === args.planId)) throw new Error("plan not found: " + args.planId);
            const at = nowMs(System);
            const task = {
                id: newId("task"), planId: args.planId, title: args.title,
                detail: typeof args.detail === "string" ? args.detail : "",
                state: "pending", createdAt: at, updatedAt: at,
                etaMs: typeof args.etaMs === "number" && isFinite(args.etaMs) ? args.etaMs : null,
                linkedSessionId: typeof args.linkedSessionId === "string" && args.linkedSessionId ? args.linkedSessionId : null,
                tombstone: null, history: [], percent: null,
            };
            data.tasks.push(task);
            save(data);
            return { task: task };
        },
    });
    ctx.AddMcpTool({
        name: "plan_task_transition",
        description: "Apply a lifecycle event to a task: start, pause, resume, cancel, fail, review, approve, complete, archive, progress. Illegal transitions return an error string and do not mutate. fail stores a tombstone from message/stack/logRefs.",
        inputSchema: {
            type: "object",
            properties: {
                taskId: str("Task id (required)"),
                event: { type: "string", enum: ["start", "pause", "resume", "cancel", "fail", "review", "approve", "complete", "archive", "progress"], description: "Lifecycle event (required)" },
                message: str("Optional message (progress/fail)"),
                stack: str("Optional stack text stored on fail"),
                logRefs: { type: "array", items: { type: "string" }, description: "Optional log references stored on fail" },
                percent: { type: "number", description: "For progress: percent value" },
                etaMs: { type: "number", description: "For progress: ETA milliseconds" },
            },
            required: ["taskId", "event"], additionalProperties: false,
        },
        call(args) {
            if (!args || typeof args.taskId !== "string" || typeof args.event !== "string") throw new Error("plan_task_transition requires taskId and event");
            const data = load();
            const event = { type: args.event, message: typeof args.message === "string" ? args.message : undefined, stack: typeof args.stack === "string" ? args.stack : undefined, logRefs: Array.isArray(args.logRefs) ? args.logRefs : undefined, percent: args.percent, etaMs: args.etaMs };
            const res = applyTransition(data, args.taskId, event);
            if (res.error) return { task: res.task, error: res.error };
            save(data);
            return { task: res.task };
        },
    });
    ctx.AddMcpTool({
        name: "plan_status",
        description: "Per-plan status: percent=completed/(total-archived) (0 when denominator 0), nextTask=first pending/running task title or null, queue=pending titles in order, etaMs=sum and etaMax=max over pending/running/paused/needs_review tasks. With planId returns one plan; without, all plans.",
        inputSchema: { type: "object", properties: { planId: str("Optional plan id") }, additionalProperties: false },
        call(args) {
            const data = load();
            if (args && typeof args.planId === "string" && args.planId) {
                const plan = data.plans.find((p) => p.id === args.planId);
                if (!plan) throw new Error("plan not found: " + args.planId);
                return summarize(data, plan);
            }
            return { plans: data.plans.map((p) => summarize(data, p)) };
        },
    });

    // ---- Deterministic observer ----
    function eventSessionId(event) {
        const payload = event && event.data && typeof event.data === "object" ? event.data : {};
        const data = payload.sessionID == null && payload.data && typeof payload.data === "object" ? payload.data : payload;
        return data.sessionID || data.sessionId || data.session_id || null;
    }
    function eventText(event) {
        const payload = event && event.data && typeof event.data === "object" ? event.data : {};
        const data = payload.sessionID == null && payload.data && typeof payload.data === "object" ? payload.data : payload;
        const parts = [String(event && event.type || ""), String(data.status || ""), String(data.state || ""), String(data.phase || "")];
        return parts.join(" ").toLowerCase();
    }
    function eventMessage(event) {
        const payload = event && event.data && typeof event.data === "object" ? event.data : {};
        const data = payload.sessionID == null && payload.data && typeof payload.data === "object" ? payload.data : payload;
        const m = data.error || data.message || data.reason;
        return typeof m === "string" && m ? m : (event && event.type ? String(event.type) : "failed");
    }
    function handleServerEvent(event, kind) {
        const data0 = load();
        const cfg = configOf(data0);
        if (!cfg.observer) return;
        const sessionId = eventSessionId(event);
        if (!sessionId) return;
        const text = eventText(event);
        const failed = text.indexOf("fail") >= 0 || text.indexOf("error") >= 0;
        const started = text.indexOf("started") >= 0 || text.indexOf("running") >= 0 || text.indexOf("start") >= 0;
        let ev = null;
        if (failed) {
            if (kind === "step" && !cfg.tripwires.stepFailed) return;
            if (kind === "shell" && !cfg.tripwires.shellFailed) return;
            ev = { type: "fail", message: eventMessage(event), stack: null, logRefs: [sessionId] };
        } else if (started) {
            ev = { type: "start" };
        } else {
            return;
        }
        const data = load();
        let changedAny = false;
        const affected = [];
        for (const t of data.tasks.slice()) {
            if (t.linkedSessionId !== sessionId) continue;
            if (ev.type === "start" && t.state !== "pending") continue;
            const res = applyTransition(data, t.id, ev);
            if (!res.error && res.task) { changedAny = true; affected.push(res.task); }
        }
        if (!changedAny) return;
        save(data);
        for (const t of affected) emitProgress(load(), t, sessionId);
    }
    try {
        Server.OnEvent("session.step.").Connect((event) => handleServerEvent(event, "step"));
        Server.OnEvent("session.shell.").Connect((event) => handleServerEvent(event, "shell"));
    } catch (e) { /* observer unavailable in this host half */ }

    // ---- Settings page ----
    function setConfig(mut) {
        const data = load();
        mut(data.config);
        save(data);
    }
    ctx.AddSettingsPage({
        id: "plans",
        title: "Plans",
        description: "Task observer and failure tripwires",
        entries: [
            { id: "plans-observer", title: "Session observer" },
            { id: "plans-step-failed", title: "Step failed tripwire" },
            { id: "plans-shell-failed", title: "Shell failed tripwire" },
        ],
        render(view, props) {
            const cfg = configOf(load());
            const version = String(store.Version()) + ":" + changed.Version();
            return view.Memo("plans-settings", version, () => ui.settingsList({ key: "plans-settings-list", title: "Plans" }, [
                ui.settingsRow({ id: "plans-observer", title: "Session observer", description: "Watch linked sessions and advance tasks deterministically" },
                    ui.switch({ key: "plans-observer-switch", label: "Session observer", checked: cfg.observer === true,
                        onChange: (e) => setConfig((c) => { c.observer = e.checked === true; }) })),
                ui.settingsRow({ id: "plans-step-failed", title: "Step failed tripwire", description: "Mark linked tasks error when a session step fails" },
                    ui.switch({ key: "plans-step-failed-switch", label: "Step failed tripwire", checked: cfg.tripwires.stepFailed === true,
                        onChange: (e) => setConfig((c) => { c.tripwires.stepFailed = e.checked === true; }) })),
                ui.settingsRow({ id: "plans-shell-failed", title: "Shell failed tripwire", description: "Mark linked tasks error when a session shell command fails" },
                    ui.switch({ key: "plans-shell-failed-switch", label: "Shell failed tripwire", checked: cfg.tripwires.shellFailed === true,
                        onChange: (e) => setConfig((c) => { c.tripwires.shellFailed = e.checked === true; }) })),
            ]));
        },
    });
});
