//! Headless scenes (`--scene projects-* --snap out.png`) for the Projects page's three
//! layouts and its Edit jump into the project's Settings page.

use rune::Tx;

use crate::{App, Route};

use super::{PROJECTS, View, entries};

fn setup(s: &mut App, view: View) {
    crate::open_scene(s);
    s.finish_stream();
    s.kernel.slots.get_mut(&PROJECTS).view = view;
    *s.route = Route::Projects;
}

rune_register::register!(crate::scenes::SCENE_LIST: crate::scenes::Scene = [
    ("projects-grid", |s| setup(s, View::Grid)),
    ("projects-tiles", |s| setup(s, View::Tiles)),
    ("projects-list", |s| setup(s, View::List)),
    ("projects-edit", |s| {
        setup(s, View::Grid);
        if let Some(first) = entries(s).first() {
            let dir = first.project.directory.clone();
            s.edit_project(&dir, &mut Tx::default());
        }
    }),
]);
