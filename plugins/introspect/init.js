// Introspect plugin: read-only self-introspection MCP tools so agents can
// peruse their own conversations/sessions (recover summaries, tool calls made,
// where work left off) via Code Mode (`rune_introspect_<tool>`) without bash.
// Window half only: AddMcpTool in a window half is the proven seam
// (plugins/plans/init.js, plugins/review/init.js; api.md McpToolSpec —
// window, app). All reads go through Server.RequestAsync GETs against the
// kit session endpoints (crates/opencode-kit: session_ops.rs,
// client/worker.rs SESSION_INDEX_PATH), following plugins/context/export.js.
// Every tool is bounded and returns {error: "..."} instead of throwing;
// payload fields that are absent are omitted, never invented.

const plugin = require("@opencode/plugin");

const CAPS = {
    sessions: 50,
    messages: 80,
    toolCalls: 100,
    summaryChars: 8000,
    textPreviewChars: 500,
    outputPreviewChars: 300,
    pathValueChars: 500,
};
const PATH_KEY = /path|file/i;

function str(desc) {
    return { type: "string", description: desc };
}
function intArg(desc, minimum, maximum) {
    return { type: "integer", minimum: minimum, maximum: maximum, description: desc };
}
// Optional server routing: options.server defaults to the window's active
// (routed) server when omitted (api.md ServerRequestOptions).
function serverProp() {
    return str("Optional server key (ServerInfo.key, 'local' for the app's own server). Defaults to the current/routed server.");
}

function clampLimit(value, fallback, cap) {
    const n = typeof value === "number" && isFinite(value) ? Math.floor(value) : fallback;
    return Math.max(1, Math.min(cap, n));
}
function truncate(text, cap) {
    const s = typeof text === "string" ? text : String(text == null ? "" : text);
    return s.length <= cap ? s : s.slice(0, cap) + "\u2026[truncated " + (s.length - cap) + " chars]";
}
function idString(value) {
    return typeof value === "string" && value !== "" ? value : null;
}
function numOrUndef(value) {
    return typeof value === "number" && isFinite(value) ? value : undefined;
}
function errText(e) {
    return e && e.message ? String(e.message) : String(e);
}

// A page answer is a bare array, {data:[...]}, or {items:[...]}; a single
// object answer is {data:{...}} or the object itself (res.json first, then
// a JSON.parse of res.text — context/export.js reads res.json/res.text).
function asList(payload) {
    if (Array.isArray(payload)) return payload;
    if (payload && typeof payload === "object") {
        if (Array.isArray(payload.data)) return payload.data;
        if (Array.isArray(payload.items)) return payload.items;
        if (Array.isArray(payload.sessions)) return payload.sessions;
        if (Array.isArray(payload.messages)) return payload.messages;
    }
    return null;
}
function asObject(payload) {
    if (payload && typeof payload === "object" && !Array.isArray(payload)) {
        if (payload.data && typeof payload.data === "object" && !Array.isArray(payload.data)) return payload.data;
        return payload;
    }
    return null;
}
function pageCursor(payload) {
    if (payload && typeof payload === "object" && payload.cursor && typeof payload.cursor.next === "string") {
        return payload.cursor.next;
    }
    return null;
}

// Message wire: {info:{id,role,type,time},parts:[...]} or a flat message
// carrying role/parts directly. Both shapes are accepted.
function msgInfo(msg) {
    if (!msg || typeof msg !== "object") return {};
    if (msg.info && typeof msg.info === "object") return msg.info;
    return msg;
}
function msgParts(msg) {
    if (!msg || typeof msg !== "object") return [];
    if (Array.isArray(msg.parts)) return msg.parts;
    const info = msg.info;
    if (info && Array.isArray(info.parts)) return info.parts;
    return [];
}
function msgText(msg) {
    let out = "";
    for (const part of msgParts(msg)) {
        if (part && part.type === "text" && typeof part.text === "string") {
            out += part.text;
            if (out.length > CAPS.summaryChars) break;
        }
    }
    if (out === "") {
        const info = msgInfo(msg);
        if (typeof info.text === "string") out = info.text;
    }
    return out;
}
// Tool part wire: {type:"tool", tool:<name>, state:{status,input,output,...}}.
function toolNameStatus(part) {
    const state = part && part.state && typeof part.state === "object" ? part.state : {};
    const name = (part && (part.tool || part.name)) || state.tool || "";
    const status = part && (part.status || state.status) || null;
    return { name: typeof name === "string" ? name : String(name || ""), status: typeof status === "string" ? status : null, state: state };
}
// String values of path/filePath-like keys only, walked from the tool input
// (depth- and count-bounded; never the input's other string values).
function collectPaths(value, out, depth) {
    if (!value || typeof value !== "object" || depth > 4 || out.length >= 20) return;
    if (Array.isArray(value)) {
        for (const item of value) collectPaths(item, out, depth + 1);
        return;
    }
    for (const key of Object.keys(value)) {
        const v = value[key];
        if (typeof v === "string" && PATH_KEY.test(key)) {
            out.push(truncate(v, CAPS.pathValueChars));
        } else if (v && typeof v === "object") {
            collectPaths(v, out, depth + 1);
        }
        if (out.length >= 20) return;
    }
}
function toolOutputPreview(state) {
    const out = state.output;
    if (typeof out === "string") return truncate(out, CAPS.outputPreviewChars);
    if (out != null) {
        try { return truncate(JSON.stringify(out), CAPS.outputPreviewChars); } catch (e) { /* fall through */ }
    }
    if (typeof state.error === "string") return truncate(state.error, CAPS.outputPreviewChars);
    return "";
}
// Session wire fields present in the payload are surfaced; absent = omitted.
// Summary counters appear flat (summary_additions/...) or nested (summary.*).
function sessionCore(s) {
    const time = s.time && typeof s.time === "object" ? s.time : {};
    const out = { id: s.id, title: s.title };
    const parentID = s.parentID != null ? s.parentID : s.parent;
    if (parentID != null) out.parentID = parentID;
    const updated = numOrUndef(s.updated != null ? s.updated : time.updated);
    const created = numOrUndef(s.created != null ? s.created : time.created);
    if (updated != null) out.updated = updated;
    if (created != null) out.created = created;
    const archived = s.archived != null ? s.archived : time.archived;
    if (archived != null) out.archived = archived;
    if (s.outcome != null) out.outcome = s.outcome;
    return out;
}
function sessionExtras(s) {
    const out = {};
    const summary = s.summary && typeof s.summary === "object" && !Array.isArray(s.summary) ? s.summary : null;
    const additions = s.summary_additions != null ? s.summary_additions : summary && summary.additions;
    const deletions = s.summary_deletions != null ? s.summary_deletions : summary && summary.deletions;
    const files = s.summary_files != null ? s.summary_files : summary && summary.files;
    const diffs = s.summary_diffs != null ? s.summary_diffs : summary && summary.diffs;
    if (additions != null) out.summary_additions = additions;
    if (deletions != null) out.summary_deletions = deletions;
    if (files != null) out.summary_files = files;
    if (diffs != null) out.summary_diffs = diffs;
    if (s.metadata != null) out.metadata = s.metadata;
    // revert: string boundary or {messageID, ...} object on the wire.
    if (typeof s.revert === "string") out.revert = s.revert;
    else if (s.revert && typeof s.revert === "object" && !Array.isArray(s.revert)) {
        const rid = s.revert.messageID != null ? s.revert.messageID : s.revert.messageId;
        out.revert = rid != null ? rid : s.revert;
    }
    const time = s.time && typeof s.time === "object" ? s.time : {};
    const busy = s.busy != null ? s.busy : time.busy;
    if (busy != null) out.busy = busy;
    return out;
}
// Latest compaction summary: a compaction message (info.type, or a
// type:"compaction" part) whose summary/text carries the compacted history
// (crates/opencode-kit/src/model/compaction.rs: summary, native.messages).
function latestCompaction(messages) {
    for (let i = messages.length - 1; i >= 0; i--) {
        const msg = messages[i];
        const info = msgInfo(msg);
        const candidates = [];
        if (info && (info.type === "compaction" || typeof info.summary === "string")) candidates.push(info);
        for (const part of msgParts(msg)) {
            if (part && (part.type === "compaction" || typeof part.summary === "string")) candidates.push(part);
        }
        for (const c of candidates) {
            const text = typeof c.summary === "string" && c.summary !== "" ? c.summary
                : typeof c.text === "string" && c.text !== "" ? c.text : "";
            const native = !!(c.native && c.native.messages != null);
            if (text !== "" || native) {
                return {
                    messageId: idString(info.id) || idString(c.id),
                    status: typeof c.status === "string" ? c.status : null,
                    manual: c.reason === "manual" || c.manual === true,
                    native: native,
                    summary: text === "" ? null : truncate(text, CAPS.summaryChars),
                };
            }
        }
    }
    return null;
}

module.exports = plugin.defineWindow((ctx) => {
    const Server = ctx.GetService("Server");

    function encode(id) {
        if (Server && typeof Server.EncodeUri === "function") return Server.EncodeUri(id);
        return encodeURIComponent(id);
    }
    function reqOptions(args) {
        const opts = { timeout: 60 };
        const server = args && idString(args.server);
        if (server) opts.server = server;
        return opts;
    }
    // One GET; returns {payload} or {error}. Never throws.
    async function getJson(args, path) {
        try {
            const res = await Server.RequestAsync("GET", path, null, reqOptions(args));
            if (!res || !res.ok) {
                const why = res && (res.error || ("HTTP " + res.status));
                return { error: "GET " + path + " failed: " + (why || "no response") };
            }
            let payload = res.json;
            if (payload == null && typeof res.text === "string" && res.text !== "") {
                try { payload = JSON.parse(res.text); } catch (e) { payload = null; }
            }
            if (payload == null) return { error: "GET " + path + " returned no JSON body" };
            return { payload: payload };
        } catch (e) {
            return { error: "GET " + path + " failed: " + errText(e) };
        }
    }
    async function getSession(args, sessionId) {
        const r = await getJson(args, "/api/session/" + encode(sessionId));
        if (r.error) return r;
        const s = asObject(r.payload);
        return s ? { session: s } : { error: "GET /api/session/" + sessionId + " returned no session object" };
    }
    // Newest-first page of messages; `before` is the cursor param the kit
    // paging uses (session_ops.rs: ?limit=&cursor= / ?limit=&order=desc).
    async function getMessages(args, sessionId, limit, before) {
        let path = "/api/session/" + encode(sessionId) + "/message?limit=" + limit + "&order=desc";
        if (before) path += "&cursor=" + encode(before);
        const r = await getJson(args, path);
        if (r.error) return r;
        const list = asList(r.payload);
        if (!list) return { error: "GET " + path + " returned no message list" };
        return { messages: list, cursor: pageCursor(r.payload) };
    }
    function requireSessionId(args) {
        const sid = args && idString(args.sessionId);
        return sid ? { sessionId: sid } : { error: "sessionId (non-empty string) is required" };
    }

    ctx.AddMcpTool({
        name: "sessions_list",
        description: "List sessions (roots when parentID is omitted), newest first: id, title, parentID, updated, plus archived/outcome when present. Read-only, limit capped at 50.",
        inputSchema: {
            type: "object",
            properties: {
                parentID: str("Optional parent session id; list its direct children. Omit for root sessions."),
                limit: intArg("Max sessions to return (default 20, hard cap 50).", 1, CAPS.sessions),
                server: serverProp(),
            },
            additionalProperties: false,
        },
        async call(args) {
            args = args || {};
            const limit = clampLimit(args.limit, 20, CAPS.sessions);
            const parent = args.parentID != null && args.parentID !== "" ? String(args.parentID) : "null";
            const path = "/api/session?parentID=" + encode(parent) + "&order=desc&limit=" + limit;
            const r = await getJson(args, path);
            if (r.error) return { error: r.error };
            const list = asList(r.payload);
            if (!list) return { error: "GET " + path + " returned no session list" };
            return { sessions: list.slice(0, limit).map((s) => (s && typeof s === "object" ? sessionCore(s) : s)) };
        },
    });

    ctx.AddMcpTool({
        name: "session_summary",
        description: "Latest compaction summary text (truncated to 8000 chars) plus session outcome/archived/metadata, summary_additions/deletions/files and revert boundary when the payload carries them. Absent fields are omitted, never invented.",
        inputSchema: {
            type: "object",
            properties: {
                sessionId: str("Session id (required)."),
                server: serverProp(),
            },
            required: ["sessionId"],
            additionalProperties: false,
        },
        async call(args) {
            const need = requireSessionId(args);
            if (need.error) return { error: need.error };
            const sid = need.sessionId;
            const sr = await getSession(args, sid);
            if (sr.error) return { error: sr.error };
            const out = Object.assign({ sessionId: sid }, sessionCore(sr.session), sessionExtras(sr.session));
            const mr = await getMessages(args, sid, CAPS.messages, null);
            if (mr.error) {
                out.summary = null;
                out.error = mr.error;
                return out;
            }
            out.summary = latestCompaction(mr.messages);
            if (out.summary != null && out.summary.native && out.summary.summary == null) {
                out.summaryNote = "native compaction: no summary text on the wire (native.messages instead)";
            }
            return out;
        },
    });

    ctx.AddMcpTool({
        name: "session_messages",
        description: "Paged newest-first message summaries: id, role, time, text preview (<=500 chars) and a per-message tool-call summary (name+status). Limit capped at 80; pass before=<cursor> to page older.",
        inputSchema: {
            type: "object",
            properties: {
                sessionId: str("Session id (required)."),
                limit: intArg("Max messages to return (default 20, hard cap 80).", 1, CAPS.messages),
                before: str("Optional cursor from a previous call's nextCursor, for the next older page."),
                server: serverProp(),
            },
            required: ["sessionId"],
            additionalProperties: false,
        },
        async call(args) {
            const need = requireSessionId(args);
            if (need.error) return { error: need.error };
            const limit = clampLimit(args && args.limit, 20, CAPS.messages);
            const before = args && idString(args.before);
            const mr = await getMessages(args, need.sessionId, limit, before);
            if (mr.error) return { error: mr.error };
            const messages = mr.messages.slice(0, limit).map((msg) => {
                const info = msgInfo(msg);
                const item = { id: info.id != null ? info.id : null };
                if (info.role != null) item.role = info.role;
                if (info.type != null) item.type = info.type;
                const time = info.time && typeof info.time === "object" ? info.time : null;
                if (time) {
                    if (time.created != null) item.created = time.created;
                    if (time.completed != null) item.completed = time.completed;
                }
                const text = msgText(msg);
                item.textPreview = text === "" ? "" : truncate(text, CAPS.textPreviewChars);
                const tools = [];
                for (const part of msgParts(msg)) {
                    if (part && part.type === "tool") {
                        const t = toolNameStatus(part);
                        tools.push({ name: t.name, status: t.status });
                        if (tools.length >= 50) break;
                    }
                }
                if (tools.length > 0) item.toolCalls = tools;
                return item;
            });
            const out = { sessionId: need.sessionId, messages: messages };
            if (mr.cursor) out.nextCursor = mr.cursor;
            if (mr.messages.length >= limit && !mr.cursor) out.note = "page full and server returned no cursor; no older page addressable via this path";
            return out;
        },
    });

    ctx.AddMcpTool({
        name: "session_tool_calls",
        description: "Flattened tool parts across recent messages: name, status, input file paths (string values of path/filePath-like keys only) and output preview (<=300 chars). Limit capped at 100.",
        inputSchema: {
            type: "object",
            properties: {
                sessionId: str("Session id (required)."),
                limit: intArg("Max tool calls to return (default 50, hard cap 100).", 1, CAPS.toolCalls),
                server: serverProp(),
            },
            required: ["sessionId"],
            additionalProperties: false,
        },
        async call(args) {
            const need = requireSessionId(args);
            if (need.error) return { error: need.error };
            const limit = clampLimit(args && args.limit, 50, CAPS.toolCalls);
            const calls = [];
            let cursor = null;
            let pages = 0;
            while (calls.length < limit && pages < 4) {
                const mr = await getMessages(args, need.sessionId, CAPS.messages, cursor);
                if (mr.error) return calls.length > 0 ? { sessionId: need.sessionId, toolCalls: calls, error: mr.error } : { error: mr.error };
                pages++;
                for (const msg of mr.messages) {
                    const info = msgInfo(msg);
                    for (const part of msgParts(msg)) {
                        if (!part || part.type !== "tool") continue;
                        const t = toolNameStatus(part);
                        const paths = [];
                        collectPaths(t.state.input, paths, 0);
                        calls.push({
                            messageId: info.id != null ? info.id : null,
                            partId: part.id != null ? part.id : null,
                            name: t.name,
                            status: t.status,
                            paths: paths,
                            outputPreview: toolOutputPreview(t.state),
                        });
                        if (calls.length >= limit) break;
                    }
                    if (calls.length >= limit) break;
                }
                cursor = mr.cursor;
                if (!cursor || mr.messages.length === 0) break;
            }
            return { sessionId: need.sessionId, toolCalls: calls };
        },
    });

    ctx.AddMcpTool({
        name: "session_state",
        description: "Resume state: busy/archived/outcome, last message id+time, revert point, and a resume hint {lastUserText preview, lastToolCall name+status, pendingTodos}. Todos have no kit endpoint, so pendingTodos reports unavailable-via-api rather than fabricating.",
        inputSchema: {
            type: "object",
            properties: {
                sessionId: str("Session id (required)."),
                server: serverProp(),
            },
            required: ["sessionId"],
            additionalProperties: false,
        },
        async call(args) {
            const need = requireSessionId(args);
            if (need.error) return { error: need.error };
            const sid = need.sessionId;
            const sr = await getSession(args, sid);
            if (sr.error) return { error: sr.error };
            const extras = sessionExtras(sr.session);
            const out = {
                sessionId: sid,
                busy: extras.busy != null ? extras.busy : null,
                archived: sessionCore(sr.session).archived != null ? sessionCore(sr.session).archived : null,
                outcome: sr.session.outcome != null ? sr.session.outcome : null,
            };
            if (extras.revert != null) out.revert = extras.revert;
            out.resumeHint = { pendingTodos: "unavailable-via-api" };
            const mr = await getMessages(args, sid, 10, null);
            if (mr.error) {
                out.error = mr.error;
                return out;
            }
            let lastUserText = "";
            let lastToolCall = null;
            for (const msg of mr.messages) {
                const info = msgInfo(msg);
                if (lastUserText === "" && info.role === "user") {
                    const text = msgText(msg);
                    if (text !== "") lastUserText = truncate(text, CAPS.textPreviewChars);
                }
                if (lastToolCall == null) {
                    const parts = msgParts(msg);
                    for (let i = parts.length - 1; i >= 0; i--) {
                        if (parts[i] && parts[i].type === "tool") {
                            const t = toolNameStatus(parts[i]);
                            lastToolCall = { name: t.name, status: t.status };
                            break;
                        }
                    }
                }
                if (lastUserText !== "" && lastToolCall != null) break;
            }
            const head = mr.messages.length > 0 ? msgInfo(mr.messages[0]) : null;
            if (head) {
                out.lastMessage = { id: head.id != null ? head.id : null };
                const time = head.time && typeof head.time === "object" ? head.time : null;
                if (time && time.created != null) out.lastMessage.created = time.created;
                if (time && time.completed != null) out.lastMessage.completed = time.completed;
            }
            out.resumeHint.lastUserText = lastUserText;
            out.resumeHint.lastToolCall = lastToolCall;
            return out;
        },
    });
});
