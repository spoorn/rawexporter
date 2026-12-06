//! Moving and copying folders with all that's in them, as Explorer does, and the files of a paste
//! or a drop.
//!
//! On the same drive, a folder moves to a name that's free in one rename: nothing is copied, and
//! when Windows won't, as when a file in it is open, nothing moves. Otherwise the folders are made
//! where it goes, and each file is moved or copied as [`move_file`](super::move_file) and
//! [`copy_file`](super::copy_file) do, checked; a move then removes the folders it has emptied, the
//! deepest first, each only once nothing is left in it. Nothing with anything in it is ever
//! deleted.
//!
//! A folder of the same name where it goes is merged into: what's there stays, the same file
//! there already, by its size and modified time, stays as it is, and a different file of the same
//! name stays too, the new one taking a number beside it. A file of the folder's name in the way
//! gives the folder a number, as `2026-11-29 (2)`, and so does a copy into the folder it's in.
//! Links and junctions aren't followed: they stay where they are.
//!
//! The work comes as [`Step`]s, which [`plan_folder`] makes, for a caller to run one at a time with
//! [`run_step`], showing how it goes and stopping between them.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, anyhow, bail};

use super::{
    Mover, OnConflict, Outcome, Rename, crosses_drives, is_taken, is_within, rename_no_replace,
    same_drive, same_path,
};
use crate::delete;

/// How many numbers a folder's name tries before giving up.
const MAX_NUMBERS: u32 = 10_000;

/// Why a plan wasn't made: Cancel was pressed while it was.
pub const CANCELLED: &str = "it was cancelled";

/// A step of a move or a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Makes the folder at this path, unless there's one: what goes into it then joins what's
    /// there.
    MakeFolder(PathBuf),
    /// Moves the folder `from` to `to`, a name that was free, with all that's in it, in one
    /// rename. Where that can't be, as on another drive, it's planned file by file instead.
    MoveFolder { from: PathBuf, to: PathBuf },
    /// Moves the file `from` into the folder `into`, or copies it, merging: a copy into the
    /// folder it's in takes a number.
    File {
        from: PathBuf,
        into: PathBuf,
        size: u64,
    },
    /// Removes the folder `from`, which the move has emptied into the folder `to`, if nothing's
    /// left in it. Only once `to` is there: a folder that couldn't be made keeps the one it was
    /// to take the place of.
    RemoveEmptied { from: PathBuf, to: PathBuf },
}

/// What moving or copying a folder takes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Where the folder goes.
    pub target: PathBuf,
    pub steps: Vec<Step>,
    /// The links and junctions in it, which aren't followed: they stay where they are.
    pub links: Vec<PathBuf>,
    /// The folders in it that couldn't be read, with why: what's in them stays where it is.
    pub unreadable: Vec<(PathBuf, String)>,
}

impl Plan {
    /// How many files its steps move or copy one at a time, and their size in bytes.
    pub fn files(&self) -> (usize, u64) {
        self.steps
            .iter()
            .filter_map(|step| match step {
                Step::File { size, .. } => Some(*size),
                _ => None,
            })
            .fold((0, 0), |(count, bytes), size| (count + 1, bytes + size))
    }
}

/// What a step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// The folder was made, if it's `new`, or was there already.
    Made { new: bool },
    /// The folder moved in one rename, with all that's in it.
    Moved,
    /// The folder couldn't move in one rename, as it's going to another drive: these steps, which
    /// move what's in it one file at a time, take this one's place.
    Planned(Plan),
    /// What became of the file.
    File(Outcome),
    /// The folder the move emptied is gone.
    Removed,
    /// Something is still in the folder the move was to empty, so it stays.
    NotEmpty,
}

/// Plans moving the folder at `source` into the folder `into`, or with `copies`, copying it,
/// with all that's in it. A move on the same drive, to a name that's free, is a step of its own;
/// otherwise the plan makes its folders, moves or copies each of its files, and for a move,
/// removes the folders it emptied. Looks at the drive, so call it off the UI thread. Fails for a
/// folder that isn't there or can't be read, for one going into itself or a folder in it, for
/// a move into the folder it's in, which would do nothing, and once `cancel` is set, as it
/// stops looking through the folder then ([`CANCELLED`]).
pub fn plan_folder(source: &Path, into: &Path, copies: bool, cancel: &AtomicBool) -> Result<Plan> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    let name = source
        .file_name()
        .ok_or_else(|| anyhow!("{} is a whole drive", source.display()))?;
    match fs::symlink_metadata(source) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            bail!("it's a link, which isn't followed")
        }
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => bail!("it isn't a folder"),
        Err(error) if error.kind() == ErrorKind::NotFound => bail!("it's no longer there"),
        Err(error) => {
            return Err(error).with_context(|| format!("unable to look at {}", source.display()));
        }
    }
    if goes_into_itself(source, into) {
        bail!("a folder can't go into itself, or into a folder in it");
    }
    let own_folder = is_in(source, into);
    if own_folder && !copies {
        bail!("it's in that folder already");
    }
    let target = folder_target(into, name, own_folder)?;
    let mut plan = Plan {
        target: target.clone(),
        ..Plan::default()
    };
    if !copies && !is_taken(&target) {
        plan.steps.push(Step::MoveFolder {
            from: source.to_path_buf(),
            to: target,
        });
    } else {
        let whole = !copies && same_drive(source, &target);
        let mut entries = match entries_of(source, cancel) {
            Ok(entries) => entries,
            Err(error) => {
                return Err(error).with_context(|| format!("unable to read {}", source.display()));
            }
        };
        let way = Way {
            copies,
            whole,
            cancel,
        };
        plan_contents(source, &target, &mut entries, way, &mut plan);
        if cancel.load(Ordering::Relaxed) {
            bail!(CANCELLED);
        }
    }
    Ok(plan)
}

/// How a plan brings what's in a folder where it goes.
#[derive(Clone, Copy)]
struct Way<'a> {
    /// It copies, rather than moves.
    copies: bool,
    /// A folder whose name is free where it goes moves in one rename.
    whole: bool,
    /// Once set, the plan stops looking through the folders.
    cancel: &'a AtomicBool,
}

/// Runs `step`, a step of a move, or with `copies`, of a copy. A copy to another drive stops once
/// `cancel` is set, leaving nothing behind. Blocks until done, so call it off the UI thread.
pub fn run_step(step: &Step, copies: bool, cancel: &AtomicBool) -> Result<Done> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    run_step_with(rename_no_replace, step, copies, cancel)
}

fn run_step_with(rename: Rename, step: &Step, copies: bool, cancel: &AtomicBool) -> Result<Done> {
    match step {
        Step::MakeFolder(folder) => make(folder).map(|new| Done::Made { new }),
        Step::MoveFolder { from, to } => move_whole(rename, from, to, cancel),
        Step::File { from, into, .. } => {
            // A copy into the folder the file's in is a copy that's asked for: it takes a number.
            let on_conflict = if is_in(from, into) {
                OnConflict::KeepBoth
            } else {
                OnConflict::Merge
            };
            // Neither replaces anything.
            let recycle = |_: &Path| delete::Outcome::Failed("nothing is replaced".to_owned());
            let mover = Mover {
                rename,
                on_conflict,
                recycle: &recycle,
                cancel,
                keep_source: copies,
            };
            mover.run(from, into).map(Done::File)
        }
        Step::RemoveEmptied { from, to } => {
            if !fs::metadata(to).is_ok_and(|there| there.is_dir()) {
                bail!("the folder it was to go into isn't there");
            }
            remove_emptied(from)
        }
    }
}

/// Adds to `plan` the steps that bring the folder at `source`, whose `entries` these are, to
/// `target`, as `way` says: makes the folder, then each file and folder in it, and for a move,
/// removes the folder once it's empty. Stops once Cancel is pressed.
fn plan_contents(
    source: &Path,
    target: &Path,
    entries: &mut [fs::DirEntry],
    way: Way,
    plan: &mut Plan,
) {
    plan.steps.push(Step::MakeFolder(target.to_path_buf()));
    // Cancelled while the folder was read, it's no use sorting what was.
    if way.cancel.load(Ordering::Relaxed) {
        return;
    }
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries.iter() {
        if way.cancel.load(Ordering::Relaxed) {
            return;
        }
        let path = entry.path();
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(error) => {
                plan.unreadable.push((path, error.to_string()));
                continue;
            }
        };
        if kind.is_symlink() {
            plan.links.push(path);
        } else if kind.is_dir() {
            plan_folder_in(&path, &entry.file_name(), target, way, plan);
        } else {
            let size = entry.metadata().map_or(0, |metadata| metadata.len());
            plan.steps.push(Step::File {
                from: path,
                into: target.to_path_buf(),
                size,
            });
        }
    }
    if !way.copies {
        plan.steps.push(Step::RemoveEmptied {
            from: source.to_path_buf(),
            to: target.to_path_buf(),
        });
    }
}

/// Adds to `plan` the steps that bring the folder at `source`, called `name`, into `target`.
fn plan_folder_in(source: &Path, name: &OsStr, target: &Path, way: Way, plan: &mut Plan) {
    let goes_to = match folder_target(target, name, false) {
        Ok(goes_to) => goes_to,
        Err(error) => {
            plan.unreadable.push((source.to_path_buf(), reason(&error)));
            return;
        }
    };
    if way.whole && !is_taken(&goes_to) {
        plan.steps.push(Step::MoveFolder {
            from: source.to_path_buf(),
            to: goes_to,
        });
        return;
    }
    match entries_of(source, way.cancel) {
        Ok(mut entries) => plan_contents(source, &goes_to, &mut entries, way, plan),
        // Nothing is made for it, and a move leaves it where it is.
        Err(error) => plan
            .unreadable
            .push((source.to_path_buf(), error.to_string())),
    }
}

/// What's in the folder at `folder`, as far as it has been read once `cancel` is set: a folder of
/// many thousands, as on a network drive, can take a while to read.
fn entries_of(folder: &Path, cancel: &AtomicBool) -> std::io::Result<Vec<fs::DirEntry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)? {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        entries.push(entry?);
    }
    Ok(entries)
}

/// Where a folder called `name` goes in `into`: under its own name, or with a number when a file
/// or link has that name. A folder of that name is merged into, unless `fresh` asks for a name
/// that's free, as a copy into the folder it's in does, which starts at `(2)`.
fn folder_target(into: &Path, name: &OsStr, fresh: bool) -> Result<PathBuf> {
    let first = if fresh { 2 } else { 1 };
    for number in first..=MAX_NUMBERS {
        let target = numbered_folder(into, name, number);
        match fs::symlink_metadata(&target) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(target),
            Ok(there) if !fresh && there.is_dir() => return Ok(target),
            Ok(_) => {}
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("unable to look at {}", target.display()));
            }
        }
    }
    bail!("no free name was found for it in {}", into.display())
}

/// The name a folder called `name` takes in `into`: its own first, then with a number added at
/// its end, as `2026.11.29 (2)`, whatever dots it has.
fn numbered_folder(into: &Path, name: &OsStr, number: u32) -> PathBuf {
    if number <= 1 {
        return into.join(name);
    }
    let mut numbered = OsString::from(name);
    numbered.push(format!(" ({number})"));
    into.join(numbered)
}

/// Whether the folder `into` is `source` or a folder in it, by their paths and, as far as they
/// can be looked at, by where they really are, as through a link.
fn goes_into_itself(source: &Path, into: &Path) -> bool {
    if is_within(into, source) {
        return true;
    }
    match (fs::canonicalize(source), fs::canonicalize(into)) {
        (Ok(source), Ok(into)) => into.starts_with(source),
        _ => false,
    }
}

/// Whether the file or folder at `path` is right in the folder `folder`.
fn is_in(path: &Path, folder: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    if same_path(parent, folder) {
        return true;
    }
    match (fs::canonicalize(parent), fs::canonicalize(folder)) {
        (Ok(parent), Ok(folder)) => parent == folder,
        _ => false,
    }
}

/// Makes the folder at `folder`, whose folder is there, unless there's one already. Says whether
/// it made one.
fn make(folder: &Path) -> Result<bool> {
    match fs::create_dir(folder) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            match fs::symlink_metadata(folder) {
                Ok(there) if there.is_dir() => Ok(false),
                _ => bail!("a file of that name is there"),
            }
        }
        Err(error) => Err(error).with_context(|| format!("unable to make {}", folder.display())),
    }
}

/// Moves the folder `from` to `to` in one rename. Going to another drive, or to a name another
/// folder has taken meanwhile, it can't: what's in it is planned file by file instead, unless
/// `cancel` is set while it's planned, which plans nothing.
fn move_whole(rename: Rename, from: &Path, to: &Path, cancel: &AtomicBool) -> Result<Done> {
    let error = match rename(from, to) {
        Ok(()) => return Ok(Done::Moved),
        Err(error) => error,
    };
    let merges = error.kind() == ErrorKind::AlreadyExists
        && fs::symlink_metadata(to).is_ok_and(|there| there.is_dir());
    if crosses_drives(&error) || merges {
        let mut entries = entries_of(from, cancel)
            .with_context(|| format!("unable to read {}", from.display()))?;
        let mut plan = Plan {
            target: to.to_path_buf(),
            ..Plan::default()
        };
        let way = Way {
            copies: false,
            // Each folder in it is on the other drive too.
            whole: merges && same_drive(from, to),
            cancel,
        };
        plan_contents(from, to, &mut entries, way, &mut plan);
        if cancel.load(Ordering::Relaxed) {
            plan.steps.clear();
        }
        return Ok(Done::Planned(plan));
    }
    if !is_taken(from) {
        bail!("it's no longer there");
    }
    if error.kind() == ErrorKind::AlreadyExists {
        bail!("a file of that name is there");
    }
    // Access denied, or in use: Windows moves a folder only when nothing in it is open.
    #[cfg(windows)]
    if matches!(error.raw_os_error(), Some(5 | 32)) {
        bail!("something in it is in use, as by another program, or it's protected");
    }
    Err(error).with_context(|| format!("unable to move {}", from.display()))
}

/// Removes the folder at `folder`, which a move has emptied, unless something is still in it: a
/// file that stayed, or one put there meanwhile.
fn remove_emptied(folder: &Path) -> Result<Done> {
    let error = match fs::remove_dir(folder) {
        Ok(()) => return Ok(Done::Removed),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Done::Removed),
        Err(error) => error,
    };
    let has_something = fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some());
    if has_something {
        return Ok(Done::NotEmpty);
    }
    Err(error).with_context(|| format!("unable to remove {}", folder.display()))
}

/// Why something failed, as a report says it: the words of what went wrong.
fn reason(error: &anyhow::Error) -> String {
    error.root_cause().to_string()
}

#[cfg(test)]
mod tests {
    use std::fs::{File, FileTimes};
    use std::io;
    use std::time::{Duration, SystemTime};

    use super::*;

    /// A temp folder with `Trip`, a folder to move or copy, and `Sorted`, one to put it in.
    /// `Trip` holds a photo, a hidden file, a note, and `Day 2` with a photo and an empty folder.
    struct Fixture {
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let trip = dir.path().join("Trip");
            fs::create_dir_all(trip.join("Day 2").join("Empty")).unwrap();
            fs::create_dir(dir.path().join("Sorted")).unwrap();
            fs::write(trip.join("DSC00001.ARW"), "the photo").unwrap();
            fs::write(trip.join(".hidden"), "hidden").unwrap();
            fs::write(trip.join("notes.txt"), "a note").unwrap();
            fs::write(trip.join("Day 2").join("DSC00002.HIF"), "day two").unwrap();
            Self { dir }
        }

        fn path(&self, path: &str) -> PathBuf {
            self.dir.path().join(path)
        }

        /// Everything in `folder`, as paths from it with `/`, folders ending in `/`, sorted.
        fn tree(&self, folder: &str) -> Vec<String> {
            let root = self.path(folder);
            let mut found = Vec::new();
            let mut folders = vec![root.clone()];
            while let Some(folder) = folders.pop() {
                for entry in fs::read_dir(&folder).unwrap() {
                    let path = entry.unwrap().path();
                    let relative = path.strip_prefix(&root).unwrap();
                    let mut name = relative.to_string_lossy().replace('\\', "/");
                    if path.is_dir() {
                        name.push('/');
                        folders.push(path);
                    }
                    found.push(name);
                }
            }
            found.sort();
            found
        }

        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.path(path)).unwrap()
        }
    }

    /// The tree `Trip` starts with, as [`Fixture::tree`] gives it.
    fn trip() -> Vec<String> {
        [
            ".hidden",
            "DSC00001.ARW",
            "Day 2/",
            "Day 2/DSC00002.HIF",
            "Day 2/Empty/",
            "notes.txt",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// A rename as if each folder of the fixture were a drive of its own: it fails unless the
    /// file stays in its folder, as a copy in the destination does when it takes its name.
    fn across_drives(from: &Path, to: &Path) -> io::Result<()> {
        if from.parent() == to.parent() {
            rename_no_replace(from, to)
        } else {
            Err(io::Error::from(ErrorKind::CrossesDevices))
        }
    }

    /// A Cancel that's never pressed.
    fn go_on() -> AtomicBool {
        AtomicBool::new(false)
    }

    /// Runs every step of `plan`, and those of the plans steps hand back, in order, with
    /// `rename`, and returns what each did.
    fn run_all(rename: Rename, plan: Plan, copies: bool) -> Vec<Done> {
        let cancel = AtomicBool::new(false);
        let mut steps: std::collections::VecDeque<Step> = plan.steps.into();
        let mut done = Vec::new();
        while let Some(step) = steps.pop_front() {
            let result = run_step_with(rename, &step, copies, &cancel).unwrap();
            if let Done::Planned(plan) = &result {
                for step in plan.steps.iter().rev() {
                    steps.push_front(step.clone());
                }
            }
            done.push(result);
        }
        done
    }

    fn set_read_only(path: &Path, read_only: bool) {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(read_only);
        fs::set_permissions(path, permissions).unwrap();
    }

    fn set_modified(path: &Path, modified: SystemTime) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();
    }

    #[test]
    fn copies_a_folder_with_everything_in_it() {
        let fixture = Fixture::new();

        let plan = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            true,
            &go_on(),
        )
        .unwrap();

        assert_eq!(plan.target, fixture.path("Sorted").join("Trip"));
        assert_eq!(plan.files(), (4, 9 + 6 + 6 + 7));
        run_all(rename_no_replace, plan, true);
        assert_eq!(fixture.tree("Sorted/Trip"), trip());
        assert_eq!(fixture.tree("Trip"), trip(), "a copy leaves the original");
        assert_eq!(fixture.read("Sorted/Trip/Day 2/DSC00002.HIF"), "day two");
    }

    #[test]
    fn moves_a_folder_on_the_same_drive_in_one_rename() {
        let fixture = Fixture::new();

        let plan = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            false,
            &go_on(),
        )
        .unwrap();

        assert_eq!(
            plan.steps,
            [Step::MoveFolder {
                from: fixture.path("Trip"),
                to: fixture.path("Sorted").join("Trip")
            }]
        );
        assert_eq!(run_all(rename_no_replace, plan, false), [Done::Moved]);
        assert!(!fixture.path("Trip").exists());
        assert_eq!(fixture.tree("Sorted/Trip"), trip());
    }

    #[test]
    fn moves_a_folder_to_another_drive_file_by_file_and_removes_the_folders_it_empties() {
        let fixture = Fixture::new();

        let plan = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            false,
            &go_on(),
        )
        .unwrap();
        let done = run_all(across_drives, plan, false);

        assert!(matches!(done[0], Done::Planned(_)), "{done:?}");
        assert!(!fixture.path("Trip").exists(), "{:?}", fixture.tree(""));
        assert_eq!(fixture.tree("Sorted/Trip"), trip());
        assert_eq!(fixture.read("Sorted/Trip/DSC00001.ARW"), "the photo");
        let removed = done.iter().filter(|done| **done == Done::Removed).count();
        assert_eq!(removed, 3, "Trip, Day 2 and Empty: {done:?}");
    }

    #[test]
    fn a_move_leaves_a_folder_that_still_has_something_in_it() {
        let fixture = Fixture::new();
        // Read-only, as a photo protected in the camera: copied to the other drive, it stays.
        let protected = fixture.path("Trip/Day 2/DSC00002.HIF");
        set_read_only(&protected, true);

        let plan = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            false,
            &go_on(),
        )
        .unwrap();
        let done = run_all(across_drives, plan, false);

        assert_eq!(fixture.tree("Trip"), ["Day 2/", "Day 2/DSC00002.HIF"]);
        assert_eq!(
            done.iter().filter(|done| **done == Done::NotEmpty).count(),
            2,
            "Day 2 and Trip stay: {done:?}"
        );
        assert_eq!(fixture.tree("Sorted/Trip"), trip());
        // So the temp folder can go: Windows deletes no read-only file.
        set_read_only(&protected, false);
        set_read_only(&fixture.path("Sorted/Trip/Day 2/DSC00002.HIF"), false);
    }

    #[test]
    fn merges_into_a_folder_of_the_same_name() {
        let fixture = Fixture::new();
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        // The photo was copied there before; the note there is another note.
        let there = fixture.path("Sorted/Trip");
        fs::create_dir(&there).unwrap();
        fs::write(there.join("DSC00001.ARW"), "the photo").unwrap();
        set_modified(&fixture.path("Trip/DSC00001.ARW"), modified);
        // A second off, as a card's FAT keeps it.
        set_modified(
            &there.join("DSC00001.ARW"),
            modified + Duration::from_secs(1),
        );
        fs::write(there.join("notes.txt"), "another note").unwrap();
        fs::write(there.join("kept.txt"), "already there").unwrap();

        let plan = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            true,
            &go_on(),
        )
        .unwrap();
        assert_eq!(plan.target, there);
        let done = run_all(rename_no_replace, plan, true);

        assert!(
            done.contains(&Done::File(Outcome::AlreadyThere {
                existing: there.join("DSC00001.ARW")
            })),
            "{done:?}"
        );
        assert_eq!(
            fixture.tree("Sorted/Trip"),
            [
                ".hidden",
                "DSC00001.ARW",
                "Day 2/",
                "Day 2/DSC00002.HIF",
                "Day 2/Empty/",
                "kept.txt",
                "notes (2).txt",
                "notes.txt",
            ]
        );
        assert_eq!(fixture.read("Sorted/Trip/notes.txt"), "another note");
        assert_eq!(fixture.read("Sorted/Trip/notes (2).txt"), "a note");
    }

    #[test]
    fn a_merging_move_leaves_the_files_that_were_there_already() {
        let fixture = Fixture::new();
        let there = fixture.path("Sorted/Trip");
        fs::create_dir(&there).unwrap();
        fs::copy(fixture.path("Trip/notes.txt"), there.join("notes.txt")).unwrap();
        let modified = fs::metadata(fixture.path("Trip/notes.txt"))
            .unwrap()
            .modified()
            .unwrap();
        set_modified(&there.join("notes.txt"), modified);

        let plan = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            false,
            &go_on(),
        )
        .unwrap();
        // `Day 2` isn't there yet, so it moves in one rename.
        assert!(plan.steps.contains(&Step::MoveFolder {
            from: fixture.path("Trip/Day 2"),
            to: there.join("Day 2")
        }));
        let done = run_all(rename_no_replace, plan, false);

        // The note the same as the one there stays, and so does its folder.
        assert_eq!(fixture.tree("Trip"), ["notes.txt"]);
        assert!(done.contains(&Done::NotEmpty), "{done:?}");
        assert_eq!(fixture.tree("Sorted/Trip"), trip());
    }

    #[test]
    fn a_file_of_the_folders_name_gives_it_a_number() {
        let fixture = Fixture::new();
        fs::write(fixture.path("Sorted/Trip"), "a file called Trip").unwrap();
        fs::create_dir(fixture.path("Sorted/Trip.2026")).unwrap();

        let plan = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            false,
            &go_on(),
        )
        .unwrap();

        assert_eq!(plan.target, fixture.path("Sorted/Trip (2)"));
        assert_eq!(
            numbered_folder(Path::new("Sorted"), OsStr::new("2026.11.29"), 3),
            Path::new("Sorted").join("2026.11.29 (3)")
        );
    }

    #[test]
    fn a_copy_into_its_own_folder_takes_a_free_number() {
        let fixture = Fixture::new();
        fs::create_dir(fixture.path("Trip (2)")).unwrap();

        let plan = plan_folder(&fixture.path("Trip"), fixture.dir.path(), true, &go_on()).unwrap();
        run_all(rename_no_replace, plan, true);

        assert_eq!(fixture.tree("Trip (3)"), trip());
        assert!(fixture.tree("Trip (2)").is_empty());
        // Moved there, it would stay where it is.
        let error =
            plan_folder(&fixture.path("Trip"), fixture.dir.path(), false, &go_on()).unwrap_err();
        assert_eq!(error.to_string(), "it's in that folder already");
    }

    #[test]
    fn never_goes_into_itself() {
        let fixture = Fixture::new();

        for into in ["Trip", "Trip/Day 2"] {
            for copies in [false, true] {
                let error =
                    plan_folder(&fixture.path("Trip"), &fixture.path(into), copies, &go_on())
                        .unwrap_err()
                        .to_string();
                assert!(error.contains("can't go into itself"), "{into}: {error}");
            }
        }
    }

    #[test]
    fn a_file_copied_into_its_own_folder_takes_a_number_each_time() {
        let fixture = Fixture::new();
        let cancel = AtomicBool::new(false);
        let step = Step::File {
            from: fixture.path("Trip/notes.txt"),
            into: fixture.path("Trip"),
            size: 6,
        };

        for _ in 0..2 {
            run_step_with(rename_no_replace, &step, true, &cancel).unwrap();
        }

        assert_eq!(fixture.read("Trip/notes (2).txt"), "a note");
        assert_eq!(fixture.read("Trip/notes (3).txt"), "a note");
    }

    #[test]
    fn a_move_removes_no_folder_whose_contents_had_nowhere_to_go() {
        let fixture = Fixture::new();
        let cancel = go_on();
        let empty = fixture.path("Trip/Day 2/Empty");
        let step = Step::RemoveEmptied {
            from: empty.clone(),
            to: fixture.path("Sorted/Trip/Day 2/Empty"),
        };

        let error = run_step_with(rename_no_replace, &step, false, &cancel).unwrap_err();

        assert_eq!(
            error.to_string(),
            "the folder it was to go into isn't there"
        );
        assert!(empty.is_dir());
        // Once that folder is made, it goes.
        fs::create_dir_all(fixture.path("Sorted/Trip/Day 2/Empty")).unwrap();
        let done = run_step_with(rename_no_replace, &step, false, &cancel).unwrap();
        assert_eq!(done, Done::Removed);
        assert!(!empty.exists());
    }

    #[test]
    fn planning_stops_once_cancelled() {
        let fixture = Fixture::new();
        let cancelled = AtomicBool::new(true);

        let error = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            true,
            &cancelled,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), CANCELLED);
        // It stops reading a folder too, which can take a while for a large one.
        let read = entries_of(&fixture.path("Trip"), &cancelled).unwrap();
        assert!(read.is_empty(), "{} read", read.len());
        let going_on = AtomicBool::new(false);
        assert!(
            !entries_of(&fixture.path("Trip"), &going_on)
                .unwrap()
                .is_empty()
        );

        // A folder that can't move whole plans nothing once cancelled.
        let step = Step::MoveFolder {
            from: fixture.path("Trip"),
            to: fixture.path("Sorted/Trip"),
        };
        let done = run_step_with(across_drives, &step, false, &cancelled).unwrap();
        let Done::Planned(plan) = done else {
            panic!("planned: {done:?}");
        };
        assert!(plan.steps.is_empty(), "{:?}", plan.steps);
        assert_eq!(fixture.tree("Trip"), trip(), "nothing moved");
    }

    #[test]
    fn says_why_a_folder_it_moves_whole_cannot_go() {
        let fixture = Fixture::new();
        let plan = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            false,
            &go_on(),
        )
        .unwrap();
        fs::remove_dir_all(fixture.path("Trip")).unwrap();
        let cancel = AtomicBool::new(false);

        let error = run_step_with(rename_no_replace, &plan.steps[0], false, &cancel).unwrap_err();

        assert_eq!(error.to_string(), "it's no longer there");
    }

    #[cfg(unix)]
    #[test]
    fn leaves_links_where_they_are() {
        let fixture = Fixture::new();
        let link = fixture.path("Trip/Latest");
        std::os::unix::fs::symlink(fixture.path("Sorted"), &link).unwrap();

        let plan = plan_folder(
            &fixture.path("Trip"),
            &fixture.path("Sorted"),
            true,
            &go_on(),
        )
        .unwrap();

        assert_eq!(plan.links, [link]);
        run_all(rename_no_replace, plan, true);
        assert_eq!(fixture.tree("Sorted/Trip"), trip());
    }
}
