// The Editor tab: the file tree beside the native code editor for the open file.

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
    // The always-mounted path field's text wins: typing in it drives the open file directly.
    // Arrows and tree picks SetText it (and steppedPath), so they read the same either way; an
    // instance-carried path only shows while the field is empty.
    if (env.steppedPath != null && env.path.Text().trim() !== env.steppedPath) {
        env.steppedPath = null;
    }
    const raw = env.path.Text().trim() || env.steppedPath || panel.instancePath(props.instance) || "";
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
    // A file arrived at without the field (an instance path, the inherited one) fills the field
    // while it is empty, so the path is always readable there; typed text is never overwritten.
    if (path != null && env.path.Text().trim() === "") {
        env.path.SetText(path);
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
        const message = raw === "" ? "Select a file in this folder" : `Not in this folder: ${raw}`;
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
    const sideBar = env.Layout.PanelSidebar();
    const atEnd = sideBar.side === "end";
    const opened = sideBar.opened;
    const compact = props.width > 0 && props.width < 420;
    // One 48-tall toolbar over its rule, as the review's (`review-toolbar`): the arrows in the
    // start group (gap after them), then the file's identity (type icon, name, weak fades-out
    // path), Open in right-aligned in its segment (46 in past the sidebar toggle while it is
    // shut, at the toolbar's end when the sidebar is on the end edge). The host code editor's
    // own action row sits directly under this divider as one attached header block.
    const shutEnd = !opened && atEnd;
    const startGroup = [
        ui.row({ key: "editor-toolbar-arrows", align: "center", shrink: true, minW: 0 }, [
            arrow("editor-prev-file", "review-arrow-left", `${env.I18n.T("ui.sessionReviewV2.previousFile")} \u2190`, step(-1)),
            arrow("editor-next-file", "review-arrow-right", `${env.I18n.T("ui.sessionReviewV2.nextFile")} \u2192`, step(1)),
        ]),
    ];
    if (path != null) {
        startGroup.push(
            ui.icon(`file:${basename(path)}`, { size: 16, color: "icon-base" }),
            ui.text(basename(path), { size: 13, weight: "medium", lineHeight: 16, color: "text-strong", fadeOut: true, shrink: true, minW: 0 }),
            ui.text(path, { size: 13, lineHeight: 20, color: "text-weak", fadeOut: true, shrink: true, minW: 0 })
        );
    }
    const toolbar = ui.col({ key: "editor-toolbar", w: "full", h: 48 }, [
        ui.row(
            {
                key: "editor-toolbar-row",
                w: "full",
                grow: 1,
                minH: 0,
                pl: opened || shutEnd ? 8 : 46,
                pr: shutEnd ? 46 : compact ? 8 : 12,
                gap: compact ? 4 : 8,
                align: "center",
                fill: "bg-base",
                clip: true,
            },
            [
                ui.row({ key: "editor-toolbar-start", gap: compact ? 4 : 8, align: "center", shrink: true, minW: 0 }, startGroup),
                ui.spacer(),
                ...(path ? [ui.row({ key: "editor-toolbar-segments", gap: compact ? 6 : 12, align: "center" }, [ui.openInButton({ key: "editor-open-in", path })])] : []),
            ]
        ),
        ui.divider({ color: "border-base" }),
    ]);
    // The file tree beside the editor, as in the Files panel: browsing drives the path
    // field (and the stepped override), so tree and editor stay in one motion.
    const treeQuery = env.treeFilter.Text();
    const sidebar = ui.col({ key: "editor-side", w: "full", h: "full" }, [
        ui.row({ key: "editor-side-head", h: 48, pl: atEnd ? 8 : 46, pr: atEnd ? 46 : 16, gap: 8, align: "center" }, [
            ui.text(basename(props.directory) || env.I18n.T("rune.files.workspace"), { size: 13, weight: "medium", lineHeight: 16, color: "text-strong", fadeOut: true, shrink: true, minW: 0 }),
            ui.spacer(),
        ]),
        ui.col({ key: "editor-tree-filter-slot", w: "full" }, [
            ui.field({ key: "editor-tree-filter", editor: env.treeFilter, variant: "filter", placeholder: env.I18n.T("ui.sessionReviewV2.filterFiles") }),
        ]),
        ui.col({ key: "editor-tree-slot", w: "full", grow: 1, minH: 0 }, [
            ui.fileTree({
                tree: env.Workspace.OpenTree(props.directory),
                filter: treeQuery,
                pt: 4,
                grow: 1,
                ...(path != null ? { selectedPath: path } : {}),
                onSelect: (e) => {
                    if (e.path) {
                        env.path.SetText(e.path);
                        env.steppedPath = e.path;
                    }
                },
            }),
        ]),
    ]);
    const maxW = Math.min(480, Math.max(200, (props.width || 400) * 0.6));
    return ui.panelSidebar({ id: "editor", maxWidth: maxW, locked: false }, [
        sidebar,
        ui.col({ key: "editor-main", w: "full", h: "full" }, [toolbar, body]),
    ]);
};

module.exports = panel;
