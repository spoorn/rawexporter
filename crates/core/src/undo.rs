//! Undoing and redoing what the file commands did. A command that changes files says what it
//! changed, as [`Change`]s, and [`undo`] and [`redo`] take one back or do it again. Neither goes
//! over anything: a file of the name there now, something put in a folder since, a copy changed
//! since it was made, a file moved or renamed that has changed since or is another of its name,
//! or a file no longer in the Recycle Bin keeps a change from being undone, and [`Ran::Failed`]
//! says why. A copy is deleted for good only while its original is there as it was, a file of
//! its own, and a photo put back from the Recycle Bin goes there again only as it was put back.
//! What's moved back to another drive is copied and checked first, as any move is, and
//! [`drive_problem`] tells beforehand when the card or drive the changes were on is gone, or
//! another one is in its place.

use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use anyhow::Result;

use crate::delete;
use crate::fileops::folders::{Done, Step};
use crate::fileops::{self, Outcome};

/// Why a change can't be undone or redone over what has its name now.
pub const TAKEN: &str = "a file of that name is there now";

/// Why a copy isn't removed once it has changed.
pub const CHANGED: &str = "it has changed since it was copied, so it stays";

/// Why a file deleted to the Recycle Bin can't be put back when Windows didn't say where it went.
pub const NOT_SAID: &str =
    "Windows didn't say where it went in the Recycle Bin: restore it from there";

/// Why a file a command made isn't removed once it has changed.
pub const CHANGED_SINCE_MADE: &str = "it has changed since it was made, so it stays";

/// Why a file put back from the Recycle Bin isn't deleted again once it has changed, or another
/// file has its name.
pub const CHANGED_SINCE_RESTORED: &str = "it has changed since it was put back, so it stays";

/// Why a copy isn't deleted for good once its original has changed: it's the only one left as
/// it was.
pub const ORIGINAL_CHANGED: &str = "its original has changed since it was copied, so it stays";

/// Why a copy isn't deleted for good when its original's name leads to the copy itself, as
/// through a link: the copy is the only one.
pub const ORIGINAL_IS_COPY: &str = "its original's name leads to this copy, so it stays";

/// Why a file moved isn't moved back, or again, once it has changed, or is another file of its
/// name.
pub const CHANGED_SINCE_MOVED: &str =
    "it has changed since it was moved, or it's another file of its name, so it stays";

/// Why a file renamed isn't renamed back, or again, once it has changed, or is another file of
/// its name.
pub const CHANGED_SINCE_RENAMED: &str =
    "it has changed since it was renamed, or it's another file of its name, so it stays";

/// A change a file command made, which can be undone, and redone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Files or folders renamed in their folder, each given with its old path and its new one: a
    /// shot's formats together, undone and redone all or none. `stamps` has a file's size and
    /// modified time then, one for each, to tell it from another given its name since; a folder
    /// has none.
    Renamed {
        renames: Vec<(PathBuf, PathBuf)>,
        stamps: Vec<Option<Stamp>>,
    },
    /// A folder made where there was none: by New Folder, or for files to go into.
    MadeFolder(PathBuf),
    /// A folder a move emptied, removed.
    RemovedFolder(PathBuf),
    /// A file sent to the Recycle Bin from `from`, at `bin` there when Windows said where. Once an
    /// undo has put it back, `restored` is as it was then, so a redo sends nothing else there.
    Recycled {
        from: PathBuf,
        bin: Option<PathBuf>,
        restored: Option<Stamp>,
    },
    /// A file moved from `from` to `to`, in place of another one if `replaced` says so. `stamp` is
    /// its size and modified time then, to tell it from another given its name since, when they
    /// could be read.
    Moved {
        from: PathBuf,
        to: PathBuf,
        replaced: Option<Replaced>,
        stamp: Option<Stamp>,
    },
    /// A folder moved from `from` to `to` in one rename, with all that's in it.
    MovedFolder { from: PathBuf, to: PathBuf },
    /// A copy of the file at `from` made at `to`, as `stamp` says it was then, in place of
    /// another one if `replaced` says so.
    Copied {
        from: PathBuf,
        to: PathBuf,
        stamp: Stamp,
        replaced: Option<Replaced>,
    },
    /// A file made where nothing had its name, as Save as JPEG writes one, as `stamp` says it was
    /// then. Undone, it goes to the Recycle Bin, at `bin` there when Windows said where, and a
    /// redo puts it back from there.
    MadeFile {
        path: PathBuf,
        stamp: Stamp,
        bin: Option<PathBuf>,
    },
}

/// A file that a move or copy replaced, sending it to the Recycle Bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replaced {
    /// It's in the Recycle Bin, at this item there when Windows said where.
    InBin(Option<PathBuf>),
    /// An undo put it back where it was, as this stamp says it was then.
    Back(Stamp),
}

/// A file's size and modified time, to tell whether it has changed since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl Stamp {
    pub fn of(metadata: &Metadata) -> Self {
        Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }

    /// The stamp of the file at `path`, if it's a file.
    pub fn read(path: &Path) -> Option<Self> {
        fs::metadata(path)
            .ok()
            .filter(Metadata::is_file)
            .map(|metadata| Self::of(&metadata))
    }

    /// Whether `metadata` is of the same file, as far as its size and modified time say: the
    /// times may be two seconds apart, as a card's FAT keeps them.
    pub fn matches(&self, metadata: &Metadata) -> bool {
        let there = Self::of(metadata);
        let near = match (self.modified, there.modified) {
            (Some(was), Some(is)) => fileops::apart(was, is) <= fileops::SAME_TIME,
            _ => false,
        };
        metadata.is_file() && there.size == self.size && near
    }
}

/// What undoing and redoing ask of the Recycle Bin. The app's is the system's; tests have their
/// own.
pub struct RecycleBin<'a> {
    /// Sends a file to the Recycle Bin, as [`delete::recycle`] does one.
    pub recycle: &'a dyn Fn(&Path) -> delete::Outcome,
    /// Deletes a file for good, as [`delete::delete_permanently`] does one.
    pub delete_permanently: &'a dyn Fn(&Path) -> delete::Outcome,
    /// Puts the file at an item of the Recycle Bin back where it was, as [`delete::restore`]
    /// does.
    pub restore: &'a dyn Fn(&Path, &Path) -> Result<()>,
}

/// What undoing or redoing a change did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran {
    /// It's undone, or redone. `change` is what to keep to go the other way, `None` when there's
    /// nothing to go back on, and `note` says what didn't go as it should besides.
    Done {
        change: Option<Change>,
        note: Option<String>,
    },
    /// It's undone, or redone, as the change says, but can't go the other way: a file deleted
    /// for good can't come back, nor can a copy made again be told later from one changed since.
    Final(Change),
    /// It couldn't be, for the reason given, and nothing changed unless the reason says so.
    Failed(String),
    /// A copy that Windows wouldn't take into the Recycle Bin: nothing changed.
    Refused,
}

/// A card or drive the changes of an action were on, by the serial number its volume had then,
/// which a card gets when it's formatted: another card in the same reader has another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// Its root, as `E:\`.
    pub root: PathBuf,
    pub serial: u32,
}

/// What keeps changes from being undone or redone, on the drives they're on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveProblem {
    /// Nothing is at this root: the card or drive is gone, as a card taken out.
    Missing(PathBuf),
    /// Another card or drive is at this root, as another card in the reader.
    Other(PathBuf),
}

/// What undoing or redoing changes did to what's where.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effects {
    /// Files and folders no longer where they were.
    pub gone: Vec<PathBuf>,
    /// Files and folders back where they were, or new.
    pub appeared: Vec<PathBuf>,
    /// Files and folders renamed in their folder, from their old path to their new one.
    pub renamed: Vec<(PathBuf, PathBuf)>,
    /// Folders gone elsewhere with all that's in them, renamed ones too, from where to where.
    pub moved: Vec<(PathBuf, PathBuf)>,
}

impl Effects {
    pub fn add(&mut self, other: Self) {
        self.gone.extend(other.gone);
        self.appeared.extend(other.appeared);
        self.renamed.extend(other.renamed);
        self.moved.extend(other.moved);
    }
}

impl Change {
    /// The file or folder it's about, for saying which one is being undone.
    pub fn path(&self) -> &Path {
        match self {
            Self::Renamed { renames, .. } => renames
                .first()
                .map_or(Path::new(""), |(old, _)| old.as_path()),
            Self::MadeFolder(folder) | Self::RemovedFolder(folder) => folder,
            Self::Recycled { from, .. }
            | Self::Moved { from, .. }
            | Self::MovedFolder { from, .. } => from,
            Self::Copied { to, .. } => to,
            Self::MadeFile { path, .. } => path,
        }
    }

    /// Every file and folder it's about, where it was and where it went.
    fn paths(&self) -> Vec<&Path> {
        match self {
            Self::Renamed { renames, .. } => renames
                .iter()
                .flat_map(|(old, new)| [old.as_path(), new.as_path()])
                .collect(),
            Self::MadeFolder(folder) | Self::RemovedFolder(folder) => vec![folder.as_path()],
            Self::Recycled { from, .. } => vec![from.as_path()],
            Self::MadeFile { path, .. } => vec![path.as_path()],
            Self::Moved { from, to, .. }
            | Self::MovedFolder { from, to }
            | Self::Copied { from, to, .. } => vec![from.as_path(), to.as_path()],
        }
    }

    /// What it did to what's where once undone, with `undone`, or redone. Call it on the change
    /// that undoing or redoing kept.
    pub fn effects(&self, undone: bool) -> Effects {
        let mut effects = Effects::default();
        match self {
            Self::Renamed { renames, .. } => {
                let renames: Vec<(PathBuf, PathBuf)> = if undone {
                    renames
                        .iter()
                        .map(|(old, new)| (new.clone(), old.clone()))
                        .collect()
                } else {
                    renames.clone()
                };
                effects.moved.clone_from(&renames);
                effects.renamed = renames;
            }
            Self::MadeFolder(folder) if undone => effects.gone.push(folder.clone()),
            Self::MadeFolder(folder) => effects.appeared.push(folder.clone()),
            Self::RemovedFolder(folder) if undone => effects.appeared.push(folder.clone()),
            Self::RemovedFolder(folder) => effects.gone.push(folder.clone()),
            Self::Recycled { from, .. } if undone => effects.appeared.push(from.clone()),
            Self::Recycled { from, .. } => effects.gone.push(from.clone()),
            Self::Moved {
                from, to, replaced, ..
            } if undone => {
                effects.appeared.push(from.clone());
                if matches!(replaced, Some(Replaced::Back(_))) {
                    effects.appeared.push(to.clone());
                } else {
                    effects.gone.push(to.clone());
                }
            }
            Self::Moved { from, to, .. } => {
                effects.gone.push(from.clone());
                effects.appeared.push(to.clone());
            }
            Self::MovedFolder { from, to } => {
                let (was, is) = if undone { (to, from) } else { (from, to) };
                effects.gone.push(was.clone());
                effects.appeared.push(is.clone());
                effects.moved.push((was.clone(), is.clone()));
            }
            Self::Copied { to, replaced, .. } => {
                if undone && !matches!(replaced, Some(Replaced::Back(_))) {
                    effects.gone.push(to.clone());
                } else {
                    effects.appeared.push(to.clone());
                }
            }
            Self::MadeFile { path, .. } if undone => effects.gone.push(path.clone()),
            Self::MadeFile { path, .. } => effects.appeared.push(path.clone()),
        }
        effects
    }
}

/// Undoes `change`. A copy goes to the Recycle Bin, or with `permanently`, as on a drive without
/// one once the user has said so, it's deleted for good. Blocks until done, so call it off the UI
/// thread.
pub fn undo(change: &Change, permanently: bool, bin: &RecycleBin) -> Ran {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    match change {
        Change::Renamed { renames, stamps } => {
            let renamed = renames.iter().map(|(_, new)| new);
            if let Some(why) = not_as_left(renamed, stamps, CHANGED_SINCE_RENAMED) {
                return Ran::Failed(why);
            }
            rename_all(renames.iter().map(|(old, new)| (new, old)), change)
        }
        Change::MadeFolder(folder) => match remove_empty(folder) {
            Emptied::Removed => kept(change),
            Emptied::NotEmpty => Ran::Failed("something is in it now, so it stays".to_owned()),
            Emptied::Failed(reason) => Ran::Failed(reason),
        },
        Change::RemovedFolder(folder) => make(folder, change),
        Change::Recycled {
            from, bin: item, ..
        } => {
            let Some(item) = item else {
                return Ran::Failed(NOT_SAID.to_owned());
            };
            match (bin.restore)(item, from) {
                Ok(()) => kept(&Change::Recycled {
                    from: from.clone(),
                    bin: None,
                    restored: Stamp::read(from),
                }),
                Err(error) => Ran::Failed(reason(&error)),
            }
        }
        Change::Moved {
            from,
            to,
            replaced,
            stamp,
        } => {
            if let Some(why) = not_as_left([to], &[*stamp], CHANGED_SINCE_MOVED) {
                return Ran::Failed(why);
            }
            if let Err(reason) = move_file(to, from) {
                return Ran::Failed(reason);
            }
            let (replaced, note) = put_back(replaced.as_ref(), to, bin);
            Ran::Done {
                change: Some(Change::Moved {
                    from: from.clone(),
                    to: to.clone(),
                    replaced,
                    stamp: *stamp,
                }),
                note,
            }
        }
        Change::MovedFolder { from, to } => match rename_folder(to, from) {
            Ok(()) => kept(change),
            Err(reason) => Ran::Failed(reason),
        },
        Change::Copied {
            from,
            to,
            stamp,
            replaced,
        } => {
            match remove_copy(from, to, stamp, permanently, bin) {
                Removal::Removed => {}
                Removal::Refused => return Ran::Refused,
                Removal::Failed(reason) => return Ran::Failed(reason),
            }
            let (replaced, note) = put_back(replaced.as_ref(), to, bin);
            Ran::Done {
                change: Some(Change::Copied {
                    from: from.clone(),
                    to: to.clone(),
                    stamp: *stamp,
                    replaced,
                }),
                note,
            }
        }
        Change::MadeFile { path, stamp, .. } => match remove_made(path, stamp, permanently, bin) {
            Unmade::Recycled(item) => kept(&Change::MadeFile {
                path: path.clone(),
                stamp: *stamp,
                bin: item,
            }),
            // Gone for good, or already: there's nothing to bring back.
            Unmade::Gone => Ran::Final(change.clone()),
            Unmade::Refused => Ran::Refused,
            Unmade::Failed(reason) => Ran::Failed(reason),
        },
    }
}

/// Does `change` again, once undone. A file it replaced the first time, which the undo put back,
/// goes to the Recycle Bin again, if it hasn't changed since. Blocks until done, so call it off
/// the UI thread.
pub fn redo(change: &Change, bin: &RecycleBin) -> Ran {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    match change {
        Change::Renamed { renames, stamps } => {
            let renamed_back = renames.iter().map(|(old, _)| old);
            if let Some(why) = not_as_left(renamed_back, stamps, CHANGED_SINCE_RENAMED) {
                return Ran::Failed(why);
            }
            rename_all(renames.iter().map(|(old, new)| (old, new)), change)
        }
        Change::MadeFolder(folder) => match fs::create_dir(folder) {
            Ok(()) => kept(change),
            // Made since by something else, so it's not this one's to remove on an undo.
            Err(error) if error.kind() == ErrorKind::AlreadyExists && is_folder(folder) => {
                Ran::Done {
                    change: None,
                    note: None,
                }
            }
            Err(error) => Ran::Failed(make_reason(&error)),
        },
        Change::RemovedFolder(folder) => match remove_empty(folder) {
            Emptied::Removed => kept(change),
            // It stays, as a move leaves a folder with something in it.
            Emptied::NotEmpty => Ran::Done {
                change: None,
                note: None,
            },
            Emptied::Failed(reason) => Ran::Failed(reason),
        },
        Change::Recycled { from, restored, .. } => {
            // Only the file the undo put back goes again, not another that has its name since.
            if let Some(stamp) = restored {
                match fs::symlink_metadata(from) {
                    Err(error) if error.kind() == ErrorKind::NotFound => {
                        return Ran::Failed(no_longer_in(from));
                    }
                    Err(error) => return Ran::Failed(io_reason(&error)),
                    Ok(metadata) if !stamp.matches(&metadata) => {
                        return Ran::Failed(CHANGED_SINCE_RESTORED.to_owned());
                    }
                    Ok(_) => {}
                }
            }
            match (bin.recycle)(from) {
                delete::Outcome::Recycled { bin } => kept(&Change::Recycled {
                    from: from.clone(),
                    bin,
                    restored: None,
                }),
                delete::Outcome::Deleted => Ran::Final(Change::Recycled {
                    from: from.clone(),
                    bin: None,
                    restored: None,
                }),
                delete::Outcome::Missing => Ran::Failed(no_longer_in(from)),
                delete::Outcome::NoRecycleBin => {
                    Ran::Failed("Windows wouldn't take it into the Recycle Bin".to_owned())
                }
                delete::Outcome::Failed(reason) => Ran::Failed(reason),
            }
        }
        Change::Moved {
            from,
            to,
            replaced,
            stamp,
        } => {
            // The file moved back, not another given its name since: before anything makes way.
            if let Some(why) = not_as_left([from], &[*stamp], CHANGED_SINCE_MOVED) {
                return Ran::Failed(why);
            }
            let replaced = match make_way(replaced.as_ref(), to, bin) {
                Ok(replaced) => replaced,
                Err(reason) => return Ran::Failed(reason),
            };
            match move_file(from, to) {
                Ok(()) => kept(&Change::Moved {
                    from: from.clone(),
                    to: to.clone(),
                    replaced,
                    stamp: *stamp,
                }),
                Err(reason) => {
                    undo_make_way(replaced.as_ref(), to, bin);
                    Ran::Failed(reason)
                }
            }
        }
        Change::MovedFolder { from, to } => match rename_folder(from, to) {
            Ok(()) => kept(change),
            Err(reason) => Ran::Failed(reason),
        },
        Change::Copied {
            from,
            to,
            stamp,
            replaced,
        } => {
            if to.parent().is_some_and(|folder| !is_folder(folder)) {
                return Ran::Failed(FOLDER_GONE.to_owned());
            }
            let replaced = match make_way(replaced.as_ref(), to, bin) {
                Ok(replaced) => replaced,
                Err(reason) => return Ran::Failed(reason),
            };
            let failed = |reason: String| {
                undo_make_way(replaced.as_ref(), to, bin);
                Ran::Failed(reason)
            };
            match fileops::copy_to(from, to) {
                Ok(Outcome::Copied { .. }) => match Stamp::read(to) {
                    Some(stamp) => kept(&Change::Copied {
                        from: from.clone(),
                        to: to.clone(),
                        stamp,
                        replaced: replaced.clone(),
                    }),
                    // It can't be told later whether the copy has changed, so it isn't undone.
                    None => Ran::Final(Change::Copied {
                        from: from.clone(),
                        to: to.clone(),
                        stamp: *stamp,
                        replaced: replaced.clone(),
                    }),
                },
                Ok(Outcome::Skipped { .. }) => failed(TAKEN.to_owned()),
                Ok(Outcome::Missing) => failed("the original is no longer there".to_owned()),
                Ok(_) => failed("it couldn't be copied".to_owned()),
                Err(error) => failed(reason(&error)),
            }
        }
        Change::MadeFile {
            path,
            stamp,
            bin: item,
        } => {
            let Some(item) = item else {
                return Ran::Failed(NOT_SAID.to_owned());
            };
            match (bin.restore)(item, path) {
                Ok(()) => kept(&Change::MadeFile {
                    path: path.clone(),
                    stamp: Stamp::read(path).unwrap_or(*stamp),
                    bin: None,
                }),
                Err(error) => Ran::Failed(reason(&error)),
            }
        }
    }
}

/// What making a new file at `path` changed, as Save as JPEG does, for undoing it. Reads its size
/// and modified time, so call it off the UI thread; `None` when it isn't there to read.
pub fn made_file(path: &Path) -> Option<Change> {
    Some(Change::MadeFile {
        path: path.to_path_buf(),
        stamp: Stamp::read(path)?,
        bin: None,
    })
}

/// What a step of a paste or a drop changed, as `done` says, for undoing it. Reads a copy's size
/// and modified time, so call it off the UI thread.
pub fn step_change(step: &Step, done: &Done) -> Option<Change> {
    match (step, done) {
        (Step::MakeFolder(folder), Done::Made { new: true }) => {
            Some(Change::MadeFolder(folder.clone()))
        }
        (Step::MoveFolder { from, to }, Done::Moved) => Some(Change::MovedFolder {
            from: from.clone(),
            to: to.clone(),
        }),
        (Step::File { from, .. }, Done::File(outcome)) => file_change(from, outcome, None),
        (Step::RemoveEmptied { from, .. }, Done::Removed) => {
            Some(Change::RemovedFolder(from.clone()))
        }
        _ => None,
    }
}

/// What moving or copying the file at `from` changed, as `outcome` says, for undoing it. A file
/// it replaced went to the Recycle Bin at `replaced`, when Windows said where. Reads the size and
/// modified time of the file where it went, so call it off the UI thread.
pub fn file_change(from: &Path, outcome: &Outcome, replaced: Option<PathBuf>) -> Option<Change> {
    let from = from.to_path_buf();
    match outcome {
        Outcome::Moved {
            to,
            replaced: did_replace,
            ..
        } => Some(Change::Moved {
            from,
            to: to.clone(),
            replaced: did_replace.then_some(Replaced::InBin(replaced)),
            stamp: Stamp::read(to),
        }),
        Outcome::Copied {
            to,
            replaced: did_replace,
        } => Some(Change::Copied {
            from,
            to: to.clone(),
            stamp: Stamp::read(to)?,
            replaced: did_replace.then_some(Replaced::InBin(replaced)),
        }),
        // Moved to another drive, a read-only original stays: undone, the copy goes, and what it
        // replaced comes back.
        Outcome::CopiedOnly {
            to,
            replaced: did_replace,
            ..
        } => Some(Change::Copied {
            from,
            to: to.clone(),
            stamp: Stamp::read(to)?,
            replaced: did_replace.then_some(Replaced::InBin(replaced)),
        }),
        _ => None,
    }
}

/// Whether the original of the copy `change` made is where it was, as it was then, a file of its
/// own, so the copy isn't the only one of it: only then is a copy deleted for good. `None` for a
/// change that made no copy. Asks the drive, so call it off the UI thread.
pub fn original_is_there(change: &Change) -> Option<bool> {
    match change {
        Change::Copied {
            from, to, stamp, ..
        } => Some(original_problem(from, to, stamp).is_none()),
        _ => None,
    }
}

/// The cards and drives `changes` are on, each by its volume's serial number now, for telling
/// later whether it's still the same one there. Asks the drives, so call it off the UI thread.
pub fn volumes(changes: &[Change]) -> Vec<Volume> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    roots_of(changes)
        .into_iter()
        .filter_map(|root| {
            let serial = crate::browse::volume_serial(&root)?;
            Some(Volume { root, serial })
        })
        .collect()
}

/// What keeps `changes` from being undone or redone until the user does something: a drive they
/// are on that isn't there, as a card taken out, or that's another card or drive than the one
/// `volumes` says they were on. Asks the drives, so call it off the UI thread.
pub fn drive_problem(changes: &[Change], volumes: &[Volume]) -> Option<DriveProblem> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    drive_problem_with(changes, volumes, crate::browse::volume_serial)
}

/// [`drive_problem`], with `serial_of` reading a volume's serial number.
fn drive_problem_with(
    changes: &[Change],
    volumes: &[Volume],
    serial_of: impl Fn(&Path) -> Option<u32>,
) -> Option<DriveProblem> {
    for root in roots_of(changes) {
        if fs::metadata(&root).is_err() {
            return Some(DriveProblem::Missing(root));
        }
        // A volume whose serial can't be read, then or now, can't be told from another.
        let was = volumes.iter().find(|volume| volume.root == root);
        if let Some(was) = was
            && serial_of(&root).is_some_and(|serial| serial != was.serial)
        {
            return Some(DriveProblem::Other(root));
        }
    }
    None
}

/// The tops of the drives `changes` are on, each once.
fn roots_of(changes: &[Change]) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for root in changes
        .iter()
        .flat_map(Change::paths)
        .filter_map(drive_root)
    {
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

/// The top of the drive `path` is on, as `E:\`; `None` for a path that isn't full.
fn drive_root(path: &Path) -> Option<PathBuf> {
    let mut root = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => root.push(component.as_os_str()),
            _ => break,
        }
    }
    (!root.as_os_str().is_empty()).then_some(root)
}

/// Why a file can't go where its folder is gone.
const FOLDER_GONE: &str = "its folder is no longer there";

/// Done, keeping `change` as it is.
fn kept(change: &Change) -> Ran {
    Ran::Done {
        change: Some(change.clone()),
        note: None,
    }
}

/// Renames each file or folder of `renames` from the first path to the name of the second, all
/// or none, as the rename that made `change` did.
fn rename_all<'a>(
    renames: impl Iterator<Item = (&'a PathBuf, &'a PathBuf)>,
    change: &Change,
) -> Ran {
    let renames: Vec<(PathBuf, String)> = renames
        .map(|(from, to)| (from.clone(), name_of(to)))
        .collect();
    match fileops::rename_all(&renames) {
        Ok(_) => kept(change),
        Err(error) => Ran::Failed(reason(&error)),
    }
}

/// Makes the folder `folder` again, which a move removed, for what was in it to go back.
fn make(folder: &Path, change: &Change) -> Ran {
    match fs::create_dir(folder) {
        Ok(()) => kept(change),
        // Made again since: what was in it goes back in all the same.
        Err(error) if error.kind() == ErrorKind::AlreadyExists && is_folder(folder) => kept(change),
        Err(error) => Ran::Failed(make_reason(&error)),
    }
}

/// Why a folder couldn't be made.
fn make_reason(error: &io::Error) -> String {
    match error.kind() {
        ErrorKind::AlreadyExists => TAKEN.to_owned(),
        ErrorKind::NotFound => FOLDER_GONE.to_owned(),
        _ => io_reason(error),
    }
}

/// What became of a folder to be removed.
enum Emptied {
    /// It's gone, or was already.
    Removed,
    /// Something is in it, so it stays.
    NotEmpty,
    Failed(String),
}

/// Removes the folder at `folder` if nothing is in it. Never anything with something in it.
fn remove_empty(folder: &Path) -> Emptied {
    let error = match fs::remove_dir(folder) {
        Ok(()) => return Emptied::Removed,
        Err(error) if error.kind() == ErrorKind::NotFound => return Emptied::Removed,
        Err(error) => error,
    };
    if fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some()) {
        return Emptied::NotEmpty;
    }
    Emptied::Failed(io_reason(&error))
}

/// Why one of the files at `paths` isn't the one a move or rename left there, as its stamp in
/// `stamps` says it was: it has changed since, or another file has been given its name, as `why`
/// says. `None` when each is as it was, or isn't there, which moving or renaming it says in words
/// of its own, or has no stamp to tell by, as a folder.
fn not_as_left<'a>(
    paths: impl IntoIterator<Item = &'a PathBuf>,
    stamps: &[Option<Stamp>],
    why: &str,
) -> Option<String> {
    paths.into_iter().zip(stamps).find_map(|(path, stamp)| {
        let stamp = stamp.as_ref()?;
        let metadata = fs::symlink_metadata(path).ok()?;
        (!stamp.matches(&metadata)).then(|| why.to_owned())
    })
}

/// Moves the file at `from` to `to`, never over anything there.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if to.parent().is_some_and(|folder| !is_folder(folder)) {
        return Err(FOLDER_GONE.to_owned());
    }
    match fileops::move_to(from, to) {
        Ok(Outcome::Moved { .. }) => Ok(()),
        Ok(Outcome::Skipped { .. }) => Err(TAKEN.to_owned()),
        Ok(Outcome::Missing) => Err(no_longer_in(from)),
        Ok(Outcome::CopiedOnly { reason, .. }) => Err(format!(
            "it was copied to {}, but it stays where it was too: {reason}",
            folder_name(to)
        )),
        Ok(_) => Err("it couldn't be moved".to_owned()),
        Err(error) => Err(reason(&error)),
    }
}

/// Renames the folder `from` to `to`, on the same drive, with all that's in it, never over
/// anything there.
fn rename_folder(from: &Path, to: &Path) -> Result<(), String> {
    let Err(error) = fileops::rename_no_replace(from, to) else {
        return Ok(());
    };
    if error.kind() == ErrorKind::AlreadyExists {
        return Err("a file or folder of that name is there now".to_owned());
    }
    if fs::symlink_metadata(from).is_err() {
        return Err(no_longer_in(from));
    }
    if to.parent().is_some_and(|folder| !is_folder(folder)) {
        return Err(FOLDER_GONE.to_owned());
    }
    if fileops::crosses_drives(&error) {
        return Err("it's on another drive now".to_owned());
    }
    // Access denied, or in use: Windows moves a folder only when nothing in it is open.
    #[cfg(windows)]
    if matches!(error.raw_os_error(), Some(5 | 32)) {
        return Err(
            "something in it is in use, as by another program, or it's protected".to_owned(),
        );
    }
    Err(io_reason(&error))
}

/// What became of a copy to be removed.
enum Removal {
    Removed,
    /// Windows wouldn't take it into the Recycle Bin.
    Refused,
    Failed(String),
}

/// Removes the copy at `to` of the file at `from`, unless it has changed since it was made, as
/// `stamp` says it was: to the Recycle Bin, or with `permanently`, for good, but only while its
/// original is there as it was, so it's never the last one.
fn remove_copy(
    from: &Path,
    to: &Path,
    stamp: &Stamp,
    permanently: bool,
    bin: &RecycleBin,
) -> Removal {
    match fs::symlink_metadata(to) {
        // Gone already: nothing to remove.
        Err(error) if error.kind() == ErrorKind::NotFound => return Removal::Removed,
        Err(error) => return Removal::Failed(io_reason(&error)),
        Ok(metadata) if !stamp.matches(&metadata) => return Removal::Failed(CHANGED.to_owned()),
        Ok(_) => {}
    }
    if permanently && let Some(why) = original_problem(from, to, stamp) {
        return Removal::Failed(why);
    }
    let outcome = if permanently {
        (bin.delete_permanently)(to)
    } else {
        (bin.recycle)(to)
    };
    match outcome {
        delete::Outcome::Recycled { .. } | delete::Outcome::Deleted | delete::Outcome::Missing => {
            Removal::Removed
        }
        delete::Outcome::NoRecycleBin => Removal::Refused,
        delete::Outcome::Failed(reason) => Removal::Failed(reason),
    }
}

/// Why the original of the copy at `to`, at `from`, isn't as the copy is, `stamp`: gone, changed
/// since, or the copy itself, as when a link was left in its place, which leaves the copy the only
/// one of it as it was. `None` when it's there as it was, a file of its own.
fn original_problem(from: &Path, to: &Path, stamp: &Stamp) -> Option<String> {
    match fs::metadata(from) {
        Ok(metadata) if stamp.matches(&metadata) => match fileops::is_one_file(from, to) {
            Ok(false) => None,
            Ok(true) => Some(ORIGINAL_IS_COPY.to_owned()),
            // It can't be told whether it's the copy itself: the copy stays.
            Err(error) => Some(io_reason(&error)),
        },
        Ok(_) => Some(ORIGINAL_CHANGED.to_owned()),
        Err(_) => Some(format!(
            "its original is no longer in {}, so it stays",
            folder_name(from)
        )),
    }
}

/// What became of a file a command made, which an undo removes.
enum Unmade {
    /// It went to the Recycle Bin, at this item there when Windows said where.
    Recycled(Option<PathBuf>),
    /// It's gone for good, or was already.
    Gone,
    /// Windows wouldn't take it into the Recycle Bin.
    Refused,
    Failed(String),
}

/// Removes the file at `path` a command made, unless it has changed since, as `stamp` says it
/// was: to the Recycle Bin, or with `permanently`, for good.
fn remove_made(path: &Path, stamp: &Stamp, permanently: bool, bin: &RecycleBin) -> Unmade {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Unmade::Gone,
        Err(error) => return Unmade::Failed(io_reason(&error)),
        Ok(metadata) if !stamp.matches(&metadata) => {
            return Unmade::Failed(CHANGED_SINCE_MADE.to_owned());
        }
        Ok(_) => {}
    }
    let outcome = if permanently {
        (bin.delete_permanently)(path)
    } else {
        (bin.recycle)(path)
    };
    match outcome {
        delete::Outcome::Recycled { bin } => Unmade::Recycled(bin),
        delete::Outcome::Deleted | delete::Outcome::Missing => Unmade::Gone,
        delete::Outcome::NoRecycleBin => Unmade::Refused,
        delete::Outcome::Failed(reason) => Unmade::Failed(reason),
    }
}

/// Once an undo has moved a file away from `at`, or removed its copy there, puts back the file
/// it replaced there the first time, from the Recycle Bin. Says what to keep of it, and why it
/// couldn't be put back, if it couldn't.
fn put_back(
    replaced: Option<&Replaced>,
    at: &Path,
    bin: &RecycleBin,
) -> (Option<Replaced>, Option<String>) {
    match replaced {
        None | Some(Replaced::Back(_)) => (None, None),
        Some(Replaced::InBin(None)) => (
            None,
            Some(format!(
                "the file it replaced is in the Recycle Bin: {NOT_SAID}"
            )),
        ),
        Some(Replaced::InBin(Some(item))) => match (bin.restore)(item, at) {
            Ok(()) => (Stamp::read(at).map(Replaced::Back), None),
            Err(error) => (
                None,
                Some(format!(
                    "the file it replaced couldn't be put back: {}",
                    reason(&error)
                )),
            ),
        },
    }
}

/// Before a redo moves or copies a file to `at` in place of another, as the first time did, sends
/// that one, which the undo put back, to the Recycle Bin again: unless it has changed since,
/// which keeps the redo from going there. Says what to keep of it.
fn make_way(
    replaced: Option<&Replaced>,
    at: &Path,
    bin: &RecycleBin,
) -> Result<Option<Replaced>, String> {
    let Some(Replaced::Back(stamp)) = replaced else {
        return Ok(None);
    };
    match fs::symlink_metadata(at) {
        // Gone meanwhile: the way is clear.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_reason(&error)),
        Ok(metadata) if !stamp.matches(&metadata) => return Err(TAKEN.to_owned()),
        Ok(_) => {}
    }
    match (bin.recycle)(at) {
        delete::Outcome::Recycled { bin } => Ok(Some(Replaced::InBin(bin))),
        delete::Outcome::Deleted | delete::Outcome::Missing => Ok(None),
        delete::Outcome::NoRecycleBin => {
            Err("the file it replaced can't go to the Recycle Bin, so it stays".to_owned())
        }
        delete::Outcome::Failed(reason) => Err(format!(
            "the file it replaced can't go to the Recycle Bin: {reason}"
        )),
    }
}

/// Puts back the file [`make_way`] sent to the Recycle Bin, when the redo it made way for failed.
fn undo_make_way(replaced: Option<&Replaced>, at: &Path, bin: &RecycleBin) {
    if let Some(Replaced::InBin(Some(item))) = replaced {
        let _ = (bin.restore)(item, at);
    }
}

fn is_folder(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// Why a file isn't where a change left it, as `it's no longer in ARW`.
fn no_longer_in(path: &Path) -> String {
    format!("it's no longer in {}", folder_name(path))
}

/// The name of the folder `path` is in.
fn folder_name(path: &Path) -> String {
    path.parent().map_or_else(String::new, |folder| {
        folder.file_name().map_or_else(
            || folder.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    })
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Why something failed, in a few words: what went wrong, without Windows' error number or the
/// full stop.
fn reason(error: &anyhow::Error) -> String {
    words(&error.root_cause().to_string())
}

fn io_reason(error: &io::Error) -> String {
    words(&error.to_string())
}

fn words(text: &str) -> String {
    let text = match text.find(" (os error ") {
        Some(at) => &text[..at],
        None => text,
    };
    text.trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs::{File, FileTimes};
    use std::time::Duration;

    use anyhow::bail;

    use super::*;

    /// A Recycle Bin of the test's: a temp folder that each file goes into, in a folder of its
    /// own, so files of the same name don't meet. It can play a drive without a Recycle Bin.
    struct TestBin {
        folder: tempfile::TempDir,
        count: Cell<usize>,
        refuses: Cell<bool>,
    }

    impl TestBin {
        fn new() -> Self {
            Self {
                folder: tempfile::tempdir().unwrap(),
                count: Cell::new(0),
                refuses: Cell::new(false),
            }
        }

        fn recycle(&self, path: &Path) -> delete::Outcome {
            if self.refuses.get() {
                return delete::Outcome::NoRecycleBin;
            }
            if fs::symlink_metadata(path).is_err() {
                return delete::Outcome::Missing;
            }
            self.count.set(self.count.get() + 1);
            let item = self.folder.path().join(self.count.get().to_string());
            fs::create_dir(&item).unwrap();
            let item = item.join(path.file_name().unwrap());
            fs::rename(path, &item).unwrap();
            delete::Outcome::Recycled { bin: Some(item) }
        }

        fn restore(&self, item: &Path, to: &Path) -> Result<()> {
            match fileops::move_to(item, to)? {
                Outcome::Moved { .. } => Ok(()),
                Outcome::Skipped { .. } => bail!("{TAKEN}"),
                _ => bail!("{}", delete::NOT_IN_BIN),
            }
        }

        /// The names of the files in it, in alphabetical order.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.folder.path())
                .unwrap()
                .flat_map(|item| fs::read_dir(item.unwrap().path()).unwrap())
                .map(|file| file.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    /// Runs `run` with `bin` as the Recycle Bin.
    fn with<T>(bin: &TestBin, run: impl FnOnce(&RecycleBin) -> T) -> T {
        let recycle = |path: &Path| bin.recycle(path);
        let delete_permanently =
            |path: &Path| delete::delete_permanently(&[path.to_path_buf()]).remove(0);
        let restore = |item: &Path, to: &Path| bin.restore(item, to);
        run(&RecycleBin {
            recycle: &recycle,
            delete_permanently: &delete_permanently,
            restore: &restore,
        })
    }

    fn undone(change: &Change, bin: &TestBin) -> Ran {
        with(bin, |recycle_bin| undo(change, false, recycle_bin))
    }

    fn redone(change: &Change, bin: &TestBin) -> Ran {
        with(bin, |recycle_bin| redo(change, recycle_bin))
    }

    /// The change kept by a change undone or redone.
    fn kept_by(ran: Ran) -> Change {
        match ran {
            Ran::Done {
                change: Some(change),
                note: None,
            } => change,
            other => panic!("{other:?}"),
        }
    }

    /// A card's folder, `DCIM`, with a photo in it, and a folder to move it to, `ARW`.
    fn card() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let (dcim, arw) = (dir.path().join("DCIM"), dir.path().join("ARW"));
        fs::create_dir(&dcim).unwrap();
        fs::create_dir(&arw).unwrap();
        let photo = dcim.join("DSC00001.ARW");
        fs::write(&photo, "the photo").unwrap();
        (dir, photo, arw)
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn moves_a_photo_back_and_again() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        let moved = arw.join("DSC00001.ARW");
        fs::rename(&photo, &moved).unwrap();
        let change = Change::Moved {
            from: photo.clone(),
            to: moved.clone(),
            replaced: None,
            stamp: Stamp::read(&moved),
        };

        let back = kept_by(undone(&change, &bin));

        assert_eq!(back, change);
        assert_eq!(read(&photo), "the photo");
        assert!(!moved.exists());
        assert_eq!(
            back.effects(true),
            Effects {
                gone: vec![moved.clone()],
                appeared: vec![photo.clone()],
                ..Effects::default()
            }
        );
        kept_by(redone(&back, &bin));
        assert_eq!(read(&moved), "the photo");
        assert!(!photo.exists());
    }

    #[test]
    fn moves_nothing_back_over_a_file_or_into_a_folder_that_is_gone() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        let moved = arw.join("DSC00001.ARW");
        fs::rename(&photo, &moved).unwrap();
        let change = Change::Moved {
            from: photo.clone(),
            to: moved.clone(),
            replaced: None,
            stamp: Stamp::read(&moved),
        };
        fs::write(&photo, "another photo").unwrap();

        assert_eq!(undone(&change, &bin), Ran::Failed(TAKEN.to_owned()));

        assert_eq!(read(&photo), "another photo");
        assert_eq!(read(&moved), "the photo");
        fs::remove_file(&photo).unwrap();
        fs::remove_dir(photo.parent().unwrap()).unwrap();
        assert_eq!(undone(&change, &bin), Ran::Failed(FOLDER_GONE.to_owned()));
        fs::remove_file(&moved).unwrap();
        fs::create_dir(photo.parent().unwrap()).unwrap();
        assert_eq!(
            undone(&change, &bin),
            Ran::Failed("it's no longer in ARW".to_owned())
        );
    }

    #[test]
    fn a_move_undone_puts_back_the_file_it_replaced_and_redone_replaces_it_again() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        // The move replaced an older file of the name, sending it to the Recycle Bin.
        let moved = arw.join("DSC00001.ARW");
        fs::write(&moved, "older").unwrap();
        let delete::Outcome::Recycled { bin: item } = bin.recycle(&moved) else {
            panic!("recycled");
        };
        fs::rename(&photo, &moved).unwrap();
        let change = Change::Moved {
            from: photo.clone(),
            to: moved.clone(),
            replaced: Some(Replaced::InBin(item)),
            stamp: Stamp::read(&moved),
        };

        let back = kept_by(undone(&change, &bin));

        assert_eq!(read(&photo), "the photo");
        assert_eq!(read(&moved), "older");
        assert!(bin.names().is_empty());
        assert!(matches!(
            &back,
            Change::Moved {
                replaced: Some(Replaced::Back(_)),
                ..
            }
        ));
        assert_eq!(back.effects(true).appeared, [photo.clone(), moved.clone()]);

        let again = kept_by(redone(&back, &bin));

        assert_eq!(read(&moved), "the photo");
        assert_eq!(bin.names(), ["DSC00001.ARW"]);
        kept_by(undone(&again, &bin));
        assert_eq!(read(&moved), "older");
        assert_eq!(read(&photo), "the photo");
    }

    #[test]
    fn a_redo_replaces_nothing_that_changed_since() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        let older = arw.join("DSC00001.ARW");
        fs::write(&older, "older").unwrap();
        let change = Change::Moved {
            from: photo.clone(),
            to: older.clone(),
            replaced: Some(Replaced::Back(Stamp::read(&older).unwrap())),
            stamp: Stamp::read(&photo),
        };
        fs::write(&older, "edited since").unwrap();

        assert_eq!(redone(&change, &bin), Ran::Failed(TAKEN.to_owned()));

        assert_eq!(read(&older), "edited since");
        assert_eq!(read(&photo), "the photo");
        assert!(bin.names().is_empty());
    }

    #[test]
    fn moves_back_and_again_only_the_file_it_moved() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        let moved = arw.join("DSC00001.ARW");
        fs::rename(&photo, &moved).unwrap();
        let change = Change::Moved {
            from: photo.clone(),
            to: moved.clone(),
            replaced: None,
            stamp: Stamp::read(&moved),
        };
        // Moved on elsewhere, and another photo of the name in its place.
        let elsewhere = arw.join("DSC00001 moved on.ARW");
        fs::rename(&moved, &elsewhere).unwrap();
        fs::write(&moved, "another photo of the name").unwrap();

        assert_eq!(
            undone(&change, &bin),
            Ran::Failed(CHANGED_SINCE_MOVED.to_owned())
        );
        assert_eq!(read(&moved), "another photo of the name");
        assert!(!photo.exists());

        // Back in its place, it goes back; another put where it went back to doesn't go again.
        fs::rename(&moved, arw.join("another.ARW")).unwrap();
        fs::rename(&elsewhere, &moved).unwrap();
        let back = kept_by(undone(&change, &bin));
        fs::rename(&photo, &elsewhere).unwrap();
        fs::write(&photo, "yet another").unwrap();
        assert_eq!(
            redone(&back, &bin),
            Ran::Failed(CHANGED_SINCE_MOVED.to_owned())
        );
        assert_eq!(read(&photo), "yet another");
        assert!(!moved.exists());
    }

    #[test]
    fn a_copy_undone_goes_to_the_recycle_bin_unless_it_changed() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        let Outcome::Copied { to, .. } =
            fileops::copy_to(&photo, &arw.join("DSC00001.ARW")).unwrap()
        else {
            panic!("copied");
        };
        let change = file_change(
            &photo,
            &Outcome::Copied {
                to: to.clone(),
                replaced: false,
            },
            None,
        )
        .unwrap();

        let back = kept_by(undone(&change, &bin));

        assert!(!to.exists());
        assert_eq!(bin.names(), ["DSC00001.ARW"]);
        assert_eq!(read(&photo), "the photo", "the original stays");
        let again = kept_by(redone(&back, &bin));
        assert_eq!(read(&to), "the photo");

        // Changed since, it stays.
        fs::write(&to, "edited, and longer").unwrap();
        assert_eq!(undone(&again, &bin), Ran::Failed(CHANGED.to_owned()));
        assert!(to.exists());
    }

    #[test]
    fn a_copy_windows_wont_recycle_is_refused_and_can_be_deleted_for_good() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        let to = arw.join("DSC00001.ARW");
        fileops::copy_to(&photo, &to).unwrap();
        let change = Change::Copied {
            from: photo.clone(),
            to: to.clone(),
            stamp: Stamp::read(&to).unwrap(),
            replaced: None,
        };
        bin.refuses.set(true);

        assert_eq!(undone(&change, &bin), Ran::Refused);
        assert!(to.exists());

        let gone = with(&bin, |recycle_bin| undo(&change, true, recycle_bin));
        assert_eq!(kept_by(gone), change);
        assert!(!to.exists());
        assert!(photo.exists());
    }

    #[test]
    fn a_saved_file_undone_goes_to_the_recycle_bin_and_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let bin = TestBin::new();
        let saved = dir.path().join("DSC00001 edit.jpg");
        assert_eq!(made_file(&saved), None, "nothing saved yet");
        fs::write(&saved, "the edit").unwrap();
        let change = made_file(&saved).unwrap();

        let back = kept_by(undone(&change, &bin));

        assert!(!saved.exists());
        assert_eq!(bin.names(), ["DSC00001 edit.jpg"]);
        assert!(matches!(&back, Change::MadeFile { bin: Some(_), .. }));
        assert_eq!(back.effects(true).gone, std::slice::from_ref(&saved));
        let again = kept_by(redone(&back, &bin));
        assert_eq!(read(&saved), "the edit");
        assert!(bin.names().is_empty());
        assert_eq!(again, change, "as it was saved");
        assert_eq!(again.effects(false).appeared, std::slice::from_ref(&saved));

        // Changed since, it stays.
        fs::write(&saved, "edited again, and longer").unwrap();
        assert_eq!(
            undone(&again, &bin),
            Ran::Failed(CHANGED_SINCE_MADE.to_owned())
        );
        assert!(saved.exists());
    }

    #[test]
    fn a_saved_file_windows_wont_recycle_is_refused_and_can_be_deleted_for_good() {
        let dir = tempfile::tempdir().unwrap();
        let bin = TestBin::new();
        let saved = dir.path().join("DSC00001 edit.jpg");
        fs::write(&saved, "the edit").unwrap();
        let change = made_file(&saved).unwrap();
        bin.refuses.set(true);

        assert_eq!(undone(&change, &bin), Ran::Refused);
        assert!(saved.exists());
        let gone = with(&bin, |recycle_bin| undo(&change, true, recycle_bin));
        assert_eq!(gone, Ran::Final(change.clone()), "nothing to bring back");
        assert_eq!(change.effects(true).gone, std::slice::from_ref(&saved));
        assert!(!saved.exists());

        let Change::MadeFile { stamp, .. } = change else {
            panic!("made");
        };
        let unsaid = Change::MadeFile {
            path: saved,
            stamp,
            bin: None,
        };
        assert_eq!(redone(&unsaid, &bin), Ran::Failed(NOT_SAID.to_owned()));
    }

    #[test]
    fn a_new_folder_goes_only_while_it_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let bin = TestBin::new();
        let folder = dir.path().join("New folder");
        fs::create_dir(&folder).unwrap();
        let change = Change::MadeFolder(folder.clone());

        kept_by(undone(&change, &bin));
        assert!(!folder.exists());
        kept_by(redone(&change, &bin));
        assert!(folder.is_dir());

        fs::write(folder.join("notes.txt"), "a note").unwrap();
        assert_eq!(
            undone(&change, &bin),
            Ran::Failed("something is in it now, so it stays".to_owned())
        );
        assert!(folder.join("notes.txt").exists());
        // Made again by something else meanwhile, it's not the redo's to remove later.
        assert_eq!(
            redone(&change, &bin),
            Ran::Done {
                change: None,
                note: None
            }
        );
    }

    #[test]
    fn a_folder_a_move_removed_comes_back_and_goes_again_only_while_empty() {
        let dir = tempfile::tempdir().unwrap();
        let bin = TestBin::new();
        let folder = dir.path().join("Trip");
        let change = Change::RemovedFolder(folder.clone());

        assert_eq!(kept_by(undone(&change, &bin)), change);
        assert!(folder.is_dir());
        fs::write(folder.join("kept.txt"), "kept").unwrap();
        assert_eq!(
            redone(&change, &bin),
            Ran::Done {
                change: None,
                note: None
            },
            "a folder with something in it stays, as a move leaves it"
        );
        fs::remove_file(folder.join("kept.txt")).unwrap();
        kept_by(redone(&change, &bin));
        assert!(!folder.exists());
        let nested = Change::RemovedFolder(dir.path().join("gone").join("Day 2"));
        assert_eq!(undone(&nested, &bin), Ran::Failed(FOLDER_GONE.to_owned()));
    }

    #[test]
    fn a_folder_moved_whole_goes_back_whole() {
        let dir = tempfile::tempdir().unwrap();
        let bin = TestBin::new();
        let (from, to) = (dir.path().join("Trip"), dir.path().join("Sorted"));
        fs::create_dir_all(to.join("Trip")).unwrap();
        fs::write(to.join("Trip").join("a.ARW"), "a photo").unwrap();
        let change = Change::MovedFolder {
            from: from.clone(),
            to: to.join("Trip"),
        };

        let back = kept_by(undone(&change, &bin));

        assert_eq!(read(&from.join("a.ARW")), "a photo");
        assert_eq!(back.effects(true).moved, [(to.join("Trip"), from.clone())]);
        kept_by(redone(&back, &bin));
        assert_eq!(read(&to.join("Trip").join("a.ARW")), "a photo");
        // Another folder of its name where it was: it stays where it is.
        fs::create_dir(&from).unwrap();
        assert_eq!(
            undone(&change, &bin),
            Ran::Failed("a file or folder of that name is there now".to_owned())
        );
    }

    #[test]
    fn renames_back_and_again_all_or_none() {
        let dir = tempfile::tempdir().unwrap();
        let bin = TestBin::new();
        let path = |name: &str| dir.path().join(name);
        for name in ["Harbour.ARW", "Harbour.HIF"] {
            fs::write(path(name), name).unwrap();
        }
        let change = Change::Renamed {
            renames: vec![
                (path("DSC00001.ARW"), path("Harbour.ARW")),
                (path("DSC00001.HIF"), path("Harbour.HIF")),
            ],
            stamps: vec![
                Stamp::read(&path("Harbour.ARW")),
                Stamp::read(&path("Harbour.HIF")),
            ],
        };

        kept_by(undone(&change, &bin));
        assert_eq!(read(&path("DSC00001.HIF")), "Harbour.HIF");
        assert_eq!(
            change.effects(true).renamed,
            [
                (path("Harbour.ARW"), path("DSC00001.ARW")),
                (path("Harbour.HIF"), path("DSC00001.HIF"))
            ]
        );

        // A name taken meanwhile renames neither.
        fs::write(path("Harbour.HIF"), "another").unwrap();
        assert!(matches!(redone(&change, &bin), Ran::Failed(_)));
        assert!(path("DSC00001.ARW").exists() && path("DSC00001.HIF").exists());
    }

    #[test]
    fn renames_back_only_the_files_it_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let bin = TestBin::new();
        let path = |name: &str| dir.path().join(name);
        for name in ["Harbour.ARW", "Harbour.HIF"] {
            fs::write(path(name), name).unwrap();
        }
        let change = Change::Renamed {
            renames: vec![
                (path("DSC00001.ARW"), path("Harbour.ARW")),
                (path("DSC00001.HIF"), path("Harbour.HIF")),
            ],
            stamps: vec![
                Stamp::read(&path("Harbour.ARW")),
                Stamp::read(&path("Harbour.HIF")),
            ],
        };
        // Another file given the HIF's new name since.
        fs::rename(path("Harbour.HIF"), path("Elsewhere.HIF")).unwrap();
        fs::write(path("Harbour.HIF"), "another file of the name").unwrap();

        assert_eq!(
            undone(&change, &bin),
            Ran::Failed(CHANGED_SINCE_RENAMED.to_owned())
        );
        // Neither went back.
        assert!(path("Harbour.ARW").exists());
        assert!(!path("DSC00001.ARW").exists() && !path("DSC00001.HIF").exists());
    }

    #[test]
    fn a_photo_deleted_comes_back_from_the_recycle_bin_and_goes_again() {
        let (_dir, photo, _) = card();
        let bin = TestBin::new();
        let delete::Outcome::Recycled { bin: item } = bin.recycle(&photo) else {
            panic!("recycled");
        };
        let change = Change::Recycled {
            from: photo.clone(),
            bin: item,
            restored: None,
        };

        let back = kept_by(undone(&change, &bin));

        assert_eq!(read(&photo), "the photo");
        assert!(bin.names().is_empty());
        assert!(matches!(
            back,
            Change::Recycled {
                restored: Some(_),
                ..
            }
        ));
        let again = kept_by(redone(&back, &bin));
        assert!(!photo.exists());
        assert!(matches!(again, Change::Recycled { bin: Some(_), .. }));
        // Restored meanwhile and deleted again, or emptied from the Recycle Bin: not there.
        fs::remove_dir_all(bin.folder.path()).unwrap();
        fs::create_dir(bin.folder.path()).unwrap();
        assert!(matches!(undone(&again, &bin), Ran::Failed(_)));
        let unsaid = Change::Recycled {
            from: photo,
            bin: None,
            restored: None,
        };
        assert_eq!(undone(&unsaid, &bin), Ran::Failed(NOT_SAID.to_owned()));
    }

    #[test]
    fn a_photo_put_back_goes_again_only_as_it_was_put_back() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        let delete::Outcome::Recycled { bin: item } = bin.recycle(&photo) else {
            panic!("recycled");
        };
        let change = Change::Recycled {
            from: photo.clone(),
            bin: item,
            restored: None,
        };
        let back = kept_by(undone(&change, &bin));
        // Moved away since, and another file took its name.
        fs::rename(&photo, arw.join("DSC00001.ARW")).unwrap();
        fs::write(&photo, "another photo, of the same name").unwrap();

        assert_eq!(
            redone(&back, &bin),
            Ran::Failed(CHANGED_SINCE_RESTORED.to_owned())
        );

        assert_eq!(read(&photo), "another photo, of the same name");
        assert!(bin.names().is_empty());
        fs::remove_file(&photo).unwrap();
        assert_eq!(
            redone(&back, &bin),
            Ran::Failed("it's no longer in DCIM".to_owned())
        );
    }

    #[test]
    fn a_copy_is_deleted_for_good_only_while_its_original_is_there() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        let to = arw.join("DSC00001.ARW");
        fileops::copy_to(&photo, &to).unwrap();
        let change = Change::Copied {
            from: photo.clone(),
            to: to.clone(),
            stamp: Stamp::read(&to).unwrap(),
            replaced: None,
        };
        let for_good = |change: &Change| with(&bin, |recycle_bin| undo(change, true, recycle_bin));
        assert_eq!(original_is_there(&change), Some(true));
        assert_eq!(original_is_there(&Change::MadeFolder(arw.clone())), None);

        // The original changed since: the copy is the only one as it was.
        fs::write(&photo, "the photo, edited since").unwrap();
        assert_eq!(original_is_there(&change), Some(false));
        assert_eq!(for_good(&change), Ran::Failed(ORIGINAL_CHANGED.to_owned()));
        // Or it's gone.
        fs::remove_file(&photo).unwrap();
        assert_eq!(
            for_good(&change),
            Ran::Failed("its original is no longer in DCIM, so it stays".to_owned())
        );
        assert_eq!(read(&to), "the photo");
        // To the Recycle Bin it goes all the same: it can come back from there.
        kept_by(undone(&change, &bin));
        assert_eq!(bin.names(), ["DSC00001.ARW"]);
    }

    /// A link needs no privileges on Linux, as it does on Windows.
    #[cfg(unix)]
    #[test]
    fn a_copy_whose_original_leads_to_it_is_not_deleted_for_good() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        let to = arw.join("DSC00001.ARW");
        fileops::copy_to(&photo, &to).unwrap();
        let change = Change::Copied {
            from: photo.clone(),
            to: to.clone(),
            stamp: Stamp::read(&to).unwrap(),
            replaced: None,
        };
        // The original moved where the copy is, leaving a link to it in its place: the copy is the
        // only one now, as the link shows it, as it was.
        fs::remove_file(&photo).unwrap();
        std::os::unix::fs::symlink(&to, &photo).unwrap();

        assert_eq!(original_is_there(&change), Some(false));
        let for_good = with(&bin, |recycle_bin| undo(&change, true, recycle_bin));

        assert_eq!(for_good, Ran::Failed(ORIGINAL_IS_COPY.to_owned()));
        assert_eq!(read(&to), "the photo");
    }

    #[test]
    fn a_read_only_original_that_stayed_puts_back_what_its_copy_replaced() {
        let (_dir, photo, arw) = card();
        let bin = TestBin::new();
        // Moved to another drive with Replace: the file there went to the Recycle Bin, and the
        // protected original stayed.
        let to = arw.join("DSC00001.ARW");
        fs::write(&to, "older").unwrap();
        let delete::Outcome::Recycled { bin: item } = bin.recycle(&to) else {
            panic!("recycled");
        };
        fs::copy(&photo, &to).unwrap();
        let outcome = Outcome::CopiedOnly {
            to: to.clone(),
            reason: fileops::READ_ONLY.to_owned(),
            replaced: true,
        };
        let change = file_change(&photo, &outcome, item).unwrap();
        assert!(matches!(
            &change,
            Change::Copied {
                replaced: Some(Replaced::InBin(Some(_))),
                ..
            }
        ));

        kept_by(undone(&change, &bin));

        assert_eq!(read(&to), "older");
        assert_eq!(read(&photo), "the photo");
        assert_eq!(bin.names(), ["DSC00001.ARW"], "the copy went there");
    }

    #[test]
    fn says_what_each_step_of_a_paste_changed() {
        let (_dir, photo, arw) = card();
        let copy = arw.join("DSC00001.ARW");
        fs::copy(&photo, &copy).unwrap();
        let file = Step::File {
            from: photo.clone(),
            into: arw.clone(),
            size: 9,
        };
        let made = Step::MakeFolder(arw.clone());

        assert_eq!(
            step_change(&made, &Done::Made { new: true }),
            Some(Change::MadeFolder(arw.clone()))
        );
        assert_eq!(step_change(&made, &Done::Made { new: false }), None);
        let copied = Done::File(Outcome::Copied {
            to: copy.clone(),
            replaced: false,
        });
        assert_eq!(
            step_change(&file, &copied),
            Some(Change::Copied {
                from: photo.clone(),
                to: copy.clone(),
                stamp: Stamp::read(&copy).unwrap(),
                replaced: None
            })
        );
        let there = Done::File(Outcome::AlreadyThere {
            existing: copy.clone(),
        });
        assert_eq!(step_change(&file, &there), None, "nothing changed");
        let emptied = Step::RemoveEmptied {
            from: arw.clone(),
            to: photo.with_file_name("Sorted"),
        };
        assert_eq!(step_change(&emptied, &Done::NotEmpty), None);
        assert_eq!(
            step_change(&emptied, &Done::Removed),
            Some(Change::RemovedFolder(arw.clone()))
        );
    }

    #[test]
    fn a_stamp_allows_two_seconds_as_a_card_keeps_times() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.ARW");
        fs::write(&path, "the photo").unwrap();
        let stamp = Stamp::read(&path).unwrap();
        let later = stamp.modified.unwrap() + Duration::from_secs(1);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(later))
            .unwrap();

        assert!(stamp.matches(&fs::metadata(&path).unwrap()));
        fs::write(&path, "the photo, edited").unwrap();
        assert!(!stamp.matches(&fs::metadata(&path).unwrap()));
        assert!(!stamp.matches(&fs::metadata(dir.path()).unwrap()));
    }

    #[test]
    fn finds_the_drive_a_change_is_on_when_it_is_gone_or_another() {
        let dir = tempfile::tempdir().unwrap();
        let change = Change::MadeFolder(dir.path().join("New folder"));
        let changes = std::slice::from_ref(&change);
        let root = roots_of(changes).remove(0);
        let was = [Volume {
            root: root.clone(),
            serial: 0x1234_5678,
        }];

        assert_eq!(drive_problem(changes, &[]), None);
        assert_eq!(
            drive_problem_with(changes, &was, |_| Some(0x1234_5678)),
            None
        );
        // Another card in the reader has another serial number.
        assert_eq!(
            drive_problem_with(changes, &was, |_| Some(0x0bad_cafe)),
            Some(DriveProblem::Other(root.clone()))
        );
        // One that can't be read, then or now, can't be told from another.
        assert_eq!(drive_problem_with(changes, &was, |_| None), None);
        assert_eq!(drive_problem_with(changes, &[], |_| Some(1)), None);
        assert_eq!(drive_root(Path::new("relative")), None);
        #[cfg(windows)]
        assert_eq!(
            drive_root(Path::new(r"E:\DCIM\DSC00001.ARW")),
            Some(PathBuf::from(r"E:\"))
        );
        #[cfg(windows)]
        assert!(volumes(changes).iter().all(|volume| volume.root == root));
    }
}
