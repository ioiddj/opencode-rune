//! Projects screen (`Route::Projects`): the active server's projects as cards, icon tiles, or a
//! list with a detail pane. Edit opens the project's own Settings page (`Page::Project`), the
//! same target Settings › Projects rows and Home's Edit project menu item use.

#![forbid(unsafe_code)]

mod detail;
mod grid;
mod parts;
mod scenes;
pub mod view;

use opencode_i18n::t;
use opencode_kernel::{CommandEntry, Feature, KernelBuilder, Slot};
use opencode_kit::model::Project;
use opencode_kit::servers::ServerKey;
use opencode_ui::popup::{self, Item, Menu};
use rune::{Align, Icon, TextEdit, Tx};

use crate::{App, Route};

/// Card-grid glyph (two project cards side by side), in the `CLOCK` local-icon style below.
pub static GRID_ICON: Icon = Icon {
    name: "projects-grid",
    view: 16.0,
    body: r#"<path d="M2.5 2.5h4.5v11H2.5zM9 2.5h4.5v11H9z" fill="none" stroke="currentColor" stroke-linejoin="round"/>"#,
};

/// Icon-tile glyph (four tiles), in the same local-icon style.
pub static TILES_ICON: Icon = Icon {
    name: "projects-tiles",
    view: 16.0,
    body: r#"<path d="M2.5 2.5h4.5v4.5H2.5zM9 2.5h4.5v4.5H9zM2.5 9h4.5v4.5H2.5zM9 9h4.5v4.5H9z" fill="none" stroke="currentColor" stroke-linejoin="round"/>"#,
};

/// Which layout the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Project cards with name, path and session meta.
    #[default]
    Grid,
    /// Dense icon tiles.
    Tiles,
    /// List beside a detail pane.
    List,
}

/// One project on the checked-out server, and whether this client has used it (the Settings
/// Projects split: used first, the rest folded as Other projects).
#[derive(Clone)]
pub struct Entry {
    pub server: ServerKey,
    pub project: Project,
    pub used: bool,
}

pub struct State {
    pub view: View,
    pub query: TextEdit,
    /// The selected project, by id (list-detail's detail; grid/tiles keep it in step).
    pub selected: Option<String>,
    /// Other projects unfolded.
    pub others_open: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            view: View::Grid,
            query: TextEdit::default(),
            selected: None,
            others_open: false,
        }
    }
}

pub(crate) static PROJECTS: Slot<State> = Slot::new();

/// A project's display name (its name, else its folder's), as Settings › Projects shows it.
pub fn name_of(project: &Project) -> String {
    crate::settings::pages::projects::name(project)
}

/// The checked-out server's projects: used first (server order), then the rest.
pub fn entries(s: &App) -> Vec<Entry> {
    let server = crate::servers::runtime::active(s).clone();
    let mut out: Vec<Entry> = s
        .used_projects()
        .into_iter()
        .map(|project| Entry { server: server.clone(), project: project.clone(), used: true })
        .collect();
    out.extend(
        s.other_projects()
            .into_iter()
            .map(|project| Entry { server: server.clone(), project: project.clone(), used: false }),
    );
    out
}

/// `all` filtered by the page's search (name or folder path, case-insensitive, as Settings does).
pub fn filtered<'a>(s: &App, all: &'a [Entry]) -> Vec<&'a Entry> {
    let query = s.kernel.slots.get(&PROJECTS).query.text.trim().to_lowercase();
    all.iter()
        .filter(|e| query.is_empty() || name_of(&e.project).to_lowercase().contains(&query) || e.project.directory.to_lowercase().contains(&query))
        .collect()
}

/// The entry the detail pane shows: the selection, else the first (used projects lead).
pub fn selected_entry<'a>(s: &App, filtered: &[&'a Entry]) -> Option<&'a Entry> {
    let id = s.kernel.slots.get(&PROJECTS).selected.as_deref();
    filtered
        .iter()
        .find(|e| id == Some(e.project.id.as_str()))
        .copied()
        .or_else(|| filtered.first().copied())
}

/// Root, unarchived sessions in `project` among those this window has loaded (the browse
/// history's count).
pub fn sessions_count(s: &App, project: &Project) -> usize {
    s.sessions
        .iter()
        .filter(|i| i.archived.is_none() && i.parent.is_none() && s.project_for_session(i).is_some_and(|p| p.id == project.id))
        .count()
}

/// The popup anchor key for `entry`'s menu, scoped by server and id.
pub fn menu_key(entry: &Entry) -> String {
    format!("projects-menu-{}-{}", entry.server, entry.project.id)
}

/// Navigates to the Projects page or back to the prior tab / Home when already there
/// (Automations' `toggle`).
pub fn toggle(s: &mut App, tx: &mut Tx) {
    s.close_settings();
    if *s.route == Route::Projects {
        if let Some(uid) = s.gestures.home_return_tab.take()
            && s.tabs.iter().any(|tab| tab.uid() == uid && s.tab_visible(tab))
        {
            s.select_tab(&uid, tx);
            return;
        }
        s.go_home(tx);
        return;
    }
    if let Some(cur) = s.current_tab() {
        *s.gestures.home_return_tab = Some(cur);
    }
    *s.route = Route::Projects;
    tx.instant();
}

/// A New session in `entry`'s project (leaves the page for a draft there).
pub fn open_new_session(s: &mut App, entry: &Entry, tx: &mut Tx) {
    if entry.server != *crate::servers::runtime::active(s) {
        crate::servers::runtime::switch(s, &entry.server);
    }
    s.new_session_in(&entry.project.directory, tx);
}

/// Edit `entry`: Settings on the project's own General page.
pub fn edit(s: &mut App, entry: &Entry, tx: &mut Tx) {
    s.edit_project(&entry.project.directory, tx);
}

/// `entry`'s menu (the Home project menu's items, minus history): New session, Edit project,
/// Import session, Reveal in the file manager (a local server's), separator, Close.
pub fn open_menu(s: &mut App, entry: &Entry, anchor: String, tx: &mut Tx) {
    let proj = entry.project.clone();
    let server = entry.server.clone();
    let mut menu = Menu::new(t!("command.category.project"))
        .min_width(160.0)
        .align(Align::End)
        .gap(6.0)
        .item(Item::new("new-session", t!("command.session.new")))
        .item(Item::new("edit", t!("dialog.project.edit.title")))
        .item(Item::new("import", t!("command.session.import")).enabled(!s.project_state.import.importing()));
    // Reveal only for this computer's server (the checkout's source), as Home's menu does.
    let local = matches!(&*s.source, crate::Source::Live { server, .. } if server.is_local());
    if local {
        menu = menu.item(Item::new("reveal", crate::view::location_card::reveal_label()));
    }
    menu = menu.separator().item(Item::new("close", t!("common.close")));
    popup::open_drawn(s, menu, anchor, tx, move |s: &mut App, picked, tx| {
        let entry = Entry { server: server.clone(), project: proj.clone(), used: true };
        match picked {
            Some("new-session") => open_new_session(s, &entry, tx),
            Some("edit") => edit(s, &entry, tx),
            Some("import") => s.import_session(&proj.directory, tx),
            Some("reveal") => {
                let target = crate::view::location_card::reveal_target(s, &proj.directory);
                if let Err(e) = target.and_then(|t| crate::view::location_card::reveal(&t)) {
                    if e == crate::view::location_card::MISSING_DIR_ERR {
                        crate::status_toast::fail(
                            s,
                            t!("home.project.missing.title"),
                            t!("home.project.missing.description", name = name_of(&proj)),
                        );
                    } else {
                        crate::status_toast::fail(s, t!("common.requestFailed"), e);
                    }
                }
            }
            Some("close") => s.close_project(&server, &proj.id, tx),
            _ => {}
        }
    });
}

pub struct ProjectsFeature;

impl Feature<App> for ProjectsFeature {
    fn id(&self) -> &'static str {
        "feature.projects-page"
    }

    fn register(&self, builder: &mut KernelBuilder<App>) {
        builder.register_slot(&PROJECTS);
        builder.add_command(
            CommandEntry::<App>::from_key("projects.open", opencode_i18n::key!("home.projects"), crate::commands::order::PROJECTS, toggle)
                .section("view"),
        );
    }
}
