// The Editor tab: a path field over the native code editor for the file it names.

const ui = require("@opencode/ui");

const panel = {};

// A path carried by the tab's instance id (`main:<path>`), from another surface opening
// the panel on a file; null for the plain launcher tab.
panel.instancePath = function (id) {
    const prefix = "main:";
    return typeof id === "string" && id.startsWith(prefix) && id.length > prefix.length ? id.slice(prefix.length) : null;
};

panel.render = function (env, view, props) {
    // Read the field's version so typing rebuilds the tab.
    env.path.Version();
    const raw = panel.instancePath(props.instance) || env.path.Text().trim();
    const path = raw === "" ? null : env.Workspace.Relative(raw, props.directory);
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
    return ui.col({ w: "full", h: "full" }, [
        ui.col({ key: "editor-path-bar", w: "full", pad: 8 }, [
            ui.field({ key: "editor-path", editor: env.path, variant: "filter", placeholder: "Path to a file in this folder" }),
        ]),
        body,
    ]);
};

module.exports = panel;
