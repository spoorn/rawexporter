//! The Settings and Keyboard Shortcuts dialogs.

use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::setting::{
    SettingField, SettingGroup, SettingItem, SettingPage, Settings as SettingsView,
};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Keystroke, SharedString, Window, div, px};

use crate::commands::{SELECTION_HINTS, commands};
use crate::settings::{AppSettings, StartFolder, ThemeChoice, from_key, key_of};

/// Opens the Settings dialog. Changes apply and are saved as they're made.
pub fn open_settings(window: &mut Window, cx: &mut App) {
    // The settings view fills the height it's given, so give it room for every setting.
    window.open_dialog(cx, |dialog, _, _| {
        dialog
            .title("Settings")
            .width(px(720.))
            .child(div().h(px(460.)).child(settings_view()))
    });
}

/// Opens a list of the commands that have keys, and of how the selection is moved.
pub fn open_shortcuts(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        dialog
            .title("Keyboard Shortcuts")
            .width(px(560.))
            .child(shortcut_list(cx))
    });
}

fn settings_view() -> SettingsView {
    let theme = SettingItem::new(
        "Theme",
        SettingField::dropdown(
            options(&ThemeChoice::OPTIONS),
            |cx| key_of(&ThemeChoice::OPTIONS, AppSettings::get(cx).theme).into(),
            |key, cx| {
                if let Some(theme) = from_key(&ThemeChoice::OPTIONS, &key) {
                    AppSettings::update(cx, |settings| settings.theme = theme);
                }
            },
        ),
    )
    .description("Use the same light or dark mode as Windows, or always one of them.");

    let show_hidden = SettingItem::new(
        "Show hidden files and folders",
        SettingField::switch(
            |cx| AppSettings::get(cx).show_hidden,
            |show, cx| AppSettings::update(cx, |settings| settings.show_hidden = show),
        ),
    )
    .description(
        "Also show what Windows hides, and names that start with a dot. Protected system files \
         stay hidden.",
    );

    let start_in = SettingItem::new(
        "Start in",
        SettingField::dropdown(
            options(&StartFolder::OPTIONS),
            |cx| key_of(&StartFolder::OPTIONS, AppSettings::get(cx).start_in).into(),
            |key, cx| {
                if let Some(start_in) = from_key(&StartFolder::OPTIONS, &key) {
                    AppSettings::update(cx, |settings| settings.start_in = start_in);
                }
            },
        ),
    )
    .description("The folder the app opens when it starts.");

    SettingsView::new("settings").sidebar_width(px(160.)).page(
        SettingPage::new("General").groups([
            SettingGroup::new().title("Appearance").item(theme),
            SettingGroup::new()
                .title("Browsing")
                .items([show_hidden, start_in]),
        ]),
    )
}

/// A settings table as dropdown options: the stored key, and the label shown.
fn options<T>(table: &[(T, &'static str, &'static str)]) -> Vec<(SharedString, SharedString)> {
    table
        .iter()
        .map(|(_, key, label)| (SharedString::from(*key), SharedString::from(*label)))
        .collect()
}

fn shortcut_list(cx: &App) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let commands = commands();
    let command_rows = commands
        .iter()
        .filter(|command| command.menu.is_some() && !command.keys.is_empty())
        .map(|command| row(command.label, keys(command.keys)));
    let hint_rows = SELECTION_HINTS.iter().map(|(what, how)| {
        row(
            what,
            div()
                .text_color(muted)
                .child(SharedString::from(*how))
                .into_any_element(),
        )
    });
    v_flex().gap_2().children(command_rows).children(hint_rows)
}

fn row(label: &'static str, keys: AnyElement) -> impl IntoElement {
    h_flex()
        .justify_between()
        .gap_4()
        .child(SharedString::from(label))
        .child(keys)
}

fn keys(keys: &'static [&'static str]) -> AnyElement {
    h_flex()
        .gap_1()
        .children(
            keys.iter()
                .filter_map(|keys| Keystroke::parse(keys).ok())
                .map(Kbd::new),
        )
        .into_any_element()
}
