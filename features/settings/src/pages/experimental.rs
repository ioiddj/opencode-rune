//! Settings › Experimental (`settings/experimental/experimental.tsx`): Organize vertical sidebar,
//! New question UI, and Rune's own Readability, Styled menus (macOS) and Snooze tabs; then the host's Developer section (Rewind).

use opencode_i18n::{key, t};
use opencode_ui::palette::Pal;
use opencode_ui::popup::PopupHost;
use rune::{El, Tx, col};

use super::{header, page};
use crate::host::SettingsHost;
use crate::preferences::{self, ChoiceCurrent, ChoiceWrite, PreferenceKey, PreferencePage, PreferenceRow, RowDescription, map_options};
use crate::{Choice as _, Organize, Settings, change_settings, list};

fn legacy_sidebar(st: &Settings, _: &dyn SettingsHost) -> bool {
    !st.new_navigation_enabled()
}

fn new_navigation_available(_: &Settings, _: &dyn SettingsHost) -> bool {
    crate::new_navigation::available()
}

fn question_composer_visible(_: &Settings, _: &dyn SettingsHost) -> bool {
    crate::question_composer_available()
}

/// Handwritten one-time migration and seeding for the New navigation experiment (`opencode#67793`).
fn set_new_navigation(s: &mut dyn SettingsHost, enable: bool, tx: &mut Tx) {
    if enable && !s.settings().new_navigation.seeded {
        s.migrate_new_navigation();
    }
    change_settings(s, |x| {
        if enable && !x.new_navigation.seeded {
            x.new_navigation = crate::new_navigation::seed(
                x.tab_layout,
                x.sidebar_organize,
                x.navigation,
                x.tab_grouping,
                &x.new_navigation,
            );
        } else {
            x.new_navigation.enabled = enable;
        }
    });
    s.sync_tab_layout(tx);
}

fn pick_organize(s: &mut dyn SettingsHost, id: &str, tx: &mut Tx) {
    change_settings(s, |x| x.sidebar_organize = Organize::parse(Some(id)));
    s.sync_tab_layout(tx);
}

fn pick_progress_mount(s: &mut dyn SettingsHost, id: &str, _tx: &mut Tx) {
    let mount = match id {
        "window-bottom" => "window-bottom",
        "timeline" => "timeline",
        _ => "chat",
    };
    change_settings(s, |x| x.progress_mount = Some(mount.to_owned()));
}

/// Static descriptors shared between the Experimental page and Settings search (`search::index`).
pub const PREFERENCES: &[PreferenceRow] = &[
    PreferenceRow::switch_host_tx(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-new-navigation", "new-navigation-switch"),
        key!("navigation.experiment.title"),
        key!("navigation.experiment.description"),
        |s| s.new_navigation.enabled,
        set_new_navigation,
    )
    .keywords("new navigation sidebar tabs sessions experiment")
    .visible(new_navigation_available),
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-tab-groups", "tab-groups-switch"),
        key!("settings.experimental.row.tabGroups.title"),
        key!("settings.experimental.row.tabGroups.description"),
        Settings::tab_groups,
        |x, on| x.tab_groups = Some(on),
    )
    .keywords("tab groups server project colors drag organize search sessions")
    .visible(legacy_sidebar),
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-sidebar-sections", "sidebar-sections-switch"),
        key!("rune.settings.experimental.row.sidebarSections.title"),
        key!("rune.settings.experimental.row.sidebarSections.description"),
        Settings::sidebar_sections,
        |x, on| x.sidebar_sections = Some(on),
    )
    .keywords("sections select multiple batch group headers collapse side tabs")
    .visible(legacy_sidebar),
    PreferenceRow::select(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-sidebar-organize", "settings-sidebar-organize-select"),
        key!("settings.experimental.row.sidebarOrganize.title"),
        RowDescription::Static(key!("settings.experimental.row.sidebarOrganize.description")),
        |_| map_options(Organize::options(), Organize::name, Organize::label),
        ChoiceCurrent::Static(|s| s.sidebar_organize.effective().name()),
        ChoiceWrite::Host(pick_organize),
    )
    .keywords("vertical side tabs projects recents organize sidebar")
    .visible(legacy_sidebar),
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-question-composer", "question-composer-switch"),
        key!("settings.experimental.row.questionComposer.title"),
        key!("settings.experimental.row.questionComposer.description"),
        Settings::question_composer,
        |x, on| x.question_composer = Some(on),
    )
    .keywords("question answers composer dock redesign")
    .visible(question_composer_visible),
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-new-code-mode-timeline", "new-code-mode-timeline-switch"),
        key!("settings.experimental.row.newCodeModeTimeline.title"),
        key!("settings.experimental.row.newCodeModeTimeline.description"),
        Settings::new_code_mode_timeline,
        |x, on| x.new_code_mode_timeline = Some(on),
    )
    .keywords("new code mode timeline flatten execute scripts tools"),
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-progress-events", "progress-events-switch"),
        key!("rune.settings.experimental.row.progressEvents.title"),
        key!("rune.settings.experimental.row.progressEvents.description"),
        Settings::progress_events,
        |x, on| x.progress_events = Some(on),
    )
    .keywords("progress events runs percent task file operations ndjson scripts apps"),
    PreferenceRow::select(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-progress-mount", "progress-mount-select"),
        key!("rune.settings.experimental.row.progressMount.title"),
        RowDescription::Static(key!("rune.settings.experimental.row.progressMount.description")),
        |_| {
            vec![
                ("chat".to_owned(), t!("rune.progress.mount.chat").to_owned()),
                ("timeline".to_owned(), t!("rune.progress.mount.timeline").to_owned()),
                ("window-bottom".to_owned(), t!("rune.progress.mount.windowBottom").to_owned()),
            ]
        },
        ChoiceCurrent::Static(|s| s.progress_mount()),
        ChoiceWrite::Host(pick_progress_mount),
    )
    .keywords("progress mount chat timeline window bottom strip")
    .visible(|s, _| s.progress_events()),
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-timeline-tiles", "timeline-tiles-switch"),
        key!("rune.settings.experimental.row.timelineTiles.title"),
        key!("rune.settings.experimental.row.timelineTiles.description"),
        Settings::timeline_tiles,
        |x, on| x.timeline_tiles = Some(on),
    )
    .keywords("timeline icon tiles squircle pip subagent script shell notice"),
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-readability", "readability-switch"),
        key!("rune.settings.experimental.row.readability.title"),
        key!("rune.settings.experimental.row.readability.description"),
        Settings::readability,
        |x, on| x.readability = Some(on),
    )
    .keywords("readability contrast line width measure typography halation font"),
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-snooze-tabs", "snooze-tabs-switch"),
        key!("rune.settings.experimental.row.snoozeTabs.title"),
        key!("rune.settings.experimental.row.snoozeTabs.description"),
        Settings::snooze_tabs,
        |x, on| x.snooze_tabs = Some(on),
    )
    .keywords("snooze later remind hide tabs away come back timer"),
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-tool-choice-recovery", "tool-choice-recovery-switch"),
        key!("settings.experimental.toolChoiceRecovery.title"),
        key!("settings.experimental.toolChoiceRecovery.description"),
        |s| s.new_navigation.recover_tool_choice,
        |x, on| x.new_navigation.recover_tool_choice = on,
    )
    .keywords("tool choice auto none required resend recovery provider error"),
    #[cfg(target_os = "macos")]
    PreferenceRow::switch(
        PreferencePage::Experimental,
        PreferenceKey::new("settings-styled-menus", "styled-menus-switch"),
        key!("rune.settings.experimental.row.styledMenus.title"),
        key!("rune.settings.experimental.row.styledMenus.description"),
        Settings::styled_menus,
        |x, on| x.styled_menus = Some(on),
    )
    .keywords("styled menus drawn popover native nsmenu context menu"),
];

pub fn view<H: SettingsHost + PopupHost + 'static>(s: &H, p: &Pal) -> El {
    let rows = preferences::render_rows(s, p, PREFERENCES);
    let developer = s.developer_section(p).map(|section| super::revealable(s, p, "record-glitches", 0.0, section));
    let body = col()
        .w_full()
        .gap(32.0)
        .child(list(p, "experimental-list", super::rows(s, p, 20.0, rows)))
        .children(developer);
    page(p, "settings-experimental-page", header(p, t!("settings.tab.experimental"), t!("settings.experimental.description")), body)
}
