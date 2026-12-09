//! Shared pieces for the Projects page: typography, the secondary fold, the view switcher, the
//! copyable folder path, and the detail pane's labelled fields (Automations' inspector pieces).

use opencode_i18n::t;
use opencode_ui::palette::Pal;
use rune::{Direction, El, Icon, Spring, TextStyle, Tx, el, icon, row, text};
use rune_theme_opencode::icons as ic;
use session_view::focus::FocusExt as _;

use crate::App;

use super::{Entry, PROJECTS, View};

pub(super) const TITLE: TextStyle = TextStyle::new(15.0, 560.0).lh(20.0).tracking(-0.13);
pub(super) const BODY: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0).tracking(-0.04);
pub(super) const META: TextStyle = TextStyle::new(12.0, 440.0).lh(20.0);
pub(super) const FOLD: TextStyle = TextStyle::new(13.0, 530.0).lh(16.0);
pub(super) const COUNT: TextStyle = TextStyle::new(11.0, 530.0).lh(16.0);

const LABEL_W: f32 = 88.0;
const LABEL_GAP: f32 = 16.0;

/// A project's badge at `size` (Settings' 16 pt `project_badge`, bigger).
pub(super) fn badge(s: &App, p: &Pal, entry: &Entry, size: f32) -> El {
    s.appearance_state.icons.view(&crate::icons::palette(p), &entry.project, size)
}

/// Sessions count and last activity, one muted line (`12 sessions · 2h ago`).
pub(super) fn meta_line(s: &App, p: &Pal, entry: &Entry) -> El {
    let count = super::sessions_count(s, &entry.project);
    let mut body = format!("{}", opencode_i18n::plural!("rune.projects.sessionsCount", count));
    if entry.project.active > 0 {
        body.push_str(" · ");
        body.push_str(&crate::automations::format::relative_time(entry.project.active, s.now_minute_ms()));
    }
    text(body).font(META).color(p.faint).truncate().dir(Direction::Auto)
}

/// A labelled metadata row in the detail pane (`grid-cols-[88px_minmax(0,1fr)]`).
pub(super) fn field(p: &Pal, label: &str, values: El) -> El {
    row()
        .w_full()
        .gap(LABEL_GAP)
        .items_start()
        .child(text(label).w(LABEL_W).font(META).color(p.faint))
        .child(values.grow(1.0).shrink().min_w(0.0))
}

/// Clickable monospace folder path with hover copy glyph (Automations' `CopyPathButton`).
pub(super) fn copy_path(s: &App, p: &Pal, id: &str, full_path: String) -> El {
    let copy_key = format!("project-copy-path:{id}");
    let done = s.copied(&copy_key);
    let tip = if done { t!("automations.copied") } else { t!("automations.copy") };
    let glyph = if done {
        icon(&ic::CHECK, 14.0).color(p.success)
    } else {
        icon(&ic::COPY, 14.0).color(p.icon_muted).group_opacity(0.0, 1.0)
    };
    let path_copy = full_path.clone();
    row()
        .key("project-detail-folder")
        .role("button")
        .label(full_path.clone())
        .help(tip)
        .help_above()
        .help_open(done)
        .ml(-6.0)
        .px(6.0)
        .py(2.0)
        .gap(6.0)
        .center_y()
        .radius(5.0)
        .focus_inset(p)
        .hover_group()
        .hover(p.hover)
        .hover_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            tx.copy(path_copy.clone());
            s.mark_copied(copy_key.clone(), tx);
        })
        .child(text(full_path).font(META).color(p.muted).group_color(p.text).dir(Direction::Ltr).truncate_head().shrink().min_w(0.0))
        .child(row().size(16.0, 16.0).center().child(glyph))
}

/// The Other-projects fold: triangle, title and count badge (Settings' fold).
pub(super) fn fold_header(s: &App, p: &Pal, count: usize) -> El {
    let open = s.kernel.slots.get(&PROJECTS).others_open;
    let label = t!("settings.projects.other");
    let triangle = icon(&ic::FILL_TRIANGLE_DOWN, 14.0)
        .color(p.icon_muted)
        .group_color(p.icon)
        .icon_rotation(if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 })
        .motion(Spring::NONE)
        .mirror_in_rtl();
    row()
        .key("projects-others-toggle")
        .role("button")
        .label(label)
        .expanded(open)
        .h(28.0)
        .pl(4.0)
        .pr(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .focus_inset(p)
        .hover_group()
        .on_press(|s: &mut App, tx: &mut Tx| {
            tx.instant();
            let st = s.kernel.slots.get_mut(&PROJECTS);
            st.others_open = !st.others_open;
        })
        .child(text(label).font(FOLD).color(p.muted).group_color(p.text))
        .child(triangle)
        .child(
            row()
                .h(16.0)
                .min_w(16.0)
                .px(4.0)
                .center()
                .radius(3.0)
                .fill(p.layer2)
                .child(text(count.to_string()).font(COUNT).color(p.muted)),
        )
}

/// One view-switcher button (grid / tiles / list): the pressed wash while its view shows.
pub(super) fn view_button(s: &App, p: &Pal, mode: View) -> El {
    let (key, label, glyph): (&str, &str, &'static Icon) = match mode {
        View::Grid => ("projects-view-grid", t!("rune.projects.view.grid"), &super::GRID_ICON),
        View::Tiles => ("projects-view-tiles", t!("rune.projects.view.tiles"), &super::TILES_ICON),
        View::List => ("projects-view-list", t!("rune.projects.view.list"), &ic::BULLET_LIST),
    };
    let active = s.kernel.slots.get(&PROJECTS).view == mode;
    let mut b = el()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .expanded(active)
        .size(28.0, 28.0)
        .radius(6.0)
        .center()
        .focus_inset(p)
        .no_window_drag()
        .hover_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
        .child(icon(glyph, 16.0).color(if active { p.icon } else { p.icon_muted }));
    b = if active { b.fill(p.pressed) } else { b.hover(p.hover).press(p.pressed) };
    b.on_press(move |s: &mut App, tx: &mut Tx| {
        tx.instant();
        s.kernel.slots.get_mut(&PROJECTS).view = mode;
    })
}

/// The three view-switcher buttons in a row.
pub(super) fn view_switcher(s: &App, p: &Pal) -> El {
    row()
        .key("projects-view-switcher")
        .gap(4.0)
        .center_y()
        .child(view_button(s, p, View::Grid))
        .child(view_button(s, p, View::Tiles))
        .child(view_button(s, p, View::List))
}

/// A quiet centred line for a section with no matches.
pub(super) fn no_matches(p: &Pal, key: &str) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .px(6.0)
        .py(24.0)
        .justify_center()
        .child(text(t!("settings.projects.empty")).font(BODY).color(p.faint).wrap())
}
