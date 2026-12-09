//! The Projects page (`Route::Projects`), in Automations' shell geometry: a sidebar (title,
//! search, the project list) beside the selected project's inspector in list view; a centred
//! board (header over the card/tile grid) in grid and tile views.

use opencode_i18n::t;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::widgets::button;
use rune::{Color, El, TextStyle, Tx, col, el, icon, row, spacer, text};
use rune_kit::{ButtonVariant, ControlSize, IconButton, IconButtonVariant, TextInput};
use rune_theme_opencode::icons as ic;

use crate::App;

use super::{Entry, PROJECTS, View, detail, entries, filtered, grid, selected_entry};

const SIDEBAR_TITLE: TextStyle = TextStyle::new(13.0, 530.0).lh(16.0).tracking(-0.04);
const EMPTY_TITLE: TextStyle = TextStyle::new(13.0, 530.0).lh(20.0).tracking(-0.04);
const EMPTY_DESC: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0).tracking(-0.04);

/// Settings & Home two-column breakpoint (`automations.css:36`).
const WIDE_BP: f32 = 800.0;
const FULL_BP: f32 = 1008.0;
const MAX_SHELL_W: f32 = 1056.0;
const INSPECTOR_MAX_W: f32 = 728.0;

pub fn page(s: &App, p: &Pal, panel_sz: [f32; 2]) -> El {
    let all = entries(s);
    if all.is_empty() {
        return col()
            .key("projects-panel")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(empty_header(s, p))
            .child(empty_state(p));
    }
    let filtered = filtered(s, &all);
    match s.kernel.slots.get(&PROJECTS).view {
        View::List => list_page(s, p, panel_sz, &filtered),
        view => board_page(s, p, panel_sz, &filtered, view == View::Tiles),
    }
}

fn empty_header(s: &App, p: &Pal) -> El {
    row()
        .key("projects-header")
        .w_full()
        .h(48.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .window_drag()
        .child(crate::view::sidebar::collapsed_slot(s))
        .child(text(t!("home.projects")).key("projects-title").font(SIDEBAR_TITLE).color(p.text).truncate())
}

fn empty_state(p: &Pal) -> El {
    let inner = col()
        .key("projects-empty")
        .w_full()
        .max_w(440.0)
        .px(24.0)
        .gap(16.0)
        .items_center()
        .child(
            col()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(icon(&ic::FOLDER, 24.0).color(p.icon_muted).mb(8.0))
                .child(text(t!("settings.projects.empty.title")).font(EMPTY_TITLE).color(p.text).wrap().align(rune::Align::Center))
                .child(text(t!("settings.projects.empty.description")).font(EMPTY_DESC).color(p.muted).wrap().align(rune::Align::Center)),
        )
        .child(el().mt(24.0).child(
            button(t!("home.project.add"), ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .icon(&ic::PLUS)
                .on_press(|s: &mut App, tx: &mut Tx| s.open_project_dialog(tx))
                .build(&kit(p))
                .key("projects-empty-add"),
        ));
    col().w_full().grow(1.0).shrink().min_h(0.0).center().child(inner)
}

/// The ghost-muted Add project button (Automations' New button).
fn add_button(p: &Pal) -> El {
    IconButton::new(&ic::PLUS)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .label(t!("home.project.add"))
        .on_press(|s: &mut App, tx: &mut Tx| s.open_project_dialog(tx))
        .build(&kit(p))
        .key("projects-add")
        .help(t!("home.project.add"))
        .no_window_drag()
}

/// The page's filter search (Automations' sidebar search): the clear glyph only while a query
/// is present, over whatever the slot's editor holds.
fn search_field(s: &App, p: &Pal) -> El {
    let st = s.kernel.slots.get(&PROJECTS);
    let mut search = TextInput::new(&st.query)
        .placeholder(t!("settings.projects.search.placeholder"))
        .label(t!("settings.projects.search.placeholder"))
        .leading_icon(&ic::MAGNIFYING_GLASS)
        .spellcheck(false)
        .width(None)
        .height(28.0)
        .plain();
    if !st.query.text.is_empty() {
        search = search.clear_button().on_action(|s: &mut App, tx: &mut Tx| {
            let query = &mut s.kernel.slots.get_mut(&PROJECTS).query;
            query.replace_text("");
            query.focused = true;
            tx.instant();
        });
    }
    search
        .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&PROJECTS).query)
        .build(&kit(p))
        .key("projects-search")
        .radius(6.0)
        .fill(if st.query.text.is_empty() { Color::TRANSPARENT } else { p.hover })
        .hover(p.hover)
}

/// Board columns that fit `avail` at roughly `each` per card/tile.
fn board_cols(avail: f32, each: f32, min: usize, max: usize) -> usize {
    ((avail / each).floor() as usize).clamp(min, max)
}

/// Grid / tiles page: a centred shell, its header over the scrolling board.
fn board_page(s: &App, p: &Pal, panel_sz: [f32; 2], filtered: &[&Entry], tiles: bool) -> El {
    let w = if panel_sz[0] == 0.0 { 1080.0 } else { panel_sz[0] };
    let px_outer = if w >= WIDE_BP { ((w - MAX_SHELL_W) / 2.0 + 24.0).max(24.0) } else { 16.0 };
    let avail = (w - 2.0 * px_outer).min(MAX_SHELL_W);
    let cols = if tiles { board_cols(avail, 132.0, 2, 7) } else { board_cols(avail, 252.0, 1, 4) };

    let header = row()
        .key("projects-board-header")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(crate::view::sidebar::collapsed_slot(s))
        .child(text(t!("home.projects")).key("projects-title").font(SIDEBAR_TITLE).color(p.muted).truncate())
        .child(spacer())
        .child(el().w(240.0).grow(1.0).shrink().min_w(80.0).child(search_field(s, p)))
        .child(super::parts::view_switcher(s, p))
        .child(add_button(p));

    let fade = || rune::ScrollFade::strength(16.0);
    let viewport = col().w_full().grow(1.0).shrink().min_h(0.0).scroll_fade(fade());
    let content = col().key("projects-content").w_full().pt(8.0).pb(64.0).child(grid::board(s, p, filtered, cols, tiles));
    let scroller = session_view::scroller::scroller("projects-scroll").stable_gutter().build::<App>(p, viewport, content);

    row()
        .key("projects-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .px(px_outer)
        .child(
            col()
                .w_full()
                .max_w(MAX_SHELL_W)
                .h_full()
                .min_h(0.0)
                .pt(20.0)
                .child(header)
                .child(el().h(12.0))
                .child(scroller.grow(1.0)),
        )
}

/// List-detail page: Automations' two panes (list beside the inspector).
fn list_page(s: &App, p: &Pal, panel_sz: [f32; 2], filtered: &[&Entry]) -> El {
    let selected = selected_entry(s, filtered);
    let w = if panel_sz[0] == 0.0 { 1080.0 } else { panel_sz[0] };
    let h = if panel_sz[1] == 0.0 { 720.0 } else { panel_sz[1] };
    let wide = w >= WIDE_BP;
    let medium = wide && w < FULL_BP;

    let inspector = detail::inspector(s, p, selected);
    let fade = || rune::ScrollFade::strength(16.0);
    let sidebar_head = sidebar_header(s, p, !wide || medium);
    let list_vp = col().w_full().grow(1.0).shrink().min_h(0.0).scroll_fade(fade());
    let list_el = detail::pane(s, p, list_vp, filtered, selected);

    if wide {
        let side_w = if medium { 240.0 } else { 256.0 };
        let px_outer = if medium { 24.0 } else { ((w - MAX_SHELL_W) / 2.0 + 24.0).max(24.0) };
        let (side_pl, side_pr) = if medium { (16.0, 24.0) } else { (0.0, 12.0) };
        let content_ml = if medium { 0.0 } else { 28.0 };

        let sidebar = col()
            .key("projects-sidebar")
            .w(side_w)
            .h_full()
            .min_h(0.0)
            .pt(44.0)
            .pb(48.0)
            .pl(side_pl)
            .pr(side_pr)
            .child(sidebar_head)
            .child(list_el);

        let content_vp = col().grow(1.0).shrink().min_w(0.0).h_full().min_h(0.0).scroll_fade(fade());
        let content_inner = col().key("projects-detail-content").w_full().max_w(INSPECTOR_MAX_W).pt(48.0).pb(64.0).child(inspector);
        let content_scroll = session_view::scroller::scroller("projects-detail-scroll").stable_gutter().build::<App>(p, content_vp, content_inner);

        row()
            .key("projects-panel")
            .w_full()
            .h_full()
            .min_h(0.0)
            .px(px_outer)
            .child(sidebar)
            .child(col().grow(1.0).shrink().min_w(0.0).h_full().min_h(0.0).ml(content_ml).child(content_scroll))
    } else {
        let sidebar = col()
            .key("projects-sidebar")
            .w_full()
            .max_h((h * 0.42).max(160.0))
            .min_h(0.0)
            .px(16.0)
            .py(12.0)
            .child(sidebar_head)
            .child(list_el);
        let content_vp = col().w_full().grow(1.0).shrink().min_h(0.0).scroll_fade(fade());
        let content_inner = col().key("projects-detail-content").w_full().px(20.0).pt(24.0).pb(48.0).child(inspector);
        let content_scroll = session_view::scroller::scroller("projects-detail-scroll").stable_gutter().build::<App>(p, content_vp, content_inner);

        col()
            .key("projects-panel")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(sidebar)
            .child(el().w_full().h(0.5).fill(p.border_muted).a11y_hidden())
            .child(content_scroll)
    }
}

/// The list pane's head: title, the view switcher and Add project, then the search.
fn sidebar_header(s: &App, p: &Pal, show_toggle: bool) -> El {
    let title_row = row()
        .key("projects-header")
        .w_full()
        .h(28.0)
        .pl(6.0)
        .pr(4.0)
        .gap(8.0)
        .center_y()
        .window_drag()
        .children(show_toggle.then(|| crate::view::sidebar::collapsed_slot(s)))
        .child(text(t!("home.projects")).key("projects-title").font(SIDEBAR_TITLE).color(p.muted).truncate())
        .child(spacer())
        .child(super::parts::view_switcher(s, p))
        .child(add_button(p));
    col().w_full().mb(18.0).gap(14.0).child(title_row).child(search_field(s, p))
}
