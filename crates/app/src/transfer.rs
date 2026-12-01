//! The dialog that moves or copies files and folders into a folder, for a paste or a drop: files
//! of any kind, and folders with everything in them, as Explorer takes them. It starts at once:
//! it counts the files in the background, then moves or copies them one at a time, merging with
//! what's there, as [`fileops::folders`] does, and says how that went. One that went well is
//! closed by the browser, which says so in a notification.
//!
//! The browser opens it with [`open`] and hears from it through [`TransferEvent`].

mod state;

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, AsyncApp, ClickEvent, Context, Entity, EventEmitter, SharedString, Task,
    TestSupportExt as _, WeakEntity, Window, div, px,
};
use imangoe_core::dragdrop;
use imangoe_core::fileops::folders::{self, Done, Step};
use imangoe_core::fileops::{self, Outcome};
use imangoe_core::format::ImageFormat;
use imangoe_core::undo::{self, Change};

pub use state::Origin;
use state::{Counted, Item, Kind, Stage, TransferState, name_of};

use crate::move_by_format::{reason, render_troubles};

/// What Cancel does once a move is under way.
const CANCEL_MOVE_NOTE: &str = "Cancel stops the move once the file being moved is done. What's \
                                moved so far stays moved, and a file being copied to another \
                                drive stays where it was.";

/// What Cancel does once a copy is under way.
const CANCEL_COPY_NOTE: &str = "Cancel stops the copy. What's copied so far stays copied, and \
                                the copy being made is removed.";

/// What the dialog tells the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferEvent {
    /// It has stopped, done or cancelled. The `folders` have something new in them; the files
    /// and folders at `gone` are no longer where they were, and the folders `moved`, from where
    /// to where, went with all that's in them. `troubles` says whether the report names anything
    /// that didn't go as asked; one that went well closes, with `notice` in a notification. It
    /// made the `changes`, moving, or with `copies`, copying, for Undo.
    Finished {
        folders: Vec<PathBuf>,
        gone: Vec<PathBuf>,
        moved: Vec<(PathBuf, PathBuf)>,
        cancelled: bool,
        troubles: bool,
        notice: (String, Option<String>),
        copies: bool,
        changes: Vec<Change>,
    },
    /// Open the folder the files went to.
    Open(PathBuf),
}

/// Opens the dialog that moves the files and folders at `paths` into the folder `into`, or with
/// `copies`, copies them there, from a paste or a drop, as `origin` says, and starts at once.
/// Returns the dialog, to subscribe to.
pub fn open(
    paths: Vec<PathBuf>,
    into: PathBuf,
    copies: bool,
    origin: Origin,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Transfer> {
    let state = TransferState::new(into, copies, origin);
    let title = SharedString::from(state.title());
    // Made before the dialog opens: its builder can run again.
    let view = cx.new(|_| Transfer {
        state,
        cancel: Arc::new(AtomicBool::new(false)),
        job: None,
    });
    let dialog = view.clone();
    window.open_dialog(cx, move |base, _, cx| {
        // While files move, the dialog stays: nothing but its own button stops them.
        let running = dialog.read(cx).state.is_running();
        base.title(
            div()
                .id("move-title")
                .test_support()
                .aria_label(title.clone())
                .child(title.clone()),
        )
        .width(px(560.))
        .close_button(false)
        .keyboard(!running)
        .overlay_closable(!running)
        .on_ok(|_, window, cx| {
            window.close_dialog(cx);
            false
        })
        .child(dialog.clone())
    });
    view.update(cx, |transfer, cx| transfer.start(paths, cx));
    view
}

pub struct Transfer {
    state: TransferState,
    /// Set to stop it.
    cancel: Arc<AtomicBool>,
    /// The move or copy under way.
    job: Option<Task<()>>,
}

impl EventEmitter<TransferEvent> for Transfer {}

impl Transfer {
    fn start(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let into = self.state.destination().to_path_buf();
        let copies = self.state.copies();
        let cancel = self.cancel.clone();
        self.job = Some(cx.spawn(async move |dialog, cx| {
            run(paths, into, copies, cancel, dialog, cx).await;
        }));
    }

    /// Stops once the step under way is done. A copy to another drive stops at once.
    fn stop(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.state.cancel();
        cx.notify();
    }

    fn open(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        cx.emit(TransferEvent::Open(folder));
    }

    fn render_running(&self, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (line, bytes, percent) = self.state.progress();
        let line = SharedString::from(line);
        let cancelling = self.state.is_cancelling();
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
                    .child(if self.state.copies() {
                        CANCEL_COPY_NOTE
                    } else {
                        CANCEL_MOVE_NOTE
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
        let into = self.state.destination().to_path_buf();
        let shown = SharedString::from(into.display().to_string());
        v_flex()
            .gap_4()
            .child(
                div()
                    .id("move-summary")
                    .test_support()
                    .aria_label(summary.clone())
                    .child(summary),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(muted)
                            .truncate()
                            .child(shown),
                    )
                    .child(
                        Button::new("move-open")
                            .label("Open")
                            .small()
                            .ghost()
                            .on_click(cx.listener(move |dialog, _: &ClickEvent, window, cx| {
                                dialog.open(into.clone(), window, cx);
                            })),
                    ),
            )
            .children(render_troubles(self.state.troubles(), cx))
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

impl Render for Transfer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.state.stage() {
            Stage::Done(_) => self.render_done(cx),
            Stage::Counting | Stage::Running(_) => self.render_running(cx),
        }
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        // Gone with the window, mid-copy: a copy under way stops, leaving nothing behind.
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Counts what's at `paths` in the background, then moves or copies it into `into` a step at a
/// time, each in the background, telling the dialog what each did. Stops between steps once
/// `cancel` is set.
async fn run(
    paths: Vec<PathBuf>,
    into: PathBuf,
    copies: bool,
    cancel: Arc<AtomicBool>,
    dialog: WeakEntity<Transfer>,
    cx: &mut AsyncApp,
) {
    let counted = {
        let (into, cancel) = (into.clone(), cancel.clone());
        cx.background_executor()
            .spawn(async move { count(&paths, &into, copies, &cancel) })
            .await
    };
    let Ok(work) = dialog.update(cx, |dialog, cx| {
        cx.notify();
        dialog.state.counted(counted)
    }) else {
        return;
    };
    // What each step changed, for Undo.
    let mut changes = Vec::new();
    'items: for (at, steps) in work {
        let mut steps: VecDeque<Step> = steps.into();
        // Folders that couldn't be made, and why: what goes into them can't either.
        let mut unmade: Vec<(PathBuf, String)> = Vec::new();
        while let Some(step) = steps.pop_front() {
            if cancel.load(Ordering::Relaxed) {
                break 'items;
            }
            let blocked = unmade
                .iter()
                .find(|(folder, _)| goes_into(&step, folder))
                .map(|(_, reason)| format!("its folder couldn't be made: {reason}"));
            let result = match blocked {
                Some(reason) => Err(reason),
                None => {
                    let shown = dialog.update(cx, |dialog, cx| {
                        dialog.state.working_on(&step);
                        cx.notify();
                    });
                    if shown.is_err() {
                        return;
                    }
                    let (work, cancel) = (step.clone(), cancel.clone());
                    let (result, change) = cx
                        .background_executor()
                        .spawn(async move {
                            let result = folders::run_step(&work, copies, &cancel)
                                .map_err(|error| reason(&error));
                            let change = result
                                .as_ref()
                                .ok()
                                .and_then(|done| undo::step_change(&work, done));
                            (result, change)
                        })
                        .await;
                    changes.extend(change);
                    result
                }
            };
            match (&step, &result) {
                (Step::MakeFolder(folder), Err(reason)) => {
                    unmade.push((folder.clone(), reason.clone()));
                }
                // On another drive: what's in the folder goes file by file, before what's next.
                (_, Ok(Done::Planned(plan))) => {
                    for planned in plan.steps.iter().rev() {
                        steps.push_front(planned.clone());
                    }
                }
                _ => {}
            }
            let stopped = matches!(result, Ok(Done::File(Outcome::Cancelled)));
            let recorded = dialog.update(cx, |dialog, cx| {
                dialog.state.did(at, &step, &result);
                cx.notify();
            });
            if recorded.is_err() {
                return;
            }
            if stopped {
                break 'items;
            }
        }
        let _ = dialog.update(cx, |dialog, _| dialog.state.finished(at));
    }
    let _ = dialog.update(cx, |dialog, cx| {
        dialog.state.finish();
        let notice = dialog.state.notice().unwrap_or_default();
        cx.emit(TransferEvent::Finished {
            folders: dialog.state.changed_folders(),
            gone: dialog.state.gone(),
            moved: dialog.state.moved_folders(),
            cancelled: dialog.state.was_cancelled(),
            troubles: !dialog.state.troubles().is_empty(),
            notice,
            copies,
            changes,
        });
        cx.notify();
    });
}

/// Whether `step` puts something in `folder`, or in a folder in it, or removes a folder whose
/// contents went there: a step that can't, once `folder` couldn't be made.
fn goes_into(step: &Step, folder: &Path) -> bool {
    match step {
        Step::MakeFolder(made) => fileops::is_within(made, folder),
        Step::MoveFolder { to, .. } | Step::RemoveEmptied { to, .. } => {
            fileops::is_within(to, folder)
        }
        Step::File { into, .. } => fileops::is_within(into, folder),
    }
}

/// Looks at each of `paths`, files and folders to move into the folder `into`, or with
/// `copies`, to copy there, and plans what each takes. A move leaves out what's in `into`
/// already, which would stay where it is. Links and whole drives are left out too. Once
/// `cancel` is set, it stops, and has counted nothing. Asks the drive, so call it off the UI
/// thread.
pub fn count(paths: &[PathBuf], into: &Path, copies: bool, cancel: &AtomicBool) -> Counted {
    let mut counted = Counted::default();
    for path in paths {
        if cancel.load(Ordering::Relaxed) {
            return Counted::default();
        }
        let name = name_of(path);
        if dragdrop::is_drive(path) {
            counted.left_out.push(name);
            continue;
        }
        let home = path
            .parent()
            .is_some_and(|parent| fileops::same_path(parent, into));
        if home && !copies {
            continue;
        }
        match fileops::look_at(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => counted.missing.push(name),
            Err(error) => counted.failed.push((name, error.to_string())),
            Ok(metadata) if metadata.file_type().is_symlink() => counted.left_out.push(name),
            Ok(metadata) if metadata.is_dir() => {
                match folders::plan_folder(path, into, copies, cancel) {
                    // Cancelled while it looked through the folder.
                    Err(_) if cancel.load(Ordering::Relaxed) => return Counted::default(),
                    Ok(plan) => {
                        counted.note_plan(path, &plan);
                        counted.items.push(Item {
                            path: path.clone(),
                            name,
                            kind: Kind::Folder,
                            target: plan.target,
                            steps: plan.steps,
                        });
                    }
                    Err(error) => counted.failed.push((name, reason(&error))),
                }
            }
            Ok(metadata) => {
                let kind = if ImageFormat::from_path(path).is_some() {
                    Kind::Photo
                } else {
                    Kind::File
                };
                counted.items.push(Item {
                    path: path.clone(),
                    name,
                    kind,
                    target: into.to_path_buf(),
                    steps: vec![Step::File {
                        from: path.clone(),
                        into: into.to_path_buf(),
                        size: metadata.len(),
                    }],
                });
            }
        }
    }
    counted
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn counts_files_of_every_kind_and_folders_and_leaves_out_what_it_cannot_take() {
        let dir = tempfile::tempdir().unwrap();
        let (from, into) = (dir.path().join("Card"), dir.path().join("Sorted"));
        fs::create_dir_all(from.join("Trip")).unwrap();
        fs::create_dir(&into).unwrap();
        fs::write(from.join("a.ARW"), "a photo").unwrap();
        fs::write(from.join("notes.txt"), "a note").unwrap();
        fs::write(from.join("Trip").join("b.HIF"), "another").unwrap();
        fs::write(into.join("c.JPG"), "already there").unwrap();
        let paths = [
            from.join("a.ARW"),
            from.join("notes.txt"),
            from.join("Trip"),
            from.join("gone.ARW"),
            into.join("c.JPG"),
            PathBuf::from("/"),
        ];

        let counted = count(&paths, &into, false, &AtomicBool::new(false));

        let kinds: Vec<(String, Kind)> = counted
            .items
            .iter()
            .map(|item| (item.name.clone(), item.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                ("a.ARW".to_owned(), Kind::Photo),
                ("notes.txt".to_owned(), Kind::File),
                ("Trip".to_owned(), Kind::Folder),
            ]
        );
        assert_eq!(counted.missing, ["gone.ARW"]);
        // Moved home, c.JPG would stay where it is: it's left alone.
        assert_eq!(counted.left_out, ["/"]);
        assert_eq!(counted.items[2].target, into.join("Trip"));
        // Copied home, it's a copy.
        let counted = count(&[into.join("c.JPG")], &into, true, &AtomicBool::new(false));
        assert_eq!(counted.items.len(), 1);
        // Cancelled, it stops, having counted nothing.
        let counted = count(&paths, &into, false, &AtomicBool::new(true));
        assert_eq!(counted, Counted::default());
    }

    #[test]
    fn a_step_into_a_folder_that_could_not_be_made_does_not_run() {
        let folder = Path::new("/Sorted/Trip");
        let into = |into: &str| Step::File {
            from: PathBuf::from("/Card/Trip/a.ARW"),
            into: PathBuf::from(into),
            size: 1,
        };

        assert!(goes_into(&into("/Sorted/Trip"), folder));
        assert!(goes_into(&into("/Sorted/Trip/Day 2"), folder));
        assert!(!goes_into(&into("/Sorted"), folder));
        assert!(goes_into(
            &Step::MakeFolder(PathBuf::from("/Sorted/Trip/Day 2")),
            folder
        ));
        // Nor is a folder removed whose contents had nowhere to go.
        let emptied = |to: &str| Step::RemoveEmptied {
            from: PathBuf::from("/Card/Trip/Empty"),
            to: PathBuf::from(to),
        };
        assert!(goes_into(&emptied("/Sorted/Trip/Empty"), folder));
        assert!(!goes_into(&emptied("/Sorted/Other"), folder));
    }
}
