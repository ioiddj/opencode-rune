// An Editor tab: the + menu's Editor launcher opens a workspace file in the native code
// editor (`ui.codeEditor`), whose editing, highlighting, find/replace, undo and saving stay
// in the host. The file is picked with a path field, or carried by the tab's instance id
// (`main:<path>`) from another surface opening the panel on a file.

const plugin = require("@opencode/plugin");
const panel = require("./panel");

// The panel's id: its tabs key as `editor:<instance>`.
const PANEL = "main";

module.exports = plugin.defineWindow((ctx) => {
    const Contracts = ctx.GetService("Contracts");
    const env = {
        I18n: ctx.GetService("I18n"),
        Workspace: ctx.GetService("Workspace"),
        Layout: ctx.GetService("Layout"),
        // The review's changes, for inheriting the file its diff viewer is showing.
        changes: Contracts.Use("review.changes"),
        // Editor 0 of this plugin: the path field, kept across hot reloads.
        path: ctx.CreateEditor(""),
        // Editor 1: the tree filter beside the editor, kept across hot reloads.
        treeFilter: ctx.CreateEditor(""),
    };

    ctx.AddPanel({
        id: PANEL,
        title: "Editor",
        description: "Edit a workspace file",
        icon: "file-tree",
        order: 40,
        // The tab is named for the open file, not the launcher: the same path the
        // render resolves (field text, an arrow step, then the pinned inherited
        // file), basename only. Reading Version() is what gets this re-asked when
        // typing or an arrow step changes the path (as in panel.render).
        tabTitle: (sessionId) => {
            env.path.Version();
            let path = env.path.Text().trim() || env.steppedPath || env.inheritedBySession?.[sessionId] || null;
            if (path == null && typeof sessionId === "string") {
                const active = env.changes.Get()?.active?.(sessionId);
                if (typeof active === "string" && active !== "") {
                    (env.inheritedBySession ??= {})[sessionId] = active;
                    path = active;
                }
            }
            if (path == null) {
                return "Open a file";
            }
            const match = path.match(/([^/\\]+)[/\\]*$/);
            return match ? match[1] : path;
        },
        render: (view, props) => panel.render(env, view, props),
    });
});
