//! The history that Undo and Redo go through: the actions the file commands took, each with what
//! it changed, the last on top. It has no UI code and touches no file: the browser undoes or
//! redoes an action's changes as a job, then hands back what became of each ([`settle`]), and
//! says so ([`notice`]).
//!
//! A change that can't be undone, or redone, is dropped and reported, so it never holds back
//! older ones. Those a cancelled job didn't get to, and copies left for the user to delete for
//! good, stay to be tried again.

use std::path::{Path, PathBuf};

use imangoe_core::format::ImageFormat;
use imangoe_core::undo::{Change, Effects, Ran, Volume};

use crate::move_by_format::{count, reasons};

/// How many actions Undo can go back through; older ones are forgotten.
pub const LIMIT: usize = 100;

/// Which way through the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Undo,
    Redo,
}

/// What an action in the history was, as its menu items name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Rename,
    NewFolder,
    Delete,
    /// Move to…, a paste of what was cut, or a drop that moved.
    Move,
    MoveByFormat,
    /// Copy to…, a paste of what was copied, or a drop that copied.
    Copy,
    /// Save as JPEG, from edit mode.
    SaveAsJpeg,
}

impl ActionKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rename => "Rename",
            Self::NewFolder => "New Folder",
            Self::Delete => "Delete",
            Self::Move => "Move",
            Self::MoveByFormat => "Move by Format",
            Self::Copy => "Copy",
            Self::SaveAsJpeg => "Save as JPEG",
        }
    }

    /// Its item in the Edit menu, as `Undo Move` or `Redo Move`.
    pub fn label(self, direction: Direction) -> &'static str {
        match (direction, self) {
            (Direction::Undo, Self::Rename) => "Undo Rename",
            (Direction::Undo, Self::NewFolder) => "Undo New Folder",
            (Direction::Undo, Self::Delete) => "Undo Delete",
            (Direction::Undo, Self::Move) => "Undo Move",
            (Direction::Undo, Self::MoveByFormat) => "Undo Move by Format",
            (Direction::Undo, Self::Copy) => "Undo Copy",
            (Direction::Undo, Self::SaveAsJpeg) => "Undo Save as JPEG",
            (Direction::Redo, Self::Rename) => "Redo Rename",
            (Direction::Redo, Self::NewFolder) => "Redo New Folder",
            (Direction::Redo, Self::Delete) => "Redo Delete",
            (Direction::Redo, Self::Move) => "Redo Move",
            (Direction::Redo, Self::MoveByFormat) => "Redo Move by Format",
            (Direction::Redo, Self::Copy) => "Redo Copy",
            (Direction::Redo, Self::SaveAsJpeg) => "Redo Save as JPEG",
        }
    }
}

/// An action a file command took, and what it changed, in the order it did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub kind: ActionKind,
    pub changes: Vec<Change>,
    /// The cards and drives its changes were on, by their serial numbers, once read: an undo
    /// tells another card in the same reader by them.
    pub volumes: Vec<Volume>,
    /// Which action it is, given as it's kept: the parts it splits into have it too.
    pub id: u64,
}

impl Action {
    pub fn new(kind: ActionKind, changes: Vec<Change>) -> Self {
        Self {
            kind,
            changes,
            volumes: Vec::new(),
            id: 0,
        }
    }
}

/// The actions to undo, and those undone, to redo.
#[derive(Debug, Default)]
pub struct UndoStack {
    undo: Vec<Action>,
    redo: Vec<Action>,
    /// The id the last action kept was given.
    last_id: u64,
}

impl UndoStack {
    /// Keeps `action`, which changed something, to undo next, and gives it an id, which it
    /// returns. What was undone can't be redone after it.
    pub fn record(&mut self, mut action: Action) -> Option<u64> {
        if action.changes.is_empty() {
            return None;
        }
        self.last_id += 1;
        action.id = self.last_id;
        self.redo.clear();
        push(&mut self.undo, action);
        Some(self.last_id)
    }

    /// Keeps `volumes`, the cards and drives the action with the id `id` was on, read after it
    /// was kept, with it, or the parts it split into, wherever they are.
    pub fn note_volumes(&mut self, id: u64, volumes: &[Volume]) {
        for action in self
            .undo
            .iter_mut()
            .chain(self.redo.iter_mut())
            .filter(|action| action.id == id)
        {
            action.volumes = volumes.to_vec();
        }
    }

    /// Forgets what was undone, as once files changed in a way the history doesn't keep, such as
    /// a delete for good: redone, it would act on what's no longer as it was left.
    pub fn clear_redo(&mut self) {
        self.redo.clear();
    }

    /// The menu item for the next action to undo or redo, as `Undo Move`; `None` with none.
    pub fn label(&self, direction: Direction) -> Option<&'static str> {
        self.stack(direction)
            .last()
            .map(|action| action.kind.label(direction))
    }

    /// The next action to undo or redo.
    pub fn next(&self, direction: Direction) -> Option<&Action> {
        self.stack(direction).last()
    }

    /// Takes the next action to undo or redo, for a job to work through. Hand back what became
    /// of it with [`UndoStack::put_back`].
    pub fn take(&mut self, direction: Direction) -> Option<Action> {
        match direction {
            Direction::Undo => self.undo.pop(),
            Direction::Redo => self.redo.pop(),
        }
    }

    /// Takes back `taken`, an action taken to undo, or redo: the changes that `went` can go the
    /// other way now, and those `left` can be tried again. Those that failed are in neither.
    pub fn put_back(
        &mut self,
        direction: Direction,
        taken: &Action,
        went: Vec<Change>,
        left: Vec<Change>,
    ) {
        let (this, other) = match direction {
            Direction::Undo => (&mut self.undo, &mut self.redo),
            Direction::Redo => (&mut self.redo, &mut self.undo),
        };
        let part = |changes| Action {
            kind: taken.kind,
            changes,
            volumes: taken.volumes.clone(),
            id: taken.id,
        };
        if !went.is_empty() {
            push(other, part(went));
        }
        if !left.is_empty() {
            push(this, part(left));
        }
    }

    fn stack(&self, direction: Direction) -> &[Action] {
        match direction {
            Direction::Undo => &self.undo,
            Direction::Redo => &self.redo,
        }
    }
}

fn push(stack: &mut Vec<Action>, action: Action) {
    stack.push(action);
    if stack.len() > LIMIT {
        stack.remove(0);
    }
}

/// What became of an action undone, or redone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settled {
    /// The changes that went, as kept to go the other way, in the order the action made them.
    pub went: Vec<Change>,
    /// The changes that went but can't go the other way, as a copy deleted for good, in the
    /// order the action made them.
    pub went_for_good: Vec<Change>,
    /// The changes the job didn't get to, or held back for the user to decide on, to try again.
    pub left: Vec<Change>,
    /// The files and folders that couldn't be undone, or redone, by name, with why.
    pub failed: Vec<(String, String)>,
    /// What else didn't go as it should, by name.
    pub notes: Vec<(String, String)>,
    /// Copies that Windows wouldn't take into the Recycle Bin are left, for the user to say
    /// whether to delete them for good.
    pub refused: bool,
    /// Cancel stopped the job before it got to every change.
    pub cancelled: bool,
    /// How many changes went.
    pub done: usize,
    /// What the changes that went did to what's where.
    pub effects: Effects,
}

/// Sorts out what became of each change of `action`, undone or redone as `direction` says: what
/// running each said, by its place among them, or `None` for one the job didn't get to.
pub fn settle(direction: Direction, action: &Action, results: Vec<Option<Ran>>) -> Settled {
    let mut settled = Settled::default();
    let mut unreached = false;
    for (change, result) in action.changes.iter().zip(results) {
        let name = name_of(change.path());
        match result {
            None => {
                unreached = true;
                settled.left.push(change.clone());
            }
            Some(Ran::Done { change: kept, note }) => {
                settled.done += 1;
                if let Some(kept) = kept {
                    settled
                        .effects
                        .add(kept.effects(direction == Direction::Undo));
                    settled.went.push(kept);
                }
                if let Some(note) = note {
                    settled.notes.push((name, note));
                }
            }
            Some(Ran::Final(done)) => {
                settled.done += 1;
                settled
                    .effects
                    .add(done.effects(direction == Direction::Undo));
                settled.went_for_good.push(done);
            }
            Some(Ran::Failed(reason)) => settled.failed.push((name, reason)),
            Some(Ran::Refused) => {
                settled.refused = true;
                settled.left.push(change.clone());
            }
        }
    }
    // A refusal stops the job too, to ask about the copies.
    settled.cancelled = unreached && !settled.refused;
    // With the files deleted for good, the folders they were made in would come back empty, on
    // their own: they went for good too.
    let only_folders = settled
        .went
        .iter()
        .all(|change| matches!(change, Change::MadeFolder(_)));
    if !settled.went_for_good.is_empty() && only_folders {
        // Made first, they come first, as the action made them.
        let folders = std::mem::take(&mut settled.went);
        settled.went_for_good.splice(0..0, folders);
    }
    settled
}

/// How a notification says something went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Success,
    Info,
    Warning,
    Error,
}

/// What the notification says once `action` was undone, or redone, as `settled` says: its tone,
/// its title and its detail. `None` when there's nothing to say yet, as when the copies left are
/// to be asked about first.
pub fn notice(
    direction: Direction,
    action: &Action,
    settled: &Settled,
) -> Option<(Tone, String, Option<String>)> {
    // What went, whether it can go the other way or not.
    let went: Vec<Change> = settled
        .went
        .iter()
        .chain(&settled.went_for_good)
        .cloned()
        .collect();
    if settled.refused && went.is_empty() && settled.failed.is_empty() {
        return None;
    }
    let undone = direction == Direction::Undo;
    let failures = (!settled.failed.is_empty()).then(|| {
        let verb = if undone { "undone" } else { "redone" };
        match settled.failed.as_slice() {
            [(name, reason)] => format!("{name} couldn't be {verb}: {reason}"),
            failed => format!(
                "{} couldn't be {verb}: {}",
                failed.len(),
                reasons(failed).join("; ")
            ),
        }
    });
    let notes = (!settled.notes.is_empty()).then(|| reasons(&settled.notes).join("; "));
    let label = action.kind.label(direction);
    if settled.cancelled {
        let still = if undone { "to undo" } else { "to redo" };
        let detail = [
            Some(format!(
                "{} of {} done, the rest still {still}",
                settled.done,
                action.changes.len()
            )),
            failures,
            notes,
        ];
        return Some((Tone::Info, format!("{label} cancelled"), join(detail)));
    }
    let Some(title) = title(direction, action.kind, &went) else {
        let verb = if undone { "undo" } else { "redo" };
        let title = format!("Couldn't {verb} {}", action.kind.name());
        let detail = match settled.failed.as_slice() {
            [(name, reason)] => Some(format!("{name}: {reason}")),
            failed => (!failed.is_empty()).then(|| reasons(failed).join("; ")),
        };
        return Some((Tone::Error, title, join([detail, notes])));
    };
    let tone = if failures.is_some() || notes.is_some() {
        Tone::Warning
    } else {
        Tone::Success
    };
    let place = place(direction, action.kind, &went);
    Some((tone, title, join([place, failures, notes])))
}

/// What a notification says went, as `Moved 3 photos back`; `None` for nothing.
fn title(direction: Direction, kind: ActionKind, went: &[Change]) -> Option<String> {
    let undone = direction == Direction::Undo;
    match kind {
        ActionKind::Rename => {
            let renames: Vec<&(PathBuf, PathBuf)> = went
                .iter()
                .filter_map(|change| match change {
                    Change::Renamed { renames, .. } => Some(renames),
                    _ => None,
                })
                .flatten()
                .collect();
            Some(match (renames.as_slice(), undone) {
                ([], _) => return None,
                ([(old, new)], true) => {
                    format!("Renamed {} back to {}", name_of(new), name_of(old))
                }
                ([(old, new)], false) => {
                    format!("Renamed {} to {} again", name_of(old), name_of(new))
                }
                (renames, true) => {
                    format!("Renamed {} back", count(renames.len(), "file", "files"))
                }
                (renames, false) => {
                    format!("Renamed {} again", count(renames.len(), "file", "files"))
                }
            })
        }
        ActionKind::NewFolder => {
            let folder = went.iter().find_map(|change| match change {
                Change::MadeFolder(folder) => Some(name_of(folder)),
                _ => None,
            })?;
            Some(if undone {
                format!("Removed the new folder {folder}")
            } else {
                format!("Made the folder {folder} again")
            })
        }
        // An undo sends the JPEGs to the Recycle Bin, and a redo brings them back from there.
        ActionKind::SaveAsJpeg => {
            let jpegs: Vec<&Path> = went
                .iter()
                .filter_map(|change| match change {
                    Change::MadeFile { path, .. } => Some(path.as_path()),
                    _ => None,
                })
                .collect();
            let what = match jpegs.as_slice() {
                [] => return None,
                [jpeg] => name_of(jpeg),
                jpegs => format!("{} JPEGs", jpegs.len()),
            };
            Some(if undone {
                format!("Removed {what}")
            } else {
                format!("Put {what} back")
            })
        }
        ActionKind::Copy if undone => {
            let copies: Vec<&Path> = went
                .iter()
                .filter_map(|change| match change {
                    Change::Copied { to, .. } => Some(to.as_path()),
                    _ => None,
                })
                .collect();
            match copies.as_slice() {
                [] => None,
                [copy] => Some(format!("Removed the copy {}", name_of(copy))),
                copies => Some(format!("Removed {} copies", copies.len())),
            }
        }
        _ => {
            let what = what(went)?;
            Some(match (kind, undone) {
                (ActionKind::Delete, true) => format!("Restored {what}"),
                (ActionKind::Delete, false) => format!("Deleted {what} again"),
                (ActionKind::Copy, _) => format!("Copied {what} again"),
                (_, true) => format!("Moved {what} back"),
                (_, false) => format!("Moved {what} again"),
            })
        }
    }
}

/// Where what went went, or is, as `to E:\DCIM`.
fn place(direction: Direction, kind: ActionKind, went: &[Change]) -> Option<String> {
    let undone = direction == Direction::Undo;
    let (word, path) = went.iter().find_map(|change| match change {
        Change::Renamed { renames, .. } => renames.first().map(|(old, _)| ("in", old)),
        Change::MadeFolder(folder) if kind == ActionKind::NewFolder => Some(("in", folder)),
        Change::Recycled { from, .. } => Some((if undone { "to" } else { "from" }, from)),
        Change::Moved { from, to, .. } | Change::MovedFolder { from, to } => {
            Some(if undone { ("to", from) } else { ("to", to) })
        }
        Change::Copied { to, .. } => Some((if undone { "from" } else { "to" }, to)),
        Change::MadeFile { path, .. } => Some((if undone { "from" } else { "in" }, path)),
        _ => None,
    })?;
    let folder = path.parent()?;
    Some(format!("{word} {}", folder.display()))
}

/// What of `went` is files and folders, as `3 photos, 2 other files and 1 folder`, or a file's
/// name when it's one alone. `None` for nothing.
fn what(went: &[Change]) -> Option<String> {
    let files: Vec<&Path> = went
        .iter()
        .filter_map(|change| match change {
            Change::Recycled { from, .. } | Change::Moved { from, .. } => Some(from.as_path()),
            Change::Copied { to, .. } => Some(to.as_path()),
            _ => None,
        })
        .collect();
    let folders = went
        .iter()
        .filter(|change| matches!(change, Change::MovedFolder { .. }))
        .count();
    if let ([file], 0) = (files.as_slice(), folders) {
        return Some(name_of(file));
    }
    let photos = files
        .iter()
        .filter(|file| ImageFormat::from_path(file).is_some())
        .count();
    let others = files.len() - photos;
    let mut parts = Vec::new();
    if photos > 0 {
        parts.push(count(photos, "photo", "photos"));
    }
    if others > 0 {
        let (one, many) = if photos > 0 {
            ("other file", "other files")
        } else {
            ("file", "files")
        };
        parts.push(count(others, one, many));
    }
    if folders > 0 {
        parts.push(count(folders, "folder", "folders"));
    }
    match parts.as_slice() {
        [] => None,
        [one] => Some(one.clone()),
        [first @ .., last] => Some(format!("{} and {last}", first.join(", "))),
    }
}

/// The parts of a detail there are, one after the other.
fn join<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(". "))
}

pub(super) fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use imangoe_core::undo::Stamp;

    use super::*;

    fn path(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    fn moved(name: &str) -> Change {
        Change::Moved {
            from: path(&format!("/DCIM/{name}")),
            to: path(&format!("/DCIM/ARW/{name}")),
            replaced: None,
            stamp: None,
        }
    }

    fn action(kind: ActionKind, changes: Vec<Change>) -> Action {
        Action::new(kind, changes)
    }

    fn done(change: &Change) -> Option<Ran> {
        Some(Ran::Done {
            change: Some(change.clone()),
            note: None,
        })
    }

    #[test]
    fn undoes_the_last_action_first_and_a_new_one_ends_what_can_be_redone() {
        let mut stack = UndoStack::default();
        assert_eq!(stack.label(Direction::Undo), None);
        stack.record(action(ActionKind::Rename, vec![moved("a.ARW")]));
        stack.record(action(ActionKind::Move, vec![moved("b.ARW")]));
        // An action that changed nothing isn't kept.
        stack.record(action(ActionKind::Copy, Vec::new()));

        assert_eq!(stack.label(Direction::Undo), Some("Undo Move"));
        let taken = stack.take(Direction::Undo).unwrap();
        stack.put_back(Direction::Undo, &taken, taken.changes.clone(), Vec::new());
        assert_eq!(stack.label(Direction::Undo), Some("Undo Rename"));
        assert_eq!(stack.label(Direction::Redo), Some("Redo Move"));

        stack.record(action(ActionKind::Delete, vec![moved("c.ARW")]));
        assert_eq!(stack.label(Direction::Redo), None);
        assert_eq!(stack.label(Direction::Undo), Some("Undo Delete"));
    }

    #[test]
    fn keeps_the_last_hundred_actions() {
        let mut stack = UndoStack::default();
        for number in 0..=LIMIT {
            stack.record(action(
                ActionKind::Move,
                vec![moved(&format!("{number}.ARW"))],
            ));
        }

        let mut count = 0;
        while let Some(taken) = stack.take(Direction::Undo) {
            count += 1;
            assert_ne!(taken.changes, [moved("0.ARW")], "the oldest went");
        }
        assert_eq!(count, LIMIT);
    }

    #[test]
    fn what_went_can_go_back_what_failed_is_dropped_and_what_was_left_waits() {
        let changes = vec![moved("a.ARW"), moved("b.ARW"), moved("c.ARW")];
        let move_ = action(ActionKind::Move, changes.clone());
        // Undone from the last: c went, b failed, and Cancel stopped it before a.
        let results = vec![None, Some(Ran::Failed(undo_taken())), done(&changes[2])];

        let settled = settle(Direction::Undo, &move_, results);

        assert_eq!(settled.went, [changes[2].clone()]);
        assert_eq!(settled.left, [changes[0].clone()]);
        assert_eq!(
            settled.failed,
            [("b.ARW".to_owned(), undo_taken())],
            "named where it was"
        );
        assert!(settled.cancelled);
        assert_eq!(settled.effects.appeared, [path("/DCIM/c.ARW")]);
        let mut stack = UndoStack::default();
        stack.put_back(Direction::Undo, &move_, settled.went, settled.left);
        assert_eq!(
            stack.next(Direction::Undo).unwrap().changes,
            [changes[0].clone()]
        );
        assert_eq!(
            stack.next(Direction::Redo).unwrap().changes,
            [changes[2].clone()]
        );
    }

    fn undo_taken() -> String {
        "a file of that name is there now".to_owned()
    }

    #[test]
    fn copies_windows_wont_recycle_wait_to_be_asked_about() {
        let copy = |name: &str| Change::Copied {
            from: path(&format!("/DCIM/{name}")),
            to: path(&format!("/Sorted/{name}")),
            stamp: Stamp {
                size: 9,
                modified: None,
            },
            replaced: None,
        };
        let copy_ = action(ActionKind::Copy, vec![copy("a.ARW"), copy("b.ARW")]);

        let settled = settle(Direction::Undo, &copy_, vec![None, Some(Ran::Refused)]);

        assert!(settled.refused && !settled.cancelled);
        assert_eq!(settled.left, copy_.changes);
        assert_eq!(notice(Direction::Undo, &copy_, &settled), None);
    }

    #[test]
    fn says_what_went_and_where() {
        let move_ = action(ActionKind::Move, vec![moved("a.ARW"), moved("b.HIF")]);
        let results = move_.changes.iter().map(done).collect();
        let settled = settle(Direction::Undo, &move_, results);

        assert_eq!(
            notice(Direction::Undo, &move_, &settled),
            Some((
                Tone::Success,
                "Moved 2 photos back".to_owned(),
                Some(format!("to {}", Path::new("/DCIM").display()))
            ))
        );
        let settled = Settled {
            went: move_.changes.clone(),
            ..Settled::default()
        };
        assert_eq!(
            notice(Direction::Redo, &move_, &settled).unwrap().1,
            "Moved 2 photos again"
        );

        let rename = action(
            ActionKind::Rename,
            vec![Change::Renamed {
                renames: vec![(path("/DCIM/DSC00001.ARW"), path("/DCIM/Harbour.ARW"))],
                stamps: vec![None],
            }],
        );
        let settled = Settled {
            went: rename.changes.clone(),
            ..Settled::default()
        };
        assert_eq!(
            notice(Direction::Undo, &rename, &settled).unwrap().1,
            "Renamed Harbour.ARW back to DSC00001.ARW"
        );
        let deleted = action(
            ActionKind::Delete,
            vec![Change::Recycled {
                from: path("/DCIM/a.ARW"),
                bin: None,
                restored: None,
            }],
        );
        let settled = Settled {
            went: deleted.changes.clone(),
            ..Settled::default()
        };
        assert_eq!(
            notice(Direction::Undo, &deleted, &settled).unwrap().1,
            "Restored a.ARW"
        );
    }

    #[test]
    fn says_where_a_saved_jpeg_went_and_came_back() {
        let saved = action(
            ActionKind::SaveAsJpeg,
            vec![Change::MadeFile {
                path: path("/DCIM/DSC00273 edit.jpg"),
                stamp: Stamp {
                    size: 9,
                    modified: None,
                },
                bin: None,
            }],
        );
        let settled = Settled {
            went: saved.changes.clone(),
            ..Settled::default()
        };
        let folder = Path::new("/DCIM").display();

        assert_eq!(
            notice(Direction::Undo, &saved, &settled),
            Some((
                Tone::Success,
                "Removed DSC00273 edit.jpg".to_owned(),
                Some(format!("from {folder}"))
            ))
        );
        assert_eq!(
            notice(Direction::Redo, &saved, &settled),
            Some((
                Tone::Success,
                "Put DSC00273 edit.jpg back".to_owned(),
                Some(format!("in {folder}"))
            ))
        );
        assert_eq!(
            ActionKind::SaveAsJpeg.label(Direction::Undo),
            "Undo Save as JPEG"
        );

        // A shot's JPEGs, one of each format, are counted.
        let made = |name: &str| Change::MadeFile {
            path: path(&format!("/DCIM/{name}")),
            stamp: Stamp {
                size: 9,
                modified: None,
            },
            bin: None,
        };
        let shot = action(
            ActionKind::SaveAsJpeg,
            vec![made("DSC00001 edit ARW.jpg"), made("DSC00001 edit HIF.jpg")],
        );
        let settled = Settled {
            went: shot.changes.clone(),
            ..Settled::default()
        };
        assert_eq!(
            notice(Direction::Undo, &shot, &settled).unwrap().1,
            "Removed 2 JPEGs"
        );
    }

    #[test]
    fn a_jpeg_deleted_for_good_is_said_to_be_removed_and_leaves_nothing_to_redo() {
        let jpeg = Change::MadeFile {
            path: path("/DCIM/DSC00273 edit.jpg"),
            stamp: Stamp {
                size: 9,
                modified: None,
            },
            bin: None,
        };
        let saved = action(ActionKind::SaveAsJpeg, vec![jpeg.clone()]);

        let settled = settle(
            Direction::Undo,
            &saved,
            vec![Some(Ran::Final(jpeg.clone()))],
        );

        assert!(settled.went.is_empty(), "nothing to redo");
        assert_eq!(settled.went_for_good, [jpeg]);
        assert_eq!(settled.effects.gone, [path("/DCIM/DSC00273 edit.jpg")]);
        assert_eq!(
            notice(Direction::Undo, &saved, &settled),
            Some((
                Tone::Success,
                "Removed DSC00273 edit.jpg".to_owned(),
                Some(format!("from {}", Path::new("/DCIM").display()))
            ))
        );
        let mut stack = UndoStack::default();
        stack.put_back(Direction::Undo, &saved, settled.went, settled.left);
        assert_eq!(stack.label(Direction::Redo), None);
    }

    #[test]
    fn a_folder_emptied_of_jpegs_deleted_for_good_leaves_nothing_to_redo() {
        let folder = Change::MadeFolder(path("/DCIM/Edits"));
        let jpeg = Change::MadeFile {
            path: path("/DCIM/Edits/DSC00273 edit.jpg"),
            stamp: Stamp {
                size: 9,
                modified: None,
            },
            bin: None,
        };
        let saved = action(ActionKind::SaveAsJpeg, vec![folder.clone(), jpeg.clone()]);

        let settled = settle(
            Direction::Undo,
            &saved,
            vec![done(&folder), Some(Ran::Final(jpeg.clone()))],
        );

        assert!(settled.went.is_empty(), "nothing to redo");
        assert_eq!(settled.went_for_good, [folder.clone(), jpeg]);
        assert_eq!(
            notice(Direction::Undo, &saved, &settled).unwrap().1,
            "Removed DSC00273 edit.jpg"
        );
        let mut stack = UndoStack::default();
        stack.put_back(Direction::Undo, &saved, settled.went, settled.left);
        assert_eq!(stack.label(Direction::Redo), None);

        // A new folder undone, with nothing deleted for good, is there to make again.
        let made = action(ActionKind::NewFolder, vec![folder.clone()]);
        let settled = settle(Direction::Undo, &made, vec![done(&folder)]);
        assert_eq!(settled.went, [folder]);
    }

    #[test]
    fn the_volumes_read_after_an_action_is_kept_stay_with_its_parts() {
        let mut stack = UndoStack::default();
        let id = stack
            .record(action(
                ActionKind::Move,
                vec![moved("a.ARW"), moved("b.ARW")],
            ))
            .unwrap();
        assert_eq!(stack.record(action(ActionKind::Copy, Vec::new())), None);
        let card = [Volume {
            root: path("/"),
            serial: 0x1234_5678,
        }];

        stack.note_volumes(id, &card);

        let taken = stack.take(Direction::Undo).unwrap();
        assert_eq!(taken.volumes, card);
        // Half undone: each part keeps them.
        stack.put_back(
            Direction::Undo,
            &taken,
            vec![taken.changes[1].clone()],
            vec![taken.changes[0].clone()],
        );
        for direction in [Direction::Undo, Direction::Redo] {
            let part = stack.next(direction).unwrap();
            assert_eq!((part.id, part.volumes.as_slice()), (id, card.as_slice()));
        }
        let next = stack
            .record(action(ActionKind::Rename, vec![moved("c.ARW")]))
            .unwrap();
        assert_ne!(next, id);
    }

    #[test]
    fn says_what_could_not_be_undone() {
        let move_ = action(ActionKind::Move, vec![moved("a.ARW"), moved("b.ARW")]);
        let failed = Some(Ran::Failed(undo_taken()));

        let some = settle(
            Direction::Undo,
            &move_,
            vec![failed.clone(), done(&move_.changes[1])],
        );
        let (tone, title, detail) = notice(Direction::Undo, &move_, &some).unwrap();
        assert_eq!((tone, title.as_str()), (Tone::Warning, "Moved b.ARW back"));
        assert!(
            detail
                .unwrap()
                .ends_with("a.ARW couldn't be undone: a file of that name is there now"),
        );

        let none = settle(Direction::Undo, &move_, vec![failed.clone(), failed]);
        assert_eq!(
            notice(Direction::Undo, &move_, &none),
            Some((
                Tone::Error,
                "Couldn't undo Move".to_owned(),
                Some(
                    "a.ARW: a file of that name is there now; b.ARW: a file of that name is \
                     there now"
                        .to_owned()
                )
            ))
        );
    }

    #[test]
    fn says_how_far_a_cancelled_undo_got() {
        let move_ = action(
            ActionKind::MoveByFormat,
            vec![moved("a.ARW"), moved("b.ARW")],
        );

        let settled = settle(Direction::Undo, &move_, vec![None, done(&move_.changes[1])]);

        assert_eq!(
            notice(Direction::Undo, &move_, &settled),
            Some((
                Tone::Info,
                "Undo Move by Format cancelled".to_owned(),
                Some("1 of 2 done, the rest still to undo".to_owned())
            ))
        );
    }
}
