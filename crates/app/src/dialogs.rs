//! The Settings and Keyboard Shortcuts dialogs.

use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::setting::{
    RenderOptions, SettingField, SettingGroup, SettingItem, SettingPage, Settings as SettingsView,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Axis, Entity, Hsla, Keystroke, SharedString, TestSupportExt as _, Window, div,
    px,
};

use crate::commands::{SELECTION_HINTS, commands};
use crate::settings::{
    Accent, AppSettings, DarkTheme, FillWith, StartFolder, ThemeChoice, from_key, key_of,
};
use crate::themes;
use crate::viewer::{self, Tool};

/// Opens the Settings dialog. Changes apply and are saved as they're made, but for an accent
/// dragged in the color picker, saved once the picker closes. Gives the picker, for tests.
pub fn open_settings(window: &mut Window, cx: &mut App) -> Entity<ColorPickerState> {
    let picker = accent_picker(window, cx);
    let shown = picker.clone();
    // The settings view fills the height it's given, so give it room for every setting. The
    // dialog builds it again for each frame, so the Accent row follows the dark theme picked.
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .title("Settings")
            .width(px(720.))
            .child(div().h(px(540.)).child(settings_view(&shown, cx)))
    });
    picker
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

fn settings_view(picker: &Entity<ColorPickerState>, cx: &App) -> SettingsView {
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

    let dark_theme = SettingItem::new(
        "Dark theme",
        SettingField::dropdown(
            options(&DarkTheme::OPTIONS),
            |cx| key_of(&DarkTheme::OPTIONS, AppSettings::get(cx).dark_theme).into(),
            |key, cx| {
                if let Some(dark_theme) = from_key(&DarkTheme::OPTIONS, &key) {
                    AppSettings::update(cx, |settings| settings.dark_theme = dark_theme);
                }
            },
        ),
    )
    .description("The colors the app uses while it's dark.");

    let picker = picker.clone();
    let accent = SettingItem::new(
        "Accent",
        SettingField::render(
            move |options: &RenderOptions, _: &mut Window, cx: &mut App| {
                accent_field(&picker, options.is_disabled(), cx)
            },
        ),
    )
    .description("The color of what's selected, and of buttons and sliders, in One Dark Pro.")
    .layout(Axis::Vertical)
    // Black has its own: white.
    .disabled(AppSettings::get(cx).dark_theme != DarkTheme::OneDarkPro);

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

    // What each retouch tool's Remove fills with, as the edit panel picks it too.
    let has_lama = viewer::has_lama(cx);
    let fill_with = |tool: Tool, title: &'static str, description: &'static str| {
        let options = FillWith::OPTIONS
            .iter()
            .map(|&(engine, key, _)| {
                let label = FillWith::label(engine, has_lama);
                (SharedString::from(key), SharedString::from(label))
            })
            .collect();
        SettingItem::new(
            title,
            SettingField::dropdown(
                options,
                move |cx| {
                    let engine = AppSettings::get(cx).fill_with.of(Some(tool));
                    key_of(&FillWith::OPTIONS, engine).into()
                },
                move |key, cx| {
                    if let Some(engine) = from_key(&FillWith::OPTIONS, &key) {
                        AppSettings::update(cx, |settings| settings.fill_with.set(tool, engine));
                    }
                },
            ),
        )
        .description(description)
    };
    let fills = [
        fill_with(
            Tool::Lasso,
            "Lasso",
            "What Remove fills what a lasso selects with.",
        ),
        fill_with(
            Tool::Brush,
            "Brush",
            "What Remove fills what the Brush paints over with.",
        ),
        fill_with(
            Tool::Wand,
            "Wand",
            "What Remove fills what the Wand picks with.",
        ),
        fill_with(
            Tool::Heal,
            "Heal",
            "What Heal fills a spot with. The built-in fill takes it out at once.",
        ),
    ];

    SettingsView::new("settings")
        .sidebar_width(px(160.))
        .page(
            SettingPage::new("General").groups([
                SettingGroup::new()
                    .title("Appearance")
                    .items([theme, dark_theme, accent]),
                SettingGroup::new()
                    .title("Browsing")
                    .items([show_hidden, start_in]),
            ]),
        )
        .page(
            SettingPage::new("Editing").group(
                SettingGroup::new()
                    .title("Remove fills with")
                    .description(
                        "LaMa, an AI model, makes out what's behind what's taken out, in a second \
                         or two. The built-in fill copies from what's around it.",
                    )
                    .items(fills),
            ),
        )
}

/// The Accent row's color picker, for any color. A color dragged in its sliders the app takes on
/// at once, and the settings keep once the picker closes, or goes with the dialog: written at
/// each move, they'd wait for the disk at each. A color picked from its swatches, or typed in its
/// hex field, closes it, and is saved at once.
fn accent_picker(window: &mut Window, cx: &mut App) -> Entity<ColorPickerState> {
    let accent = themes::hsla_of(AppSettings::get(cx).accent);
    let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(accent));
    cx.subscribe(&picker, |picker, event: &ColorPickerEvent, cx| {
        let ColorPickerEvent::Change(Some(color)) = event else {
            return;
        };
        let accent = themes::accent_of(*color);
        if picker.read(cx).is_open() {
            AppSettings::update_unsaved(cx, |settings| settings.accent = accent);
        } else {
            AppSettings::update(cx, |settings| settings.accent = accent);
        }
    })
    .detach();
    cx.observe(&picker, |picker, cx| {
        if !picker.read(cx).is_open() {
            AppSettings::save(cx);
        }
    })
    .detach();
    cx.observe_release(&picker, |_, cx| AppSettings::save(cx))
        .detach();
    picker
}

/// The Accent row: a swatch for each accent offered, the one picked ringed, then the field that
/// opens the color picker. While One Dark Pro isn't the dark theme they take no clicks, the field
/// a copy of the picker's, which can't be turned off.
fn accent_field(picker: &Entity<ColorPickerState>, disabled: bool, cx: &App) -> AnyElement {
    let accent = AppSettings::get(cx).accent;
    let theme = cx.theme();
    let swatches = themes::ACCENTS.iter().enumerate().map(|(at, preset)| {
        let picked = preset.accent == accent;
        let swatch = div()
            .id(("accent", at))
            .test_support()
            .aria_label(SharedString::from(preset.name))
            .aria_selected(picked)
            .p(px(2.))
            .rounded_full()
            .border_2()
            .border_color(if picked {
                theme.foreground
            } else {
                theme.transparent
            })
            .child(
                div()
                    .size(px(16.))
                    .rounded_full()
                    .bg(themes::hsla_of(preset.accent)),
            );
        if disabled {
            return swatch.into_any_element();
        }
        let (name, accent, picker) = (preset.name, preset.accent, picker.clone());
        swatch
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
            .on_click(move |_, window, cx| {
                AppSettings::update(cx, |settings| settings.accent = accent);
                // It opens on the accent picked.
                picker.update(cx, |picker, cx| {
                    picker.set_value(themes::hsla_of(accent), window, cx);
                });
            })
            .into_any_element()
    });
    let field = if disabled {
        field_copy(accent, cx)
    } else {
        ColorSelect::new(picker)
            .featured_colors(picker_colors())
            .small()
            .accessibility_label("Accent color")
            .into_any_element()
    };
    h_flex()
        .flex_wrap()
        .gap_1p5()
        .children(swatches)
        .child(div().ml_1().w(px(150.)).child(field))
        .into_any_element()
}

/// The color picker's quick colors: One Dark's own, and the user's pick of each family of the
/// others.
fn picker_colors() -> Vec<Hsla> {
    themes::ACCENTS
        .iter()
        .filter(|preset| preset.in_picker)
        .map(|preset| themes::hsla_of(preset.accent))
        .collect()
}

/// The color picker's field as it shows `accent`, taking no clicks.
fn field_copy(accent: Accent, cx: &App) -> AnyElement {
    let theme = cx.theme();
    h_flex()
        .h(px(24.))
        .px_2()
        .gap_2()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.input)
        .text_sm()
        .child(
            div()
                .size(px(14.))
                .rounded(theme.radius / 2.)
                .bg(themes::hsla_of(accent)),
        )
        .child(SharedString::from(accent.hex().to_uppercase()))
        .into_any_element()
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
