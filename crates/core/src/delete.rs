//! Deleting photos: to the Recycle Bin, or for good once the user has said so.
//!
//! Windows keeps no Recycle Bin on removable drives, such as a camera's card in a reader, or on
//! network drives. Asked to recycle a file there, the shell deletes it for good instead, and with
//! its prompts off, as they are for work in the background, it does so without asking. So
//! [`recycle`] never lets the shell delete a file outright: such a file stays where it is, as
//! [`Outcome::NoRecycleBin`], for the user to decide on. [`delete_permanently`] is for once they
//! have.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::browse::{RootKind, drive_kind};

#[cfg(windows)]
mod windows;

/// What became of a file to be deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It's gone from its folder: in the Recycle Bin, or deleted for good when that was asked.
    Deleted,
    /// It was gone already.
    Missing,
    /// It can't go to the Recycle Bin, so it was left where it is.
    NoRecycleBin,
    /// It couldn't be deleted, for the reason given, such as `another program is using it`.
    Failed(String),
}

/// Whether files in `folder` can go to the Recycle Bin, which Windows keeps on fixed drives only:
/// not on a card in a reader, nor on a network drive. Asks the drive, so call it off the UI
/// thread. A fixed drive whose Recycle Bin is turned off still says yes; [`recycle`] finds out.
pub fn has_recycle_bin(folder: &Path) -> bool {
    cfg!(windows) && drive_kind(folder) == RootKind::Fixed
}

/// Moves each file to the Recycle Bin, one at a time, so one that can't go doesn't hold back the
/// others. A file the shell would delete for good instead, as one on a card, is left where it is.
/// Blocks until done, so call it off the UI thread.
///
/// Elsewhere than on Windows there's no Recycle Bin to use, and nothing is deleted.
pub fn recycle(paths: &[PathBuf]) -> Vec<Outcome> {
    #[cfg(windows)]
    {
        windows::recycle(paths)
    }
    #[cfg(not(windows))]
    {
        paths
            .iter()
            .map(|path| {
                if is_missing(path) {
                    Outcome::Missing
                } else {
                    Outcome::NoRecycleBin
                }
            })
            .collect()
    }
}

/// Deletes each file for good, as the user asked once told it can't go to the Recycle Bin. A
/// read-only file is left alone: that's how a camera marks a photo protected from deletion.
pub fn delete_permanently(paths: &[PathBuf]) -> Vec<Outcome> {
    paths.iter().map(|path| delete_one(path)).collect()
}

fn delete_one(path: &Path) -> Outcome {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Outcome::Missing,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    if metadata.is_dir() {
        return Outcome::Failed("it's a folder".to_owned());
    }
    if metadata.permissions().readonly() {
        return Outcome::Failed(READ_ONLY.to_owned());
    }
    match fs::remove_file(path) {
        Ok(()) => Outcome::Deleted,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Outcome::Missing,
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

/// Why a read-only file isn't deleted for good.
const READ_ONLY: &str = "it's read-only, as photos protected in the camera are";

/// Whether there's nothing at `path` any more.
fn is_missing(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path) {
        fs::write(path, "not a real photo").unwrap();
    }

    /// Marks a file read-only, as a camera does a protected photo, or clears that so the temp
    /// folder can go.
    fn set_read_only(path: &Path, read_only: bool) {
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(read_only);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn deletes_for_good_and_says_which_were_gone_already() {
        let dir = tempfile::tempdir().unwrap();
        let (arw, hif) = (
            dir.path().join("DSC00001.ARW"),
            dir.path().join("DSC00001.HIF"),
        );
        write(&arw);
        write(&hif);

        let outcomes = delete_permanently(&[arw.clone(), dir.path().join("DSC00002.ARW"), hif]);

        assert_eq!(
            outcomes,
            [Outcome::Deleted, Outcome::Missing, Outcome::Deleted]
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn leaves_a_read_only_photo_alone() {
        let dir = tempfile::tempdir().unwrap();
        let protected = dir.path().join("DSC00001.ARW");
        write(&protected);
        set_read_only(&protected, true);

        let outcomes = delete_permanently(std::slice::from_ref(&protected));

        assert_eq!(outcomes, [Outcome::Failed(READ_ONLY.to_owned())]);
        assert!(protected.exists());
        set_read_only(&protected, false);
    }

    #[test]
    fn never_deletes_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("DCIM");
        fs::create_dir(&folder).unwrap();

        let outcomes = delete_permanently(std::slice::from_ref(&folder));

        assert_eq!(outcomes, [Outcome::Failed("it's a folder".to_owned())]);
        assert!(folder.exists());
    }

    #[cfg(not(windows))]
    #[test]
    fn elsewhere_there_is_no_recycle_bin_and_nothing_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("DSC00001.ARW");
        write(&photo);

        assert!(!has_recycle_bin(dir.path()));
        let outcomes = recycle(&[photo.clone(), dir.path().join("DSC00002.ARW")]);

        assert_eq!(outcomes, [Outcome::NoRecycleBin, Outcome::Missing]);
        assert!(photo.exists());
    }

    #[cfg(windows)]
    #[test]
    fn the_temp_folder_has_a_recycle_bin() {
        assert!(has_recycle_bin(&std::env::temp_dir()));
    }

    /// Run on its own: `cargo test -p imangoe-core delete -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "leaves a small file in the Recycle Bin"]
    fn moves_a_file_to_the_recycle_bin() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("imangoe recycle test.txt");
        write(&file);

        let outcomes = recycle(&[file.clone(), dir.path().join("missing.txt")]);

        assert_eq!(outcomes, [Outcome::Deleted, Outcome::Missing]);
        assert!(!file.exists());
    }

    /// A card in a reader has no Recycle Bin: the file has to stay where it is. Set
    /// `IMANGOE_CARD_FOLDER` to an empty folder of its own on one, never a folder of photos; the
    /// test writes a small file there and deletes it again after.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a card: set IMANGOE_CARD_FOLDER to an empty folder on one"]
    fn leaves_a_file_on_a_card_where_it_is() {
        let folder = std::env::var_os("IMANGOE_CARD_FOLDER")
            .map(PathBuf::from)
            .expect("IMANGOE_CARD_FOLDER names an empty folder on a card");
        let empty = fs::read_dir(&folder)
            .unwrap_or_else(|error| panic!("{}: {error}", folder.display()))
            .next()
            .is_none();
        assert!(empty, "{} isn't empty", folder.display());
        let file = folder.join("imangoe recycle test.txt");
        write(&file);

        let bin = has_recycle_bin(&folder);
        let outcomes = recycle(std::slice::from_ref(&file));
        let stayed = file.exists();
        let _ = fs::remove_file(&file);

        assert!(
            !bin,
            "{} is on a drive with a Recycle Bin",
            folder.display()
        );
        assert_eq!(outcomes, [Outcome::NoRecycleBin]);
        assert!(stayed);
    }
}
