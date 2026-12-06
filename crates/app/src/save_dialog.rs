//! The dialog Save as JPEG… asks with: the name an edit's JPEGs take, and the folder they go to,
//! typed, or picked with Windows' folder picker (Browse…), with where each JPEG goes said under
//! them in full. While the whole shot is edited, the other formats' JPEGs are offered along with
//! the photo open's, each with a tick. It opens at once, in the folder the last save went to, and
//! looks at it in the background, as [`look_for_start`] does, starting in the photos' own folder
//! instead when that one can't be used; the browser keeps the folder once it has saved there
//! ([`folder_to_keep`]).
//!
//! As the folder is typed or picked, it's looked at in the background, and the dialog says why
//! the JPEGs can't go there: a name Windows doesn't take, or one the folder has, a file in the
//! folder's place or in its way, or a drive that isn't there. A folder that isn't there yet is
//! made as they're saved. Save waits until the folder has been looked at, and the dialog says it's
//! looking if that takes a while, as on a network drive. Nothing is saved here: whoever asked does
//! that with what was chosen, never over anything.

mod state;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, ClickEvent, Context, Entity, PathPromptOptions, SharedString, Subscription, Task,
    TestSupportExt as _, Window, div, px,
};
use imangoe_core::fileops::{self, Found};

use crate::destination;
pub use state::Chosen;
use state::{Looked, Refill, SaveState};

/// The width of the labels before the fields.
const LABEL_WIDTH: f32 = 56.;

/// The space between a label and its field.
const LABEL_GAP: f32 = 8.;

/// How long a folder is looked at before the dialog says it's looking, so a quick look doesn't
/// flash it, as the browser's "Loading…" waits.
const LOOKING_NOTICE_DELAY: Duration = Duration::from_millis(300);

/// What the dialog asks for.
pub struct Request {
    /// The folder the photos are in, which a folder's name alone, or a path that starts with
    /// one, is in.
    pub photo_folder: PathBuf,
    /// The name it offers, as `DSC01234 edit`, with a number while that's taken in the folder.
    pub stem: String,
    /// What follows the name in each photo's JPEG, the photo open's first: `.jpg`, or for a shot,
    /// its format first, as ` ARW.jpg`.
    pub endings: Vec<String>,
    /// What the tick of each other photo's JPEG says, as `Also save from DSC01234.HIF`.
    pub others: Vec<String>,
    /// The folder the last save went to, as [`folder_to_keep`] kept it: where the dialog starts,
    /// while it can.
    pub kept: String,
}

type OnConfirm = Rc<dyn Fn(Chosen, &mut Window, &mut App)>;

struct SaveDialog {
    state: SaveState,
    /// What each other photo's tick says.
    others: Vec<String>,
    name: Entity<InputState>,
    folder: Entity<InputState>,
    on_confirm: OnConfirm,
    /// What was chosen was handed over, by Enter or the button; the dialog is closing.
    confirmed: bool,
    /// Looks at the folder the dialog starts in, or the one typed; replacing it drops what it
    /// would have found.
    looking: Option<Task<()>>,
    /// Waits to say the folder is being looked at; replacing it starts the wait over.
    looking_notice: Option<Task<()>>,
    /// Waits for the folder the user picks.
    picking: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl SaveDialog {
    fn new(
        state: SaveState,
        others: Vec<String>,
        on_confirm: OnConfirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = state.name().to_owned();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let folder = state.folder_text().to_owned();
        let folder = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("A folder's name, or a path")
                .default_value(folder)
        });
        // Enter in either field goes on to the dialog, whose `on_ok` saves.
        let subscriptions = vec![
            cx.subscribe(&name, |dialog, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let name = input.read(cx).value().to_string();
                    dialog.state.set_name(name);
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &folder,
                window,
                |dialog, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = input.read(cx).value().to_string();
                        dialog.state.set_folder(text);
                        dialog.look(window, cx);
                        cx.notify();
                    }
                },
            ),
        ];
        Self {
            state,
            others,
            name,
            folder,
            on_confirm,
            confirmed: false,
            looking: None,
            looking_notice: None,
            picking: None,
            _subscriptions: subscriptions,
        }
    }

    /// Looks in the background at the folder the dialog starts in, the one the last save went to
    /// as `kept` says, which it shows meanwhile, and starts in the photos' own folder instead if
    /// that one can't be used.
    fn look_for_start(&mut self, kept: String, window: &mut Window, cx: &mut Context<Self>) {
        let photo_folder = self.state.photo_folder().to_path_buf();
        let looked = cx.background_spawn(async move { look_for_start(&photo_folder, &kept) });
        self.wait_to_say_looking(cx);
        self.looking = Some(cx.spawn_in(window, async move |dialog, cx| {
            let start = looked.await;
            let _ = dialog.update_in(cx, |dialog, window, cx| {
                dialog.looking_notice = None;
                let refill = dialog.state.set_start(start);
                dialog.refill(refill, window, cx);
                cx.notify();
            });
        }));
    }

    /// Looks at the folder typed in the background: whether it's there, and what's in it. Unless
    /// the name was typed, it's offered anew for that folder.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(folder) = self.state.folder() else {
            self.looking = None;
            self.looking_notice = None;
            return;
        };
        let looked = cx.background_spawn(async move { look_at(&folder) });
        self.wait_to_say_looking(cx);
        self.looking = Some(cx.spawn_in(window, async move |dialog, cx| {
            let looked = looked.await;
            let _ = dialog.update_in(cx, |dialog, window, cx| {
                dialog.looking_notice = None;
                let name = dialog.state.set_looked(looked);
                dialog.refill(Refill { folder: None, name }, window, cx);
                cx.notify();
            });
        }));
    }

    /// Says the folder is being looked at once that has taken a while.
    fn wait_to_say_looking(&mut self, cx: &mut Context<Self>) {
        self.looking_notice = Some(cx.spawn(async move |dialog, cx| {
            cx.background_executor().timer(LOOKING_NOTICE_DELAY).await;
            let _ = dialog.update(cx, |dialog, cx| {
                dialog.state.still_looking();
                cx.notify();
            });
        }));
    }

    /// Shows in the fields what `refill` says they show now. Setting the text doesn't tell the
    /// fields' subscribers. A name offered is all selected, ready to be typed over, as it was
    /// when the dialog opened.
    fn refill(&mut self, refill: Refill, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = refill.folder {
            self.folder
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
        if let Some(name) = refill.name {
            self.name.update(cx, |input, cx| {
                input.set_value(name, window, cx);
                input.select_all(window, cx);
            });
        }
    }

    /// Asks for the folder with Windows' folder picker.
    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        self.picking = Some(cx.spawn_in(window, async move |dialog, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = dialog.update_in(cx, |dialog, window, cx| {
                dialog.picked(&path, window, cx);
            });
        }));
    }

    /// Takes the folder picked, as its full path.
    fn picked(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let text = path.display().to_string();
        // Setting the text doesn't tell the field's subscribers.
        self.folder
            .update(cx, |input, cx| input.set_value(text.clone(), window, cx));
        self.state.set_folder(text);
        self.look(window, cx);
        cx.notify();
    }

    /// Hands over what was chosen, once, if the JPEGs can go there. Returns whether the dialog
    /// can close.
    fn confirm(&mut self, window: &mut Window, cx: &mut App) -> bool {
        if self.confirmed {
            return true;
        }
        let Some(chosen) = self.state.chosen() else {
            return false;
        };
        self.confirmed = true;
        (self.on_confirm)(chosen, window, cx);
        true
    }
}

/// A field's label, before it.
fn label(text: &'static str) -> impl IntoElement {
    div()
        .w(px(LABEL_WIDTH))
        .flex_none()
        .text_sm()
        .child(SharedString::from(text))
}

impl Render for SaveDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let lines = self.state.lines();
        let said = lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let ending = SharedString::from(self.state.ending().to_owned());
        let others =
            self.others
                .iter()
                .zip(self.state.others())
                .enumerate()
                .map(|(at, (label, ticked))| {
                    Checkbox::new(("save-other", at))
                        .label(SharedString::from(label.clone()))
                        .checked(*ticked)
                        .on_click(cx.listener(move |dialog, ticked: &bool, _, cx| {
                            dialog.state.set_ticked(at, *ticked);
                            cx.notify();
                        }))
                });
        let confirm = Button::new("save-confirm")
            .label("Save")
            .primary()
            .disabled(self.state.chosen().is_none())
            .on_click(cx.listener(|dialog, _: &ClickEvent, window, cx| {
                if dialog.confirm(window, cx) {
                    window.close_dialog(cx);
                }
            }));
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap(px(LABEL_GAP))
                    .child(label("Name"))
                    .child(
                        div()
                            .id("save-name")
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.name)),
                    )
                    .child(div().text_color(muted).child(ending)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap(px(LABEL_GAP))
                            .child(label("Save in"))
                            .child(
                                div()
                                    .id("save-folder")
                                    .test_support()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.folder)),
                            )
                            .child(Button::new("save-browse").label("Browse…").on_click(
                                cx.listener(|dialog, _: &ClickEvent, window, cx| {
                                    dialog.pick_folder(window, cx);
                                }),
                            )),
                    )
                    .child(
                        v_flex()
                            .id("save-where")
                            .test_support()
                            .aria_label(SharedString::from(said))
                            .ml(px(LABEL_WIDTH + LABEL_GAP))
                            .min_h(px(16.))
                            .text_xs()
                            .children(lines.into_iter().map(|line| {
                                div()
                                    .text_color(if line.warning { danger } else { muted })
                                    .child(SharedString::from(line.text))
                            })),
                    ),
            )
            .children(others)
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("save-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(confirm),
            )
    }
}

/// Opens the dialog that asks where to save an edit as JPEGs, and under which name, as `request`
/// says. It opens at once, and looks at the folder it starts in meanwhile. Enter or Save hands
/// what was chosen to `on_confirm`, once the JPEGs can go there; Esc or Cancel closes it.
pub fn open_dialog(
    request: Request,
    on_confirm: impl Fn(Chosen, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let Request {
        photo_folder,
        stem,
        endings,
        others,
        kept,
    } = request;
    let state = SaveState::new(&photo_folder, stem, endings, &kept);
    // Made before the dialog opens: its builder can run again.
    let on_confirm: OnConfirm = Rc::new(on_confirm);
    let dialog = cx.new(|cx| {
        let mut dialog = SaveDialog::new(state, others, on_confirm, window, cx);
        dialog.look_for_start(kept, window, cx);
        dialog
    });
    let name = dialog.read(cx).name.clone();
    window.open_dialog(cx, move |base, _, _| {
        let on_ok = dialog.clone();
        base.title(
            div()
                .id("save-title")
                .test_support()
                .aria_label("Save as JPEG")
                .child("Save as JPEG"),
        )
        .width(px(560.))
        .close_button(false)
        // As the Delete dialog does: it comes and goes at once, and closes itself, so the keys
        // pressed right after reach the photo again rather than wait for an exit animation.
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
        name.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    });
}

/// Looks at what's at `folder`: whether the JPEGs can go there, and the names in it, which they
/// can't take. A folder whose contents can't be read, as a share files can be left in but not
/// listed, is a folder all the same, with no names known: saving finds out whether one is taken.
/// Asks the drive, so call it off the UI thread.
fn look_at(folder: &Path) -> Looked {
    let found = fileops::what_is_at(folder);
    let names = match found {
        Found::Folder => fileops::names_in(folder)
            .map(|names| names.iter().collect())
            .unwrap_or_default(),
        _ => Default::default(),
    };
    Looked {
        folder: folder.to_path_buf(),
        found,
        names,
    }
}

/// Looks at the folder a save of photos in `photo_folder` starts in: the one the last save went
/// to, as [`folder_to_keep`] kept it in `kept`, while [`state::starts_in`] says so, or else the
/// photos' own. Asks the drive, so call it off the UI thread.
fn look_for_start(photo_folder: &Path, kept: &str) -> Looked {
    let photo_folder = destination::full(photo_folder);
    if let Some(folder) = state::kept_folder(&photo_folder, kept) {
        let looked = look_at(&folder);
        if state::starts_in(kept, looked.found) {
            return looked;
        }
    }
    look_at(&photo_folder)
}

/// How `folder`, which an edit of photos in `photo_folder` was saved to, is kept in the settings
/// for the next save: one in their folder by its path from there, the photos' folder itself as
/// nothing, and any other by its full path.
pub fn folder_to_keep(photo_folder: &Path, folder: &Path) -> String {
    state::to_keep(photo_folder, folder)
}
