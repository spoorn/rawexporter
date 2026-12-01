//! Move by Format: the dialog that moves the folder's photos, or those selected, into a folder for
//! each format, as ARW raws into one folder and HIF files into another. It makes the folders that
//! aren't there yet, moves the photos in the background one at a time, and says how that went.
//!
//! The browser opens it with [`open_dialog`] and hears from it through [`MoveEvent`]: when the
//! move has stopped, so the folder is listed again, and when a folder photos went to is to be
//! opened. Move to… and Copy to… open it with [`open_dialog_to`], with one row for all the
//! photos and the folder they last went to.

mod state;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, AsyncApp, ClickEvent, Context, Entity, EventEmitter, PathPromptOptions,
    SharedString, Subscription, Task, TestSupportExt as _, WeakEntity, Window, div, px,
};
use imangoe_core::browse::Entry;
use imangoe_core::delete;
use imangoe_core::fileops::{self, OnConflict};
use imangoe_core::undo::{self, Change};

use crate::delete::Bin;
use crate::settings::{AppSettings, SavedConflict};
use state::{Batch, CONFLICTS, COPY_TO_KEY, Check, MOVE_TO_KEY, MoveState, Stage};
pub use state::{Kind, Scope};
/// A paste's or a drop's report says what didn't go as asked as this one does.
pub(crate) use state::{Trouble, count, names, reasons};

/// The width of the column of formats, before each row's destination.
const FORMAT_WIDTH: f32 = 140.;

/// What Cancel does once the move is under way.
const CANCEL_NOTE: &str = "Cancel stops the move. Photos moved so far stay moved, and the one \
                           being copied to another drive stays where it was.";

/// What Cancel does once a copy is under way.
const CANCEL_COPY_NOTE: &str = "Cancel stops the copy. Photos copied so far stay copied, and the \
                                copy being made is removed.";

/// What the choices for a file of the same name do.
const CONFLICT_NOTE: &str = "Keep both adds a number to the name, as DSC00001 (2).ARW. Replace \
                             sends the file that's there to the Recycle Bin; where there's none, \
                             as on a card, both stay.";

/// What the dialog tells the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveEvent {
    /// The move has stopped, done or cancelled, having put photos in these `folders`, or made
    /// them: the folder needs listing again, and the folder tree may show new folders. The photos
    /// at `gone` left the folder; a copy leaves none. The move, or copy, as `kind` says, made the
    /// `changes`, for Undo.
    Finished {
        folders: Vec<PathBuf>,
        gone: Vec<PathBuf>,
        kind: Kind,
        changes: Vec<Change>,
    },
    /// Open a folder photos went to.
    Open(PathBuf),
}

/// Opens the dialog for the photos among `entries`, which are in `folder`, chosen as `scope`
/// says. Files the photos replace go to `bin`'s Recycle Bin. Returns the dialog, to subscribe
/// to.
pub fn open_dialog(
    folder: PathBuf,
    entries: &[Entry],
    scope: Scope,
    bin: Arc<dyn Bin>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<MoveByFormat> {
    let remembered = AppSettings::get(cx).move_by_format.clone();
    let state = MoveState::new(
        folder,
        entries,
        scope,
        &remembered.destinations,
        remembered.on_conflict.choice(),
    );
    let title = match scope {
        Scope::Selection { .. } => "Move Selected Photos by Format",
        Scope::Folder => "Move All Photos by Format",
    };
    open(state, title, bin, window, cx)
}

/// Opens the dialog that moves the photos among `entries`, or copies them as `kind` says, into
/// one folder: the one Move to… or Copy to… last used. They're in `folder`, chosen as `scope`
/// says. Returns the dialog, to subscribe to.
pub fn open_dialog_to(
    folder: PathBuf,
    entries: &[Entry],
    scope: Scope,
    kind: Kind,
    bin: Arc<dyn Bin>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<MoveByFormat> {
    let remembered = AppSettings::get(cx).move_by_format.clone();
    let key = if kind.copies() {
        COPY_TO_KEY
    } else {
        MOVE_TO_KEY
    };
    let destination = remembered
        .destinations
        .get(key)
        .cloned()
        .unwrap_or_default();
    let state = MoveState::to_one_folder(
        folder,
        entries,
        scope,
        kind,
        destination,
        remembered.on_conflict.choice(),
    );
    let title = if kind.copies() {
        "Copy Photos to a Folder"
    } else {
        "Move Photos to a Folder"
    };
    open(state, title, bin, window, cx)
}

fn open(
    state: MoveState,
    title: &'static str,
    bin: Arc<dyn Bin>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<MoveByFormat> {
    // Made before the dialog opens: its builder can run again.
    let view = cx.new(|cx| MoveByFormat::new(state, bin, window, cx));
    let title = SharedString::from(title);
    let dialog = view.clone();
    window.open_dialog(cx, move |base, _, cx| {
        // While photos move, the dialog stays: nothing but its own button stops the move.
        let running = dialog.read(cx).state.is_running();
        let on_ok = dialog.clone();
        base.title(
            div()
                .id("move-title")
                .test_support()
                .aria_label(title.clone())
                .child(title.clone()),
        )
        .width(px(640.))
        .close_button(false)
        .keyboard(!running)
        .overlay_closable(!running)
        .on_ok(move |_, window, cx| {
            on_ok.update(cx, |dialog, cx| dialog.confirm(window, cx));
            false
        })
        .child(dialog.clone())
    });
    view
}

pub struct MoveByFormat {
    state: MoveState,
    /// Where each row's photos go, as typed.
    inputs: Vec<Entity<InputState>>,
    /// Looks at the folder each row goes to; replacing one drops what it would have found.
    checks: Vec<Option<Task<()>>>,
    /// Where files the photos replace go.
    bin: Arc<dyn Bin>,
    /// Set to stop the move.
    cancel: Arc<AtomicBool>,
    /// The move, once started.
    job: Option<Task<()>>,
    /// Waits for the folder the user picks.
    picking: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<MoveEvent> for MoveByFormat {}

impl MoveByFormat {
    fn new(
        state: MoveState,
        bin: Arc<dyn Bin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut inputs = Vec::new();
        let mut subscriptions = Vec::new();
        for (at, row) in state.rows().iter().enumerate() {
            let text = row.destination.clone();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("A folder's name, or a path")
                    .default_value(text)
            });
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |dialog, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = input.read(cx).value().to_string();
                        dialog.state.set_destination(at, text);
                        dialog.check(at, cx);
                        cx.notify();
                    }
                },
            ));
            inputs.push(input);
        }
        let rows = inputs.len();
        let mut dialog = Self {
            state,
            inputs,
            checks: (0..rows).map(|_| None).collect(),
            bin,
            cancel: Arc::new(AtomicBool::new(false)),
            job: None,
            picking: None,
            _subscriptions: subscriptions,
        };
        for at in 0..rows {
            dialog.check(at, cx);
        }
        dialog
    }

    /// Looks at the folder `row` goes to in the background: whether it's there, or a file is in
    /// its way, and whether its drive has a Recycle Bin.
    fn check(&mut self, row: usize, cx: &mut Context<Self>) {
        let Ok(folder) = self.state.destination(row) else {
            self.checks[row] = None;
            return;
        };
        let bin = self.bin.clone();
        let looked = cx.background_spawn({
            let folder = folder.clone();
            async move { (fileops::what_is_at(&folder), bin.has_recycle_bin(&folder)) }
        });
        self.checks[row] = Some(cx.spawn(async move |dialog, cx| {
            let (found, recycle_bin) = looked.await;
            let _ = dialog.update(cx, |dialog, cx| {
                let check = Check {
                    folder,
                    found,
                    recycle_bin,
                };
                dialog.state.set_check(row, check);
                cx.notify();
            });
        }));
    }

    /// Asks for a folder for `row`'s photos with Windows' folder picker.
    fn pick_folder(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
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
                dialog.picked(row, &path, window, cx);
            });
        }));
    }

    /// Takes the folder picked for `row`. One in the photos' folder is kept as its name from
    /// there, so next time it's a folder in whichever folder is open then.
    fn picked(&mut self, row: usize, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let text = match path.strip_prefix(self.state.folder()) {
            Ok(inside) if !inside.as_os_str().is_empty() => inside.display().to_string(),
            _ => path.display().to_string(),
        };
        // Setting the text doesn't tell the field's subscribers.
        self.inputs[row].update(cx, |input, cx| input.set_value(text.clone(), window, cx));
        self.state.set_destination(row, text);
        self.check(row, cx);
        cx.notify();
    }

    /// Enter: starts the move, or once it's done, closes the dialog.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if *self.state.stage() == Stage::Setup {
            self.start(cx);
        } else if matches!(self.state.stage(), Stage::Done(_)) {
            window.close_dialog(cx);
        }
    }

    /// Starts moving the photos, and keeps where each format went for next time.
    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(batches) = self.state.start() else {
            return;
        };
        let keep = self.state.destinations_to_keep();
        let on_conflict = self.state.on_conflict();
        AppSettings::update(cx, |settings| {
            let remembered = &mut settings.move_by_format;
            remembered.destinations.extend(keep);
            remembered.on_conflict = SavedConflict::of(on_conflict);
        });
        let from = self.state.folder().to_path_buf();
        let kind = self.state.kind();
        let (bin, cancel) = (self.bin.clone(), self.cancel.clone());
        self.job = Some(cx.spawn(async move |dialog, cx| {
            let how = How {
                on_conflict,
                kind,
                bin,
                cancel,
            };
            run(batches, from, how, dialog, cx).await;
        }));
        cx.notify();
    }

    /// Stops the move once the photo being moved is dealt with. A copy to another drive stops
    /// at once.
    fn stop(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.state.cancel();
        cx.notify();
    }

    fn open(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        cx.emit(MoveEvent::Open(folder));
    }

    fn render_setup(&self, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, warning, border) = (theme.muted_foreground, theme.danger, theme.border);
        // Each format can be left out; the one row of Move to… and Copy to… is the whole move.
        let by_format = self.state.kind() == Kind::ByFormat;
        let rows = self.state.rows().iter().enumerate().map(|(at, row)| {
            let hint = self.state.hint(at);
            let included = row.included;
            let label = SharedString::from(row.label());
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex()
                                .w(px(FORMAT_WIDTH))
                                .flex_none()
                                .gap_0p5()
                                .map(|column| {
                                    if !by_format {
                                        return column.child(div().text_sm().child(label));
                                    }
                                    column.child(
                                        Checkbox::new(("move-include", at))
                                            .label(label)
                                            .checked(included)
                                            .on_click(cx.listener(
                                                move |dialog, included: &bool, _, cx| {
                                                    dialog.state.set_included(at, *included);
                                                    cx.notify();
                                                },
                                            )),
                                    )
                                })
                                .child(
                                    div()
                                        .when(by_format, |amount| amount.pl(px(24.)))
                                        .text_xs()
                                        .text_color(muted)
                                        .child(SharedString::from(row.amount())),
                                ),
                        )
                        .child(
                            div()
                                .id(("move-destination", at))
                                .test_support()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.inputs[at]).disabled(!included)),
                        )
                        .child(
                            Button::new(("move-browse", at))
                                .label("Browse…")
                                .disabled(!included)
                                .on_click(cx.listener(
                                    move |dialog, _: &ClickEvent, window, cx| {
                                        dialog.pick_folder(at, window, cx);
                                    },
                                )),
                        ),
                )
                .child(
                    div()
                        .id(("move-hint", at))
                        .test_support()
                        .aria_label(SharedString::from(hint.text.clone()))
                        .ml(px(FORMAT_WIDTH + 12.))
                        .text_xs()
                        .text_color(if hint.warning { warning } else { muted })
                        .child(SharedString::from(hint.text)),
                )
        });
        let choice = CONFLICTS
            .iter()
            .position(|(choice, _)| *choice == self.state.on_conflict());
        let conflict = v_flex()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .child("If a file of the same name is already there"),
            )
            .child(
                RadioGroup::horizontal("move-conflict")
                    .children(CONFLICTS.map(|(_, label)| label))
                    .selected_index(choice)
                    .on_click(cx.listener(|dialog, index: &usize, _, cx| {
                        if let Some((choice, _)) = CONFLICTS.get(*index) {
                            dialog.state.set_on_conflict(*choice);
                            cx.notify();
                        }
                    })),
            )
            .child(div().text_xs().text_color(muted).child(CONFLICT_NOTE));
        let description = SharedString::from(self.state.description());
        v_flex()
            .gap_4()
            .child(
                div()
                    .id("move-description")
                    .test_support()
                    .aria_label(description.clone())
                    .text_sm()
                    .text_color(muted)
                    .child(description),
            )
            .child(v_flex().gap_3().children(rows))
            .child(div().h(px(1.)).bg(border))
            .child(conflict)
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("move-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("move-start")
                            .label(self.state.start_label())
                            .primary()
                            .disabled(!self.state.can_start())
                            .on_click(cx.listener(|dialog, _: &ClickEvent, _, cx| {
                                dialog.start(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_moving(&self, cancelling: bool, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (line, bytes, percent) = self.state.progress().unwrap_or_default();
        let line = SharedString::from(line);
        v_flex()
            .gap_3()
            .child(
                div()
                    .id("move-progress")
                    .test_support()
                    .aria_label(line.clone())
                    .child(line),
            )
            .child(Progress::new("move-progress-bar").value(percent))
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(SharedString::from(bytes)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(if self.state.kind().copies() {
                        CANCEL_COPY_NOTE
                    } else {
                        CANCEL_NOTE
                    }),
            )
            .child(
                h_flex().justify_end().child(
                    Button::new("move-stop")
                        .label(if cancelling {
                            "Cancelling…"
                        } else {
                            "Cancel"
                        })
                        .disabled(cancelling)
                        .on_click(cx.listener(|dialog, _: &ClickEvent, _, cx| dialog.stop(cx))),
                ),
            )
            .into_any_element()
    }

    fn render_done(&self, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let summary = SharedString::from(self.state.summary().unwrap_or_default());
        let reports = self.state.reports().into_iter().map(|report| {
            let at = report.row;
            let label = format!("{}: {}", report.folder.display(), report.text);
            let folder = report.folder.clone();
            h_flex()
                .gap_3()
                .child(
                    div()
                        .w(px(90.))
                        .flex_none()
                        .text_sm()
                        .child(SharedString::from(report.label)),
                )
                .child(
                    v_flex()
                        .id(("move-report", at))
                        .test_support()
                        .aria_label(SharedString::from(label))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .truncate()
                                .child(SharedString::from(report.folder.display().to_string())),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(SharedString::from(report.text)),
                        ),
                )
                .children(report.opens.then(|| {
                    Button::new(("move-open", at))
                        .label("Open")
                        .small()
                        .ghost()
                        .on_click(cx.listener(move |dialog, _: &ClickEvent, window, cx| {
                            dialog.open(folder.clone(), window, cx);
                        }))
                }))
        });
        let troubles = render_troubles(self.state.troubles(), cx);
        v_flex()
            .gap_4()
            .child(
                div()
                    .id("move-summary")
                    .test_support()
                    .aria_label(summary.clone())
                    .child(summary),
            )
            .child(v_flex().gap_2().children(reports))
            .children(troubles)
            .child(
                h_flex().justify_end().child(
                    Button::new("move-close")
                        .label("Close")
                        .primary()
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
            .into_any_element()
    }
}

impl Render for MoveByFormat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.state.stage() {
            Stage::Setup => self.render_setup(cx),
            Stage::Moving(run) => self.render_moving(run.cancelling, cx),
            Stage::Done(_) => self.render_done(cx),
        }
    }
}

impl Drop for MoveByFormat {
    fn drop(&mut self) {
        // Gone with the window, mid-move: a copy under way stops, leaving the photo where it was.
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// How a run moves its photos: what to do with a name that's taken, whether it moves them by
/// format, to a folder, or copies them, where files it replaces go, and what tells it to stop.
struct How {
    on_conflict: OnConflict,
    kind: Kind,
    bin: Arc<dyn Bin>,
    cancel: Arc<AtomicBool>,
}

/// Moves the photos of each batch in turn, or copies them: makes its folder, then moves its
/// photos one at a time in the background, telling the dialog what became of each.
async fn run(
    batches: Vec<Batch>,
    from: PathBuf,
    how: How,
    dialog: WeakEntity<MoveByFormat>,
    cx: &mut AsyncApp,
) {
    let How {
        on_conflict,
        kind,
        bin,
        cancel,
    } = how;
    let copies = kind.copies();
    let mut made = Vec::new();
    let mut gone = Vec::new();
    // What the move changed, for Undo: the folders it made, and each photo it moved or copied.
    let mut changes = Vec::new();
    'batches: for batch in batches {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let folder_made = {
            let (folder, from) = (batch.folder.clone(), from.clone());
            cx.background_executor()
                .spawn(async move { fileops::make_folder(&folder, &from) })
                .await
        };
        let noted = dialog.update(cx, |dialog, cx| {
            match &folder_made {
                Ok(_) => dialog.state.folder_made(batch.row),
                Err(error) => dialog.state.folder_failed(&batch, reason(error)),
            }
            cx.notify();
        });
        if noted.is_err() {
            return;
        }
        let Ok(new_folders) = folder_made else {
            continue;
        };
        changes.extend(new_folders.into_iter().map(Change::MadeFolder));
        made.push(batch.folder.clone());
        for photo in &batch.photos {
            if cancel.load(Ordering::Relaxed) {
                break 'batches;
            }
            let shown = dialog.update(cx, |dialog, cx| {
                dialog.state.moving(&photo.name);
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
            let work = {
                let (source, folder) = (photo.path.clone(), batch.folder.clone());
                let (bin, cancel) = (bin.clone(), cancel.clone());
                cx.background_executor().spawn(async move {
                    // Where a file the photo replaces went in the Recycle Bin, for Undo to put
                    // it back from there.
                    let replaced = RefCell::new(None);
                    let to_bin = |path: &Path| {
                        let outcome = recycle(bin.as_ref(), path);
                        if let delete::Outcome::Recycled { bin } = &outcome {
                            replaced.replace(bin.clone());
                        }
                        outcome
                    };
                    let transfer = if copies {
                        fileops::copy_file
                    } else {
                        fileops::move_file
                    };
                    let result = transfer(&source, &folder, on_conflict, &to_bin, &cancel)
                        .map_err(|error| reason(&error));
                    let change = result
                        .as_ref()
                        .ok()
                        .and_then(|outcome| undo::file_change(&source, outcome, replaced.take()));
                    (result, change)
                })
            };
            let (result, change) = work.await;
            changes.extend(change);
            if matches!(result, Ok(fileops::Outcome::Moved { .. })) {
                gone.push(photo.path.clone());
            }
            let recorded = dialog.update(cx, |dialog, cx| {
                dialog.state.record(batch.row, photo, result);
                cx.notify();
            });
            if recorded.is_err() {
                return;
            }
        }
    }
    let _ = dialog.update(cx, |dialog, cx| {
        dialog.state.finish();
        cx.emit(MoveEvent::Finished {
            folders: made,
            gone,
            kind,
            changes,
        });
        cx.notify();
    });
}

/// The report's notes on what didn't go as asked, each a title over the files it's about, which a
/// test reads as lines.
pub(crate) fn render_troubles(troubles: Vec<Trouble>, cx: &App) -> Vec<AnyElement> {
    let theme = cx.theme();
    let (muted, warning) = (theme.muted_foreground, theme.warning);
    troubles
        .into_iter()
        .enumerate()
        .map(|(at, trouble)| {
            let label = std::iter::once(trouble.title.clone())
                .chain(trouble.lines.iter().cloned())
                .collect::<Vec<_>>()
                .join("\n");
            v_flex()
                .id(("move-trouble", at))
                .test_support()
                .aria_label(SharedString::from(label))
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(warning)
                        .child(SharedString::from(trouble.title)),
                )
                .children(trouble.lines.into_iter().map(|line| {
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(SharedString::from(line))
                }))
                .into_any_element()
        })
        .collect()
}

/// Sends a file a photo replaces to `bin`'s Recycle Bin, which leaves it where it is when the
/// drive has none.
fn recycle(bin: &dyn Bin, path: &Path) -> delete::Outcome {
    bin.recycle(&[path.to_path_buf()])
        .into_iter()
        .next()
        .unwrap_or_else(|| delete::Outcome::Failed("the Recycle Bin didn't answer".to_owned()))
}

/// Why something failed, as the report says it: the words of what went wrong first, without
/// Windows' error number or the full stop.
pub(crate) fn reason(error: &anyhow::Error) -> String {
    let text = error.root_cause().to_string();
    let text = match text.find(" (os error ") {
        Some(at) => text[..at].to_owned(),
        None => text,
    };
    text.trim_end_matches('.').to_owned()
}
