//! The model picker: Desktop's `DialogSelectModel` (`providers/models/select-dialog.tsx:629-1124`,
//! `select-dialog.css`), a dialog centred over the scrim rather than a popover on the composer.
//!
//! - **The dialog** (`select-dialog.css:40-45`, `shell/commands/dialog.css:6-12`): 480 wide
//!   and 480 tall, less 24 and 96 in a small window, 12 pt corners on `bg-base`, floating.
//! - **The search** (`select-dialog.css:49-96`): Search models, with Connect an integration and
//!   Manage models at its end, and a hairline under it.
//! - **The list** (`select-dialog.css:98-187`): Favorites, Recent, then each provider, under
//!   headers that stick for the whole list; 28 pt rows with the check before the name, and on
//!   the lit row its effort, "Default ›", whose flyout ([`super::flyout`]) opens beside it.

use std::borrow::Cow;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use opencode_kit::model::{effort_label, is_default_effort};
use rune::{El, GrowthSpec, Icon, Span, Spring, Transition, Tx, col, el, icon, rich, row, text};
use rune_theme_opencode::icons as ic;

use super::{FAVORITES, FREE, Item, Kind, ModelAction, PickerHost, WorkspaceRole, flyout, hover, workspace};
use crate::palette::{Elevate as _, Pal};
use crate::popover::{self as pop, LIST};
use crate::style::UI;

/// `<Dialog size="large" fit>` (`select-dialog.tsx`): the large size, 32 short of a narrower window
/// and 96 short of a shorter one (the scrim's padding). It fits its rows up to the size's
/// height, its top edge where the full-height dialog's would be (`dialog.css:166-176`).
const SIZE: crate::dialog::DialogSize = crate::dialog::DialogSize::Large;
/// `search-list-empty`: "No model results" in the middle of 120 pt.
const EMPTY_H: f32 = 120.0;
/// `model-dialog-variant`: the lit row's effort is at most 120 wide.
const VARIANT_W: f32 = 120.0;
/// The favorite star after a model's name: smaller than the 16 pt slot, so it sits at the
/// name's cap height rather than over it.
const STAR: f32 = 12.0;

static STAR_FILLED: Icon = Icon {
    name: "star-filled",
    view: 16.0,
    body: r#"<path d="M8 2.25L9.85 6L13.98 6.6L10.99 9.52L11.69 13.63L8 11.69L4.31 13.63L5.01 9.52L2.02 6.6L6.15 6Z" fill="currentColor" stroke="currentColor" stroke-linejoin="round"/>"#,
};

/// A favorite model's star, where it isn't already under Favorites (a search lists each model
/// under its provider). Desktop's dialog shows no mark here, so a search can't tell which of a
/// model's providers is the favorite without opening its flyout; this mark is Rune's addition.
pub(super) fn favorite_star(p: &Pal) -> El {
    icon(&STAR_FILLED, STAR).key("favorite").color(p.icon_muted)
}

/// The scrim, the dialog and the lit model's flyout, while the model picker is open.
pub fn layer<S: PickerHost>(s: &S, p: &Pal) -> Vec<El> {
    // A press on the scrim closes it and hands focus back to the composer, as Desktop's picker
    // does on an outside click.
    let scrim = col().key("picker-model-scrim").absolute(0.0, 0.0).w_full().h_full().px(16.0).py(48.0).center()
        .fill(p.scrim)
        .transition(Transition::none())
        .focusable(false)
        .on_press(|s: &mut S, tx: &mut Tx| {
            tx.instant();
            s.close_picker(true);
        })
        // Desktop's dialog: Tab cycles its search, Connect and Manage; Escape or a press outside
        // closes it and the composer takes the keys back. The modal is the scrim rather than the
        // dialog, as Desktop's overlay holds both, so the pointer over the scrim still reaches the
        // flyout's watch (`hover::watch`) and the flyout drawn after it.
        .escape_band(rune::EscapeBand::MODAL)
        .modal_tx(true, |s: &mut S, tx: &mut Tx| {
            tx.instant();
            if s.pickers().header_menu.is_open() {
                workspace::dispatch_header_menu(s, workspace::HeaderMenuEvent::Close, tx);
            } else {
                s.close_picker(true);
            }
        })
        // The size's box holds the fitting dialog at its top; the room under it is the scrim's.
        .child(col().key("picker-model-box").w_full().max_w(SIZE.width(f32::INFINITY)).h(SIZE.height(f32::INFINITY)).shrink().min_h(0.0).child(dialog(s, p)));
    let mut out = vec![hover::watch::<S>(scrim)];
    out.extend(flyout::view(s, p));
    out
}

fn dialog<S: PickerHost>(s: &S, p: &Pal) -> El {
    let pk = s.pickers();
    // The list is built once here and shared with its rows and the active row, not rebuilt per use
    // (and not at all on a frame whose query, catalog, prefs and locale are unchanged).
    let items = s.picker_items_cached();
    let active_desc = flyout::active_option_key(s)
        .or_else(|| s.picker_active(&items).map(|k| format!("option-{k}")));
    let field = pop::search_field(p, "picker-search", &pk.search, opencode_i18n::t!("dialog.model.search.placeholder"))
        .label_static(opencode_i18n::t!("dialog.model.search.placeholder"))
        .active_descendant(active_desc.unwrap_or_default())
        .on_edit(|s: &mut S| &mut s.pickers_mut().search)
        .on_input_change(|s: &mut S, _: &mut Tx| s.pickers_mut().query_changed())
        .on_input_key(|s: &mut S, ev, tx| s.picker_key(ev, tx) || s.picker_search_key(ev, tx));
    let trailing: Vec<El> = s.picker_model_actions().into_iter().map(|a| model_action::<S>(p, a)).collect();
    col()
        .key("picker-model")
        .role("dialog")
        .label_static(opencode_i18n::t!("dialog.model.select.title"))
        .w_full()
        .shrink()
        .min_h(0.0)
        .radius(LIST.radius())
        .fill(p.bg_base)
        .elevate(p.overlay)
        .transition(Transition::none())
        .motion(Spring::NONE)
        .instant_changes()
        // Presses on its own space stay in it, off the scrim.
        .on_press(|_: &mut S| {})
        .on_key(|s: &mut S, ev, tx| workspace::header_menu_key(s, ev, tx))
        .child(
            col()
                .w_full()
                .shrink()
                .min_h(0.0)
                .clip_rounded(LIST.radius())
                .child(pop::search_row(p, "picker-search-row", field, trailing))
                .child(list(s, p, &items)),
        )
}

/// One row of the flattened list: a group header or a model option, with the height the layout
/// gives it and the gap above it baked in, so `virtual_rows` measures the same heights
/// `pop::List` counted.
struct FlatRow {
    key: String,
    height: f32,
    above: f32,
    /// The row's top in content points, its gap above included.
    top: f32,
    kind: FlatKind,
}

/// The flattened list for one items/version pair: rows, header tops and the keys' hash.
pub(crate) struct FlatData {
    rows: Rc<Vec<FlatRow>>,
    headers: Vec<hover::HeaderSpan>,
    total_h: f32,
    version: u64,
}

enum FlatKind {
    Header { heading: String, lead: Option<usize> },
    Option(usize),
}

/// The results under its search, as tall as their rows up to the dialog's height.
///
/// Only the rows in (and near) the viewport are built: the list is flattened header/option
/// rows fed to `virtual_rows`, each option memoized by everything it draws, so a hover
/// crossing rebuilds at most the two rows whose lit state changed. A header that scrolls
/// past the top is off-window and unbuilt, so the pinned group header is an overlay over
/// the viewport, switched by the poll when the scroll crosses into another group.
fn list<S: PickerHost>(s: &S, p: &Pal, items: &Rc<Vec<Item>>) -> El {
    let pk = s.pickers();
    let query = pk.search.text.trim().to_lowercase();
    let favorited: Rc<HashSet<String>> = {
        let ver = pk.prefs.version();
        let hit = pk.fav_cache.borrow().as_ref().filter(|(v, _)| *v == ver).map(|(_, f)| f.clone());
        match hit {
            Some(f) => f,
            None => {
                let f: Rc<HashSet<String>> = Rc::new(pk.prefs.favorites.iter().cloned().collect());
                *pk.fav_cache.borrow_mut() = Some((ver, f.clone()));
                f
            }
        }
    };
    let active = s.picker_active(items);
    let selected = s.picker_current(Kind::Model);
    let ws_header = s.picker_workspace_header();

    let flat_key = ws_header.is_some();
    let flat: Rc<FlatData> = {
        // The items Rc itself is kept in the cache entry, so its address cannot be reused by a
        // later allocation while the flattening of it is still served.
        let hit = pk.flat_cache.borrow().as_ref().filter(|(rc, lead, _)| Rc::ptr_eq(rc, items) && *lead == flat_key).map(|(_, _, f)| f.clone());
        match hit {
            Some(f) => f,
            None => {
                let mut rows: Vec<FlatRow> = Vec::with_capacity(items.len() + 8);
                let mut headers: Vec<hover::HeaderSpan> = Vec::new();
                let mut y = 0.0f32;
                let mut group = "";
                for (idx, item) in items.iter().enumerate() {
                    if item.group != group {
                        let heading = if item.heading.is_empty() { item.group.as_str() } else { item.heading.as_str() };
                        let lead = (item.workspace == Some(WorkspaceRole::Lead) && ws_header.is_some()).then_some(idx);
                        let content_h = if lead.is_some() { workspace::lead_header_height(item) } else { pop::HEADER_H };
                        let height = LIST.head + content_h;
                        let above = if rows.is_empty() { 0.0 } else { LIST.row_gap };
                        headers.push((y + above, height, heading.to_owned(), lead));
                        rows.push(FlatRow { key: format!("group-{}", item.group), height, above, top: y + above, kind: FlatKind::Header { heading: heading.to_owned(), lead } });
                        y += above + height;
                        group = item.group.as_str();
                    }
                    let above = LIST.row_gap;
                    rows.push(FlatRow { key: format!("option-{}", item.key), height: LIST.row_h, above, top: y + above, kind: FlatKind::Option(idx) });
                    y += above + LIST.row_h;
                }
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                (flat_key, opencode_i18n::locale().id()).hash(&mut hasher);
                rows.iter().for_each(|r| {
                    (r.key.as_str(), r.height.to_bits()).hash(&mut hasher);
                    if let FlatKind::Header { heading, .. } = &r.kind {
                        heading.hash(&mut hasher);
                    }
                });
                let f = Rc::new(FlatData { rows: Rc::new(rows), headers, total_h: y + LIST.inset, version: hasher.finish() });
                *pk.flat_cache.borrow_mut() = Some((items.clone(), flat_key, f.clone()));
                *pk.hover.list_scroll.headers.borrow_mut() = f.headers.clone();
                f
            }
        }
    };
    let rows = &flat.rows;
    let lit_y = active.as_ref().and_then(|a| rows.iter().find(|r| matches!(r.kind, FlatKind::Option(i) if items[i].key == *a)).map(|r| r.top));

    let pal = *p;
    let content = if items.is_empty() {
        col().key("picker-options").w_full().padding(LIST.inset).pt(0.0)
            .child(el().key("picker-empty").w_full().h(EMPTY_H).center().transition(Transition::none())
                .child(text(opencode_i18n::t!("dialog.model.empty")).font(UI).color(p.muted)))
    } else {
        let under = lit_y.map(|ly| pop::slide_highlight(s.knobs(), p.hover, LIST, ly, &pk.search.text));
        let rows_rc = flat.rows.clone();
        let items_rc = items.clone();
        let query_rc = Rc::new(query);
        let favorited_rc = favorited.clone();
        let selected_rc = Rc::new(selected);
        let active_rc = Rc::new(active);
        let rows_version = flat.version;
        let key_rows = rows_rc.clone();
        let build_rows = rows_rc.clone();
        let virtual_el = col().key("picker-options-rows").w_full().growth(GrowthSpec::default())
            .virtual_rows(
                rows_rc.len(),
                LIST.row_h,
                move |_, i| Cow::Owned(key_rows[i].key.clone()),
                move |s: &S, i| {
                    let flat = &build_rows[i];
                    let child: El = match &flat.kind {
                        FlatKind::Header { heading, lead } => {
                            let inner: El = match *lead {
                                Some(li) => match s.picker_workspace_header() {
                                    Some(info) => workspace::lead_header(s, &pal, &info, &items_rc[li], Some(format!("option-{}", items_rc[li].key))),
                                    None => text(heading.clone()).font(pop::HEADER).color(pal.faint).shrink().truncate(),
                                },
                                None => text(heading.clone()).font(pop::HEADER).color(pal.faint).shrink().truncate(),
                            };
                            row().key(flat.key.clone()).transition(Transition::none()).h(flat.height).mx(-LIST.inset)
                                .pl(LIST.inset + LIST.pad_l + pop::SLOT + LIST.gap).pr(LIST.inset).pt(LIST.head).pb(2.0)
                                .child(row().key("label").grow(1.0).shrink().min_w(0.0).h_full().center_y().fill(pal.bg_base).child(inner))
                        }
                        FlatKind::Option(idx) => {
                            let item = &items_rc[*idx];
                            let lit = active_rc.as_deref() == Some(item.key.as_str());
                            let is_sel = selected_rc.as_str() == item.key.as_str();
                            let budget = s.model_budget(&item.key);
                            let effort = lit.then(|| s.model_effort(&item.key).unwrap_or_default());
                            let mut h = std::collections::hash_map::DefaultHasher::new();
                            (lit, is_sel, favorited_rc.contains(item.key.as_str()), item.free, item.latest, pal.theme, pal.generation, pal.dark, opencode_i18n::locale().id()).hash(&mut h);
                            (&*query_rc, item.label.as_str(), item.note.as_str(), item.group.as_str()).hash(&mut h);
                            budget.hash(&mut h);
                            effort.hash(&mut h);
                            rune::memo(format!("option-{}", item.key), h.finish(), || model_row(s, &pal, item, lit, is_sel, &query_rc, &favorited_rc))
                        }
                    };
                    el().w_full().pt(flat.above).child(child)
                },
            )
            .virtual_rows_version(rows_version);
        col().key("picker-options").w_full().padding(LIST.inset).pt(0.0)
            .children(under)
            .child(virtual_el)
    };
    let total_h = if items.is_empty() { EMPTY_H + LIST.inset } else { flat.total_h };

    // The pinned group header: the group the poll last crossed into, shown while its own
    // header is scrolled past and the next has not reached the top yet.
    let offset = pk.hover.list_scroll.offset.get();
    let overlay = pk.hover.list_group.get().and_then(|gi| {
        let stored = pk.hover.list_scroll.headers.borrow();
        let (top, height, heading, lead) = stored.get(gi)?;
        let next = stored.get(gi + 1).map(|h| h.0);
        (offset > *top && next.is_none_or(|nt| offset + height < nt)).then(|| {
            // Fades out over the last 16 pt before the next header reaches the top, as the
            // stuck header's label did (`select-dialog.tsx:785-818`).
            let fade = next.map_or(1.0, |nt| ((nt - offset - height) / 16.0).clamp(0.0, 1.0));
            (heading.clone(), *height, *lead, fade)
        })
    });
    let overlay_el = overlay.map(|(heading, height, lead, fade)| {
        let inner: El = match lead {
            Some(li) => match s.picker_workspace_header() {
                Some(info) => workspace::lead_header(s, p, &info, &items[li], Some(format!("option-{}", items[li].key))),
                None => text(heading).font(pop::HEADER).color(p.faint).shrink().truncate(),
            },
            None => text(heading).font(pop::HEADER).color(p.faint).shrink().truncate(),
        };
        col().key("picker-stuck-header").absolute(0.0, 0.0).w_full().inert()
            .child(row().key("picker-stuck-label").h(height).pl(LIST.inset + LIST.pad_l + pop::SLOT + LIST.gap).pr(LIST.inset).pt(LIST.head).pb(2.0)
                .child(row().key("label").grow(1.0).shrink().min_w(0.0).h_full().center_y().fill(p.bg_base).opacity(fade).child(inner)))
            .child(el().key("shade").absolute(0.0, height).w_full().h(16.0)
                .linear_gradient(std::f32::consts::PI, opencode_ui::style::eased_fade(p.bg_base)))
    });

    let offset_cell = pk.hover.list_scroll.offset.clone();
    let viewport = col().w_full().h(total_h).shrink().min_h(0.0)
        .scroll_fade(rune::ScrollFade::strength(24.0).linear().end_only())
        .scroll_margin(36.0)
        .on_scroll_offset(move |at: rune::ScrollPos| offset_cell.set(at.offset[1]));
    let scroller = opencode_ui::scroller::scroller("picker-scroll")
        .bar(opencode_ui::scroller::Bar::MenuScroll)
        .build::<S>(p, viewport, content);
    let stack = el().key("picker-scroll-stack").w_full()
        .children([scroller.shrink().min_h(0.0)])
        .children(overlay_el);
    hover::scroll::<S>(stack)
}

/// A model's row (`select-dialog.tsx:911-979`, `select-dialog.css:177-218`): its check slot, its
/// name with the query marked, its provider after it in Favorites and Recent, Free and Latest,
/// and on the lit row the effort it would run with and a chevron. A press picks it.
fn model_row<S: PickerHost>(s: &S, p: &Pal, item: &Item, lit: bool, selected: bool, query: &str, favorited: &HashSet<String>) -> El {
    let key = item.key.clone();
    let pick = key.clone();
    let name = match search_match(&item.label, query) {
        Some(r) => rich(item.label.clone(), vec![Span::new(r.start, r.end).color(p.accent)]),
        None => text(item.label.clone()),
    };
    let starred = item.group != FAVORITES && favorited.contains(key.as_str());
    // The Free group's header already says so (`select-dialog.tsx:1136`).
    let show_free_badge = item.free && item.group != FREE;
    let words = row().key("name").grow(1.0).shrink().min_w(0.0).gap(6.0).center_y()
        .child(name.key("label").font(UI).color(p.text).shrink().truncate())
        .children(starred.then(|| favorite_star(p)))
        .children((!item.note.is_empty()).then(|| text(item.note.clone()).key("note").font(UI).color(p.faint).shrink().truncate()))
        .children(show_free_badge.then(|| pop::badge(p, opencode_i18n::t!("model.tag.free"))))
        .children(item.latest.then(|| pop::badge(p, opencode_i18n::t!("model.tag.latest"))));
    let budget = s.model_budget(&key);
    let effort = lit.then(|| {
        let raw = s.model_effort(&key).unwrap_or_default();
        if is_default_effort(&raw) { opencode_i18n::t!("rune.picker.effort.automatic").to_owned() } else { effort_label(&raw) }
    });
    let variant = effort.as_ref().map(|label| {
        row().key("variant").shrink().min_w(0.0).max_w(VARIANT_W).center_y()
            .child(text(label.clone()).font(UI).color(p.muted).shrink().truncate())
            .child(icon(&ic::CHEVRON_RIGHT, pop::SLOT).mirror_in_rtl().color(p.icon_muted).offset(0.0, 0.5))
    });
    // `Role::ListBoxOption` is a leaf in Rune's accessibility tree, so include budget, provider
    // note, tags, and current effort in the row's accessible description.
    let mut desc_parts: Vec<&str> = Vec::new();
    if starred {
        desc_parts.push(opencode_i18n::t!("rune.model.favorited"));
    }
    if !item.note.is_empty() {
        desc_parts.push(&item.note);
    }
    if show_free_badge {
        desc_parts.push(opencode_i18n::t!("model.tag.free"));
    }
    if item.latest {
        desc_parts.push(opencode_i18n::t!("model.tag.latest"));
    }
    if let Some(label) = effort.as_deref() {
        desc_parts.push(label);
    }
    if let Some((label, _)) = budget.as_ref() {
        desc_parts.push(label.as_str());
    }
    let mut r = row()
        .key(format!("option-{}", item.key))
        .role("option")
        .label(item.label.clone())
        .checked(selected)
        .transition(Transition::none())
        .h(LIST.row_h)
        .w_full()
        .pl(LIST.pad_l)
        .pr(LIST.pad_r)
        .gap(LIST.gap)
        .center_y()
        .radius(LIST.row_radius)
        .on_press(move |s: &mut S, tx: &mut Tx| s.choose_picker_tx(&pick, tx))
        .child(row().key("check").size(pop::SLOT, pop::SLOT).center().children(selected.then(|| icon(&ic::CHECK, pop::SLOT).color(p.icon))))
        .child(words)
        .children((!lit).then_some(budget.as_ref()).flatten().map(|(label, reached)|
            text(label.clone()).font(UI).color(if *reached { p.v2.danger.fg } else { p.faint })))
        .children(variant);
    if !desc_parts.is_empty() {
        r = r.description(desc_parts.join(", "));
    }
    // The pointer on it, and its hover change (not `on_hover`: its commit would animate the
    // highlight from row to row), are the flyout's (`hover::row`).
    hover::row::<S>(r, &key)
}

/// Where the query first shows in a model's name, ignoring case: the one stretch Desktop's
/// `SearchHighlight` marks (`search-list.tsx:385-411`). None when it isn't there as typed, or
/// when lowercasing moves the name's offsets. `needle` is the already-lowercased query, done once
/// per frame rather than once per row.
fn search_match(name: &str, needle: &str) -> Option<std::ops::Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let hay = name.to_lowercase();
    if hay.len() != name.len() {
        return None;
    }
    hay.find(needle).map(|at| at..at + needle.len())
}

/// A `ghost-muted` button at the search's end (`select-dialog.tsx:1010-1034`): it closes the
/// dialog and opens Manage models, or hands Connect to the host. Its tooltip sits above it
/// (`Tooltip placement="top" gutter={4}`).
fn model_action<S: PickerHost>(p: &Pal, action: ModelAction) -> El {
    let (key, glyph) = match action {
        ModelAction::Connect => ("picker-connect", &ic::PLUS),
        ModelAction::Manage => ("picker-manage", &ic::OUTLINE_SLIDERS),
    };
    pop::search_button::<S>(p, key, glyph, action.label(), move |s: &mut S, tx: &mut Tx| {
        tx.instant();
        s.close_picker(false);
        match action {
            ModelAction::Manage => s.pickers_mut().open_manage(),
            ModelAction::Connect => s.picker_model_action(action, tx),
        }
    })
    .help_above()
}
