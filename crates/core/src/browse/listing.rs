//! A folder's subfolders and the images the browser shows.

use std::fs::{self, DirEntry, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};

use crate::format::ImageFormat;

/// A subfolder or image in a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The full path, exactly as the file system returned it. Use it to open the entry.
    pub path: PathBuf,
    /// The file name, for showing and sorting. Anything in it that isn't valid Unicode is
    /// replaced, so it can differ from the name in `path`.
    pub name: String,
    pub kind: EntryKind,
    /// The size in bytes; `None` for folders.
    pub size: Option<u64>,
    /// When the entry last changed, if the file system says.
    pub modified: Option<SystemTime>,
}

impl Entry {
    pub fn is_folder(&self) -> bool {
        self.kind == EntryKind::Folder
    }
}

/// Whether an entry is a folder or an image, and which format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Folder,
    Image(ImageFormat),
}

impl EntryKind {
    /// The text the Type column shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Image(format) => format.label(),
        }
    }
}

/// A folder's contents, in no particular order. Sort them with
/// [`sort_entries`](super::sort_entries).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// How many entries were left out because they couldn't be read, such as files the user has
    /// no permission to examine.
    pub unreadable: usize,
}

/// Lists the subfolders and supported images in `folder`.
///
/// Hidden entries are left out: names starting with a dot everywhere, and on Windows anything
/// with the hidden or system attribute, such as `$RECYCLE.BIN`. Links and junctions are listed as
/// what they point to, and broken ones are left out. Fails only when `folder` itself can't be
/// read; an entry that can't be read is counted in [`Listing::unreadable`].
pub fn list_folder(folder: &Path) -> Result<Listing> {
    #[cfg(windows)]
    let _no_dialogs = super::windows::CriticalErrorDialogsOff::new();

    let reader =
        fs::read_dir(folder).with_context(|| format!("unable to read {}", folder.display()))?;
    let mut listing = Listing::default();
    for entry in reader {
        match entry.and_then(|entry| read_entry(&entry)) {
            Ok(Some(entry)) => listing.entries.push(entry),
            Ok(None) => {}
            Err(_) => listing.unreadable += 1,
        }
    }
    Ok(listing)
}

/// Reads one directory entry, or returns `None` for an entry the browser doesn't show.
fn read_entry(entry: &DirEntry) -> io::Result<Option<Entry>> {
    let file_name = entry.file_name();
    if file_name.as_encoded_bytes().starts_with(b".") {
        return Ok(None);
    }
    let file_type = entry.file_type()?;
    let format = ImageFormat::from_path(Path::new(&file_name));
    // Leave out unsupported files before reading their metadata, which costs a system call per
    // file on Linux.
    if file_type.is_file() && format.is_none() {
        return Ok(None);
    }
    let mut metadata = entry.metadata()?;
    if is_hidden(&metadata) {
        return Ok(None);
    }
    let path = entry.path();
    if file_type.is_symlink() {
        match fs::metadata(&path) {
            Ok(target) => metadata = target,
            Err(_) => return Ok(None),
        }
    }

    let kind = if metadata.is_dir() {
        EntryKind::Folder
    } else {
        match format {
            Some(format) if metadata.is_file() => EntryKind::Image(format),
            _ => return Ok(None),
        }
    };
    let size = match kind {
        EntryKind::Folder => None,
        EntryKind::Image(_) => Some(metadata.len()),
    };
    Ok(Some(Entry {
        name: file_name.to_string_lossy().into_owned(),
        kind,
        size,
        modified: metadata.modified().ok(),
        path,
    }))
}

#[cfg(windows)]
fn is_hidden(metadata: &Metadata) -> bool {
    super::windows::is_hidden_or_system(metadata)
}

#[cfg(not(windows))]
fn is_hidden(_: &Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names in a listing, in byte order.
    fn names(listing: &Listing) -> Vec<&str> {
        let mut names: Vec<&str> = listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        names.sort_unstable();
        names
    }

    fn entry<'a>(listing: &'a Listing, name: &str) -> &'a Entry {
        listing
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("{name} is not in the listing"))
    }

    #[test]
    fn lists_folders_and_supported_images() {
        let dir = tempfile::tempdir().unwrap();
        let files = [
            "DSC00001.ARW",
            "DSC00001.HIF",
            "IMG_0001.JPG",
            "photo.jpeg",
            "screenshot.png",
            "phone.heic",
            "export.heif",
            "notes.txt",
            "C0001.MP4",
            "README",
        ];
        for name in files {
            fs::write(dir.path().join(name), name).unwrap();
        }
        fs::create_dir(dir.path().join("Selects")).unwrap();

        let listing = list_folder(dir.path()).unwrap();

        assert_eq!(
            names(&listing),
            [
                "DSC00001.ARW",
                "DSC00001.HIF",
                "IMG_0001.JPG",
                "Selects",
                "export.heif",
                "phone.heic",
                "photo.jpeg",
                "screenshot.png",
            ]
        );
        assert_eq!(listing.unreadable, 0);

        let arw = entry(&listing, "DSC00001.ARW");
        assert_eq!(arw.path, dir.path().join("DSC00001.ARW"));
        assert_eq!(arw.kind, EntryKind::Image(ImageFormat::Arw));
        assert_eq!(arw.size, Some("DSC00001.ARW".len() as u64));
        assert!(arw.modified.is_some());
        assert_eq!(
            entry(&listing, "DSC00001.HIF").kind,
            EntryKind::Image(ImageFormat::Heif)
        );
        assert_eq!(
            entry(&listing, "photo.jpeg").kind,
            EntryKind::Image(ImageFormat::Jpeg)
        );
        assert_eq!(
            entry(&listing, "screenshot.png").kind,
            EntryKind::Image(ImageFormat::Png)
        );

        let folder = entry(&listing, "Selects");
        assert_eq!(folder.kind, EntryKind::Folder);
        assert_eq!(folder.size, None);
    }

    #[test]
    fn leaves_out_names_starting_with_a_dot() {
        let dir = tempfile::tempdir().unwrap();
        // `._` files are the metadata macOS writes next to each file on a camera card.
        for name in [".hidden.jpg", "._DSC00001.ARW", "shown.jpg"] {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        fs::create_dir(dir.path().join(".thumbnails")).unwrap();

        assert_eq!(names(&list_folder(dir.path()).unwrap()), ["shown.jpg"]);
    }

    #[test]
    fn fails_for_a_missing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");

        let error = list_folder(&missing).unwrap_err();

        assert!(error.to_string().contains(&missing.display().to_string()));
    }

    #[test]
    fn fails_for_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("photo.jpg");
        fs::write(&file, "x").unwrap();

        assert!(list_folder(&file).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn fails_for_a_folder_it_may_not_read() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

        let result = list_folder(&locked);

        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn counts_entries_it_cannot_examine() {
        use std::os::unix::fs::PermissionsExt;

        // Without execute permission on a folder, its names can be read but not its files'
        // metadata.
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("names-only");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("photo.jpg"), "x").unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o444)).unwrap();

        let result = list_folder(&folder);

        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        let listing = result.unwrap();
        assert!(listing.entries.is_empty());
        assert_eq!(listing.unreadable, 1);
    }

    #[cfg(unix)]
    #[test]
    fn lists_links_as_what_they_point_to() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("2026")).unwrap();
        fs::write(dir.path().join("photo.jpg"), "jpeg").unwrap();
        let links = dir.path().join("links");
        fs::create_dir(&links).unwrap();
        symlink(dir.path().join("2026"), links.join("Latest")).unwrap();
        symlink(dir.path().join("photo.jpg"), links.join("cover.jpg")).unwrap();
        symlink(dir.path().join("gone.jpg"), links.join("broken.jpg")).unwrap();

        let listing = list_folder(&links).unwrap();

        assert_eq!(names(&listing), ["Latest", "cover.jpg"]);
        assert_eq!(entry(&listing, "Latest").kind, EntryKind::Folder);
        assert_eq!(entry(&listing, "cover.jpg").size, Some(4));
    }

    #[cfg(windows)]
    #[test]
    fn leaves_out_hidden_and_system_files() {
        use std::os::windows::fs::OpenOptionsExt;

        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM,
        };

        let dir = tempfile::tempdir().unwrap();
        let files = [
            ("hidden.jpg", FILE_ATTRIBUTE_HIDDEN),
            ("system.jpg", FILE_ATTRIBUTE_SYSTEM),
            ("shown.jpg", 0),
        ];
        for (name, attributes) in files {
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .attributes(attributes)
                .open(dir.path().join(name))
                .unwrap();
        }

        assert_eq!(names(&list_folder(dir.path()).unwrap()), ["shown.jpg"]);
    }
}
