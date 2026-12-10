// ctx-tools — agent-facing context management over Server.RequestAsync.
// Digest-first: breakdown never returns full bodies or any system-prompt text
// (system prompt is server-assembled and not client-visible by design).
// Token numbers are labeled: exact* only from server-reported step tokens,
// estTokens are chars/4 estimates. All tools return {error} instead of throwing.
"use strict";

const plugin = require("@opencode/plugin");

const MAX_MESSAGES = 400;
const PAGE = 50;
const MAX_PRUNE = 50;
const FETCH_DEFAULT = 1200;
const FETCH_MAX = 2000;
const PREVIEW_MAX = 160;
const BRIEF_MAX = 6000;
const RESIDUAL = "system+tools+media (server-assembled, not client-visible)";

function hash8(s) {
    let h = 5381;
    const str = String(s == null ? "" : s);
    for (let i = 0; i < str.length; i++) h = (((h << 5) + h) + str.charCodeAt(i)) >>> 0;
    return ("00000000" + h.toString(16)).slice(-8);
}

const num = (v, fb) => (typeof v === "number" && Number.isFinite(v) ? v : fb);
const str = (v) => (typeof v === "string" ? v : "");
const enc = (s) => encodeURIComponent(String(s));
const estTok = (chars) => (chars > 0 ? Math.ceil(chars / 4) : 0);

function toolInputText(p) {
    const st = p && p.state && typeof p.state === "object" ? p.state : null;
    const inp = st && st.input !== undefined ? st.input : p.input;
    if (inp == null) return "";
    return typeof inp === "string" ? inp : JSON.stringify(inp);
}

function toolOutputText(p) {
    const st = p && p.state && typeof p.state === "object" ? p.state : null;
    if (!st) return "";
    if (typeof st.output === "string") return st.output;
    if (Array.isArray(st.content)) {
        return st.content.filter((c) => c && c.type === "text").map((c) => str(c.text)).join("\n");
    }
    return "";
}

// Measurable text of one part (media data/uri fields deliberately excluded).
function partText(p) {
    if (!p || typeof p !== "object") return "";
    const t = p.type || "";
    if (t === "tool") return [toolInputText(p), toolOutputText(p)].filter(Boolean).join("\n");
    if (t === "compaction") return str(p.summary) || str(p.text);
    // System text is server-assembled and never client-visible; never echo it
    // into previews/fetch (segment still listed by kind, contributing 0 chars).
    if (t === "system") return "";
    return str(p.text);
}

function normalize(row) {
    const info = (row && typeof row === "object" && row.info && typeof row.info === "object") ? row.info : (row || {});
    const parts = Array.isArray(row && row.parts) ? row.parts
        : Array.isArray(row && row.content) ? row.content
        : Array.isArray(info.parts) ? info.parts : [];
    const role = str(info.role) || str(info.type) || str(row && row.role) || str(row && row.type) || "unknown";
    return {
        id: str(info.id) || str(row && row.id),
        role,
        type: str(info.type) || role,
        info,
        parts,
    };
}

function segmentOf(msg) {
    const kinds = [];
    let chars = 0;
    let firstText = "";
    for (const p of msg.parts) {
        const k = str(p && p.type) || "unknown";
        if (!kinds.includes(k)) kinds.push(k);
        const txt = partText(p);
        chars += txt.length;
        if (!firstText && txt) firstText = txt;
    }
    const preview = firstText.replace(/\s+/g, " ").trim().slice(0, PREVIEW_MAX);
    return {
        id: msg.id,
        role: msg.role,
        kinds,
        estTokens: estTok(chars),
        estTokensLabel: "estimated (chars/4 over text/tool-input/tool-output parts)",
        preview,
        hash8: hash8(msg.id + preview),
    };
}

function stepTokens(info) {
    const t = (info && (info.tokens || info.usage)) || null;
    if (!t || typeof t !== "object") return null;
    const cache = t.cache && typeof t.cache === "object" ? t.cache : {};
    const out = {
        input: num(t.input, 0),
        output: num(t.output, 0),
        reasoning: num(t.reasoning, 0),
        cacheRead: num(t.cacheRead, num(cache.read, 0)),
        cacheWrite: num(t.cacheWrite, num(cache.write, 0)),
    };
    return (out.input || out.output || out.reasoning || out.cacheRead || out.cacheWrite) ? out : null;
}

plugin.defineWindow((ctx) => {
    const Server = ctx.services.Server;

    async function req(method, path, body, timeout) {
        const res = await Server.RequestAsync(method, path, body == null ? null : body, { timeout: timeout || 30 });
        if (!res || !res.ok) throw new Error((res && res.error) || `${method} ${path} failed`);
        return res;
    }

    function dataOf(res) {
        if (res && res.json && typeof res.json === "object") {
            return res.json.data !== undefined ? res.json.data : res.json;
        }
        return null;
    }

    // Oldest->newest, paged like plugins/context/export.js; hard cap MAX_MESSAGES.
    async function fetchMessages(sid) {
        const rows = [];
        let cursor = null;
        let truncated = false;
        while (rows.length < MAX_MESSAGES) {
            const limit = Math.min(PAGE, MAX_MESSAGES - rows.length);
            const path = cursor
                ? `/api/session/${enc(sid)}/message?limit=${limit}&cursor=${enc(cursor)}`
                : `/api/session/${enc(sid)}/message?limit=${limit}&order=asc`;
            const res = await req("GET", path, null, 30);
            const data = dataOf(res);
            const page = Array.isArray(data) ? data : [];
            for (const row of page) {
                if (rows.length >= MAX_MESSAGES) { truncated = true; break; }
                rows.push(normalize(row));
            }
            const nxt = res.json && res.json.cursor && res.json.cursor.next;
            cursor = typeof nxt === "string" && nxt ? nxt : null;
            if (truncated || !cursor || page.length === 0) break;
            if (rows.length >= MAX_MESSAGES) { truncated = true; break; }
        }
        return { messages: rows, truncated };
    }

    function lastUserId(messages) {
        for (let i = messages.length - 1; i >= 0; i--) {
            if (messages[i].role === "user" || messages[i].type === "user") return messages[i].id;
        }
        return null;
    }

    function resolveTargets(messages, args) {
        const byId = new Map(messages.map((m) => [m.id, m]));
        if (Array.isArray(args.messageIds) && args.messageIds.length) {
            const ids = [...new Set(args.messageIds.filter((x) => typeof x === "string" && x))];
            return { ids, byId, notFound: ids.filter((id) => !byId.has(id)) };
        }
        if (typeof args.beforeId === "string" && args.beforeId) {
            const at = messages.findIndex((m) => m.id === args.beforeId);
            if (at === -1) return { ids: [], byId, notFound: [args.beforeId], badBefore: true };
            return { ids: messages.slice(0, at).map((m) => m.id), byId, notFound: [] };
        }
        return { ids: [], byId, notFound: [], empty: true };
    }

    function guardTargets(ids, messages) {
        const lastUser = lastUserId(messages);
        const refused = lastUser && ids.includes(lastUser) ? [lastUser] : [];
        return { targets: ids.filter((id) => id !== lastUser), refused, lastUser };
    }

    const okSid = (a) => a && typeof a.sessionId === "string" && a.sessionId ? a.sessionId : null;

    ctx.AddMcpTool({
        name: "context_breakdown",
        description: "Digest-only context breakdown for a session: one segment per message (id, role, part kinds, estimated tokens via chars/4, <=160 char preview, hash8). Includes server-reported exactLastStep tokens when present, estimatedSegmentsSum, and residualUnmeasured for server-assembled system/tools/media. Never includes system prompt text. Oldest->newest, hard cap 400 messages (truncated:true when more).",
        inputSchema: {
            type: "object",
            properties: { sessionId: { type: "string" } },
            required: ["sessionId"],
        },
        call: async (args) => {
            try {
                const sid = okSid(args);
                if (!sid) return { error: "sessionId (string) required" };
                const { messages, truncated } = await fetchMessages(sid);
                const segments = messages.map(segmentOf);
                const estimatedSegmentsSum = segments.reduce((a, s) => a + s.estTokens, 0);
                let exactLastStep = null;
                for (let i = messages.length - 1; i >= 0; i--) {
                    if (messages[i].role !== "assistant" && messages[i].type !== "assistant") continue;
                    exactLastStep = stepTokens(messages[i].info);
                    if (exactLastStep) break;
                }
                const compactionPoints = messages
                    .filter((m) => m.type === "compaction" || m.role === "compaction"
                        || m.parts.some((p) => p && (p.type === "compaction" || p.type === "summary")))
                    .map((m) => m.id);
                return {
                    sessionId: sid,
                    segments,
                    messageCount: messages.length,
                    truncated,
                    compactionPoints,
                    totals: {
                        exactLastStep,
                        exactLastStepLabel: exactLastStep ? "measured (server-reported step tokens)" : "unavailable (no assistant step tokens in fetched window)",
                        estimatedSegmentsSum,
                        estimatedSegmentsSumLabel: "estimated (chars/4; excludes system/tools/media)",
                        residualUnmeasured: RESIDUAL,
                        residualLabel: "unmeasured by design (not client-visible)",
                    },
                    estimator: "chars/4 over text/tool-input/tool-output part text (estimated, never measured)",
                };
            } catch (e) { return { error: String((e && e.message) || e) }; }
        },
    });

    ctx.AddMcpTool({
        name: "context_fetch",
        description: "Fetch one message segment's full text/tool inputs, paged by characters (limit <=2000/call, default 1200). Pass segmentId=message id; optional partId fetches a single part. Returns {text,nextOffset,totalChars}; nextOffset is null when done.",
        inputSchema: {
            type: "object",
            properties: {
                sessionId: { type: "string" },
                segmentId: { type: "string" },
                partId: { type: "string" },
                offset: { type: "integer" },
                limit: { type: "integer" },
            },
            required: ["sessionId", "segmentId"],
        },
        call: async (args) => {
            try {
                const sid = okSid(args);
                if (!sid) return { error: "sessionId (string) required" };
                if (!args || typeof args.segmentId !== "string" || !args.segmentId) return { error: "segmentId (message id, string) required" };
                const res = await req("GET", `/api/session/${enc(sid)}/message/${enc(args.segmentId)}`, null, 15);
                const msg = normalize(dataOf(res) || {});
                let parts = msg.parts;
                if (typeof args.partId === "string" && args.partId) {
                    parts = parts.filter((p) => p && p.id === args.partId);
                    if (!parts.length) return { error: `partId not found in segment: ${args.partId}` };
                }
                const full = parts.map((p) => {
                    const head = `[${str(p && p.id)} ${str(p && p.type)}${p && p.name ? ":" + p.name : ""}]`;
                    return `${head}\n${partText(p)}`;
                }).join("\n\n");
                const totalChars = full.length;
                const offset = Math.max(0, Math.min(num(args.offset, 0), totalChars));
                const limit = Math.max(1, Math.min(num(args.limit, FETCH_DEFAULT), FETCH_MAX));
                const text = full.slice(offset, offset + limit);
                const consumed = offset + text.length;
                return {
                    segmentId: args.segmentId,
                    partId: typeof args.partId === "string" && args.partId ? args.partId : null,
                    text,
                    nextOffset: consumed < totalChars ? consumed : null,
                    totalChars,
                };
            } catch (e) { return { error: String((e && e.message) || e) }; }
        },
    });

    ctx.AddMcpTool({
        name: "context_prune",
        description: "Delete messages from a session by DELETE /api/session/:id/message/:mid endpoints. Default dryRun=true returns wouldDelete, estTokensSaved (estimated chars/4) and confirmToken=hash8(sessionId+sorted ids), deleting nothing. Re-call with dryRun=false and that confirmToken to execute (sequential, cap 50/call, stops on first error). The most recent user message is always refused (listed in refused[]). Targets via messageIds or beforeId (all messages before it, exclusive).",
        inputSchema: {
            type: "object",
            properties: {
                sessionId: { type: "string" },
                messageIds: { type: "array", items: { type: "string" } },
                beforeId: { type: "string" },
                dryRun: { type: "boolean" },
                confirmToken: { type: "string" },
            },
            required: ["sessionId"],
        },
        call: async (args) => {
            try {
                const sid = okSid(args);
                if (!sid) return { error: "sessionId (string) required" };
                const { messages, truncated } = await fetchMessages(sid);
                const resolved = resolveTargets(messages, args || {});
                if (resolved.empty) return { error: "messageIds or beforeId required" };
                if (resolved.badBefore) return { error: `beforeId not found: ${args.beforeId}` };
                const { targets, refused, lastUser } = guardTargets(resolved.ids, messages);
                const estById = new Map(messages.map((m) => [m.id, segmentOf(m).estTokens]));
                const estTokensSaved = targets.reduce((a, id) => a + (estById.get(id) || 0), 0);
                const sorted = [...targets].sort();
                const confirmToken = hash8(sid + sorted.join(","));
                const base = {
                    sessionId: sid,
                    dryRun: args.dryRun !== false,
                    refused,
                    protectedLastUserId: lastUser,
                    notFound: resolved.notFound || [],
                    truncated,
                    estTokensSaved,
                    estTokensSavedLabel: "estimated (chars/4 over fetched parts)",
                };
                if (targets.length > MAX_PRUNE) {
                    return { ...base, error: `refusing ${targets.length} targets; cap is ${MAX_PRUNE}/call — batch the request`, count: targets.length };
                }
                if (args.dryRun !== false) {
                    return { ...base, wouldDelete: targets, confirmToken };
                }
                if (args.confirmToken !== confirmToken) {
                    return { ...base, error: "confirmToken mismatch — re-run with dryRun:true and pass its confirmToken", expectedConfirmToken: confirmToken, wouldDelete: targets };
                }
                const deleted = [];
                for (const id of targets) {
                    try {
                        await req("DELETE", `/api/session/${enc(sid)}/message/${enc(id)}`, null, 15);
                        deleted.push(id);
                    } catch (e) {
                        return {
                            ...base, dryRun: false, deleted,
                            error: `DELETE failed for ${id}: ${String((e && e.message) || e)}; stopped, ${targets.length - deleted.length - 1} not attempted`,
                            failedId: id,
                            remaining: targets.slice(deleted.length + 1),
                        };
                    }
                }
                return { ...base, dryRun: false, deleted, confirmToken };
            } catch (e) { return { error: String((e && e.message) || e) }; }
        },
    });

    ctx.AddMcpTool({
        name: "context_compact",
        description: "Ask the server to compact/summarize the session via POST /api/session/:id/compact (kit shape: optional client-minted {id}; this tool sends {} so the server mints ids — kit's empty branch). Returns {accepted:true} or {error}. Compaction itself is asynchronous server-side.",
        inputSchema: {
            type: "object",
            properties: { sessionId: { type: "string" } },
            required: ["sessionId"],
        },
        call: async (args) => {
            try {
                const sid = okSid(args);
                if (!sid) return { error: "sessionId (string) required" };
                await req("POST", `/api/session/${enc(sid)}/compact`, {}, 30);
                return { accepted: true, sessionId: sid };
            } catch (e) { return { error: String((e && e.message) || e) }; }
        },
    });

    ctx.AddMcpTool({
        name: "context_fork_triage",
        description: "Fork a session for triage: POST /api/session/:id/fork {before:beforeId}, optionally delete fork messages before pruneBeforeId (best-effort sequential, cap 50, failures reported), then POST a brief prompt (goal, evidenceIds, constraints, expected; includes a READ-ONLY line unless constraints say otherwise) into the fork via POST /api/session/:forkId/prompt {text}. Returns {forkId, pruned, pruneFailures, briefChars, promptDelivered, forkIsTaskChild:false} — forkIsTaskChild is false honestly: the fork route creates no parent linkage, so this is not a task child.",
        inputSchema: {
            type: "object",
            properties: {
                sessionId: { type: "string" },
                beforeId: { type: "string" },
                pruneBeforeId: { type: "string" },
                brief: {
                    type: "object",
                    properties: {
                        goal: { type: "string" },
                        evidenceIds: { type: "array", items: { type: "string" } },
                        constraints: { type: "string" },
                        expected: { type: "string" },
                    },
                    required: ["goal"],
                },
            },
            required: ["sessionId", "brief"],
        },
        call: async (args) => {
            try {
                const sid = okSid(args);
                if (!sid) return { error: "sessionId (string) required" };
                const brief = (args && args.brief) || {};
                if (typeof brief.goal !== "string" || !brief.goal.trim()) return { error: "brief.goal (non-empty string) required" };
                const forkBody = typeof args.beforeId === "string" && args.beforeId ? { before: args.beforeId } : {};
                const res = await req("POST", `/api/session/${enc(sid)}/fork`, forkBody, 30);
                const data = dataOf(res) || {};
                const forkId = str(data.id) || str(res.json && res.json.id);
                if (!forkId) return { error: "fork succeeded but no session id in reply" };

                const pruned = [];
                const pruneFailures = [];
                let pruneTruncated = false;
                if (typeof args.pruneBeforeId === "string" && args.pruneBeforeId) {
                    const { messages } = await fetchMessages(forkId);
                    const at = messages.findIndex((m) => m.id === args.pruneBeforeId);
                    if (at === -1) {
                        pruneFailures.push({ id: args.pruneBeforeId, error: "pruneBeforeId not found in fork (within fetched window)" });
                    } else {
                        let ids = messages.slice(0, at).map((m) => m.id);
                        if (ids.length > MAX_PRUNE) { pruneTruncated = true; ids = ids.slice(0, MAX_PRUNE); }
                        for (const id of ids) {
                            try {
                                await req("DELETE", `/api/session/${enc(forkId)}/message/${enc(id)}`, null, 15);
                                pruned.push(id);
                            } catch (e) {
                                pruneFailures.push({ id, error: String((e && e.message) || e) });
                            }
                        }
                    }
                }

                const constraints = str(brief.constraints);
                const allowsEdits = /modifications?\s+(allowed|permitted|ok)|not\s+read[- ]only|edits?\s+(allowed|permitted|ok)/i.test(constraints);
                const evidence = Array.isArray(brief.evidenceIds)
                    ? brief.evidenceIds.filter((x) => typeof x === "string" && x).slice(0, 50) : [];
                const lines = [];
                if (!allowsEdits) lines.push("READ-ONLY triage: do not modify files.");
                lines.push(`Goal: ${brief.goal.trim()}`);
                if (evidence.length) lines.push(`Evidence: ${evidence.join(", ")}`);
                if (constraints) lines.push(`Constraints: ${constraints}`);
                if (str(brief.expected)) lines.push(`Expected output: ${str(brief.expected)}`);
                const briefText = lines.join("\n").slice(0, BRIEF_MAX);

                let promptDelivered = false;
                let promptError = null;
                try {
                    await req("POST", `/api/session/${enc(forkId)}/prompt`, { text: briefText }, 30);
                    promptDelivered = true;
                } catch (e) { promptError = String((e && e.message) || e); }

                const out = {
                    forkId,
                    pruned,
                    pruneFailures,
                    pruneTruncated,
                    briefChars: briefText.length,
                    promptDelivered,
                    forkIsTaskChild: false,
                    forkIsTaskChildNote: "no parent linkage — fork is an independent session, not a task child",
                };
                if (promptError) out.error = `brief prompt failed: ${promptError}`;
                return out;
            } catch (e) { return { error: String((e && e.message) || e) }; }
        },
    });
});
