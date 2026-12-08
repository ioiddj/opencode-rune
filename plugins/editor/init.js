// An Editor tab: the + menu's Editor launcher opens a workspace file in the native code
// editor (`ui.codeEditor`), whose editing, highlighting, find/replace, undo and saving stay
// in the host. The file is picked with a path field, or carried by the tab's instance id
// (`main:<path>`) from another surface opening the panel on a file.

const plugin = require("@opencode/plugin");
const panel = require("./panel");

// The panel's id: its tabs key as `editor:<instance>`.
const PANEL = "main";

module.exports = plugin.defineWindow((ctx) => {
    const env = {
        Workspace: ctx.GetService("Workspace"),
        // Editor 0 of this plugin: the path field, kept across hot reloads.
        path: ctx.CreateEditor(""),
    };

    ctx.AddPanel({
        id: PANEL,
        title: "Editor",
        description: "Edit a workspace file",
        icon: "file-tree",
        order: 40,
        render: (view, props) => panel.render(env, view, props),
    });
});
