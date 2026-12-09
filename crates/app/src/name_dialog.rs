//! The dialog that asks for a name: Rename… for a photo or a folder, with the other formats of a
//! photo's shot renamed along with it, and New Folder…; and a look's, for Save as Look… and
//! Rename… of one of My looks. Save as JPEG… asks with a dialog of its own, which names files by
//! the same rules ([`names_problem`], [`free_file_name`]).
//!
//! As the name is typed, it says why the name can't be used: a character Windows doesn't take,
//! or the name of something the folder already shows, or for a look, the name of another. Nothing
//! is renamed or made here: whoever asked does that with the name given, and the rename of a
//! file itself still never replaces anything.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, ClickEvent, Context, Entity, SharedString, Subscription, TestSupportExt as _, Window, div,
    px,
};
use imangoe_core::fileops;

/// What the dialog asks for.
pub struct Request {
    /// Its title, as `Rename` or `New Folder`.
    pub title: &'static str,
    /// The name it starts with: a file's name without its extension, or a folder's name.
    pub name: String,
    /// What the file's name has after the name typed, shown after it: the extension that stays,
    /// as `.ARW`; none for a folder.
    pub extension: Option<String>,
    /// The other files offered along with it, each ticked.
    pub others: Vec<Other>,
    /// The names of what else the folder shows, or of the other looks, which a new name can't
    /// take.
    pub taken: Vec<String>,
    /// The label of the button that does it, as `Rename`.
    pub confirm: &'static str,
    /// What the name is of, which says what it can be.
    pub rules: Rules,
}

/// What a name is of, which says what it can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rules {
    /// A file's or a folder's: one Windows takes, and none of what the folder shows.
    File,
    /// A look's: any but another look's.
    Look,
    /// A layer's: any, another layer's too.
    Layer,
}

/// Another file offered along with the one named, as the other format of a shot is.
pub struct Other {
    /// What its tick says, as `Also rename DSC00001.HIF`.
    pub label: String,
    /// What its name has after the name typed, as `.HIF`.
    pub extension: String,
}

/// The name given, and which of the others offered go with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// The name typed, without the extension, spaces at either end dropped.
    pub name: String,
    pub others: Vec<bool>,
}

/// Names a folder holds, or the looks there are, which a new name can't take, as Windows tells
/// names apart: by any case. Looked up rather than searched, as a folder can hold thousands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Taken(HashSet<String>);

impl Taken {
    /// Whether `name` is among them, by any case.
    pub fn has(&self, name: &str) -> bool {
        self.0.contains(&name.to_lowercase())
    }
}

impl<S: AsRef<str>> FromIterator<S> for Taken {
    fn from_iter<I: IntoIterator<Item = S>>(names: I) -> Self {
        Self(
            names
                .into_iter()
                .map(|name| name.as_ref().to_lowercase())
                .collect(),
        )
    }
}

type OnConfirm = Rc<dyn Fn(Named, &mut Window, &mut App)>;

struct NameDialog {
    request: Request,
    /// The request's names taken, to look the name up in at every frame.
    taken: Taken,
    input: Entity<InputState>,
    /// Which of the others are ticked.
    ticked: Vec<bool>,
    on_confirm: OnConfirm,
    /// The name was handed over, by Enter or the button; the dialog is closing.
    confirmed: bool,
    _subscription: Subscription,
}

impl NameDialog {
    fn typed(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_owned()
    }

    /// The name with its extension, as `typed` would be given.
    fn full_name(&self, typed: &str) -> String {
        format!("{typed}{}", self.request.extension.as_deref().unwrap_or(""))
    }

    /// The names the photo and the others ticked would take, as `typed` gives them.
    fn new_names(&self, typed: &str) -> Vec<String> {
        let others = self
            .request
            .others
            .iter()
            .zip(&self.ticked)
            .filter(|(_, ticked)| **ticked)
            .map(|(other, _)| format!("{typed}{}", other.extension));
        std::iter::once(self.full_name(typed))
            .chain(others)
            .collect()
    }

    /// Why the name typed can't be used, if it can't.
    fn problem(&self, cx: &App) -> Option<String> {
        let typed = self.typed(cx);
        if typed.is_empty() {
            return Some("Type a name".to_owned());
        }
        match self.request.rules {
            Rules::Look => {
                return self
                    .taken
                    .has(&typed)
                    .then(|| format!("There's a look called {typed} already"));
            }
            Rules::Layer => return None,
            Rules::File => {}
        }
        names_problem(&self.new_names(&typed), &self.taken)
    }

    /// Hands over the name, once, unless it can't be used. Returns whether the dialog can close.
    fn confirm(&mut self, window: &mut Window, cx: &mut App) -> bool {
        if self.confirmed {
            return true;
        }
        if self.problem(cx).is_some() {
            return false;
        }
        self.confirmed = true;
        let named = Named {
            name: self.typed(cx),
            others: self.ticked.clone(),
        };
        (self.on_confirm)(named, window, cx);
        true
    }
}

impl Render for NameDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let problem = self.problem(cx);
        let note = SharedString::from(problem.clone().unwrap_or_default());
        let others = self.request.others.iter().enumerate().map(|(at, other)| {
            Checkbox::new(("name-other", at))
                .label(SharedString::from(other.label.clone()))
                .checked(self.ticked[at])
                .on_click(cx.listener(move |dialog, ticked: &bool, _, cx| {
                    dialog.ticked[at] = *ticked;
                    cx.notify();
                }))
        });
        let confirm = Button::new("name-confirm")
            .label(self.request.confirm)
            .primary()
            .disabled(problem.is_some())
            .on_click(cx.listener(|dialog, _: &ClickEvent, window, cx| {
                if dialog.confirm(window, cx) {
                    window.close_dialog(cx);
                }
            }));
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .id("name-input")
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.input)),
                    )
                    .children(self.request.extension.clone().map(|extension| {
                        div().text_color(muted).child(SharedString::from(extension))
                    })),
            )
            .child(
                div()
                    .id("name-problem")
                    .test_support()
                    .aria_label(note.clone())
                    .min_h(px(16.))
                    .text_xs()
                    .text_color(danger)
                    .child(note),
            )
            .children(others)
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("name-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(confirm),
            )
    }
}

/// Opens the dialog that asks for a name, as `request` says. Enter or its button hands the name
/// to `on_confirm`, once it can be used; Esc or Cancel closes it.
pub fn open_dialog(
    request: Request,
    on_confirm: impl Fn(Named, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let name = request.name.clone();
    let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
    let title = SharedString::from(request.title);
    // Made before the dialog opens: its builder can run again.
    let dialog = cx.new(|cx| {
        // Enter in the field goes on to the dialog, whose `on_ok` takes the name.
        let subscription = cx.subscribe(&input, |_: &mut NameDialog, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        NameDialog {
            ticked: vec![true; request.others.len()],
            taken: request.taken.iter().collect(),
            request,
            input: input.clone(),
            on_confirm: Rc::new(on_confirm),
            confirmed: false,
            _subscription: subscription,
        }
    });
    window.open_dialog(cx, move |base, _, _| {
        let on_ok = dialog.clone();
        base.title(
            div()
                .id("name-title")
                .test_support()
                .aria_label(title.clone())
                .child(title.clone()),
        )
        .width(px(420.))
        .close_button(false)
        // As the Delete dialog does: it comes and goes at once, and closes itself, so the keys
        // pressed right after reach the photos again rather than wait for an exit animation.
        .entrance(DialogEntrance::None)
        .on_ok(move |_, window, cx| {
            if on_ok.update(cx, |dialog, cx| dialog.confirm(window, cx)) {
                window.close_dialog(cx);
            }
            false
        })
        .child(dialog.clone())
    });
    // Once the dialog has taken the keyboard, the name gets it, all selected, ready to be typed
    // over.
    window.defer(cx, move |window, cx| {
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    });
}

/// Why files can't take `names` in a folder that holds `taken`, if they can't: a name Windows
/// doesn't take, or one the folder has already, by any case, as Windows doesn't tell names apart
/// by case.
pub fn names_problem(names: &[String], taken: &Taken) -> Option<String> {
    for name in names {
        if let Some(problem) = fileops::name_problem(name) {
            return Some(problem.to_owned());
        }
        if taken.has(name) {
            return Some(format!("{name} is already in this folder"));
        }
    }
    None
}

/// `name`, or with a number added as `name (2)`, whichever is the first that, with any of
/// `endings` after it, isn't in `taken`, whatever the case of its letters.
pub fn free_file_name(name: &str, endings: &[String], taken: &Taken) -> String {
    let is_taken = |candidate: &str| {
        endings
            .iter()
            .any(|ending| taken.has(&format!("{candidate}{ending}")))
    };
    (1..)
        .map(|number| match number {
            1 => name.to_owned(),
            number => format!("{name} ({number})"),
        })
        .find(|candidate| !is_taken(candidate))
        .unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_why_files_cant_take_names() {
        let taken: Taken = ["DSC00001.ARW", "Edits"].into_iter().collect();
        let names = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };

        assert_eq!(names_problem(&names(&["Harbour.ARW"]), &taken), None);
        assert_eq!(
            names_problem(&names(&["Harbour.ARW", "dsc00001.arw"]), &taken),
            Some("dsc00001.arw is already in this folder".to_owned())
        );
        assert_eq!(
            names_problem(&names(&["EDITS"]), &taken),
            Some("EDITS is already in this folder".to_owned())
        );
        assert_eq!(
            names_problem(&names(&["Harbour?.ARW"]), &taken),
            Some(r#"A name can't have any of < > : " / \ | ? * in it"#.to_owned())
        );
    }

    #[test]
    fn names_taken_are_found_by_any_case() {
        let taken: Taken = ["DSC00001 EDIT.JPG".to_owned()].iter().collect();

        assert!(taken.has("dsc00001 edit.jpg"));
        assert!(!taken.has("DSC00001 edit (2).jpg"));
        assert!(!Taken::default().has(""));
    }
}
