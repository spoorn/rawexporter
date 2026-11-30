//! The dialog that asks before opening a file that isn't a photo, double-clicked in the folder
//! tree, as a double-click in Explorer would: in the app Windows has for its kind of file, which
//! the dialog names, or as a program, which runs, or after Windows asks which app to use.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, SharedString, TestSupportExt as _, Window, div};
use imangoe_core::shell::Opener;

/// Opens the file, and closes the dialog.
type Open = Rc<dyn Fn(&mut Window, &mut App)>;

/// The question the dialog asks about opening the file called `name`, and what it adds below.
fn question(name: &str, opener: &Opener) -> (String, Option<String>) {
    match opener {
        Opener::App(app) => (format!("Open {name} in {app}?"), None),
        Opener::UnnamedApp => (
            format!("Open {name}?"),
            Some("Windows opens it as a double-click in Explorer would.".to_owned()),
        ),
        Opener::Program => (
            format!("Open {name}?"),
            Some(format!("{name} is a program. Opening it runs it.")),
        ),
        Opener::NoApp => (
            format!("Open {name}?"),
            Some(format!("Windows will ask which app to open {name} with.")),
        ),
    }
}

/// Opens the dialog that asks before opening the file called `name`, saying what `opener` says
/// opening it does. Enter or Open hands it to `on_open`, once; Esc or Cancel closes it.
pub fn open_dialog(
    name: &str,
    opener: &Opener,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (question, note) = question(name, opener);
    let question = SharedString::from(question);
    let note = note.map(SharedString::from);
    // Enter and the button both open it, but once between them: the builder can run again.
    let opened = Rc::new(Cell::new(false));
    let open: Open = Rc::new(move |window: &mut Window, cx: &mut App| {
        if !opened.replace(true) {
            on_open(window, cx);
        }
        window.close_dialog(cx);
    });
    window.open_dialog(cx, move |base, _, cx| {
        let muted = cx.theme().muted_foreground;
        let (on_ok, on_click) = (open.clone(), open.clone());
        base.title(
            div()
                .id("open-question")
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
                .children(note.clone().map(|note| {
                    div()
                        .id("open-note")
                        .test_support()
                        .aria_label(note.clone())
                        .text_sm()
                        .text_color(muted)
                        .child(note)
                }))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("open-cancel")
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("open-confirm")
                                .label("Open")
                                .primary()
                                .on_click(move |_, window, cx| on_click(window, cx)),
                        ),
                ),
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_opening_a_file_does() {
        let app = Opener::App("Adobe Photoshop 2026".to_owned());
        assert_eq!(
            question("edit.psd", &app),
            ("Open edit.psd in Adobe Photoshop 2026?".to_owned(), None)
        );
        assert_eq!(
            question("setup.exe", &Opener::Program),
            (
                "Open setup.exe?".to_owned(),
                Some("setup.exe is a program. Opening it runs it.".to_owned())
            )
        );
        assert_eq!(
            question("notes.xyz", &Opener::NoApp).1.as_deref(),
            Some("Windows will ask which app to open notes.xyz with.")
        );
        assert_eq!(
            question("shortcut.lnk", &Opener::UnnamedApp),
            (
                "Open shortcut.lnk?".to_owned(),
                Some("Windows opens it as a double-click in Explorer would.".to_owned())
            )
        );
    }
}
