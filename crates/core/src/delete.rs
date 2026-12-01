//! Deleting photos: to the Recycle Bin, or for good once the user has said so.
//!
//! Windows keeps no Recycle Bin on removable drives, such as a camera's card in a reader, or on
//! network drives. Asked to recycle a file there, the shell deletes it for good instead, and with
//! its prompts off, as they are for work in the background, it does so without asking. So
//! [`recycle`] never lets the shell delete a file outright: such a file stays where it is, as
//! [`Outcome::NoRecycleBin`], for the user to decide on. [`delete_permanently`] is for once they
//! have.
//!
//! A file in the Recycle Bin is a file of its own there, as `C:\$Recycle.Bin\<user>\$R2Q9XK1.ARW`,
//! beside an `$I` file of the same name that says where it was. [`recycle`] says where each file
//! went, and [`restore`] puts one back, as the Recycle Bin's Restore does, for Undo.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::browse::{RootKind, drive_kind};
use crate::fileops;

#[cfg(windows)]
mod windows;

/// What became of a file to be deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It's gone from its folder for good, as was asked.
    Deleted,
    /// It's in the Recycle Bin, at `bin` there when Windows said where, to be restored from.
    Recycled { bin: Option<PathBuf> },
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

/// Why a file can't be restored once the Recycle Bin no longer has it.
pub const NOT_IN_BIN: &str = "it's no longer in the Recycle Bin";

/// Puts the file at `item` in the Recycle Bin, as [`recycle`] said it went there, back at `to`,
/// where it was, as the Recycle Bin's Restore does: renamed back, never over anything there, and
/// its `$I` file, which says where it was, removed. Only a file whose `$I` file names `to` is put
/// back, so one restored and deleted again, or emptied from the Recycle Bin, never is. Blocks
/// until done, so call it off the UI thread.
pub fn restore(item: &Path, to: &Path) -> Result<()> {
    #[cfg(windows)]
    let _no_dialogs = crate::browse::CriticalErrorDialogsOff::new();
    let Some(info) = info_file(item) else {
        bail!("{NOT_IN_BIN}");
    };
    let was = fs::read(&info).ok().and_then(|bytes| original_path(&bytes));
    if !was.is_some_and(|was| fileops::same_path(&was, to)) || is_missing(item) {
        bail!("{NOT_IN_BIN}");
    }
    if let Err(error) = fileops::rename_no_replace(item, to) {
        if error.kind() == io::ErrorKind::AlreadyExists {
            bail!("a file of that name is there now");
        }
        if to.parent().is_some_and(is_missing) {
            bail!("its folder is no longer there");
        }
        if is_missing(item) {
            bail!("{NOT_IN_BIN}");
        }
        return Err(anyhow::Error::new(error).context(format!(
            "unable to put back {}",
            to.file_name().unwrap_or_default().to_string_lossy()
        )));
    }
    // Without it, the Recycle Bin would list a file that isn't there.
    let _ = fs::remove_file(&info);
    #[cfg(windows)]
    if let Some(folder) = item.parent() {
        windows::bin_changed(folder);
    }
    Ok(())
}

/// The `$I` file beside the Recycle Bin's `$R` file at `item`, which says where it was.
fn info_file(item: &Path) -> Option<PathBuf> {
    let name = item.file_name()?.to_str()?;
    let rest = name.strip_prefix("$R")?;
    Some(item.with_file_name(format!("$I{rest}")))
}

/// Where a file in the Recycle Bin was, as its `$I` file says: from Windows 10 a version 2 file,
/// with the path's length before it, and before that a version 1 file, with room for 260
/// characters. `None` for anything else, or a file cut short.
fn original_path(info: &[u8]) -> Option<PathBuf> {
    let version = u64::from_le_bytes(info.get(..8)?.try_into().ok()?);
    // After the version, the file's size and when it was deleted, 8 bytes each.
    let units: Vec<u16> = match version {
        1 => info.get(24..24 + 520)?,
        2 => {
            let count = u32::from_le_bytes(info.get(24..28)?.try_into().ok()?) as usize;
            info.get(28..28 + count.checked_mul(2)?)?
        }
        _ => return None,
    }
    .chunks_exact(2)
    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
    .take_while(|&unit| unit != 0)
    .collect();
    if units.is_empty() {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt as _;
        Some(PathBuf::from(std::ffi::OsString::from_wide(&units)))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from(String::from_utf16(&units).ok()?))
    }
}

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

    /// A `$I` file as Windows 10 and later write one, for a file that was at `path`.
    fn info_v2(path: &Path) -> Vec<u8> {
        let units: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0]).collect();
        let mut info = Vec::new();
        info.extend(2_u64.to_le_bytes());
        info.extend(16_u64.to_le_bytes());
        info.extend(133_000_000_000_000_000_u64.to_le_bytes());
        info.extend((units.len() as u32).to_le_bytes());
        info.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        info
    }

    /// A Recycle Bin folder of the test's, holding the file that was at `path` as Windows keeps
    /// one: its `$R` file, and the `$I` file that says where it was. Returns the `$R` file.
    fn recycled(bin: &Path, path: &Path) -> PathBuf {
        let item = bin.join("$RX1Y2Z3.ARW");
        fs::write(&item, "the photo").unwrap();
        fs::write(bin.join("$IX1Y2Z3.ARW"), info_v2(path)).unwrap();
        item
    }

    #[test]
    fn reads_where_a_file_in_the_recycle_bin_was() {
        let path = Path::new("/Photos/2026-11-29/DSC00001.ARW");
        assert_eq!(original_path(&info_v2(path)).as_deref(), Some(path));

        // Windows 8.1 and before: room for 260 characters, the path ending in a NUL.
        let mut v1 = Vec::new();
        v1.extend(1_u64.to_le_bytes());
        v1.extend([0; 16]);
        let units: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
        v1.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        v1.resize(24 + 520, 0);
        assert_eq!(original_path(&v1).as_deref(), Some(path));

        // Cut short, of a version it doesn't know, or naming nothing.
        let whole = info_v2(path);
        assert_eq!(original_path(&whole[..30]), None);
        assert_eq!(original_path(&whole[..8]), None);
        let mut v3 = whole.clone();
        v3[0] = 3;
        assert_eq!(original_path(&v3), None);
        assert_eq!(original_path(&info_v2(Path::new(""))), None);
    }

    #[test]
    fn restores_a_file_where_it_was_and_forgets_where_it_went() {
        let (dir, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = dir.path().join("DSC00001.ARW");
        let item = recycled(bin.path(), &path);

        restore(&item, &path).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "the photo");
        assert_eq!(
            fs::read_dir(bin.path()).unwrap().count(),
            0,
            "its $I file goes too"
        );
        // Gone from the Recycle Bin, it can't come back again.
        let error = restore(&item, &path).unwrap_err();
        assert_eq!(error.to_string(), NOT_IN_BIN);
    }

    #[test]
    fn restores_nothing_over_a_file_or_into_a_folder_that_is_gone() {
        let (dir, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = dir.path().join("DSC00001.ARW");
        let item = recycled(bin.path(), &path);
        fs::write(&path, "another photo").unwrap();

        let error = restore(&item, &path).unwrap_err();

        assert_eq!(error.to_string(), "a file of that name is there now");
        assert_eq!(fs::read_to_string(&path).unwrap(), "another photo");
        assert!(item.exists());

        let gone = dir.path().join("gone").join("DSC00001.ARW");
        let item = recycled(bin.path(), &gone);
        let error = restore(&item, &gone).unwrap_err();
        assert_eq!(error.to_string(), "its folder is no longer there");
        assert!(item.exists());
    }

    #[test]
    fn restores_only_the_file_its_record_names() {
        let (dir, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = dir.path().join("DSC00001.ARW");
        // Restored and deleted again, a file of the same name has another $R name; this one
        // names another file.
        let item = recycled(bin.path(), &dir.path().join("DSC00002.ARW"));

        let error = restore(&item, &path).unwrap_err();

        assert_eq!(error.to_string(), NOT_IN_BIN);
        assert!(!path.exists());
        // Nor a file that isn't one of the Recycle Bin's.
        let stray = bin.path().join("DSC00001.ARW");
        write(&stray);
        assert_eq!(restore(&stray, &path).unwrap_err().to_string(), NOT_IN_BIN);
    }

    /// Run on its own: `cargo test -p imangoe-core --lib delete -- --ignored`. It sends two small
    /// files to the Recycle Bin and puts them back, leaving it as it was.
    #[cfg(windows)]
    #[test]
    #[ignore = "uses the real Recycle Bin"]
    fn recycles_a_file_and_puts_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("imangoe recycle test.txt");
        write(&file);

        let outcomes = recycle(&[file.clone(), dir.path().join("missing.txt")]);

        let item = match outcomes.as_slice() {
            [Outcome::Recycled { bin: Some(item) }, Outcome::Missing] => item.clone(),
            other => panic!("{other:?}"),
        };
        assert!(!file.exists());
        let name = item.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("$R"), "{}", item.display());
        let info = fs::read(info_file(&item).unwrap()).unwrap();
        assert!(fileops::same_path(&original_path(&info).unwrap(), &file));
        // Another file of its name meanwhile: it stays in the Recycle Bin until that's gone.
        fs::write(&file, "another").unwrap();
        let error = restore(&item, &file).unwrap_err();
        assert_eq!(error.to_string(), "a file of that name is there now");
        fs::remove_file(&file).unwrap();

        restore(&item, &file).unwrap();

        assert_eq!(fs::read_to_string(&file).unwrap(), "not a real photo");
        assert!(!item.exists());
        assert!(!info_file(&item).unwrap().exists());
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
