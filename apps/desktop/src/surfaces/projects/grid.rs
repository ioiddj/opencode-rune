//! The board layouts: project cards and icon tiles, used projects first and the rest under
//! the Other-projects fold (Settings › Projects' split). A card opens a New session in its
// project; its hover actions are Edit project and the project menu.

use opencode_i18n::t;
use opencode_ui::palette::Pal;
use rune::{Align, Direction, El, TextStyle, Tx, col, el, row, text};
use rune_theme_opencode::icons as ic;
use session_view::focus::FocusExt as _;

use crate::App;

use super::parts::{self, FOLD};
use super::{Entry, PROJECTS, name_of};
use crate::popup::MenuButton as _;

/// A tile's name: 12 on 16 at 530.
const TILE_NAME: TextStyle = TextStyle::new(12.0, 530.0).lh(16.0).tracking(-0.04);

/// Splits `filtered` into used projects and the rest (other projects).
pub(super) fn split<'a>(filtered: &[&'a Entry]) -> (Vec<&'a Entry>, Vec<&'a Entry>) {
    let mut used = Vec::new();
    let mut rest = Vec::new();
    for entry in filtered {
        if entry.used {
            used.push(*entry);
        } else {
            rest.push(*entry);
        }
    }
    (used, rest)
}

/// The board: `used` in `cols` columns, then the others under their fold (flat while searching).
pub(super) fn board(s: &App, p: &Pal, filtered: &[&Entry], cols: usize, tiles: bool) -> El {
    let (used, rest) = split(filtered);
    let st = s.kernel.slots.get(&PROJECTS);
    let querying = !st.query.text.trim().is_empty();
    let mut out = col().key(if tiles { "projects-tiles" } else { "projects-cards" }).w_full().gap(24.0);
    if filtered.is_empty() {
        return out.child(parts::no_matches(p, "projects-board-empty"));
    }
    if !used.is_empty() {
        out = out.child(cells(s, p, &used, cols, tiles));
    }
    if !rest.is_empty() {
        if querying {
            out = out.child(text(t!("settings.projects.other")).font(FOLD).color(p.muted));
            out = out.child(cells(s, p, &rest, cols, tiles));
        } else {
            out = out.child(parts::fold_header(s, p, rest.len()));
            if st.others_open {
                out = out.child(cells(s, p, &rest, cols, tiles));
            }
        }
    }
    out
}

/// `items` in rows of `cols`, each cell growing to share the row.
fn cells(s: &App, p: &Pal, items: &[&Entry], cols: usize, tiles: bool) -> El {
    let mut out = col().w_full().gap(12.0);
    for chunk in items.chunks(cols.max(1)) {
        let mut r = row().w_full().gap(12.0);
        for entry in chunk {
            let cell = if tiles { tile(s, p, entry) } else { card(s, p, entry) };
            r = r.child(cell.grow(1.0).shrink().min_w(0.0));
        }
        out = out.child(r);
    }
    out
}

/// The hover actions at a card's end: Edit project and the project menu, revealed on hover (or
/// while its menu is open), faded over the card's surface.
fn card_actions(s: &App, p: &Pal, entry: &Entry) -> El {
    let key = super::menu_key(entry);
    let menu_open = s.popup.open_at(&key);
    let edit_entry = entry.clone();
    let menu_entry = entry.clone();
    let anchor = key.clone();
    let actions = row()
        .key("actions")
        .gap(4.0)
        .center_y()
        .child(
            crate::view::home::projects::icon_button(p, &format!("projects-edit-{}", entry.project.id), t!("dialog.project.edit.title"), &ic::EDIT, false)
                .on_press(move |s: &mut App, tx: &mut Tx| super::edit(s, &edit_entry, tx)),
        )
        .child(
            crate::view::home::projects::icon_button(p, &key, t!("common.moreOptions"), &ic::OUTLINE_DOTS, menu_open)
                .menu_button(anchor.clone(), move |s: &mut App, tx: &mut Tx| super::open_menu(s, &menu_entry, anchor.clone(), tx)),
        );
    if menu_open || session_view::style::hover_none() {
        actions
    } else {
        actions.group_opacity(0.0, 1.0)
    }
}

/// One project card: badge, name and session meta over the folder path, on a raised tile.
/// The press that opens a New session covers the card; Edit and the menu sit over its end.
fn card(s: &App, p: &Pal, entry: &Entry) -> El {
    let name = name_of(&entry.project);
    let open_entry = entry.clone();
    let menu_entry = entry.clone();
    let menu_anchor = super::menu_key(entry);
    let open = col()
        .key("open")
        .role("button")
        .label(name.clone())
        .help(entry.project.directory.clone())
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .pl(12.0)
        .pt(12.0)
        .pb(12.0)
        // Room for the two hover actions at the card's end.
        .pr(12.0 + 20.0 + 4.0 + 20.0 + 8.0)
        .radius(10.0)
        .focus_inset(p)
        .on_press(move |s: &mut App, tx: &mut Tx| super::open_new_session(s, &open_entry, tx))
        .child(
            row()
                .w_full()
                .gap(12.0)
                .items_start()
                .child(parts::badge(s, p, entry, 40.0))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(name).font(parts::TITLE).color(p.text).w_full().truncate().dir(Direction::Auto))
                        .child(parts::meta_line(s, p, entry)),
                ),
        )
        .child(text(entry.project.directory.clone()).font(parts::META).color(p.muted).w_full().truncate().dir(Direction::Auto).mt(8.0));
    col()
        .key(format!("project-card-{}", entry.project.id))
        .w_full()
        // Fixed: the pinned overlay and actions contribute no in-flow height.
        .h(104.0)
        .radius(10.0)
        .fill(p.layer1)
        .box_shadow(Pal::ring_in(p.border_muted))
        .clip_rounded(10.0)
        .hover_group()
        .hover(p.layer2)
        .on_secondary_press(move |s: &mut App, _: rune::PointerPress, tx: &mut Tx| super::open_menu(s, &menu_entry, menu_anchor.clone(), tx))
        .child(open)
        .child(el().pin(None, Some(8.0), Some(8.0), None).child(card_actions(s, p, entry)))
}

/// One icon tile: the big badge over the name. A press opens a New session; a secondary press
/// opens the project menu (Edit lives there).
fn tile(s: &App, p: &Pal, entry: &Entry) -> El {
    let name = name_of(&entry.project);
    let open_entry = entry.clone();
    let menu_entry = entry.clone();
    let menu_anchor = super::menu_key(entry);
    col()
        .key(format!("project-tile-{}", entry.project.id))
        .role("button")
        .label(name.clone())
        .help(entry.project.directory.clone())
        .w_full()
        .h_full()
        .items_center()
        .pt(14.0)
        .pb(10.0)
        .px(8.0)
        .gap(8.0)
        .radius(10.0)
        .focus_inset(p)
        .hover(p.layer1)
        .on_press(move |s: &mut App, tx: &mut Tx| super::open_new_session(s, &open_entry, tx))
        .on_secondary_press(move |s: &mut App, _: rune::PointerPress, tx: &mut Tx| super::open_menu(s, &menu_entry, menu_anchor.clone(), tx))
        .child(parts::badge(s, p, entry, 48.0))
        .child(text(name).font(TILE_NAME).color(p.text).w_full().truncate().align(Align::Center).dir(Direction::Auto))
}
