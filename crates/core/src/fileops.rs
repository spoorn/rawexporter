//! Moving and copying photos into another folder, never over a file that's there unless the user
//! says so, and renaming them, or making a folder, never over anything at all.
//!
//! On the same drive a move is a rename, one that fails rather than replace a file of the same
//! name. To another drive, the file is copied to a temporary file in the folder, its named streams
//! too, as the mark Windows gives a file from the internet, the copy is read back to check it
//! holds the same bytes, given the original's times and renamed into place, and only then is the
//! original removed. Meanwhile the original is held open, so nothing else can write to it or put
//! another file in its place: what's removed is what was copied. A read-only original, as a photo
//! protected in the camera, isn't removed: it's then in both places, as is one with streams of its
//! own that the other drive can't keep. A copy is made the same way, on any drive, and the
//! original stays.
//!
//! A file of the same name already in the folder is dealt with as [`OnConflict`] says: the new one
//! stays where it was, or moves in under a name with a number, or takes its place, with the file
//! that was there sent to the Recycle Bin. Where the drive has no Recycle Bin, as a card in a
//! reader hasn't, nothing is replaced. Moving to another drive, the file there goes only once the
//! copy is in the folder, ready to take its name. A paste or a drop merges instead: the same file
//! there already, by its size and modified time, stays as it is, and a different one is kept
//! beside the new one, which takes a number.
//!
//! Folders move and copy with all that's in them through [`folders`].

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, FileTimes, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result, anyhow, bail};

use crate::delete;

pub mod folders;
#[cfg(windows)]
mod windows;

/// How much of a file is copied at a time, between looks at whether to stop.
const CHUNK: usize = 1024 * 1024;

/// How many names a move tries before giving up: Keep Both tries one for each number, and a name
/// another program takes meanwhile costs another.
const MAX_ATTEMPTS: u32 = 10_000;

/// Why a read-only original isn't removed after it's copied.
pub const READ_ONLY: &str = "it's read-only, as photos protected in the camera are";

/// Why an original isn't removed after it's copied, when it changed, or another file took its
/// name, while it was moved: what's there now isn't what was copied.
pub const CHANGED_WHILE_MOVED: &str = "it changed while it was moved";

/// Why an original isn't removed after it's copied to a drive that can't keep all of it: named
/// streams of its own, which a card's FAT has no room for.
pub const STREAMS_STAY: &str = "the drive it went to can't keep all of its data";

/// Why a link isn't moved to another drive: it moves as itself on its drive, and isn't followed
/// to the file it leads to, as a link in a folder isn't.
pub const LINK_STAYS: &str = "it's a link, which isn't followed to another drive";

/// How far apart two files' modified times can be for them to count as the same file: a card's
/// FAT keeps times to two seconds.
pub(crate) const SAME_TIME: Duration = Duration::from_secs(2);

/// What to do with a file of the same name in the folder a file moves to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OnConflict {
    /// Leave both where they are.
    #[default]
    Skip,
    /// Move the file in under a name with a number added, as `DSC00001 (2).ARW`.
    KeepBoth,
    /// Send the file that's there to the Recycle Bin, and move the new one in under its name.
    Replace,
    /// Leave the file that's there when it's the same one, by its size and modified time, as a
    /// paste of it before put it there: both stay where they are. A different file of that name
    /// stays too, and the new one moves in beside it with a number, as with `KeepBoth`. A paste
    /// or a drop moves and copies this way, as Explorer merges a folder into one of its name.
    Merge,
}

/// What became of a file to be moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It's in the folder now, at `to`.
    Moved {
        to: PathBuf,
        /// It went to another drive: it was copied, the copy checked, and the original removed.
        copied: bool,
        /// A file of its name was there, and went to the Recycle Bin.
        replaced: bool,
    },
    /// A file of its name is there, at `existing`, and both stay where they are.
    Skipped { existing: PathBuf },
    /// A file of its name is there, at `existing`, on a drive with no Recycle Bin to take it, so
    /// it wasn't replaced: both stay where they are.
    NotReplaced { existing: PathBuf },
    /// It was copied to `to` on another drive and the copy checked, but the original stays, for
    /// `reason`, such as [`READ_ONLY`]: it's in both places.
    CopiedOnly {
        to: PathBuf,
        reason: String,
        /// A file of its name was there, and went to the Recycle Bin.
        replaced: bool,
    },
    /// A copy of it is at `to`, checked, as [`copy_file`] makes one. The original stays.
    Copied {
        to: PathBuf,
        /// A file of its name was there, and went to the Recycle Bin.
        replaced: bool,
    },
    /// It was gone from its folder already.
    Missing,
    /// The move was cancelled while it was copied. It's where it was, and the copy is gone.
    Cancelled,
    /// The same file, by its size and modified time, is there already at `existing`, as when it
    /// was pasted there before. Both stay where they are: a move leaves the original too.
    AlreadyThere { existing: PathBuf },
}

/// Moves the file at `source` into `folder`, which has to be there, under its own name unless
/// `on_conflict` says otherwise. A file it replaces goes to `recycle`, which says what became of
/// it as [`delete::recycle`] does. A copy to another drive stops once `cancel` is set, and the
/// copy is removed. Blocks until done, so call it off the UI thread.
pub fn move_file(
    source: &Path,
    folder: &Path,
    on_conflict: OnConflict,
    recycle: &dyn Fn(&Path) -> delete::Outcome,
    cancel: &AtomicBool,
) -> Result<Outcome> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    Mover {
        rename: rename_no_replace,
        on_conflict,
        recycle,
        cancel,
        keep_source: false,
    }
    .run(source, folder)
}

/// Copies the file at `source` into `folder`, which has to be there, as [`move_file`] moves one
/// to another drive: the copy is checked and given the original's times before it takes its
/// name, and a read-only original makes a read-only copy. The original stays where it is. A file
/// of the same name there is dealt with as for a move, and a copy stops once `cancel` is set,
/// leaving nothing behind. Blocks until done, so call it off the UI thread.
pub fn copy_file(
    source: &Path,
    folder: &Path,
    on_conflict: OnConflict,
    recycle: &dyn Fn(&Path) -> delete::Outcome,
    cancel: &AtomicBool,
) -> Result<Outcome> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    Mover {
        rename: rename_no_replace,
        on_conflict,
        recycle,
        cancel,
        keep_source: true,
    }
    .run(source, folder)
}

/// Moves the file at `source` to `target`, a full path whose folder is there, as [`move_file`]
/// moves one, checked when it goes to another drive: never over anything at `target`, which
/// keeps it where it is ([`Outcome::Skipped`]). Undo moves a photo back where it was this way.
/// Blocks until done, so call it off the UI thread.
pub fn move_to(source: &Path, target: &Path) -> Result<Outcome> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    transfer_to(rename_no_replace, source, target, false)
}

/// Copies the file at `source` to `target`, a full path whose folder is there, as
/// [`copy_file`] copies one, checked: never over anything at `target`, which leaves no copy
/// ([`Outcome::Skipped`]). Redo copies a photo again this way. Blocks until done, so call it off
/// the UI thread.
pub fn copy_to(source: &Path, target: &Path) -> Result<Outcome> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    transfer_to(rename_no_replace, source, target, true)
}

fn transfer_to(rename: Rename, source: &Path, target: &Path, keep_source: bool) -> Result<Outcome> {
    let (Some(folder), Some(name)) = (target.parent(), target.file_name()) else {
        bail!("{} isn't the path of a file", target.display());
    };
    let recycle = |_: &Path| delete::Outcome::Failed("nothing is replaced".to_owned());
    let cancel = AtomicBool::new(false);
    Mover {
        rename,
        on_conflict: OnConflict::Skip,
        recycle: &recycle,
        cancel: &cancel,
        keep_source,
    }
    .run_as(source, folder, name)
}

/// Why Windows wouldn't take `name` as the name of a file or folder, if it wouldn't: it's empty,
/// has a character names can't have, ends in a space or a dot, which Windows drops, or is one of
/// the names it keeps for devices, as `CON` or `COM1`.
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        return Some("Type a name");
    }
    if name
        .chars()
        .any(|character| character < ' ' || r#"<>:"/\|?*"#.contains(character))
    {
        return Some(r#"A name can't have any of < > : " / \ | ? * in it"#);
    }
    if name.ends_with([' ', '.']) {
        return Some("A name can't end in a space or a dot");
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let reserved = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || ["COM", "LPT"].iter().any(|device| {
            stem.len() == 4
                && stem.is_char_boundary(3)
                && stem[..3].eq_ignore_ascii_case(device)
                && stem[3..].chars().all(|digit| digit.is_ascii_digit())
        });
    if reserved {
        return Some("Windows keeps that name for a device");
    }
    None
}

/// Gives the file or folder at `path` the name `name`, in the same folder, and returns its new
/// path. It never replaces anything: when another file or folder has the name, nothing changes
/// and the error says so. A name that differs only in case renames it too.
pub fn rename(path: &Path, name: &str) -> Result<PathBuf> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    rename_with(rename_no_replace, path, name)
}

/// Renames each file or folder of `renames` to the name given with it, as [`rename`] does, and
/// returns their new paths in the same order. Either all of them are renamed or none is: the
/// names are looked at first, and should one rename fail even so, those done get their old names
/// back.
pub fn rename_all(renames: &[(PathBuf, String)]) -> Result<Vec<PathBuf>> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    rename_all_with(rename_no_replace, renames)
}

fn rename_with(rename: Rename, path: &Path, name: &str) -> Result<PathBuf> {
    let old_name = path
        .file_name()
        .ok_or_else(|| anyhow!("{} has no name to change", path.display()))?;
    if let Some(problem) = name_problem(name) {
        bail!("{problem}");
    }
    let target = path.with_file_name(name);
    if old_name == OsStr::new(name) {
        return Ok(target);
    }
    match rename(path, &target) {
        Ok(()) => Ok(target),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            bail!("{name} is already there: a file or folder of that name is in the folder")
        }
        Err(error) if error.kind() == ErrorKind::NotFound && !is_taken(path) => {
            bail!("{} is no longer in the folder", old_name.to_string_lossy())
        }
        Err(error) => Err(error)
            .with_context(|| format!("unable to rename {} to {name}", old_name.to_string_lossy())),
    }
}

fn rename_all_with(rename: Rename, renames: &[(PathBuf, String)]) -> Result<Vec<PathBuf>> {
    // Looked at first, so a name that's taken renames nothing. A name only another of these has
    // now is free once that one is renamed, but order would matter then; it's not offered.
    for (path, name) in renames {
        if let Some(problem) = name_problem(name) {
            bail!("{problem}");
        }
        let target = path.with_file_name(name);
        let same_file = path
            .file_name()
            .is_some_and(|old| old.to_string_lossy().eq_ignore_ascii_case(name));
        if !same_file && is_taken(&target) {
            bail!("{name} is already there: a file or folder of that name is in the folder");
        }
    }
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (path, name) in renames {
        match rename_with(rename, path, name) {
            Ok(target) => done.push((path.clone(), target)),
            Err(error) => {
                for (old, new) in done.iter().rev() {
                    let _ = rename(new, old);
                }
                return Err(error);
            }
        }
    }
    Ok(done.into_iter().map(|(_, target)| target).collect())
}

/// Makes a folder called `name` in `folder`, and returns its path. Fails, making nothing, when a
/// file or folder has that name already.
pub fn new_folder(folder: &Path, name: &str) -> Result<PathBuf> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    if let Some(problem) = name_problem(name) {
        bail!("{problem}");
    }
    let path = folder.join(name);
    match fs::create_dir(&path) {
        Ok(()) => Ok(path),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            bail!("{name} is already there: a file or folder of that name is in the folder")
        }
        Err(error) => Err(error).with_context(|| format!("unable to make {}", path.display())),
    }
}

/// Makes `folder`, and the folders above it that are missing, for photos to be moved into from
/// `from`, and returns those it made, the one nearest the drive first, for Undo to remove again.
/// Fails when a file has its name, or when it's `from` itself by another name, as through a
/// link: the photos would be moved onto themselves.
pub fn make_folder(folder: &Path, from: &Path) -> Result<Vec<PathBuf>> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    let made = make_folders(folder)?;
    if let (Ok(made), Ok(from)) = (fs::canonicalize(folder), fs::canonicalize(from))
        && made == from
    {
        bail!("it's the folder the photos are in");
    }
    Ok(made)
}

/// Makes `folder`, and the folders above it that are missing, for files to be saved in, and
/// returns those it made, the one nearest the drive first, for Undo to remove again. Only the
/// folders this call made are its own: not one another program makes meanwhile. Fails when a file
/// has its name, or when a folder can't be made, removing again those it made on the way. Windows
/// asks for no disk that isn't in its drive: the call fails instead.
pub fn make_folders(folder: &Path) -> Result<Vec<PathBuf>> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    if fs::metadata(folder).is_ok_and(|metadata| !metadata.is_dir()) {
        bail!("a file has that name");
    }
    // Those that can't be looked at are tried too: making them says why, if it fails.
    let missing: Vec<&Path> = folder
        .ancestors()
        .take_while(|path| !path.as_os_str().is_empty() && fs::symlink_metadata(path).is_err())
        .collect();
    let mut made = Vec::new();
    // From the one nearest the drive down, each made in turn.
    for path in missing.into_iter().rev() {
        match fs::create_dir(path) {
            Ok(()) => made.push(path.to_path_buf()),
            // Made meanwhile, as by another program: there, but not this call's to remove.
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => {
                remove_folders_made(&made);
                return Err(error).with_context(|| format!("unable to make {}", path.display()));
            }
        }
    }
    // A file made meanwhile in a folder's place leaves no folder.
    if !fs::metadata(folder).is_ok_and(|metadata| metadata.is_dir()) {
        remove_folders_made(&made);
        bail!("unable to make {}", folder.display());
    }
    Ok(made)
}

/// Removes `folders`, which [`make_folders`] made for files that then weren't saved in them, the
/// last first, each only while nothing is in it: one that has something stays, as does any
/// that can't be removed.
pub fn remove_folders_made(folders: &[PathBuf]) {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    for folder in folders.iter().rev() {
        // Fails, leaving it, unless it's an empty folder: never a recursive delete.
        let _ = fs::remove_dir(folder);
    }
}

/// The names of everything in `folder`, files, folders and links, hidden ones too: the names a
/// file made there can't take. Windows asks for no disk that isn't in its drive: the call fails
/// instead.
pub fn names_in(folder: &Path) -> Result<Vec<String>> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    let entries =
        fs::read_dir(folder).with_context(|| format!("unable to read {}", folder.display()))?;
    entries
        .map(|entry| {
            let entry = entry.with_context(|| format!("unable to read {}", folder.display()))?;
            Ok(entry.file_name().to_string_lossy().into_owned())
        })
        .collect()
}

/// What's at a path photos are to be moved to, or files saved in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// A folder.
    Folder,
    /// Nothing yet, and the nearest of the folders above it that's there is a folder: the move
    /// makes it.
    Nothing,
    /// A file, so no folder can be made there.
    File,
    /// Nothing yet, but the nearest of the folders above it that's there is a file, so it can't
    /// be made either.
    FileAbove,
    /// Nothing, and no folder above it either, not even its drive.
    NoDrive,
    /// It couldn't be looked at, as when access is denied.
    Unknown,
}

/// Looks at what's at `path`, for saying whether the photos go to a folder that's there, or to
/// one the move makes. Asks the drive, so call it off the UI thread.
pub fn what_is_at(path: &Path) -> Found {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Found::Folder,
        Ok(_) => Found::File,
        // On Linux, a file in place of a folder above it fails the look as "not a folder".
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            // The nearest of the folders above it that's there decides whether it can be made.
            for above in path.ancestors().skip(1) {
                match fs::metadata(above) {
                    Ok(metadata) if metadata.is_dir() => return Found::Nothing,
                    Ok(_) => return Found::FileAbove,
                    Err(_) => {}
                }
            }
            Found::NoDrive
        }
        Err(_) => Found::Unknown,
    }
}

/// What's at `path`, a file, a folder or a link, which isn't followed. Windows asks for no disk
/// that isn't in its drive, as for a card taken out: the call fails instead.
pub fn look_at(path: &Path) -> io::Result<Metadata> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    fs::symlink_metadata(path)
}

/// A rename that fails rather than replace a file at its destination: with
/// [`ErrorKind::AlreadyExists`] when one is there, and with [`ErrorKind::CrossesDevices`], or on
/// Windows `ERROR_NOT_SAME_DEVICE`, when the destination is on another drive.
type Rename = fn(&Path, &Path) -> io::Result<()>;

struct Mover<'a> {
    rename: Rename,
    on_conflict: OnConflict,
    recycle: &'a dyn Fn(&Path) -> delete::Outcome,
    cancel: &'a AtomicBool,
    /// It copies: the original stays where it is, and the file is copied on any drive.
    keep_source: bool,
}

impl Mover<'_> {
    fn run(&self, source: &Path, folder: &Path) -> Result<Outcome> {
        let name = source
            .file_name()
            .ok_or_else(|| anyhow!("{} has no file name", source.display()))?;
        self.run_as(source, folder, name)
    }

    /// Moves or copies the file at `source` into `folder` under the name `name`, or one with a
    /// number added, as `on_conflict` says.
    fn run_as(&self, source: &Path, folder: &Path, name: &OsStr) -> Result<Outcome> {
        // A checked copy of the file in `folder`, once it's known to go to another drive, or at
        // once for a copy.
        let mut copy: Option<Staged> = None;
        let mut number = 1;
        let mut replaced = false;
        for _ in 0..MAX_ATTEMPTS {
            let target = numbered(folder, name, number);
            // A merge passes over the names other files have before any copy is made, and leaves
            // the same file where it is.
            if self.on_conflict == OnConflict::Merge && copy.is_none() {
                match taken_by(source, &target) {
                    Taken::Free => {}
                    Taken::Same => return Ok(Outcome::AlreadyThere { existing: target }),
                    Taken::Other => {
                        number += 1;
                        continue;
                    }
                }
            }
            if self.keep_source && copy.is_none() {
                if !is_taken(source) {
                    return Ok(Outcome::Missing);
                }
                // A name that's taken and kept needs no copy.
                if self.on_conflict == OnConflict::Skip && is_taken(&target) {
                    return Ok(Outcome::Skipped { existing: target });
                }
                match self.copy(source, folder, name)? {
                    Some(staged) => copy = Some(staged),
                    None => return Ok(Outcome::Cancelled),
                }
            }
            let from = copy.as_ref().map_or(source, |copy| copy.path.as_path());
            let error = match (self.rename)(from, &target) {
                Ok(()) => {
                    return Ok(placed(source, target, copy, replaced, self.keep_source));
                }
                Err(error) => error,
            };
            if copy.is_none() && crosses_drives(&error) {
                if !is_taken(source) {
                    return Ok(Outcome::Missing);
                }
                // A name that's taken and kept needs no copy.
                if self.on_conflict == OnConflict::Skip && is_taken(&target) {
                    return Ok(Outcome::Skipped { existing: target });
                }
                match self.copy(source, folder, name)? {
                    Some(staged) => copy = Some(staged),
                    None => return Ok(Outcome::Cancelled),
                }
                continue;
            }
            if copy.is_none() && error.kind() == ErrorKind::NotFound && !is_taken(source) {
                return Ok(Outcome::Missing);
            }
            if error.kind() != ErrorKind::AlreadyExists {
                return Err(error).with_context(|| {
                    format!(
                        "unable to move {} to {}",
                        source.display(),
                        target.display()
                    )
                });
            }
            match self.on_conflict {
                OnConflict::Skip => return Ok(Outcome::Skipped { existing: target }),
                OnConflict::KeepBoth => number += 1,
                // The name was taken meanwhile; a copy made for it goes again if it's no use.
                OnConflict::Merge => match taken_by(source, &target) {
                    Taken::Same => return Ok(Outcome::AlreadyThere { existing: target }),
                    Taken::Free | Taken::Other => number += 1,
                },
                OnConflict::Replace if replaced => {
                    bail!("another file of that name keeps appearing in the folder")
                }
                OnConflict::Replace => {
                    if let Some(outcome) = self.make_way(source, &target)? {
                        return Ok(outcome);
                    }
                    replaced = true;
                }
            }
        }
        bail!("no free name was found for it in the folder")
    }

    /// Sends the file of the same name at `target` to the Recycle Bin, to make way for `source`.
    /// Returns what became of `source` when that can't be done.
    fn make_way(&self, source: &Path, target: &Path) -> Result<Option<Outcome>> {
        let metadata = match fs::symlink_metadata(target) {
            Ok(metadata) => metadata,
            // Gone meanwhile: the way is clear.
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("unable to look at {}", target.display()));
            }
        };
        if !metadata.is_file() {
            bail!("a folder of that name is there, and folders aren't replaced");
        }
        if let (Ok(source), Ok(target)) = (fs::canonicalize(source), fs::canonicalize(target))
            && source == target
        {
            bail!("it's the file it would replace");
        }
        match (self.recycle)(target) {
            delete::Outcome::Recycled { .. }
            | delete::Outcome::Deleted
            | delete::Outcome::Missing => Ok(None),
            delete::Outcome::NoRecycleBin => Ok(Some(Outcome::NotReplaced {
                existing: target.to_path_buf(),
            })),
            delete::Outcome::Failed(reason) => Err(anyhow!(
                "the file of that name can't go to the Recycle Bin: {reason}"
            )),
        }
    }

    /// Copies `source` into a temporary file in `folder`, with its named streams, reads the copy
    /// back to check it holds the same bytes, and gives it the original's times. A move holds the
    /// original and each of its streams open until it's removed, so nothing else writes to them
    /// or takes its place meanwhile, and won't follow a link to another drive. `None` once the
    /// move is cancelled, with the copy removed.
    fn copy(&self, source: &Path, folder: &Path, name: &OsStr) -> Result<Option<Staged>> {
        let moving = !self.keep_source;
        // A link moves as itself, in a rename on its drive. Copied to another drive and removed
        // through what was opened, it would take the file it leads to from where that is.
        if moving && is_link(source) {
            bail!(LINK_STAYS);
        }
        let mut input = open_original(source, moving)
            .with_context(|| format!("unable to open {}", source.display()))?;
        // Made a link meanwhile, it's the file it leads to that's open.
        if moving && is_link(source) {
            bail!(LINK_STAYS);
        }
        let metadata = input
            .metadata()
            .with_context(|| format!("unable to read {}", source.display()))?;
        let (mut staged, output) = Staged::create(folder, name)?;
        staged.read_only = metadata.permissions().readonly();
        let streams_fit = takes_streams(&output);
        let mut buffer = vec![0; CHUNK];
        let copied = self.copy_checked(
            (&mut input, source),
            (output, &staged.path),
            metadata.len(),
            &mut buffer,
        )?;
        if !copied {
            return Ok(None);
        }
        let streams = named_streams(&input, source)
            .with_context(|| format!("unable to read {}", source.display()))?;
        // For a move, each stream copied is held from writes until the original goes.
        let mut held = Vec::new();
        if streams_fit {
            for (stream, length) in &streams {
                let (from, to) = (stream_of(source, stream), stream_of(&staged.path, stream));
                let mut input = open_stream(&from, moving)
                    .with_context(|| format!("unable to open {}", from.display()))?;
                let output = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&to)
                    .with_context(|| format!("unable to make {}", to.display()))?;
                if !self.copy_checked((&mut input, &from), (output, &to), *length, &mut buffer)? {
                    return Ok(None);
                }
                if moving {
                    held.push(input);
                }
            }
        } else if moving && loses_data(&streams) {
            staged.original_stays = Some(STREAMS_STAY);
        }
        keep_times(&staged.path, &metadata)
            .with_context(|| format!("unable to set the times of {}", staged.path.display()))?;
        if moving {
            staged.original = Some(Original {
                file: input,
                metadata,
                streams,
                _held: held,
            });
        }
        Ok(Some(staged))
    }

    /// Copies what `input` reads, from the file or stream at its path, to `output`, a new one at
    /// its path, then reads the copy back to check it holds the same bytes: `expected` of them,
    /// as the original had when it was looked at. `false` once the move is cancelled.
    fn copy_checked(
        &self,
        (input, from): (&mut File, &Path),
        (mut output, to): (File, &Path),
        expected: u64,
        buffer: &mut [u8],
    ) -> Result<bool> {
        let mut checksum = crc32fast::Hasher::new();
        let mut length = 0_u64;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let read = match input.read(buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("unable to read {}", from.display()));
                }
            };
            output
                .write_all(&buffer[..read])
                .with_context(|| format!("unable to write {}", to.display()))?;
            checksum.update(&buffer[..read]);
            length += read as u64;
        }
        output
            .sync_all()
            .with_context(|| format!("unable to write {}", to.display()))?;
        drop(output);
        if length != expected {
            bail!("it changed while it was copied");
        }
        let Some(copied) = self.checksum(to, buffer)? else {
            return Ok(false);
        };
        if copied != (checksum.finalize(), length) {
            bail!("the copy didn't match the original");
        }
        Ok(true)
    }

    /// The CRC-32 and length of the file at `path`, or `None` once the move is cancelled.
    fn checksum(&self, path: &Path, buffer: &mut [u8]) -> Result<Option<(u32, u64)>> {
        let mut file =
            File::open(path).with_context(|| format!("unable to open {}", path.display()))?;
        let mut checksum = crc32fast::Hasher::new();
        let mut length = 0_u64;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            match file.read(buffer) {
                Ok(0) => return Ok(Some((checksum.finalize(), length))),
                Ok(read) => {
                    checksum.update(&buffer[..read]);
                    length += read as u64;
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("unable to read {}", path.display()));
                }
            }
        }
    }
}

/// What became of a file now at `target`. A copy's original is removed now, unless it's read-only,
/// would lose data, changed meanwhile or can't be removed, which leaves the file in both places,
/// or unless `keep_source` says it was a copy all along.
fn placed(
    source: &Path,
    target: PathBuf,
    copy: Option<Staged>,
    replaced: bool,
    keep_source: bool,
) -> Outcome {
    let Some(mut copy) = copy else {
        return Outcome::Moved {
            to: target,
            copied: false,
            replaced,
        };
    };
    copy.placed = true;
    if copy.read_only {
        // As the original is: protected. Failing that, it's an ordinary file, which is no loss.
        if let Ok(metadata) = fs::metadata(&target) {
            let mut permissions = metadata.permissions();
            permissions.set_readonly(true);
            let _ = fs::set_permissions(&target, permissions);
        }
    }
    if keep_source {
        return Outcome::Copied {
            to: target,
            replaced,
        };
    }
    let stays = if copy.read_only {
        Some(READ_ONLY)
    } else {
        copy.original_stays
    };
    if let Some(reason) = stays {
        return Outcome::CopiedOnly {
            to: target,
            reason: reason.to_owned(),
            replaced,
        };
    }
    // The original goes once its handle closes, at the end of the arm.
    let removed = match copy.original.take() {
        Some(original) => remove_original(&original, source),
        None => fs::remove_file(source),
    };
    match removed {
        Ok(()) => Outcome::Moved {
            to: target,
            copied: true,
            replaced,
        },
        Err(error) => Outcome::CopiedOnly {
            to: target,
            reason: error.to_string(),
            replaced,
        },
    }
}

/// The original of a move to another drive, held open from when it's copied until it's removed.
struct Original {
    file: File,
    /// What it was when it was copied.
    metadata: Metadata,
    /// Its named streams and their sizes when it was copied.
    streams: Vec<(OsString, u64)>,
    /// The streams copied, held open from writes until it's removed.
    _held: Vec<File>,
}

/// Opens the named stream at `path` to copy it. For a move, on Windows, nothing else can write to
/// it while it's open.
#[cfg(windows)]
fn open_stream(path: &Path, moving: bool) -> io::Result<File> {
    if moving {
        windows::open_stream_to_move(path)
    } else {
        File::open(path)
    }
}

#[cfg(not(windows))]
fn open_stream(path: &Path, _moving: bool) -> io::Result<File> {
    File::open(path)
}

/// Whether the original at `path` has the named streams it had when it was copied: one added
/// since, which wasn't copied, keeps it.
fn streams_as_copied(original: &Original, path: &Path) -> io::Result<()> {
    if named_streams(&original.file, path)? == original.streams {
        Ok(())
    } else {
        Err(io::Error::other(CHANGED_WHILE_MOVED))
    }
}

/// Opens the file at `path` to copy it. For a move, on Windows, nothing else can write to it,
/// delete it or put another file in its place while it's open.
#[cfg(windows)]
fn open_original(path: &Path, moving: bool) -> io::Result<File> {
    if moving {
        windows::open_to_move(path)
    } else {
        File::open(path)
    }
}

#[cfg(not(windows))]
fn open_original(path: &Path, _moving: bool) -> io::Result<File> {
    File::open(path)
}

/// Removes `original`, the original of a move, at `path`, once its copy has taken its name. On
/// Windows that's through its handle, which with those of its streams kept anything else from
/// writing to it or taking its name, so it's the file that was copied that goes, unless a stream
/// was added meanwhile.
#[cfg(windows)]
fn remove_original(original: &Original, path: &Path) -> io::Result<()> {
    if original.file.metadata()?.len() != original.metadata.len() {
        return Err(io::Error::other(CHANGED_WHILE_MOVED));
    }
    streams_as_copied(original, path)?;
    windows::delete_open(&original.file)
}

/// Elsewhere, for the tests, by its path, once the file there is known to be the one copied, as
/// it was: one put in its place, or written to meanwhile, stays.
#[cfg(not(windows))]
fn remove_original(original: &Original, path: &Path) -> io::Result<()> {
    let there = fs::symlink_metadata(path)?;
    let was = &original.metadata;
    let mut same = there.len() == was.len() && there.modified().ok() == was.modified().ok();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        same &= there.dev() == was.dev() && there.ino() == was.ino();
        // Checked against the handle too, which follows the file wherever its name went.
        same &= original.file.metadata()?.ino() == was.ino();
    }
    if !same {
        return Err(io::Error::other(CHANGED_WHILE_MOVED));
    }
    streams_as_copied(original, path)?;
    fs::remove_file(path)
}

/// The named streams of the file `file` has open, at `path`, as `:Zone.Identifier:$DATA`, with
/// their sizes: none on a drive that has none, as a card's FAT.
#[cfg(windows)]
fn named_streams(file: &File, path: &Path) -> io::Result<Vec<(OsString, u64)>> {
    windows::named_streams(file, path)
}

#[cfg(not(windows))]
fn named_streams(_file: &File, _path: &Path) -> io::Result<Vec<(OsString, u64)>> {
    Ok(Vec::new())
}

/// Whether the drive the file `file` has open is on keeps named streams, as NTFS does.
#[cfg(windows)]
fn takes_streams(file: &File) -> bool {
    windows::takes_streams(file)
}

#[cfg(not(windows))]
fn takes_streams(_file: &File) -> bool {
    true
}

/// Whether `path` is a link, as a symbolic link or a junction, rather than what it leads to.
fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink())
}

/// The path of the stream `stream`, as `:Zone.Identifier:$DATA`, of the file at `path`.
fn stream_of(path: &Path, stream: &OsStr) -> PathBuf {
    let mut named = path.as_os_str().to_owned();
    named.push(stream);
    PathBuf::from(named)
}

/// Whether a file with the named streams `streams` would lose data of its own on a drive without
/// them. The mark Windows gives a file from the internet, `Zone.Identifier`, is no loss: it says
/// where the file came from, and Explorer drops it too, moving a file to a card.
fn loses_data(streams: &[(OsString, u64)]) -> bool {
    streams.iter().any(|(stream, _)| {
        !stream
            .to_string_lossy()
            .eq_ignore_ascii_case(":Zone.Identifier:$DATA")
    })
}

/// Gives the file at `path` the modified time of the file `metadata` is of, and on Windows its
/// created time too.
fn keep_times(path: &Path, metadata: &Metadata) -> io::Result<()> {
    let mut times = FileTimes::new();
    if let Ok(modified) = metadata.modified() {
        times = times.set_modified(modified);
    }
    #[cfg(windows)]
    if let Ok(created) = metadata.created() {
        use std::os::windows::fs::FileTimesExt as _;
        times = times.set_created(created);
    }
    OpenOptions::new().write(true).open(path)?.set_times(times)
}

/// A file in the folder a file moves to, under a temporary name until it takes the file's own.
/// It's removed if dropped before that.
struct Staged {
    path: PathBuf,
    /// The original is read-only, and so is to be the copy, once it's in place.
    read_only: bool,
    /// It's in place, under the file's name: not to be removed.
    placed: bool,
    /// For a move, the original, held open until it's removed.
    original: Option<Original>,
    /// Why the original of a move stays once the copy is in place, if it does.
    original_stays: Option<&'static str>,
}

impl Staged {
    /// Makes an empty file in `folder` for a copy of the file `name`. Its name starts with a dot,
    /// so the browser doesn't list it while it's there.
    fn create(folder: &Path, name: &OsStr) -> Result<(Self, File)> {
        let name = name.to_string_lossy();
        for attempt in 0..1000 {
            let path = folder.join(format!(
                ".{name}.imangoe-{}-{attempt}.tmp",
                std::process::id()
            ));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    let staged = Self {
                        path,
                        read_only: false,
                        placed: false,
                        original: None,
                        original_stays: None,
                    };
                    return Ok((staged, file));
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("unable to make a file in {}", folder.display()));
                }
            }
        }
        bail!("no temporary name is free in {}", folder.display())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.placed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Whether a new file took its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Written {
    New,
    /// Something had the name, which stays as it is; nothing was written.
    NameTaken,
}

/// Writes `bytes` to a new file at `output`, in a folder that's there, through a temp file beside
/// it that takes the name with the rename that never replaces: a file cut short never has the
/// name, and anything that has it, even one made a moment before, stays. The file gets `modified`
/// as its modified time.
pub(crate) fn write_new(
    output: &Path,
    bytes: &[u8],
    modified: Option<SystemTime>,
) -> Result<Written> {
    let (Some(folder), Some(name)) = (output.parent(), output.file_name()) else {
        bail!("{} isn't the path of a file", output.display());
    };
    let (mut staged, mut file) = Staged::create(folder, name)?;
    let written = (|| -> io::Result<()> {
        file.write_all(bytes)?;
        if let Some(modified) = modified {
            file.set_times(FileTimes::new().set_modified(modified))?;
        }
        file.sync_all()
    })();
    drop(file);
    written.with_context(|| format!("unable to write {}", output.display()))?;
    match rename_no_replace(&staged.path, output) {
        Ok(()) => {
            staged.placed = true;
            Ok(Written::New)
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(Written::NameTaken),
        Err(error) => Err(error).with_context(|| format!("unable to name {}", output.display())),
    }
}

/// The name a file called `name` takes in `folder`: its own first, then with a number added, as
/// `DSC00001 (2).ARW`.
fn numbered(folder: &Path, name: &OsStr, number: u32) -> PathBuf {
    if number <= 1 {
        return folder.join(name);
    }
    let path = Path::new(name);
    let mut numbered = OsString::from(path.file_stem().unwrap_or(name));
    numbered.push(format!(" ({number})"));
    if let Some(extension) = path.extension() {
        numbered.push(".");
        numbered.push(extension);
    }
    folder.join(numbered)
}

/// Whether there's anything at `path`, a file, a folder or a link.
fn is_taken(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// What has the name a file is to take, for a merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    /// Nothing.
    Free,
    /// The same file as the one moving there, by its size and modified time.
    Same,
    /// Something else: another file, a folder or a link, the file itself as when it's copied
    /// into its own folder, or something that can't be looked at.
    Other,
}

/// What's at `target`, the name the file at `source` is to take.
fn taken_by(source: &Path, target: &Path) -> Taken {
    let there = match fs::symlink_metadata(target) {
        Ok(there) => there,
        Err(error) if error.kind() == ErrorKind::NotFound => return Taken::Free,
        Err(_) => return Taken::Other,
    };
    // Copied into its own folder, the file finds itself there: a copy is what's asked for.
    if let (Ok(source), Ok(target)) = (fs::canonicalize(source), fs::canonicalize(target))
        && source == target
    {
        return Taken::Other;
    }
    match fs::metadata(source) {
        Ok(original) if there.is_file() && same_file(&original, &there) => Taken::Same,
        _ => Taken::Other,
    }
}

/// Whether the paths `a` and `b` lead to one file, as when one's name leads to the other through a
/// link: by the file system's own count of it, its volume and its index there on Windows, or its
/// device and inode elsewhere. Fails when either can't be looked at.
pub(crate) fn is_one_file(a: &Path, b: &Path) -> io::Result<bool> {
    #[cfg(windows)]
    {
        Ok(windows::file_id(a)? == windows::file_id(b)?)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let (a, b) = (fs::metadata(a)?, fs::metadata(b)?);
        Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
    }
    #[cfg(not(any(windows, unix)))]
    {
        Ok(fs::canonicalize(a)? == fs::canonicalize(b)?)
    }
}

/// Whether two files are the same, as far as their size and modified time say. The times may be
/// two seconds apart, as a card's FAT keeps them to two seconds.
fn same_file(a: &Metadata, b: &Metadata) -> bool {
    let (Ok(a_time), Ok(b_time)) = (a.modified(), b.modified()) else {
        return false;
    };
    a.len() == b.len() && apart(a_time, b_time) <= SAME_TIME
}

/// How far apart two times are, either way round.
pub(crate) fn apart(a: SystemTime, b: SystemTime) -> Duration {
    a.duration_since(b)
        .unwrap_or_else(|earlier| earlier.duration())
}

/// Whether two full paths are on the same drive, as far as the paths say: the same drive letter,
/// or the same share of the same server, ignoring case as Windows does. A folder of one that
/// another drive is mounted on, or a link to another drive, can't be told this way: moving
/// there finds out. Elsewhere than on Windows, every full path is on the one drive.
pub fn same_drive(a: &Path, b: &Path) -> bool {
    match (drive_of(a), drive_of(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The drive a full path is on, as `C:` or `\\server\share` in lower case; `None` for a path that
/// isn't full.
fn drive_of(path: &Path) -> Option<String> {
    let drive = match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                format!("{}:", char::from(letter))
            }
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => format!(
                r"\\{}\{}",
                server.to_string_lossy(),
                share.to_string_lossy()
            ),
            Prefix::Verbatim(name) | Prefix::DeviceNS(name) => name.to_string_lossy().into_owned(),
        },
        Component::RootDir => "/".to_owned(),
        _ => return None,
    };
    Some(drive.to_lowercase())
}

/// Whether two paths name the same file or folder, as far as their paths say, ignoring case as
/// Windows does.
pub fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// Whether `path` is `folder` or inside it, as far as their paths say, ignoring case as Windows
/// does.
pub fn is_within(path: &Path, folder: &Path) -> bool {
    path_key(path).starts_with(&path_key(folder))
}

/// A path's parts in lower case, so that `c:\users` matches `C:\Users` as it does on Windows. A
/// drive's letter or share is taken as [`drive_of`] has it, so `\\?\C:\` matches `C:\`.
fn path_key(path: &Path) -> Vec<String> {
    let mut key = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) => key.extend(drive_of(path)),
            Component::CurDir => {}
            other => key.push(other.as_os_str().to_string_lossy().to_lowercase()),
        }
    }
    key
}

/// Whether a rename failed because its destination is on another drive.
pub(crate) fn crosses_drives(error: &io::Error) -> bool {
    #[cfg(windows)]
    if error.raw_os_error() == Some(windows::NOT_SAME_DEVICE) {
        return true;
    }
    error.kind() == ErrorKind::CrossesDevices
}

/// Renames the file or folder `from` to `to`, on the same drive, failing rather than replace
/// anything at `to`: [`ErrorKind::AlreadyExists`] says one is there.
#[cfg(windows)]
pub(crate) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    windows::rename_no_replace(from, to)
}

/// Elsewhere, for the tests: a hard link fails as the rename should, when the name is taken and
/// across file systems. A folder can't have one, so its name is looked at first, which leaves a
/// moment for another to take it; Windows' rename has no such gap.
#[cfg(not(windows))]
pub(crate) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(from)?.is_dir() {
        if is_taken(to) {
            return Err(io::Error::from(ErrorKind::AlreadyExists));
        }
        return fs::rename(from, to);
    }
    fs::hard_link(from, to)?;
    if let Err(error) = fs::remove_file(from) {
        let _ = fs::remove_file(to);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::{Duration, SystemTime};

    use super::*;

    /// A folder with a photo in it, `DCIM`, and the folders it can be moved to, `ARW` and `bin`, a
    /// Recycle Bin of its own.
    struct Fixture {
        dir: tempfile::TempDir,
        photo: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for folder in ["DCIM", "ARW", "bin"] {
                fs::create_dir(dir.path().join(folder)).unwrap();
            }
            let photo = dir.path().join("DCIM").join("DSC00001.ARW");
            fs::write(&photo, "the photo").unwrap();
            Self { dir, photo }
        }

        fn folder(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        /// The names in a folder, in alphabetical order.
        fn names(&self, folder: &str) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.folder(folder))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        /// Puts a file called `name` in the `ARW` folder, holding `contents`.
        fn existing(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.folder("ARW").join(name);
            fs::write(&path, contents).unwrap();
            path
        }

        /// Moves the photo into `ARW` with `rename`, sending what it replaces into `bin`, or
        /// with `no_bin` saying there's no Recycle Bin there.
        fn move_with(&self, rename: Rename, on_conflict: OnConflict, no_bin: bool) -> Outcome {
            self.run(rename, on_conflict, no_bin, false)
        }

        /// Copies the photo into `ARW`, as [`Fixture::move_with`] moves it.
        fn copy_with(&self, rename: Rename, on_conflict: OnConflict, no_bin: bool) -> Outcome {
            self.run(rename, on_conflict, no_bin, true)
        }

        fn run(
            &self,
            rename: Rename,
            on_conflict: OnConflict,
            no_bin: bool,
            keep_source: bool,
        ) -> Outcome {
            let bin = self.folder("bin");
            let recycle = |path: &Path| {
                if no_bin {
                    return delete::Outcome::NoRecycleBin;
                }
                fs::rename(path, bin.join(path.file_name().unwrap())).unwrap();
                delete::Outcome::Deleted
            };
            let cancel = AtomicBool::new(false);
            Mover {
                rename,
                on_conflict,
                recycle: &recycle,
                cancel: &cancel,
                keep_source,
            }
            .run(&self.photo, &self.folder("ARW"))
            .unwrap()
        }

        fn move_on_drive(&self, on_conflict: OnConflict) -> Outcome {
            self.move_with(rename_no_replace, on_conflict, false)
        }

        fn move_across(&self, on_conflict: OnConflict) -> Outcome {
            self.move_with(across_drives, on_conflict, false)
        }
    }

    /// A rename as if every folder were on a drive of its own: it fails unless the file stays in
    /// its folder, as a copy in the destination does when it takes the file's name.
    fn across_drives(from: &Path, to: &Path) -> io::Result<()> {
        if from.parent() == to.parent() {
            rename_no_replace(from, to)
        } else {
            Err(io::Error::from(ErrorKind::CrossesDevices))
        }
    }

    fn moved(fixture: &Fixture, name: &str, copied: bool, replaced: bool) -> Outcome {
        Outcome::Moved {
            to: fixture.folder("ARW").join(name),
            copied,
            replaced,
        }
    }

    fn set_modified(path: &Path, modified: SystemTime) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();
    }

    fn set_read_only(path: &Path, read_only: bool) {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(read_only);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn moves_a_file_on_the_same_drive() {
        let fixture = Fixture::new();

        let outcome = fixture.move_on_drive(OnConflict::Skip);

        assert_eq!(outcome, moved(&fixture, "DSC00001.ARW", false, false));
        assert!(fixture.names("DCIM").is_empty());
        let moved = fixture.folder("ARW").join("DSC00001.ARW");
        assert_eq!(fs::read_to_string(moved).unwrap(), "the photo");
    }

    #[test]
    fn skips_a_name_that_is_taken() {
        let fixture = Fixture::new();
        let existing = fixture.existing("DSC00001.ARW", "another photo");

        for outcome in [
            fixture.move_on_drive(OnConflict::Skip),
            fixture.move_across(OnConflict::Skip),
        ] {
            assert_eq!(
                outcome,
                Outcome::Skipped {
                    existing: existing.clone()
                }
            );
        }

        assert_eq!(fs::read_to_string(&existing).unwrap(), "another photo");
        assert_eq!(fs::read_to_string(&fixture.photo).unwrap(), "the photo");
        // No copy was made, nor left behind.
        assert_eq!(fixture.names("ARW"), ["DSC00001.ARW"]);
    }

    #[test]
    fn keeps_both_under_the_next_free_number() {
        let fixture = Fixture::new();
        fixture.existing("DSC00001.ARW", "the first");
        fixture.existing("DSC00001 (2).ARW", "the second");

        let outcome = fixture.move_on_drive(OnConflict::KeepBoth);

        assert_eq!(outcome, moved(&fixture, "DSC00001 (3).ARW", false, false));
        assert_eq!(
            fixture.names("ARW"),
            ["DSC00001 (2).ARW", "DSC00001 (3).ARW", "DSC00001.ARW"]
        );
        let third = fixture.folder("ARW").join("DSC00001 (3).ARW");
        assert_eq!(fs::read_to_string(third).unwrap(), "the photo");
    }

    #[test]
    fn numbers_a_name_without_an_extension_too() {
        assert_eq!(
            numbered(Path::new("ARW"), OsStr::new("README"), 2),
            Path::new("ARW").join("README (2)")
        );
        assert_eq!(
            numbered(Path::new("ARW"), OsStr::new("DSC00001.ARW"), 1),
            Path::new("ARW").join("DSC00001.ARW")
        );
    }

    #[test]
    fn replaces_a_file_through_the_recycle_bin() {
        let fixture = Fixture::new();
        fixture.existing("DSC00001.ARW", "another photo");

        let outcome = fixture.move_on_drive(OnConflict::Replace);

        assert_eq!(outcome, moved(&fixture, "DSC00001.ARW", false, true));
        let moved = fixture.folder("ARW").join("DSC00001.ARW");
        assert_eq!(fs::read_to_string(moved).unwrap(), "the photo");
        let recycled = fixture.folder("bin").join("DSC00001.ARW");
        assert_eq!(fs::read_to_string(recycled).unwrap(), "another photo");
    }

    #[test]
    fn replaces_nothing_where_there_is_no_recycle_bin() {
        let fixture = Fixture::new();
        let existing = fixture.existing("DSC00001.ARW", "another photo");

        for rename in [rename_no_replace as Rename, across_drives] {
            let outcome = fixture.move_with(rename, OnConflict::Replace, true);
            assert_eq!(
                outcome,
                Outcome::NotReplaced {
                    existing: existing.clone()
                }
            );
        }

        assert_eq!(fs::read_to_string(&existing).unwrap(), "another photo");
        assert_eq!(fs::read_to_string(&fixture.photo).unwrap(), "the photo");
        // The copy made for the other drive went again.
        assert_eq!(fixture.names("ARW"), ["DSC00001.ARW"]);
    }

    #[test]
    fn never_replaces_a_folder() {
        let fixture = Fixture::new();
        let folder = fixture.folder("ARW").join("DSC00001.ARW");
        fs::create_dir(&folder).unwrap();
        let recycle = |_: &Path| -> delete::Outcome { panic!("nothing is to be recycled") };
        let cancel = AtomicBool::new(false);

        let error = move_file(
            &fixture.photo,
            &fixture.folder("ARW"),
            OnConflict::Replace,
            &recycle,
            &cancel,
        )
        .unwrap_err();

        assert_eq!(
            error.root_cause().to_string(),
            "a folder of that name is there, and folders aren't replaced"
        );
        assert!(folder.is_dir());
        assert!(fixture.photo.exists());
    }

    #[test]
    fn copies_to_another_drive_checks_the_copy_and_keeps_its_times() {
        let fixture = Fixture::new();
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        // Larger than a chunk, so the copy takes more than one.
        let contents: Vec<u8> = (0..CHUNK * 2 + 123).map(|at| (at % 251) as u8).collect();
        fs::write(&fixture.photo, &contents).unwrap();
        set_modified(&fixture.photo, modified);

        let outcome = fixture.move_across(OnConflict::Skip);

        assert_eq!(outcome, moved(&fixture, "DSC00001.ARW", true, false));
        assert!(fixture.names("DCIM").is_empty());
        // Only the photo is there: the temporary file took its name.
        assert_eq!(fixture.names("ARW"), ["DSC00001.ARW"]);
        let copy = fixture.folder("ARW").join("DSC00001.ARW");
        assert_eq!(fs::read(&copy).unwrap(), contents);
        assert_eq!(fs::metadata(&copy).unwrap().modified().unwrap(), modified);
    }

    #[test]
    fn across_drives_keeps_both_and_replaces_once_the_copy_is_there() {
        let fixture = Fixture::new();
        fixture.existing("DSC00001.ARW", "another photo");

        assert_eq!(
            fixture.move_across(OnConflict::KeepBoth),
            moved(&fixture, "DSC00001 (2).ARW", true, false)
        );
        assert_eq!(fixture.names("ARW"), ["DSC00001 (2).ARW", "DSC00001.ARW"]);

        // Again, replacing this time. When the file there goes, the copy is in the folder already.
        fs::write(&fixture.photo, "the photo again").unwrap();
        let copies_when_recycled = RefCell::new(Vec::new());
        let bin = fixture.folder("bin");
        let recycle = |path: &Path| {
            copies_when_recycled.borrow_mut().push(fixture.names("ARW"));
            fs::rename(path, bin.join("DSC00001.ARW")).unwrap();
            delete::Outcome::Deleted
        };
        let cancel = AtomicBool::new(false);
        let outcome = Mover {
            rename: across_drives,
            on_conflict: OnConflict::Replace,
            recycle: &recycle,
            cancel: &cancel,
            keep_source: false,
        }
        .run(&fixture.photo, &fixture.folder("ARW"))
        .unwrap();

        assert_eq!(outcome, moved(&fixture, "DSC00001.ARW", true, true));
        let seen = copies_when_recycled.into_inner();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].len(), 3, "{:?}", seen[0]);
        assert!(
            seen[0][0].starts_with(".DSC00001.ARW.imangoe-"),
            "{:?}",
            seen[0]
        );
        let replaced = fixture.folder("ARW").join("DSC00001.ARW");
        assert_eq!(fs::read_to_string(replaced).unwrap(), "the photo again");
        assert_eq!(fixture.names("ARW"), ["DSC00001 (2).ARW", "DSC00001.ARW"]);
    }

    #[test]
    fn a_cancelled_copy_leaves_nothing_behind() {
        let fixture = Fixture::new();
        let recycle = |_: &Path| delete::Outcome::Deleted;
        let cancel = AtomicBool::new(true);

        for keep_source in [false, true] {
            let outcome = Mover {
                rename: across_drives,
                on_conflict: OnConflict::Skip,
                recycle: &recycle,
                cancel: &cancel,
                keep_source,
            }
            .run(&fixture.photo, &fixture.folder("ARW"))
            .unwrap();

            assert_eq!(outcome, Outcome::Cancelled);
            assert!(fixture.names("ARW").is_empty());
            assert_eq!(fs::read_to_string(&fixture.photo).unwrap(), "the photo");
        }
    }

    fn copied(fixture: &Fixture, name: &str, replaced: bool) -> Outcome {
        Outcome::Copied {
            to: fixture.folder("ARW").join(name),
            replaced,
        }
    }

    #[test]
    fn copies_a_file_on_any_drive_and_keeps_the_original() {
        let fixture = Fixture::new();
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        set_modified(&fixture.photo, modified);

        for rename in [rename_no_replace as Rename, across_drives] {
            let outcome = fixture.copy_with(rename, OnConflict::KeepBoth, false);
            assert!(matches!(outcome, Outcome::Copied { .. }), "{outcome:?}");
        }

        // The second copy found the first's name taken.
        assert_eq!(fixture.names("ARW"), ["DSC00001 (2).ARW", "DSC00001.ARW"]);
        assert_eq!(fs::read_to_string(&fixture.photo).unwrap(), "the photo");
        for name in ["DSC00001.ARW", "DSC00001 (2).ARW"] {
            let copy = fixture.folder("ARW").join(name);
            assert_eq!(fs::read_to_string(&copy).unwrap(), "the photo");
            assert_eq!(fs::metadata(&copy).unwrap().modified().unwrap(), modified);
        }
    }

    #[test]
    fn a_copy_skips_a_name_that_is_taken_and_replaces_through_the_recycle_bin() {
        let fixture = Fixture::new();
        let existing = fixture.existing("DSC00001.ARW", "another photo");

        let skipped = fixture.copy_with(rename_no_replace, OnConflict::Skip, false);

        assert_eq!(
            skipped,
            Outcome::Skipped {
                existing: existing.clone()
            }
        );
        assert_eq!(fixture.names("ARW"), ["DSC00001.ARW"]);

        let not_replaced = fixture.copy_with(rename_no_replace, OnConflict::Replace, true);
        assert_eq!(
            not_replaced,
            Outcome::NotReplaced {
                existing: existing.clone()
            }
        );
        assert_eq!(fs::read_to_string(&existing).unwrap(), "another photo");
        assert_eq!(fixture.names("ARW"), ["DSC00001.ARW"]);

        let replaced = fixture.copy_with(rename_no_replace, OnConflict::Replace, false);
        assert_eq!(replaced, copied(&fixture, "DSC00001.ARW", true));
        assert_eq!(fs::read_to_string(&existing).unwrap(), "the photo");
        let recycled = fixture.folder("bin").join("DSC00001.ARW");
        assert_eq!(fs::read_to_string(recycled).unwrap(), "another photo");
        assert_eq!(fs::read_to_string(&fixture.photo).unwrap(), "the photo");
    }

    #[test]
    fn a_copy_of_a_read_only_photo_is_read_only_too() {
        let fixture = Fixture::new();
        set_read_only(&fixture.photo, true);

        let outcome = fixture.copy_with(rename_no_replace, OnConflict::Skip, false);

        assert_eq!(outcome, copied(&fixture, "DSC00001.ARW", false));
        let copy = fixture.folder("ARW").join("DSC00001.ARW");
        assert!(fs::metadata(&copy).unwrap().permissions().readonly());
        assert!(fixture.photo.exists());
        set_read_only(&fixture.photo, false);
        set_read_only(&copy, false);
    }

    #[test]
    fn a_copy_of_a_photo_gone_already_is_missing() {
        let fixture = Fixture::new();
        fs::remove_file(&fixture.photo).unwrap();

        let outcome = fixture.copy_with(rename_no_replace, OnConflict::KeepBoth, false);

        assert_eq!(outcome, Outcome::Missing);
        assert!(fixture.names("ARW").is_empty());
    }

    #[test]
    fn names_windows_takes_and_those_it_does_not() {
        for good in ["DSC00001.ARW", "Selects", "Console", "COM10", "Lisbon 2026"] {
            assert_eq!(name_problem(good), None, "{good}");
        }
        for bad in [
            "", "  ", "a/b", r"a\b", "a:b", "a?", "end.", "end ", "CON", "nul.jpg",
        ] {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
        for device in ["com1", "COM0", "LPT9.txt", "con.txt.bak"] {
            assert!(name_problem(device).is_some(), "{device}");
        }
    }

    #[test]
    fn renames_a_photo_and_never_over_another() {
        let fixture = Fixture::new();
        let taken = fixture.folder("DCIM").join("Taken.ARW");
        fs::write(&taken, "another photo").unwrap();

        let renamed = rename(&fixture.photo, "Harbour.ARW").unwrap();

        assert_eq!(renamed, fixture.folder("DCIM").join("Harbour.ARW"));
        assert_eq!(fs::read_to_string(&renamed).unwrap(), "the photo");
        let error = rename(&renamed, "Taken.ARW").unwrap_err().to_string();
        assert!(error.contains("already there"), "{error}");
        assert_eq!(fs::read_to_string(&taken).unwrap(), "another photo");
        assert_eq!(fs::read_to_string(&renamed).unwrap(), "the photo");
        // A bad name changes nothing.
        assert!(rename(&renamed, "a?b.ARW").is_err());
        assert_eq!(fixture.names("DCIM"), ["Harbour.ARW", "Taken.ARW"]);
        // Its own name is no change at all.
        assert_eq!(rename(&renamed, "Harbour.ARW").unwrap(), renamed);
    }

    #[test]
    fn renames_a_folder() {
        let fixture = Fixture::new();

        let renamed = rename(&fixture.folder("ARW"), "Raw").unwrap();

        assert_eq!(renamed, fixture.folder("Raw"));
        assert!(renamed.is_dir());
        assert!(!fixture.folder("ARW").exists());
    }

    #[test]
    fn renames_the_formats_of_a_shot_together_or_not_at_all() {
        let fixture = Fixture::new();
        let hif = fixture.folder("DCIM").join("DSC00001.HIF");
        fs::write(&hif, "the other format").unwrap();

        let renamed = rename_all(&[
            (fixture.photo.clone(), "Harbour.ARW".to_owned()),
            (hif.clone(), "Harbour.HIF".to_owned()),
        ])
        .unwrap();

        assert_eq!(
            renamed,
            [
                fixture.folder("DCIM").join("Harbour.ARW"),
                fixture.folder("DCIM").join("Harbour.HIF")
            ]
        );
        assert_eq!(fixture.names("DCIM"), ["Harbour.ARW", "Harbour.HIF"]);

        // One name taken: neither is renamed.
        fs::write(fixture.folder("DCIM").join("Pier.HIF"), "taken").unwrap();
        let error = rename_all(&[
            (renamed[0].clone(), "Pier.ARW".to_owned()),
            (renamed[1].clone(), "Pier.HIF".to_owned()),
        ])
        .unwrap_err()
        .to_string();
        assert!(error.contains("Pier.HIF is already there"), "{error}");
        assert_eq!(
            fixture.names("DCIM"),
            ["Harbour.ARW", "Harbour.HIF", "Pier.HIF"]
        );
    }

    #[test]
    fn a_rename_that_fails_part_way_puts_the_names_back() {
        let fixture = Fixture::new();
        let hif = fixture.folder("DCIM").join("DSC00001.HIF");
        fs::write(&hif, "the other format").unwrap();
        // Takes the second name between the look and the rename, as another program could.
        fn racing(from: &Path, to: &Path) -> io::Result<()> {
            if to.file_name() == Some(OsStr::new("Harbour.HIF")) {
                return Err(io::Error::from(ErrorKind::AlreadyExists));
            }
            rename_no_replace(from, to)
        }

        let result = rename_all_with(
            racing,
            &[
                (fixture.photo.clone(), "Harbour.ARW".to_owned()),
                (hif, "Harbour.HIF".to_owned()),
            ],
        );

        assert!(result.is_err());
        assert_eq!(fixture.names("DCIM"), ["DSC00001.ARW", "DSC00001.HIF"]);
    }

    #[test]
    fn makes_a_new_folder_but_not_over_anything() {
        let fixture = Fixture::new();

        let made = new_folder(&fixture.folder("DCIM"), "Selects").unwrap();

        assert!(made.is_dir());
        let error = new_folder(&fixture.folder("DCIM"), "Selects")
            .unwrap_err()
            .to_string();
        assert!(error.contains("already there"), "{error}");
        let error = new_folder(&fixture.folder("DCIM"), "DSC00001.ARW")
            .unwrap_err()
            .to_string();
        assert!(error.contains("already there"), "{error}");
        assert!(new_folder(&fixture.folder("DCIM"), "a|b").is_err());
    }

    #[test]
    fn a_read_only_original_stays_after_it_is_copied() {
        let fixture = Fixture::new();
        set_read_only(&fixture.photo, true);

        let outcome = fixture.move_across(OnConflict::Skip);

        let copy = fixture.folder("ARW").join("DSC00001.ARW");
        assert_eq!(
            outcome,
            Outcome::CopiedOnly {
                to: copy.clone(),
                reason: READ_ONLY.to_owned(),
                replaced: false,
            }
        );
        assert!(fixture.photo.exists());
        // The copy is protected as the original is.
        assert!(fs::metadata(&copy).unwrap().permissions().readonly());
        set_read_only(&fixture.photo, false);
        set_read_only(&copy, false);
    }

    #[test]
    fn a_read_only_original_that_stays_says_what_its_copy_replaced() {
        let fixture = Fixture::new();
        fixture.existing("DSC00001.ARW", "another photo");
        set_read_only(&fixture.photo, true);

        let outcome = fixture.move_across(OnConflict::Replace);

        let copy = fixture.folder("ARW").join("DSC00001.ARW");
        assert_eq!(
            outcome,
            Outcome::CopiedOnly {
                to: copy.clone(),
                reason: READ_ONLY.to_owned(),
                replaced: true,
            }
        );
        let recycled = fixture.folder("bin").join("DSC00001.ARW");
        assert_eq!(fs::read_to_string(recycled).unwrap(), "another photo");
        set_read_only(&fixture.photo, false);
        set_read_only(&copy, false);
    }

    thread_local! {
        /// Whether another file took the original's place, in
        /// [`a_move_removes_the_original_it_copied_and_never_another`].
        static TOOK_ITS_PLACE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }

    #[test]
    fn a_move_removes_the_original_it_copied_and_never_another() {
        // As if every folder were a drive of its own. Just before the copy takes its name, a
        // program saves the original as editors do: a new file put in its place.
        fn saving_meanwhile(from: &Path, to: &Path) -> io::Result<()> {
            if from.parent() != to.parent() {
                return Err(io::Error::from(ErrorKind::CrossesDevices));
            }
            let folder = to.parent().unwrap().with_file_name("DCIM");
            let saved = folder.join("saved.tmp");
            fs::write(&saved, "saved since").unwrap();
            let took = fs::rename(&saved, folder.join("DSC00001.ARW")).is_ok();
            TOOK_ITS_PLACE.set(Some(took));
            let _ = fs::remove_file(&saved);
            rename_no_replace(from, to)
        }
        let fixture = Fixture::new();

        let outcome = fixture.move_with(saving_meanwhile, OnConflict::Skip, false);

        let copy = fixture.folder("ARW").join("DSC00001.ARW");
        assert_eq!(fs::read_to_string(&copy).unwrap(), "the photo");
        if cfg!(windows) {
            // Held open, the original can't be replaced, nor written to: it's what goes.
            assert_eq!(TOOK_ITS_PLACE.get(), Some(false));
            assert_eq!(outcome, moved(&fixture, "DSC00001.ARW", true, false));
            assert!(fixture.names("DCIM").is_empty());
        } else {
            // Here it can be, but the file saved in its place isn't the one copied: it stays.
            assert_eq!(TOOK_ITS_PLACE.get(), Some(true));
            assert_eq!(
                outcome,
                Outcome::CopiedOnly {
                    to: copy,
                    reason: CHANGED_WHILE_MOVED.to_owned(),
                    replaced: false,
                }
            );
            assert_eq!(fs::read_to_string(&fixture.photo).unwrap(), "saved since");
        }
    }

    #[test]
    fn only_streams_of_its_own_keep_an_original_a_card_cannot_hold() {
        let stream = |name: &str| (OsString::from(name), 5);

        assert!(!loses_data(&[]));
        assert!(!loses_data(&[stream(":Zone.Identifier:$DATA")]));
        assert!(!loses_data(&[stream(":zone.identifier:$DATA")]));
        assert!(loses_data(&[
            stream(":Zone.Identifier:$DATA"),
            stream(":com.apple.metadata:$DATA")
        ]));
    }

    /// NTFS keeps named streams: moved to another drive, a file takes them along.
    #[cfg(windows)]
    #[test]
    fn a_move_to_another_drive_takes_the_named_streams_along() {
        let fixture = Fixture::new();
        let zone = "[ZoneTransfer]\r\nZoneId=3\r\n";
        fs::write(
            stream_of(&fixture.photo, OsStr::new(":Zone.Identifier")),
            zone,
        )
        .unwrap();
        fs::write(
            stream_of(&fixture.photo, OsStr::new(":imangoe")),
            "of its own",
        )
        .unwrap();

        let outcome = fixture.move_across(OnConflict::Skip);

        assert_eq!(outcome, moved(&fixture, "DSC00001.ARW", true, false));
        let moved = fixture.folder("ARW").join("DSC00001.ARW");
        assert_eq!(fs::read_to_string(&moved).unwrap(), "the photo");
        let read = |stream: &str| fs::read_to_string(stream_of(&moved, OsStr::new(stream)));
        assert_eq!(read(":Zone.Identifier").unwrap(), zone);
        assert_eq!(read(":imangoe").unwrap(), "of its own");
        assert!(fixture.names("DCIM").is_empty());
        // They're the moved file's own, and nothing else is.
        let file = File::open(&moved).unwrap();
        assert_eq!(named_streams(&file, &moved).unwrap().len(), 2);
    }

    #[test]
    fn says_when_the_file_is_gone_already() {
        let fixture = Fixture::new();
        fs::remove_file(&fixture.photo).unwrap();

        assert_eq!(fixture.move_on_drive(OnConflict::Skip), Outcome::Missing);
        assert_eq!(fixture.move_across(OnConflict::Skip), Outcome::Missing);
    }

    #[test]
    fn makes_the_folders_a_destination_needs() {
        let fixture = Fixture::new();
        let deep = fixture.folder("Sorted").join("2026").join("ARW");

        let made = make_folder(&deep, &fixture.folder("DCIM")).unwrap();

        assert!(deep.is_dir());
        let sorted = fixture.folder("Sorted");
        assert_eq!(made, [sorted.clone(), sorted.join("2026"), deep.clone()]);
        // There already: nothing to do, and nothing made.
        assert!(
            make_folder(&deep, &fixture.folder("DCIM"))
                .unwrap()
                .is_empty()
        );
        let beside = sorted.join("2026").join("HIF");
        assert_eq!(
            make_folder(&beside, &fixture.folder("DCIM")).unwrap(),
            [beside]
        );
    }

    #[test]
    fn moves_and_copies_a_file_to_a_name_never_over_another() {
        let fixture = Fixture::new();
        let target = fixture.folder("ARW").join("Harbour.ARW");

        for rename in [rename_no_replace as Rename, across_drives] {
            let outcome = transfer_to(rename, &fixture.photo, &target, false).unwrap();
            assert!(
                matches!(&outcome, Outcome::Moved { to, .. } if *to == target),
                "{outcome:?}"
            );
            assert_eq!(fs::read_to_string(&target).unwrap(), "the photo");
            assert!(!fixture.photo.exists());
            // And back where it was.
            transfer_to(rename, &target, &fixture.photo, false).unwrap();
            assert!(fixture.photo.exists() && !target.exists());
        }

        let copy = transfer_to(rename_no_replace, &fixture.photo, &target, true).unwrap();
        assert_eq!(
            copy,
            Outcome::Copied {
                to: target.clone(),
                replaced: false
            }
        );
        assert!(fixture.photo.exists());
        // A name that's taken keeps both where they are.
        for (rename, keep_source) in [(rename_no_replace as Rename, false), (across_drives, true)] {
            let outcome = transfer_to(rename, &fixture.photo, &target, keep_source).unwrap();
            assert_eq!(
                outcome,
                Outcome::Skipped {
                    existing: target.clone()
                }
            );
        }
        assert_eq!(fixture.names("ARW"), ["Harbour.ARW"]);
        assert_eq!(fixture.names("DCIM"), ["DSC00001.ARW"]);
    }

    #[test]
    fn makes_no_folder_over_a_file_or_onto_the_photos_folder() {
        let fixture = Fixture::new();
        let file = fixture.existing("notes", "not a folder");
        let dcim = fixture.folder("DCIM");

        let over_file = make_folder(&file, &dcim).unwrap_err();
        assert_eq!(over_file.root_cause().to_string(), "a file has that name");

        let itself = make_folder(&dcim.join("..").join("DCIM"), &dcim).unwrap_err();
        assert_eq!(
            itself.root_cause().to_string(),
            "it's the folder the photos are in"
        );
    }

    #[test]
    fn makes_the_folders_files_are_saved_in_the_photos_folder_too() {
        let fixture = Fixture::new();
        let dcim = fixture.folder("DCIM");
        let edits = dcim.join("Edits").join("2026");

        // The photos' own folder is there already: nothing to make, and nothing wrong.
        assert!(make_folders(&dcim).unwrap().is_empty());
        let made = make_folders(&edits).unwrap();
        assert_eq!(made, [dcim.join("Edits"), edits.clone()]);
        assert!(edits.is_dir());

        let file = fixture.existing("notes", "not a folder");
        let over_file = make_folders(&file).unwrap_err();
        assert_eq!(over_file.root_cause().to_string(), "a file has that name");
        assert!(make_folders(&file.join("Edits")).is_err());
    }

    #[test]
    fn removes_the_folders_made_only_while_they_are_empty() {
        let fixture = Fixture::new();
        let dcim = fixture.folder("DCIM");
        let made = make_folders(&dcim.join("Edits").join("2026")).unwrap();

        remove_folders_made(&made);
        assert_eq!(fixture.names("DCIM"), ["DSC00001.ARW"]);

        // One with a file in it stays, and so does each folder above it.
        let made = make_folders(&dcim.join("Edits").join("2026")).unwrap();
        fs::write(made[1].join("kept.jpg"), "a file").unwrap();
        remove_folders_made(&made);
        assert!(made[1].join("kept.jpg").exists());
        assert!(made[0].is_dir());
        // Nor is a folder with a photo in it ever removed.
        remove_folders_made(std::slice::from_ref(&dcim));
        assert!(fixture.photo.exists());
    }

    #[test]
    fn lists_the_names_of_everything_in_a_folder() {
        let fixture = Fixture::new();
        fixture.existing(".hidden", "dot file");
        fixture.existing("DSC00001 edit.jpg", "a JPEG");
        fs::create_dir(fixture.folder("ARW").join("Edits")).unwrap();

        let mut names = names_in(&fixture.folder("ARW")).unwrap();
        names.sort();

        assert_eq!(names, [".hidden", "DSC00001 edit.jpg", "Edits"]);
        assert!(names_in(&fixture.folder("gone")).is_err());
    }

    /// A link needs no privileges on Linux, as it does on Windows.
    #[cfg(unix)]
    #[test]
    fn a_link_stays_rather_than_go_to_another_drive() {
        let fixture = Fixture::new();
        let real = fixture.folder("DCIM").join("real.ARW");
        fs::rename(&fixture.photo, &real).unwrap();
        std::os::unix::fs::symlink(&real, &fixture.photo).unwrap();
        let recycle = |_: &Path| delete::Outcome::NoRecycleBin;
        let cancel = AtomicBool::new(false);
        let mover = |rename: Rename| Mover {
            rename,
            on_conflict: OnConflict::Skip,
            recycle: &recycle,
            cancel: &cancel,
            keep_source: false,
        };

        let error = mover(across_drives)
            .run(&fixture.photo, &fixture.folder("ARW"))
            .unwrap_err();

        assert_eq!(error.to_string(), LINK_STAYS);
        assert_eq!(fs::read_to_string(&real).unwrap(), "the photo");
        assert!(is_link(&fixture.photo));
        assert!(fixture.names("ARW").is_empty());
        // On its drive, it moves as itself, and the file it leads to stays where it is.
        let outcome = mover(rename_no_replace)
            .run(&fixture.photo, &fixture.folder("ARW"))
            .unwrap();
        assert!(
            matches!(outcome, Outcome::Moved { copied: false, .. }),
            "{outcome:?}"
        );
        assert!(is_link(&fixture.folder("ARW").join("DSC00001.ARW")));
        assert_eq!(fs::read_to_string(&real).unwrap(), "the photo");
    }

    #[cfg(unix)]
    #[test]
    fn makes_no_folder_onto_the_photos_folder_through_a_link() {
        let fixture = Fixture::new();
        let link = fixture.folder("Latest");
        std::os::unix::fs::symlink(fixture.folder("DCIM"), &link).unwrap();

        let error = make_folder(&link, &fixture.folder("DCIM")).unwrap_err();

        assert_eq!(
            error.root_cause().to_string(),
            "it's the folder the photos are in"
        );
    }

    #[test]
    fn says_what_is_at_a_destination() {
        let fixture = Fixture::new();
        let file = fixture.existing("notes", "not a folder");

        assert_eq!(what_is_at(&fixture.folder("ARW")), Found::Folder);
        assert_eq!(what_is_at(&fixture.folder("HIF")), Found::Nothing);
        assert_eq!(what_is_at(&file), Found::File);
        assert_eq!(what_is_at(&fixture.folder("a").join("b")), Found::Nothing);
        // A file where a folder on the way would be: no folder can be made there either.
        assert_eq!(what_is_at(&file.join("Edits")), Found::FileAbove);
        assert_eq!(
            what_is_at(&file.join("Edits").join("2026")),
            Found::FileAbove
        );
    }

    #[test]
    fn takes_back_the_folders_it_made_when_one_cant_be_made() {
        let fixture = Fixture::new();
        let edits = fixture.folder("DCIM").join("Edits");
        // Longer than a name can be, on Windows and Linux alike.
        let too_long = edits.join("a".repeat(300));

        assert!(make_folders(&too_long).is_err());

        assert_eq!(fixture.names("DCIM"), ["DSC00001.ARW"], "Edits went again");
        let file = fixture.existing("notes", "not a folder");
        assert!(make_folders(&file.join("Edits")).is_err());
        assert_eq!(fixture.names("ARW"), ["notes"]);
    }

    /// A card in a reader is another drive: the file is copied there, checked, and the original
    /// removed, then back again. Nothing on the card is replaced, as it has no Recycle Bin. Set
    /// `IMANGOE_CARD_FOLDER` to an empty folder of its own on a card, never a folder of photos;
    /// the test leaves it empty again. Run it with
    /// `cargo test -p imangoe-core --lib fileops -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a card: set IMANGOE_CARD_FOLDER to an empty folder on one"]
    fn moves_a_file_to_a_card_and_back() {
        let card = std::env::var_os("IMANGOE_CARD_FOLDER")
            .map(PathBuf::from)
            .expect("IMANGOE_CARD_FOLDER names an empty folder on a card");
        let empty = fs::read_dir(&card)
            .unwrap_or_else(|error| panic!("{}: {error}", card.display()))
            .next()
            .is_none();
        assert!(empty, "{} isn't empty", card.display());
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("imangoe move test.ARW");
        fs::write(&photo, "not a real photo").unwrap();
        // Even seconds: FAT keeps times to two seconds.
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        set_modified(&photo, modified);
        let recycle = |path: &Path| delete::recycle(&[path.to_path_buf()]).remove(0);
        let cancel = AtomicBool::new(false);
        let on_card = card.join("imangoe move test.ARW");

        let there = move_file(&photo, &card, OnConflict::Skip, &recycle, &cancel);
        // Replacing the file on the card would delete it for good, so both stay.
        fs::write(&photo, "another").unwrap();
        let replaced = move_file(&photo, &card, OnConflict::Replace, &recycle, &cancel);
        let _ = fs::remove_file(&photo);
        let back = move_file(&on_card, dir.path(), OnConflict::Skip, &recycle, &cancel);
        let left: Vec<_> = fs::read_dir(&card).unwrap().collect();
        let _ = fs::remove_file(&on_card);

        assert_eq!(
            there.unwrap(),
            Outcome::Moved {
                to: on_card.clone(),
                copied: true,
                replaced: false
            }
        );
        assert_eq!(
            replaced.unwrap(),
            Outcome::NotReplaced {
                existing: on_card.clone()
            }
        );
        assert_eq!(
            back.unwrap(),
            Outcome::Moved {
                to: photo.clone(),
                copied: true,
                replaced: false
            }
        );
        assert!(left.is_empty(), "left on the card: {left:?}");
        assert_eq!(fs::read_to_string(&photo).unwrap(), "not a real photo");
        assert_eq!(fs::metadata(&photo).unwrap().modified().unwrap(), modified);
    }

    #[test]
    fn the_rename_never_replaces_a_file() {
        let fixture = Fixture::new();
        let existing = fixture.existing("DSC00001.ARW", "another photo");

        let error = rename_no_replace(&fixture.photo, &existing).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&existing).unwrap(), "another photo");
        assert_eq!(fs::read_to_string(&fixture.photo).unwrap(), "the photo");
    }

    #[test]
    fn writes_a_new_file_and_never_over_one() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("DSC00001 edit.jpg");
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);

        assert_eq!(
            write_new(&output, b"the edit", Some(modified)).unwrap(),
            Written::New
        );
        assert_eq!(fs::read(&output).unwrap(), b"the edit");
        assert_eq!(fs::metadata(&output).unwrap().modified().unwrap(), modified);

        assert_eq!(
            write_new(&output, b"another", None).unwrap(),
            Written::NameTaken
        );
        assert_eq!(fs::read(&output).unwrap(), b"the edit");
        // No temp file is left behind either time.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_merge_leaves_the_same_file_there_and_numbers_a_different_one() {
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        for (rename, keep_source) in [
            (rename_no_replace as Rename, false),
            (across_drives, false),
            (rename_no_replace, true),
            (across_drives, true),
        ] {
            let fixture = Fixture::new();
            set_modified(&fixture.photo, modified);
            // Pasted before: the same size, and a second off, as a card's FAT keeps times.
            let same = fixture.existing("DSC00001.ARW", "the photo");
            set_modified(&same, modified + Duration::from_secs(1));

            let outcome = fixture.run(rename, OnConflict::Merge, false, keep_source);

            assert_eq!(
                outcome,
                Outcome::AlreadyThere {
                    existing: same.clone()
                }
            );
            assert!(fixture.photo.exists(), "the original stays, moving too");
            assert_eq!(
                fixture.names("ARW"),
                ["DSC00001.ARW"],
                "no copy left behind"
            );

            // Another photo of that name: the new one takes a number, and nothing is replaced.
            fs::write(&same, "another photo").unwrap();
            let outcome = fixture.run(rename, OnConflict::Merge, false, keep_source);
            let numbered = fixture.folder("ARW").join("DSC00001 (2).ARW");
            assert!(
                matches!(&outcome, Outcome::Moved { to, .. } | Outcome::Copied { to, .. } if *to == numbered),
                "{outcome:?}"
            );
            assert_eq!(fs::read_to_string(&same).unwrap(), "another photo");
            assert_eq!(fs::read_to_string(&numbered).unwrap(), "the photo");
            if keep_source {
                // Once more: the numbered one is the same, so it's there already.
                let outcome = fixture.run(rename, OnConflict::Merge, false, true);
                assert_eq!(outcome, Outcome::AlreadyThere { existing: numbered });
            }
        }
    }

    #[test]
    fn a_merge_into_its_own_folder_makes_a_copy() {
        let fixture = Fixture::new();
        let recycle = |_: &Path| -> delete::Outcome { panic!("nothing is replaced") };
        let cancel = AtomicBool::new(false);

        let outcome = Mover {
            rename: rename_no_replace,
            on_conflict: OnConflict::Merge,
            recycle: &recycle,
            cancel: &cancel,
            keep_source: true,
        }
        .run(&fixture.photo, &fixture.folder("DCIM"))
        .unwrap();

        let copy = fixture.folder("DCIM").join("DSC00001 (2).ARW");
        assert_eq!(
            outcome,
            Outcome::Copied {
                to: copy.clone(),
                replaced: false
            }
        );
        assert_eq!(fs::read_to_string(copy).unwrap(), "the photo");
    }

    #[test]
    fn tells_paths_on_the_same_drive_and_in_a_folder() {
        assert!(same_path(
            Path::new("/Photos/Trip"),
            Path::new("/photos/trip/")
        ));
        assert!(is_within(
            Path::new("/Photos/Trip/Day 2"),
            Path::new("/photos/trip")
        ));
        assert!(is_within(
            Path::new("/Photos/Trip"),
            Path::new("/Photos/Trip")
        ));
        assert!(!is_within(
            Path::new("/Photos/Trip 2"),
            Path::new("/Photos/Trip")
        ));
        assert!(same_drive(Path::new("/Photos"), Path::new("/Sorted")));
        assert!(!same_drive(Path::new("Photos"), Path::new("/Sorted")));
        #[cfg(windows)]
        {
            assert!(same_drive(Path::new(r"C:\Photos"), Path::new(r"c:\Sorted")));
            assert!(same_drive(Path::new(r"\\?\C:\Photos"), Path::new(r"C:\")));
            assert!(!same_drive(Path::new(r"C:\Photos"), Path::new(r"E:\DCIM")));
            assert!(same_drive(
                Path::new(r"\\NAS\Photos\2026"),
                Path::new(r"\\nas\photos\2025")
            ));
            assert!(!same_drive(
                Path::new(r"\\nas\photos\2026"),
                Path::new(r"\\nas\backup")
            ));
            assert!(same_path(
                Path::new(r"\\?\C:\Photos"),
                Path::new(r"c:\photos")
            ));
        }
    }

    /// A folder past Windows' 260 characters: the rename takes it all the same.
    #[cfg(windows)]
    #[test]
    fn renames_in_a_folder_past_260_characters() {
        let fixture = Fixture::new();
        let mut deep = fixture.folder("ARW");
        while deep.as_os_str().len() < 300 {
            deep.push("a folder with a long name to get past the limit");
        }
        fs::create_dir_all(&deep).unwrap();

        rename_no_replace(&fixture.photo, &deep.join("DSC00001.ARW")).unwrap();

        assert_eq!(
            fs::read_to_string(deep.join("DSC00001.ARW")).unwrap(),
            "the photo"
        );
        fs::remove_dir_all(fixture.folder("ARW")).unwrap();
    }
}
