//! Undo and Redo. The browser keeps what each file command changed in an [`UndoStack`], and takes
//! the last action back, or does it again, as a job: a change at a time in the background, the
//! last change first for an undo, shown in the status bar with Cancel. A change that can't be
//! undone is reported and dropped. The folder, the tree and the viewer then show what came back
//! and what went, in whichever folder is open: the browser stays where it is.
//!
//! Before it starts, the browser looks for the drives the action is on, so one taken out, as a
//! card, keeps the action for when it's back, as does another card in the same reader, told by
//! its serial number, read as the action was kept. The job looks again as it starts, and before
//! each copy it deletes for good, as the card could have been changed meanwhile, as while a
//! dialog asked. For copies an undo removes, it looks whether their drive has a Recycle Bin:
//! where it hasn't, the user is asked before they're deleted for good, and only those whose
//! originals are there as they were are.

use std::path::{Path, PathBuf};

use gpui_kit::component::notification::NotificationType;
use gpui_kit::prelude::*;
use gpui_kit::{Context, Window};
use imangoe_core::fileops;
use imangoe_core::format::ImageFormat;
use imangoe_core::undo::{self, Change, DriveProblem, Effects, Ran, RecycleBin, Stamp};

use super::Browser;
use super::file_commands::tell;
use super::job::{Job, JobKind};
use super::undo_stack::{self, Action, ActionKind, Direction, Tone, name_of};
use crate::browser::format_size;
use crate::delete::{self, CopiesOf, Offered, Way};

impl Browser {
    /// Keeps what an action of `kind` changed, for Undo, then reads in the background which card
    /// or drive each change is on, for an undo to tell another in its place. Nothing is kept of
    /// an action that changed nothing.
    pub(super) fn record(
        &mut self,
        kind: ActionKind,
        changes: Vec<Change>,
        cx: &mut Context<Self>,
    ) {
        let on = changes.clone();
        let id = self.history.record(Action::new(kind, changes));
        self.update_menus(cx);
        let Some(id) = id else {
            return;
        };
        let read = cx.background_spawn(async move { undo::volumes(&on) });
        cx.spawn(async move |browser, cx| {
            let volumes = read.await;
            let _ = browser.update(cx, |browser, _| browser.history.note_volumes(id, &volumes));
        })
        .detach();
    }

    /// Files changed in a way the history doesn't keep, as by a delete for good: what was undone
    /// can't be redone after it.
    pub(super) fn forget_redo(&mut self, cx: &mut Context<Self>) {
        self.history.clear_redo();
        self.update_menus(cx);
    }

    pub(super) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_back(Direction::Undo, window, cx);
    }

    pub(super) fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_back(Direction::Redo, window, cx);
    }

    /// Undoes, or redoes, the next action, once it's known that its drives are there, the same
    /// cards and drives it was on, and for the copies an undo removes, whether they'd go to the
    /// Recycle Bin.
    fn take_back(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(action) = self.history.next(direction).cloned() else {
            return;
        };
        let bin = self.system.bin.clone();
        let check = cx.background_spawn(async move {
            let problem = undo::drive_problem(&action.changes, &action.volumes);
            let no_bin = direction == Direction::Undo
                && problem.is_none()
                && copies_folder(&action).is_some_and(|folder| !bin.has_recycle_bin(&folder));
            (action, problem, no_bin)
        });
        self.undoing = Some(cx.spawn_in(window, async move |browser, cx| {
            let (action, problem, no_bin) = check.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.undoing = None;
                if let Some(problem) = problem {
                    let (title, detail) = drive_notice(action.kind.label(direction), problem);
                    tell(NotificationType::Warning, title, Some(detail), window, cx);
                } else if no_bin {
                    browser.ask_to_delete_copies(Way::NoRecycleBin, window, cx);
                } else {
                    browser.run_history(direction, false, window, cx);
                }
                browser.update_menus(cx);
            });
        }));
        self.update_menus(cx);
    }

    /// Asks before the copies that the next undo removes are deleted for good, as their drive has
    /// no Recycle Bin, or Windows wouldn't take them into it, as `way` says: once it has looked
    /// which can be, those whose originals are where they were, as they were. A copy whose
    /// original has gone or changed is the only one left: the undo leaves it, and says so. Yes
    /// undoes the copy, deleting them; Cancel leaves it to undo.
    fn ask_to_delete_copies(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.history.next(Direction::Undo).cloned() else {
            return;
        };
        let look = cx.background_spawn(async move { to_delete(&action.changes) });
        self.undoing = Some(cx.spawn_in(window, async move |browser, cx| {
            let found = look.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.undoing = None;
                browser.offer_copies(way, found, window, cx);
                browser.update_menus(cx);
            });
        }));
        self.update_menus(cx);
    }

    /// Asks about deleting for good the copies `found` offers, then undoes. With none to offer,
    /// it undoes at once: nothing is deleted for good then, and the copies left say why they
    /// stayed.
    fn offer_copies(
        &mut self,
        way: Way,
        found: ToDelete,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if found.offered.is_empty() {
            self.run_history(Direction::Undo, true, window, cx);
            return;
        }
        let browser = cx.weak_entity();
        delete::open_copies_dialog(
            found.offered,
            way,
            found.of,
            found.kept,
            move |window, cx| {
                let _ = browser.update(cx, |browser, cx| {
                    browser.run_history(Direction::Undo, true, window, cx);
                });
            },
            window,
            cx,
        );
    }

    /// Undoes, or redoes, the next action as a job, a change at a time in the background, the
    /// last change first for an undo. With `permanently`, the copies an undo removes are deleted
    /// for good, as the user said.
    pub(super) fn run_history(
        &mut self,
        direction: Direction,
        permanently: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        let Some(action) = self.history.take(direction) else {
            return;
        };
        let total = action.changes.len();
        let order: Vec<usize> = match direction {
            Direction::Undo => (0..total).rev().collect(),
            Direction::Redo => (0..total).collect(),
        };
        let kind = match direction {
            Direction::Undo => JobKind::Undoing(action.kind),
            Direction::Redo => JobKind::Redoing(action.kind),
        };
        let mut job = Job::new(kind, total);
        if let Some(&first) = order.first() {
            job.start_on(name_of(action.changes[first].path()));
        }
        let bin = self.system.bin.clone();
        let task = cx.spawn_in(window, async move |browser, cx| {
            let mut results: Vec<Option<Ran>> = vec![None; total];
            // The drives are looked at again now: the card checked before could have been changed
            // for another since, as while a dialog asked about deleting copies for good.
            let (changes, volumes) = (action.changes.clone(), action.volumes.clone());
            let mut stopped = cx
                .background_spawn(async move { undo::drive_problem(&changes, &volumes) })
                .await;
            for at in order {
                if stopped.is_some() {
                    break;
                }
                let change = action.changes[at].clone();
                let goes_on =
                    browser.update(cx, |browser, cx| browser.job_goes_on(change.path(), cx));
                if !matches!(goes_on, Ok(true)) {
                    break;
                }
                let (bin, volumes) = (bin.clone(), action.volumes.clone());
                let ran = cx
                    .background_spawn(async move {
                        // Deleting for good, each change's card is looked at again just before.
                        if permanently
                            && let Some(problem) =
                                undo::drive_problem(std::slice::from_ref(&change), &volumes)
                        {
                            return Err(problem);
                        }
                        let recycle = |path: &Path| delete::only(bin.recycle(&[path.to_owned()]));
                        let delete_permanently =
                            |path: &Path| delete::only(bin.delete_permanently(&[path.to_owned()]));
                        let restore = |item: &Path, to: &Path| bin.restore(item, to);
                        let recycle_bin = RecycleBin {
                            recycle: &recycle,
                            delete_permanently: &delete_permanently,
                            restore: &restore,
                        };
                        Ok(match direction {
                            Direction::Undo => undo::undo(&change, permanently, &recycle_bin),
                            Direction::Redo => undo::redo(&change, &recycle_bin),
                        })
                    })
                    .await;
                let ran = match ran {
                    Ok(ran) => ran,
                    Err(problem) => {
                        stopped = Some(problem);
                        break;
                    }
                };
                // Windows won't take the copies into the Recycle Bin: the rest waits for the user
                // to say whether to delete them for good.
                let refused = ran == Ran::Refused;
                results[at] = Some(ran);
                if browser
                    .update(cx, |browser, cx| browser.job_did_one(cx))
                    .is_err()
                {
                    return;
                }
                if refused {
                    break;
                }
            }
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.end_job(cx);
                browser.finish_history(direction, action, results, stopped, window, cx);
            });
        });
        self.start_job(job, task, cx);
    }

    /// Takes what became of each change of `action`, undone or redone: those that went can go
    /// the other way now, those the job didn't get to wait for the next try, and those that
    /// failed are dropped. The folder, the tree and the viewer show what changed, and a
    /// notification says how it went, or, when the job `stopped` as a drive was gone or another
    /// one, what the rest needs. Copies Windows wouldn't take into the Recycle Bin are offered
    /// for deleting for good.
    fn finish_history(
        &mut self,
        direction: Direction,
        action: Action,
        results: Vec<Option<Ran>>,
        stopped: Option<DriveProblem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settled = undo_stack::settle(direction, &action, results);
        self.history.put_back(
            direction,
            &action,
            settled.went.clone(),
            settled.left.clone(),
        );
        self.show_effects(&settled.effects, cx);
        if let Some(problem) = stopped {
            let (title, mut detail) = drive_notice(action.kind.label(direction), problem);
            if settled.done > 0 {
                let still = match direction {
                    Direction::Undo => "to undo",
                    Direction::Redo => "to redo",
                };
                let total = action.changes.len();
                detail = format!(
                    "{} of {total} done, the rest still {still}. {detail}",
                    settled.done
                );
            }
            tell(NotificationType::Warning, title, Some(detail), window, cx);
        } else if let Some((tone, title, detail)) = undo_stack::notice(direction, &action, &settled)
        {
            let kind = match tone {
                Tone::Success => NotificationType::Success,
                Tone::Info => NotificationType::Info,
                Tone::Warning => NotificationType::Warning,
                Tone::Error => NotificationType::Error,
            };
            tell(kind, title, detail, window, cx);
        }
        if settled.refused {
            self.ask_to_delete_copies(Way::Refused, window, cx);
        }
        self.update_menus(cx);
    }

    /// Shows what undoing or redoing did: files renamed take their new names, a folder that moved
    /// takes the open folder with it, what's gone leaves the folder and the tree, and what came
    /// back joins them, selected in the folder, or shown in the viewer.
    fn show_effects(&mut self, effects: &Effects, cx: &mut Context<Self>) {
        if !effects.renamed.is_empty() {
            self.renamed(&effects.renamed, cx);
        }
        let followed = self.follow_moved(&effects.moved, cx);
        if !effects.gone.is_empty() {
            self.forget_deleted(&effects.gone, cx);
        }
        if !effects.appeared.is_empty() {
            self.tree
                .update(cx, |tree, cx| tree.show_made(&effects.appeared, cx));
        }
        let Some(location) = self.shown_location.clone().filter(|_| !followed) else {
            return;
        };
        // The open folder went, as a new folder undone: up to the nearest folder above it that
        // didn't go with it.
        let went = |folder: &Path| {
            effects
                .gone
                .iter()
                .any(|gone| fileops::is_within(folder, gone))
        };
        if went(&location) {
            if let Some(above) = location.ancestors().skip(1).find(|folder| !went(folder)) {
                self.navigate(above.to_path_buf(), cx);
            }
            return;
        }
        let here: Vec<PathBuf> = effects
            .appeared
            .iter()
            .filter(|path| {
                path.parent()
                    .is_some_and(|parent| fileops::same_path(parent, &location))
            })
            .cloned()
            .collect();
        if here.is_empty() {
            return;
        }
        // In the viewer, a photo back in the folder shows, as after Delete and Undo there. Of the
        // formats of a shot back together, the one in the format the viewer keeps, which it goes
        // on keeping, so its steps open what they did.
        if let Some(viewer) = &self.viewer {
            let kept = viewer.read(cx).kept_format();
            let photos: Vec<&PathBuf> = here
                .iter()
                .filter(|path| ImageFormat::from_path(path).is_some())
                .collect();
            let photo = photos
                .iter()
                .find(|path| {
                    kept.as_ref()
                        .is_some_and(|kept| ImageFormat::from_path(path) == Some(kept.format))
                })
                .or(photos.first());
            if let Some(&photo) = photo {
                self.reopen_format = kept.map(|format| (photo.clone(), format));
                self.state
                    .update(cx, |state, _| state.open_when_listed(photo.clone()));
            }
            self.refresh(cx);
            return;
        }
        let request = self.state.update(cx, |state, cx| {
            cx.notify();
            state.refresh_selecting_all(here)
        });
        if let Some(request) = request {
            self.load(request, cx);
        }
    }
}

/// The folder the copies that an undo of `action` removes are in, if it made copies, or the JPEG
/// Save as JPEG made. They're all on one drive: a copy goes to one folder, and the folders in it.
fn copies_folder(action: &Action) -> Option<PathBuf> {
    action.changes.iter().find_map(|change| match change {
        Change::Copied { to, .. } | Change::MadeFile { path: to, .. } => {
            to.parent().map(Path::to_path_buf)
        }
        _ => None,
    })
}

/// The copies an undo would delete for good, once looked at.
struct ToDelete {
    /// Those that can be: copies whose originals are there as they were, and JPEGs Save as JPEG
    /// made.
    offered: Vec<Offered>,
    /// What they're of, as the dialog says.
    of: CopiesOf,
    /// How many copies stay, as their originals have gone or changed since.
    kept: usize,
}

/// Looks at which of the copies `changes` made can be deleted for good: a JPEG Save as JPEG made
/// can, as its photo stays, and a copy can while its original is where it was, as it was. Asks
/// the drive, so call it off the UI thread.
fn to_delete(changes: &[Change]) -> ToDelete {
    let offer = |path: &Path, stamp: &Stamp| Offered {
        path: path.to_path_buf(),
        name: name_of(path),
        size: Some(format_size(stamp.size)),
        bytes: Some(stamp.size),
    };
    let mut offered = Vec::new();
    let mut originals: Vec<PathBuf> = Vec::new();
    let mut kept = 0;
    let mut made = false;
    for change in changes {
        match change {
            Change::Copied {
                from, to, stamp, ..
            } => {
                if undo::original_is_there(change) == Some(true) {
                    offered.push(offer(to, stamp));
                    originals.extend(from.parent().map(Path::to_path_buf));
                } else {
                    kept += 1;
                }
            }
            Change::MadeFile { path, stamp, .. } => {
                offered.push(offer(path, stamp));
                made = true;
            }
            _ => {}
        }
    }
    // Originals with no folder in common, as on two drives, are said to stay where they are: the
    // dialog asks all the same.
    let of = if made {
        CopiesOf::Photos
    } else {
        CopiesOf::Originals(common_folder(&originals))
    };
    ToDelete { offered, of, kept }
}

/// What a notification says when `problem` keeps the action `label` names, as `Undo Move`, from
/// running: its title and what to do.
fn drive_notice(label: &str, problem: DriveProblem) -> (String, String) {
    match problem {
        DriveProblem::Missing(drive) => (
            format!("{label} needs {}", drive.display()),
            "Put the card or drive back, then try again".to_owned(),
        ),
        DriveProblem::Other(drive) => (
            format!(
                "{label} needs the card or drive that was {}",
                drive.display()
            ),
            "Another one has its letter now. Put back the one the files were on, then try again"
                .to_owned(),
        ),
    }
}

/// The deepest folder all of `folders` are, or are in.
fn common_folder(folders: &[PathBuf]) -> Option<PathBuf> {
    let (first, rest) = folders.split_first()?;
    let mut common = first.clone();
    for folder in rest {
        while !folder.starts_with(&common) {
            if !common.pop() {
                return None;
            }
        }
    }
    Some(common)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_folder_all_the_originals_are_in() {
        let path = PathBuf::from;
        assert_eq!(common_folder(&[]), None);
        assert_eq!(
            common_folder(&[path("/Trip/Day 1"), path("/Trip/Day 1")]),
            Some(path("/Trip/Day 1"))
        );
        assert_eq!(
            common_folder(&[
                path("/Trip/Day 1"),
                path("/Trip/Day 2/Selects"),
                path("/Trip")
            ]),
            Some(path("/Trip"))
        );
        // On two drives, none: the dialog says they stay where they are.
        assert_eq!(common_folder(&[path(r"C:\Trip"), path(r"D:\Trip")]), None);
    }
}
