//! List-detail layout: the project list (used first, the rest folded) beside the selected
//! project's inspector — identity, folder path, session meta, and its actions (new session,
//! edit, import, reveal, close).

use opencode_i18n::t;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::widgets::button;
use rune::{Color, Direction, El, TextStyle, Tx, col, row, text};
use rune_kit::{ButtonVariant, ControlSize};
use rune_theme_opencode::icons as ic;
use session_view::focus::FocusExt as _;

use crate::App;

use super::parts::{self, BODY, META, TITLE};
use super::{Entry, PROJECTS, name_of};

const GROUP_LABEL: TextStyle = TextStyle::new(12.0, 500.0).lh(16.0).tracking(-0.04);
const ROW_TITLE: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0).tracking(-0.04);
const ROW_SUB: TextStyle = TextStyle::new(11.0, 440.0).lh(14.0).tracking(-0.02);

/// The list beside the inspector: used projects lead without a header, the rest fold behind the
/// disclosure (flat while searching), as Settings › Projects splits them.
pub(super) fn pane(s: &App, p: &Pal, viewport: El, filtered: &[&Entry], selected: Option<&Entry>) -> El {
    let st = s.kernel.slots.get(&PROJECTS);
    let has_query = !st.query.text.trim().is_empty();
    let open = st.others_open;
    let (used, rest) = super::grid::split(filtered);
    let mut content = col().key("projects-list").w_full().gap(16.0);

    if filtered.is_empty() {
        content = content.child(
            row()
                .w_full()
                .px(6.0)
                .py(24.0)
                .justify_center()
                .child(text(t!("settings.projects.empty")).font(BODY).color(p.faint).wrap()),
        );
    }
    if !used.is_empty() {
        let mut section = col().key("projects-list-used").w_full().gap(4.0);
        for entry in &used {
            let picked = selected.is_some_and(|cur| cur.project.id == entry.project.id);
            section = section.child(row_item(s, p, entry, picked));
        }
        content = content.child(section);
    }
    if !rest.is_empty() {
        let mut section = col().key("projects-list-others").w_full().gap(4.0);
        if has_query {
            let label = t!("settings.projects.other");
            section = section.child(
                row()
                    .w_full()
                    .h(24.0)
                    .px(6.0)
                    .center_y()
                    .role("heading")
                    .label(label)
                    .child(text(label).font(GROUP_LABEL).color(p.muted)),
            );
        } else {
            section = section.child(parts::fold_header(s, p, rest.len()));
        }
        if open || has_query {
            for entry in &rest {
                let picked = selected.is_some_and(|cur| cur.project.id == entry.project.id);
                section = section.child(row_item(s, p, entry, picked));
            }
        }
        content = content.child(section);
    }

    session_view::scroller::scroller("projects-list-scroll").build::<App>(p, viewport, content)
}

fn row_item(s: &App, p: &Pal, entry: &Entry, picked: bool) -> El {
    let name = name_of(&entry.project);
    let id = entry.project.id.clone();
    let name_ink = if picked { p.text } else { p.muted };
    let sub_ink = if picked { p.muted } else { p.faint };
    let lines = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(text(name.clone()).font(ROW_TITLE).color(name_ink).group_color(p.text).w_full().truncate().dir(Direction::Auto))
        .child(text(entry.project.directory.clone()).font(ROW_SUB).color(sub_ink).w_full().truncate().dir(Direction::Auto));
    row()
        .key(format!("project-row-{id}"))
        .role("button")
        .label(name.clone())
        .focus_selected(picked)
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .focus_inset(p)
        .hover_group()
        .fill(if picked { p.layer3 } else { Color::TRANSPARENT })
        .hover(if picked { Color::TRANSPARENT } else { p.layer1 })
        .on_press(move |s: &mut App, tx: &mut Tx| {
            tx.instant();
            s.kernel.slots.get_mut(&PROJECTS).selected = Some(id.clone());
        })
        .child(crate::icons::badge(s, p, Some(&entry.project), &name))
        .child(lines)
}

/// The selected project's inspector: identity, actions, then the quiet labelled fields.
pub(super) fn inspector(s: &App, p: &Pal, entry: Option<&Entry>) -> El {
    let Some(entry) = entry else {
        return col().key("projects-detail-empty").w_full().child(row().w_full().child(parts::no_matches(p, "projects-detail-empty-row")));
    };
    let proj = &entry.project;
    let name = name_of(proj);
    let k = &kit(p);

    let new_entry = entry.clone();
    let new_btn = button(t!("command.session.new"), ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .icon(&ic::PLUS)
        .on_press(move |s: &mut App, tx: &mut Tx| super::open_new_session(s, &new_entry, tx))
        .build(k)
        .key("project-detail-new");
    let edit_entry = entry.clone();
    let edit_btn = button(t!("dialog.project.edit.title"), ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .icon(&ic::EDIT)
        .on_press(move |s: &mut App, tx: &mut Tx| super::edit(s, &edit_entry, tx))
        .build(k)
        .key("project-detail-edit");
    let dir = proj.directory.clone();
    let import_dir = dir.clone();
    let import_btn = button(t!("command.session.import"), ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .on_press(move |s: &mut App, tx: &mut Tx| s.import_session(&import_dir, tx))
        .build(k)
        .key("project-detail-import");
    let mut actions = row().key("projects-detail-actions").gap(8.0).center_y().child(new_btn).child(edit_btn).child(import_btn);
    // Reveal only for this computer's server (the checkout's source), as Home's menu does.
    let local = matches!(&*s.source, crate::Source::Live { server, .. } if server.is_local());
    if local {
        let reveal_dir = dir.clone();
        let reveal_name = name.clone();
        let reveal_btn = button(crate::view::location_card::reveal_label(), ButtonVariant::Outline)
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut App, _tx: &mut Tx| {
                let target = crate::view::location_card::reveal_target(s, &reveal_dir);
                if let Err(e) = target.and_then(|t| crate::view::location_card::reveal(&t)) {
                    if e == crate::view::location_card::MISSING_DIR_ERR {
                        crate::status_toast::fail(s, t!("home.project.missing.title"), t!("home.project.missing.description", name = reveal_name.clone()));
                    } else {
                        crate::status_toast::fail(s, t!("common.requestFailed"), e);
                    }
                }
            })
            .build(k)
            .key("project-detail-reveal");
        actions = actions.child(reveal_btn);
    }
    let close_entry = entry.clone();
    let close_btn = button(t!("common.close"), ButtonVariant::Danger)
        .control_size(ControlSize::Small)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            let server = close_entry.server.clone();
            let id = close_entry.project.id.clone();
            s.close_project(&server, &id, tx);
        })
        .build(k)
        .key("project-detail-close");
    actions = actions.child(close_btn);

    let server_label = crate::servers::runtime::label(&entry.server);
    let mut fields = col()
        .key("projects-detail-fields")
        .w_full()
        .gap(12.0)
        .child(parts::field(p, t!("settings.section.server"), text(server_label).font(META).color(p.text).truncate()))
        .child(parts::field(p, t!("rune.projects.detail.folder"), parts::copy_path(s, p, &proj.id, proj.directory.clone())));
    fields = fields.child(parts::field(
        p,
        t!("rune.projects.detail.sessions"),
        text(super::sessions_count(s, proj).to_string()).font(META).color(p.text),
    ));
    if proj.active > 0 {
        let active = crate::automations::format::relative_time(proj.active, s.now_minute_ms());
        fields = fields.child(parts::field(p, t!("rune.projects.detail.lastActive"), text(active).font(META).color(p.text).truncate()));
    }
    let worktrees = opencode_kit::model::project_sandboxes(&proj.id).len();
    fields = fields.child(parts::field(p, t!("rune.projects.detail.repos"), text(worktrees.to_string()).font(META).color(p.text)));

    col()
        .key("project-detail")
        .w_full()
        .gap(24.0)
        .child(
            row()
                .key("project-detail-head")
                .w_full()
                .gap(16.0)
                .items_center()
                .child(parts::badge(s, p, entry, 40.0))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(name).font(TITLE).color(p.text).w_full().truncate().dir(Direction::Auto))
                        .child(text(proj.directory.clone()).font(META).color(p.muted).w_full().truncate().dir(Direction::Auto)),
                ),
        )
        .child(actions)
        .child(fields)
}
