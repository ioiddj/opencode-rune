// The Editor tab: a path field over the native code editor for the file it names.

const ui = require("@opencode/ui");

const panel = {};

function basename(path) {
    const match = path.match(/([^/\\]+)[/\\]*$/);
    return match ? match[1] : path;
}

// The prev/next file arrows, shaped as the review toolbar's (`review-prev-file`).
function arrow(key, icon, help, go) {
    const props = {
        key,
        w: 36,
        h: 28,
        radius: 6,
        center: true,
        role: "button",
        label: help,
        help,
        hoverTransition: "instant",
        disabled: go == null,
    };
    if (go) {
        props.hover = "surface-hover";
        props.onPress = () => {
            go();
        };
    } else {
        props.opacity = 0.35;
    }
    return ui.row(props, [ui.icon(icon, { size: 16, color: "icon-base" })]);
}

// A path carried by the tab's instance id (`main:<path>`), from another surface opening
// the panel on a file; null for the plain launcher tab.
panel.instancePath = function (id) {
    const prefix = "main:";
    return typeof id === "string" && id.startsWith(prefix) && id.length > prefix.length ? id.slice(prefix.length) : null;
};

panel.render = function (env, view, props) {
    // Read the field's version so typing rebuilds the tab.
    const fieldVer = env.path.Version();
    env.treeFilter.Version();
    // An arrow step's path wins until the field text moves away from it (typing); focus or
    // selection changes bump Version() but not the text, so compare text, not the version.
    if (env.steppedPath != null && env.path.Text().trim() !== env.steppedPath) {
        env.steppedPath = null;
    }
    const raw = env.steppedPath || panel.instancePath(props.instance) || env.path.Text().trim();
    let path = raw === "" ? null : env.Workspace.Relative(raw, props.directory);
    if (path == null && raw === "") {
        // No file named yet: inherit the file the diff viewer is showing in this session.
        // Pinned on first sight per session, so browsing changes afterwards does not yank
        // the file out from under an edit in progress (`env.inheritedBySession`).
        const bySession = (env.inheritedBySession ??= {});
        if (bySession[props.sessionId] == null && typeof props.sessionId === "string") {
            const changes = env.changes.Get();
            const active = changes?.active?.(props.sessionId);
            if (typeof active === "string" && active !== "") {
                bySession[props.sessionId] = active;
            }
        }
        path = bySession[props.sessionId] ?? null;
    }
    // Prev/next over the tree's file order, as in the diff viewer: arrows step the path
    // field (and the stepped override above) to the neighbouring file, wrapping at the ends.
    let order = [];
    if (path != null) {
        const tree0 = env.Workspace.OpenTree(props.directory);
        const orderKey = `${props.directory}:${tree0.Version()}`;
        const orderKeyFull = `${props.sessionId}:${orderKey}`;
        if (env._orderCache?.key !== orderKeyFull) {
            env._orderCache = { key: orderKeyFull, order: tree0.Find("") };
        }
        order = env._orderCache.order;
    }
    const index = path != null ? order.indexOf(path) : -1;
    const step = (by) => {
        if (order.length === 0) {
            return null;
        }
        return () => {
            const at = index === -1 ? (by > 0 ? -1 : 0) : index;
            const nx = (((at + by) % order.length) + order.length) % order.length;
            env.path.SetText(order[nx]);
            env.steppedPath = order[nx];
        };
    };
    let body;
    if (path == null) {
        const message = raw === "" ? "Type a path to a file in this folder" : `Not in this folder: ${raw}`;
        body = ui.col({ key: "editor-empty", w: "full", grow: 1, align: "center", pad: 24 }, [
            ui.text(message, { size: 13, lineHeight: 20, color: "text-weak", wrap: true, textAlign: "center" }),
        ]);
    } else {
        const doc = env.Workspace.OpenDocument(path);
        body = doc.Missing()
            ? ui.col({ key: "editor-missing", w: "full", pad: 12 }, [
                  ui.text(`File not found: ${path}`, { size: 13, lineHeight: 20, color: "text-weak", wrap: true }),
              ])
            : ui.codeEditor({ key: `editor:${path}`, doc, grow: 1 });
    }
    const bar = [
        arrow("editor-prev-file", "review-arrow-left", `${env.I18n.T("ui.sessionReviewV2.previousFile")} \u2190`, step(-1)),
        arrow("editor-next-file", "review-arrow-right", `${env.I18n.T("ui.sessionReviewV2.nextFile")} \u2192`, step(1)),
    ];
    // The file's topbar, as the diff viewer's file header: type icon, name, relative path.
    const head =
        path == null
            ? null
            : ui.col({ key: "editor-file-head", w: "full" }, [
                  ui.row({ key: "editor-file-bar", h: 36, px: 12, gap: 8, align: "center" }, [
                      ui.icon(`file:${basename(path)}`, { size: 16, color: "icon-base" }),
                      ui.text(basename(path), { size: 13, weight: "medium", lineHeight: 16, color: "text-strong", shrink: true, minW: 0 }),
                      ui.text(path, { size: 13, lineHeight: 20, color: "text-weak", fadeOut: true, shrink: true, minW: 0, grow: 1 }),
                  ]),
                  ui.col({ w: "full", h: 1, fill: "border-base" }, []),
              ]);
    // The file tree beside the editor, as in the Files panel: browsing drives the path
    // field (and the stepped override), so tree and editor stay in one motion.
    const treeQuery = env.treeFilter.Text();
    const sideBar = env.Layout.PanelSidebar();
    const atEnd = sideBar.side === "end";
    const sidebar = ui.col({ key: "editor-side", w: "full", h: "full" }, [
        ui.row({ key: "editor-side-head", h: 48, pl: atEnd ? 16 : 54, pr: atEnd ? 54 : 16, gap: 8, align: "center" }, [
            ui.text(basename(props.directory) || env.I18n.T("rune.files.workspace"), { size: 13, weight: "medium", lineHeight: 16, color: "text-strong", fadeOut: true, shrink: true, minW: 0 }),
            ui.spacer(),
            ...(path ? [ui.openInButton({ key: "editor-open-in", path })] : []),
        ]),
        ui.col({ key: "editor-tree-filter-slot", w: "full", px: 12, pb: 4 }, [
            ui.field({ key: "editor-tree-filter", editor: env.treeFilter, variant: "filter", placeholder: env.I18n.T("ui.sessionReviewV2.filterFiles") }),
        ]),
        ui.fileTree({
            tree: env.Workspace.OpenTree(props.directory),
            filter: treeQuery,
            grow: 1,
            ...(path != null ? { selectedPath: path } : {}),
            onSelect: (e) => {
                if (e.path) {
                    env.path.SetText(e.path);
                    env.steppedPath = e.path;
                }
            },
        }),
    ]);
    const maxW = Math.min(480, Math.max(200, (props.width || 400) * 0.6));
    return ui.panelSidebar({ id: "editor", maxWidth: maxW, locked: false }, [
        sidebar,
        ui.col({ key: "editor-main", w: "full", h: "full" }, [
            ui.col({ key: "editor-path-bar", w: "full", pad: 8 }, [ui.row({ key: "editor-path-row", gap: 8, align: "center" }, bar)]),
            ...(head ? [head] : []),
            body,
        ]),
    ]);
};

module.exports = panel;
