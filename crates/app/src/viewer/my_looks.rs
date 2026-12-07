//! My looks: the looks the user saved, kept in the settings as the grades of the edit each was
//! saved from. Saving, renaming and deleting one, the names a look can't take and the name a new
//! one is offered, and the dialog that asks before deleting one.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, SharedString, TestSupportExt as _, Window, div};
use imangoe_core::grade::{Grade, looks};

use crate::settings::{AppSettings, SavedLook, Settings};

/// What a new look is called at first, numbered while another has the name.
const FIRST_NAME: &str = "My look";

/// My looks, in the order they were saved.
pub fn mine(cx: &App) -> &[SavedLook] {
    if cx.try_global::<AppSettings>().is_some() {
        &AppSettings::get(cx).my_looks
    } else {
        &[]
    }
}

/// The names a look can't take: the built-in looks', and those of `mine` but the one with the id
/// `except`, as a look keeps its own name when renamed.
pub fn names_taken(mine: &[SavedLook], except: Option<u64>) -> Vec<String> {
    let built_in = looks().iter().map(|look| look.name.to_owned());
    let others = mine
        .iter()
        .filter(|look| Some(look.id) != except)
        .map(|look| look.name.clone());
    built_in.chain(others).collect()
}

/// The name a new look is offered: `My look`, or the first of `My look 2`, `My look 3` and on
/// that no other look has, by any case.
pub fn offered_name(taken: &[String]) -> String {
    let taken: Vec<String> = taken.iter().map(|name| name.to_lowercase()).collect();
    std::iter::once(FIRST_NAME.to_owned())
        .chain((2..).map(|number| format!("{FIRST_NAME} {number}")))
        .find(|name| !taken.contains(&name.to_lowercase()))
        .unwrap_or_else(|| FIRST_NAME.to_owned())
}

/// Saves `grades` as one of My looks called `name`, after the others, with an id no look has had,
/// in this window or another. Returns the id, or why the settings file couldn't be written, the
/// look not saved then.
pub fn save(name: String, grades: Vec<Grade>, cx: &mut App) -> anyhow::Result<u64> {
    let mut id = 0;
    AppSettings::update_with_ids(cx, |settings, given| {
        id = add(settings, given, name, grades);
    })?;
    Ok(id)
}

/// Says that the look called `name` couldn't be saved, and why.
pub fn tell_unsaved(name: &str, error: &anyhow::Error, window: &mut Window, cx: &mut App) {
    let why = SharedString::from(format!(
        "The settings couldn't be written: {}",
        crate::move_by_format::reason(error)
    ));
    let note = Notification::new()
        .id::<LookUnsaved>()
        .with_type(NotificationType::Error)
        .title(format!("Couldn't save the look {name}"))
        .content(move |_, _, _| {
            div()
                .id("look-unsaved")
                .test_support()
                .aria_label(why.clone())
                .text_sm()
                .child(why.clone())
                .into_any_element()
        });
    window.push_notification(note, cx);
}

/// Names the notification that says a look couldn't be saved.
struct LookUnsaved;

/// Adds a look of `grades` called `name` to `settings`' My looks, with an id no look has had: a
/// look deleted may still be picked in an edit, its history or Previous, by its id, and another
/// window may have given ids up to `given`. Returns it.
fn add(settings: &mut Settings, given: u64, name: String, grades: Vec<Grade>) -> u64 {
    let highest = settings.my_looks.iter().map(|look| look.id).max();
    let id = settings.last_look_id.max(highest.unwrap_or(0)).max(given) + 1;
    settings.last_look_id = id;
    settings.my_looks.push(SavedLook { id, name, grades });
    id
}

/// Gives the look of My looks with the id `id` the name `name`.
pub fn rename(id: u64, name: String, cx: &mut App) {
    AppSettings::update(cx, |settings| {
        if let Some(look) = settings.my_looks.iter_mut().find(|look| look.id == id) {
            look.name = name;
        }
    });
}

/// Deletes the look of My looks with the id `id`. An edit made with it stays as it is.
pub fn delete(id: u64, cx: &mut App) {
    AppSettings::update(cx, |settings| {
        settings.my_looks.retain(|look| look.id != id);
    });
}

/// Opens the dialog that asks before deleting the look called `name`. Enter or Delete hands it
/// to `on_delete`, once; Esc or Cancel closes it.
pub fn ask_to_delete(
    name: &str,
    on_delete: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let question = SharedString::from(format!("Delete the look {name}?"));
    // Enter and the button both delete it, but once between them: the builder can run again.
    let deleted = Rc::new(Cell::new(false));
    let delete = Rc::new(move |window: &mut Window, cx: &mut App| {
        if !deleted.replace(true) {
            on_delete(window, cx);
        }
        window.close_dialog(cx);
    });
    window.open_dialog(cx, move |base, _, cx| {
        let muted = cx.theme().muted_foreground;
        let (on_ok, on_click) = (delete.clone(), delete.clone());
        base.title(
            div()
                .id("delete-look-question")
                .test_support()
                .aria_label(question.clone())
                .child(question.clone()),
        )
        .close_button(false)
        .entrance(DialogEntrance::None)
        .on_ok(move |_, window, cx| {
            // Closed here rather than by returning true, which would give the keyboard back only
            // after an exit animation.
            on_ok(window, cx);
            false
        })
        .child(
            v_flex()
                .gap_4()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("It can't be brought back. Edits made with it stay as they are."),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("delete-look-cancel")
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("delete-look-confirm")
                                .label("Delete")
                                .danger()
                                .on_click(move |_, window, cx| on_click(window, cx)),
                        ),
                ),
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(id: u64, name: &str) -> SavedLook {
        SavedLook {
            id,
            name: name.to_owned(),
            grades: Vec::new(),
        }
    }

    #[test]
    fn a_look_cant_take_a_built_in_name_or_another_of_mine() {
        let mine = [saved(1, "Warm skin"), saved(2, "Night")];

        let taken = names_taken(&mine, None);
        assert!(taken.iter().any(|name| name == "Moody"));
        assert!(taken.iter().any(|name| name == "Night"));
        // Renamed, a look keeps its own name free.
        let taken = names_taken(&mine, Some(2));
        assert!(!taken.iter().any(|name| name == "Night"));
        assert!(taken.iter().any(|name| name == "Warm skin"));
    }

    #[test]
    fn a_new_look_is_offered_the_first_name_free() {
        assert_eq!(offered_name(&[]), "My look");
        let taken = ["my LOOK".to_owned(), "My look 2".to_owned()];
        assert_eq!(offered_name(&taken), "My look 3");
    }

    #[test]
    fn a_new_look_never_takes_the_id_of_one_deleted() {
        let mut settings = Settings::default();
        let first = add(&mut settings, 0, "Warm skin".to_owned(), Vec::new());
        let second = add(&mut settings, 0, "Night".to_owned(), Vec::new());
        assert_ne!(first, second);

        // The newest deleted, as an edit may still have picked it.
        settings.my_looks.retain(|look| look.id != second);
        let third = add(&mut settings, 0, "Dusk".to_owned(), Vec::new());

        assert!(
            third != first && third != second,
            "{first} {second} {third}"
        );
        assert_eq!(settings.last_look_id, third);

        // After the ids another window gave.
        let fourth = add(&mut settings, 7, "Teal".to_owned(), Vec::new());
        assert_eq!(fourth, 8);
        assert_eq!(settings.last_look_id, 8);
    }

    /// The settings as `file` has them, as a window opening now would read them.
    fn saved_looks(file: &std::path::Path) -> Vec<(u64, String)> {
        Settings::load(file)
            .my_looks
            .into_iter()
            .map(|look| (look.id, look.name))
            .collect()
    }

    #[gpui_kit::test]
    fn looks_saved_in_two_windows_each_get_an_id_of_their_own_and_stay(
        one: &mut gpui_kit::TestAppContext,
        other: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        one.update(|cx| AppSettings::init(Some(file.clone()), cx));
        other.update(|cx| AppSettings::init(Some(file.clone()), cx));

        let warm = one
            .update(|cx| save("Warm".to_owned(), Vec::new(), cx))
            .unwrap();
        let night = other
            .update(|cx| save("Night".to_owned(), Vec::new(), cx))
            .unwrap();

        assert_ne!(warm, night);
        assert_eq!(
            saved_looks(&file),
            [(warm, "Warm".to_owned()), (night, "Night".to_owned())]
        );
        // Neither window shows the other's until it's opened again.
        one.read(|cx| assert_eq!(mine(cx).len(), 1));

        // A setting changed in one keeps the looks the other saved, and a look deleted in one
        // stays deleted as the other changes a setting.
        one.update(|cx| AppSettings::update(cx, |settings| settings.show_hidden = true));
        assert_eq!(saved_looks(&file).len(), 2);
        one.update(|cx| delete(warm, cx));
        other.update(|cx| AppSettings::update(cx, |settings| settings.thumbnail_size = 200));
        assert_eq!(saved_looks(&file), [(night, "Night".to_owned())]);
        let saved = Settings::load(&file);
        assert!(saved.show_hidden);
        assert_eq!(saved.thumbnail_size, 200);
    }

    #[gpui_kit::test]
    fn a_look_that_couldnt_be_written_isnt_kept(
        one: &mut gpui_kit::TestAppContext,
        other: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let lock = dir.path().join("settings.json.lock");
        one.update(|cx| AppSettings::init(Some(file.clone()), cx));
        other.update(|cx| AppSettings::init(Some(file.clone()), cx));

        // The file can't be locked: the look isn't saved, nor its id given out.
        std::fs::create_dir(&lock).unwrap();
        assert!(
            one.update(|cx| save("Warm".to_owned(), Vec::new(), cx))
                .is_err()
        );
        one.read(|cx| {
            assert!(mine(cx).is_empty());
            assert_eq!(AppSettings::get(cx).last_look_id, 0);
        });
        std::fs::remove_dir(&lock).unwrap();

        // So the look the other window saves next, with the id the first would have kept, stays
        // as the first writes a setting.
        let night = other
            .update(|cx| save("Night".to_owned(), Vec::new(), cx))
            .unwrap();
        one.update(|cx| AppSettings::update(cx, |settings| settings.show_hidden = true));
        assert_eq!(saved_looks(&file), [(night, "Night".to_owned())]);
    }
}
