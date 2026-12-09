// The Files tab (browser.tsx, SessionFilePanelV2): the sidebar with the folder's name, Open in,
// a filter and the workspace tree (or the files the filter finds), its change letters from the
// review; beside it the open file. With the sidebar shut, a toolbar with the name, the step
// arrows and Open in;
// the Open file launcher keeps the sidebar open and shows what to do in place of a file.

const ui = require("@opencode/ui");

const panel = {};

// The Open file launcher's instance: its tab keys as `file:open`.
panel.OPEN = "open";

function isLauncher(id) {
    return id === panel.OPEN || id.startsWith(`${panel.OPEN}:`);
}

// The path a file tab shows (`//<path>`), null for a launcher.
panel.path = function (id) {
    if (id.startsWith("//") && id.length > 2) {
        return id.slice(2);
    }
    return null;
};

function basename(path) {
    const match = path.match(/([^/\\]+)[/\\]*$/);
    return match ? match[1] : path;
}

// The prev/next file arrows, shaped as the review toolbar's (`review-prev-file`).
function arrow(env, key, icon, help, go) {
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

// The open tabs: the launcher (transient, not draggable) and one per file, named for it or as
// not found; a gone selection falls back to a file tab.
panel.tabs = function (env, sid, open) {
    const out = [];
    for (const id of open) {
        const path = panel.path(id);
        if (isLauncher(id)) {
            out.push({
                instance: id,
                title: env.I18n.T("command.open"),
                icon: "file-tree",
                transient: true,
                draggable: false,
            });
        } else if (path) {
            const name = basename(path);
            const missing = env.Workspace.OpenDocument(path).Missing();
            out.push({
                instance: id,
                title: missing ? env.I18n.T("tab.notFound", { name }) : name,
                icon: `file:${name}`,
                file: path,
                missing,
                fallback: true,
            });
        }
    }
    return out;
};

// Opens `path` in a kept tab (or browser preview for HTML files), in place of the launcher.
panel.open = function (env, sid, path) {
    if (env.steppedBySession != null) {
        delete env.steppedBySession[sid];
    }
    env.Layout.ClosePanel("main", { sessionId: sid, instance: panel.OPEN });
    env.Workspace.OpenFile(sid, path, { preview: false });
};

// The first file the filter finds for `text` in `directory`.
panel.found = function (env, directory, text) {
    const query = text.trim();
    if (query === "") {
        return null;
    }
    const found = env.Workspace.OpenTree(directory).Find(query);
    return found.length > 0 ? found[0] : null;
};

// Each changed path's kind, while the review provides them.
function kinds(env, sid) {
    const changes = env.changes.Get();
    if (changes == null) {
        return null;
    }
    return changes.kinds(sid);
}

function kindsVersion(env, sid) {
    const gen = env.changes.Generation();
    const changes = env.changes.Get();
    if (changes == null) {
        return `${gen}:nil`;
    }
    const kv = changes.kindsVersion ? changes.kindsVersion(sid) : 0;
    return `${gen}:${kv}`;
}

// The folder's name (`title()`): the last part of the session's folder.
function title(env, directory) {
    let name = basename(directory);
    if (name === "") {
        name = env.I18n.T("rune.files.workspace");
    }
    return ui.text(name, {
        size: 13,
        weight: "medium",
        lineHeight: 16,
        tracking: -0.04,
        color: "text-strong",
        fadeOut: true,
        shrink: true,
        minW: 0,
    });
}

// `session-review-v2-sidebar`: its header 48 tall, 46 in past the toggle, Open in at its end for
// a file (not the launcher), the filter, then the tree or what the filter finds. With the sidebar
// on the end edge the toggle is at the header's end (`data-sidebar-side="end"`: `8px 46px`).
function sidebar(env, view, props, tree, path, side) {
    const locale = env.I18n.Locale().id;
    const look = `${locale}:${String(view.dark)}`;
    const atEnd = side === "end";
    const header = view.Memo("files-sidebar-header-slot", `${props.directory}:${side}:${look}`, () =>
        ui.row(
            {
                key: "files-sidebar-header",
                w: "full",
                h: 48,
                pl: atEnd ? 8 : 46,
                pr: atEnd ? 46 : 16,
                gap: 8,
                align: "center",
            },
            [title(env, props.directory)]
        )
    );
    const filter = view.Memo("files-filter-slot", `${env.filter.Version()}:${look}`, () =>
        ui.col({ w: "full" }, [
            ui.field({
                key: "files-filter",
                editor: env.filter,
                variant: "filter",
                placeholder: env.I18n.T("ui.sessionReviewV2.filterFiles"),
            }),
        ])
    );
    const query = env.filter.Text();
    const kv = kindsVersion(env, props.sessionId);
    const list = view.Memo(
        "files-tree-slot",
        `${props.sessionId}:${path || ""}:${tree.Version()}:${query}:${kv}:${look}`,
        () => {
            const treeProps = { tree, filter: query, pt: 4, grow: 1 };
            const k = kinds(env, props.sessionId);
            if (k != null) {
                treeProps.kinds = k;
            }
            if (path != null) {
                treeProps.selectedPath = path;
            }
            return ui.col({ w: "full", grow: 1, minH: 0 }, [ui.fileTree(treeProps)]);
        }
    );
    return ui.col({ w: "full", h: "full" }, [header, filter, list]);
}

// `SessionFilePanelV2Empty` for the launcher: the file-tree icon, Open file and its hint.
function empty(env, view) {
    return view.Memo("files-empty-slot", `${env.I18n.Locale().id}:${String(view.dark)}`, () =>
        ui.col({ w: "full", grow: 1 }, [
            ui.col({ key: "files-placeholder", w: "full", grow: 1, align: "center", pad: 24 }, [
                ui.icon("file-tree", { size: 20, color: "text-weak" }),
                ui.col({ h: 16 }, []),
                ui.text(env.I18n.T("command.open"), { size: 13, weight: "medium", lineHeight: 16, color: "text-strong", wrap: true, textAlign: "center" }),
                ui.col({ h: 8 }, []),
                ui.text(env.I18n.T("selectToOpen"), {
                    size: 13,
                    lineHeight: 20,
                    tracking: -0.04,
                    color: "text-weak",
                    wrap: true,
                    textAlign: "center",
                }),
            ]),
        ])
    );
}

panel.wide = function (env, view, props) {
    const id = props.instance || panel.OPEN;
    const launcher = panel.path(id) === null;
    const tabPath = panel.path(id);
    // An arrow step swaps the viewed file in place, as the diff viewer's arrows swap theirs:
    // the stepped override (per session, as in the editor plugin's `steppedPath`) wins over
    // the tab's own path and over the launcher's live inheritance below, until the tab path
    // changes — a tree click or Enter pick (`panel.open`, or the host opening the picked
    // file's tab) — which clears it. The override is keyed by the tab path it was stepped
    // from, so switching tabs also drops it.
    const steppedBySession = (env.steppedBySession ??= {});
    const steppedTabBySession = (env.steppedTabBySession ??= {});
    if (steppedTabBySession[props.sessionId] !== tabPath) {
        delete steppedBySession[props.sessionId];
        steppedTabBySession[props.sessionId] = tabPath;
    }
    let path = steppedBySession[props.sessionId] || tabPath;
    if (path == null && launcher) {
        // The launcher inherits the file the diff viewer is showing in this session, so the
        // editor beside the tree opens on it instead of the empty placeholder. Live while
        // the launcher lasts and no arrow has stepped away from it; picking a file
        // (`panel.open`) replaces it with that tab.
        const changes = env.changes.Get();
        const active = changes?.active?.(props.sessionId);
        if (typeof active === "string" && active !== "") {
            path = active;
        }
    }
    const bar = env.Layout.PanelSidebar();
    const opened = bar.opened || launcher;
    const atEnd = bar.side === "end";
    const compact = props.width > 0 && props.width < 420;
    // The tree's file order for the step arrows, over the whole tree as the diff viewer's are.
    const tree0 = env.Workspace.OpenTree(props.directory);
    let order = [];
    let index = -1;
    if (path != null) {
        const orderKey = `${props.directory}:${tree0.Version()}`;
        const orderKeyFull = `${props.sessionId}:${orderKey}`;
        if (env._orderCache?.key !== orderKeyFull) {
            env._orderCache = { key: orderKeyFull, order: tree0.Find("") };
        }
        order = env._orderCache.order;
        index = order.indexOf(path);
    }
    const step = (by) => {
        if (order.length === 0) {
            return null;
        }
        return () => {
            const at = index === -1 ? (by > 0 ? -1 : 0) : index;
            const nx = (((at + by) % order.length) + order.length) % order.length;
            (env.steppedBySession ??= {})[props.sessionId] = order[nx];
            env.panel?.Refresh();
        };
    };
    const arrows = () => [
        arrow(env, "files-prev-file", "review-arrow-left", `${env.I18n.T("ui.sessionReviewV2.previousFile")} \u2190`, step(-1)),
        arrow(env, "files-next-file", "review-arrow-right", `${env.I18n.T("ui.sessionReviewV2.nextFile")} \u2192`, step(1)),
    ];
    const main = [];
    // `session-review-v2-toolbar` while the sidebar is shut (the shared 48-tall toolbar over its
    // rule, 46 in past the toggle, at its end on the end edge): the folder's name, the step
    // arrows, and Open in.
    if (!opened) {
        const look = `${env.I18n.Locale().id}:${String(view.dark)}`;
        main.push(
            view.Memo(
                "files-shut-toolbar-slot",
                `${props.directory}:${path || ""}:${bar.side}:${tree0.Version()}:${index}:${look}`,
                () =>
                    ui.col({ key: "files-toolbar", w: "full", h: 48 }, [
                        ui.row(
                            {
                                key: "files-toolbar-row",
                                w: "full",
                                grow: 1,
                                minH: 0,
                                pl: atEnd ? 8 : 46,
                                pr: atEnd ? 46 : compact ? 8 : 12,
                                gap: compact ? 4 : 8,
                                align: "center",
                                fill: "bg-base",
                                clip: true,
                            },
                            [
                                title(env, props.directory),
                                ui.row({ key: "files-toolbar-arrows", align: "center", shrink: true, minW: 0 }, arrows()),
                                ui.spacer(),
                                ui.openInButton({ key: "files-open-in", path }),
                            ]
                        ),
                        ui.divider({ color: "border-base" }),
                    ])
            )
        );
    }
    if (path) {
        const doc = env.Workspace.OpenDocument(path);
        // The shared 48-tall toolbar over its rule, as the review's (`review-toolbar`): the
        // start group (step arrows, then the file's type icon, name and weak fades-out path),
        // Open in right-aligned in its segment. Same 48/h-padding shape as the review
        // sidebar header, so the arrows share its vertical centre.
        if (opened) {
            main.push(
                ui.col({ key: "files-editor-head", w: "full", h: 48 }, [
                    ui.row(
                        {
                            key: "files-editor-bar",
                            w: "full",
                            grow: 1,
                            minH: 0,
                            pl: 8,
                            pr: compact ? 8 : 12,
                            gap: compact ? 4 : 8,
                            align: "center",
                            fill: "bg-base",
                            clip: true,
                        },
                        [
                            ui.row({ key: "files-toolbar-start", gap: compact ? 4 : 8, align: "center", shrink: true, minW: 0 }, [
                                ui.row({ key: "files-toolbar-arrows", align: "center", shrink: true, minW: 0 }, arrows()),
                                ui.icon(`file:${basename(path)}`, { size: 16, color: "icon-base" }),
                                ui.text(basename(path), { size: 13, weight: "medium", lineHeight: 16, color: "text-strong", fadeOut: true, shrink: true, minW: 0 }),
                                ui.text(path, { size: 13, lineHeight: 20, color: "text-weak", fadeOut: true, shrink: true, minW: 0 }),
                            ]),
                            ui.spacer(),
                            ui.row({ key: "files-toolbar-segments", gap: compact ? 6 : 12, align: "center" }, [
                                ui.openInButton({ key: "files-open-in", path }),
                            ]),
                        ]
                    ),
                    ui.divider({ color: "border-base" }),
                ])
            );
        }
        main.push(doc.Missing() || doc.Binary() ? ui.codeView({ doc, grow: 1 }) : ui.codeEditor({ key: `editor:${path}`, doc, grow: 1 }));
    } else {
        main.push(empty(env, view));
    }
    const maxW = Math.min(480, Math.max(200, props.width * 0.6));
    return ui.panelSidebar({ id: "files", maxWidth: maxW, locked: launcher }, [
        opened ? sidebar(env, view, props, env.Workspace.OpenTree(props.directory), path, bar.side) : ui.col({}, []),
        ui.col({ key: "files-main", w: "full", h: "full" }, main),
    ]);
};

// The narrow window's Files view: All files and the open files over the tree or the file.
panel.narrow = function (env, props) {
    return ui.fileTree({ tree: env.Workspace.OpenTree(props.directory), narrow: true, width: props.width, grow: 1 });
};

module.exports = panel;
