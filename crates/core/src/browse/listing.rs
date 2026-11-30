//! A folder's subfolders and the images the browser shows, or for the folder tree, every file.

use std::fs::{self, DirEntry, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};

use crate::format::ImageFormat;

/// A subfolder, image or other file in a listing.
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

    /// Whether the entry is a photo in one of the four formats, which the browser shows and
    /// decodes.
    pub fn is_image(&self) -> bool {
        matches!(self.kind, EntryKind::Image(_))
    }
}

/// Whether an entry is a folder, an image and which format, or another file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Folder,
    Image(ImageFormat),
    /// A file of another kind, which only a listing with [`ListOptions::all_files`] has.
    File,
}

impl EntryKind {
    /// The text the Type column shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Image(format) => format.label(),
            Self::File => "File",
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

/// How to list a folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListOptions {
    /// Also list hidden entries: names starting with a dot, and on Windows anything with the
    /// hidden attribute. Entries with the system attribute, which Windows protects, such as
    /// `$RECYCLE.BIN`, stay out either way, as they do in Explorer.
    pub show_hidden: bool,
    /// Also list the files that aren't images, as [`EntryKind::File`]: the folder tree shows
    /// every file, as a file explorer does.
    pub all_files: bool,
}

/// Whether Windows hides an entry from users.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) enum Visibility {
    Shown,
    /// The hidden attribute: shown on request.
    Hidden,
    /// The system attribute: never shown.
    System,
}

/// Lists the subfolders and supported images in `folder`, and with [`ListOptions::all_files`],
/// its other files too.
///
/// Hidden entries are left out unless `options` asks for them: see [`ListOptions`]. Links and
/// junctions are listed as what they point to, and broken ones are left out. Fails only when
/// `folder` itself can't be read; an entry that can't be read is counted in
/// [`Listing::unreadable`].
pub fn list_folder(folder: &Path, options: ListOptions) -> Result<Listing> {
    #[cfg(windows)]
    let _no_dialogs = super::windows::CriticalErrorDialogsOff::new();

    let reader =
        fs::read_dir(folder).with_context(|| format!("unable to read {}", folder.display()))?;
    let mut listing = Listing::default();
    for entry in reader {
        match entry.and_then(|entry| read_entry(&entry, options)) {
            Ok(Some(entry)) => listing.entries.push(entry),
            Ok(None) => {}
            Err(_) => listing.unreadable += 1,
        }
    }
    Ok(listing)
}

/// Reads one directory entry, or returns `None` for an entry the browser doesn't show.
fn read_entry(entry: &DirEntry, options: ListOptions) -> io::Result<Option<Entry>> {
    let file_name = entry.file_name();
    if !options.show_hidden && file_name.as_encoded_bytes().starts_with(b".") {
        return Ok(None);
    }
    let file_type = entry.file_type()?;
    let format = ImageFormat::from_path(Path::new(&file_name));
    // Leave out unsupported files before reading their metadata, which costs a system call per
    // file on Linux, unless every file is asked for.
    if file_type.is_file() && format.is_none() && !options.all_files {
        return Ok(None);
    }
    let mut metadata = entry.metadata()?;
    match visibility(&metadata) {
        Visibility::System => return Ok(None),
        Visibility::Hidden if !options.show_hidden => return Ok(None),
        Visibility::Hidden | Visibility::Shown => {}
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
            None if metadata.is_file() && options.all_files => EntryKind::File,
            _ => return Ok(None),
        }
    };
    let size = match kind {
        EntryKind::Folder => None,
        EntryKind::Image(_) | EntryKind::File => Some(metadata.len()),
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
fn visibility(metadata: &Metadata) -> Visibility {
    super::windows::visibility(metadata)
}

#[cfg(not(windows))]
fn visibility(_: &Metadata) -> Visibility {
    Visibility::Shown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lists a folder the way the browser does by default, without hidden entries.
    fn list(folder: &Path) -> Result<Listing> {
        list_folder(folder, ListOptions::default())
    }

    fn list_with_hidden(folder: &Path) -> Result<Listing> {
        let options = ListOptions {
            show_hidden: true,
            ..ListOptions::default()
        };
        list_folder(folder, options)
    }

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

        let listing = list(dir.path()).unwrap();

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
    fn lists_every_file_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["photo.jpg", "edit.psd", "notes.txt", ".hidden.txt"] {
            fs::write(dir.path().join(name), name).unwrap();
        }
        fs::create_dir(dir.path().join("Selects")).unwrap();
        let every_file = |show_hidden| {
            let options = ListOptions {
                show_hidden,
                all_files: true,
            };
            list_folder(dir.path(), options).unwrap()
        };

        assert_eq!(names(&list(dir.path()).unwrap()), ["Selects", "photo.jpg"]);
        let listing = every_file(false);
        assert_eq!(
            names(&listing),
            ["Selects", "edit.psd", "notes.txt", "photo.jpg"]
        );
        let psd = entry(&listing, "edit.psd");
        assert_eq!(psd.kind, EntryKind::File);
        assert_eq!(psd.size, Some("edit.psd".len() as u64));
        assert!(!psd.is_image() && !psd.is_folder());
        assert!(entry(&listing, "photo.jpg").is_image());
        assert_eq!(entry(&listing, "Selects").kind, EntryKind::Folder);
        // Hidden ones still only with hidden entries asked for.
        assert_eq!(
            names(&every_file(true)),
            [
                ".hidden.txt",
                "Selects",
                "edit.psd",
                "notes.txt",
                "photo.jpg"
            ]
        );
    }

    #[test]
    fn leaves_out_names_starting_with_a_dot() {
        let dir = tempfile::tempdir().unwrap();
        // `._` files are the metadata macOS writes next to each file on a camera card.
        for name in [".hidden.jpg", "._DSC00001.ARW", "shown.jpg"] {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        fs::create_dir(dir.path().join(".thumbnails")).unwrap();

        assert_eq!(names(&list(dir.path()).unwrap()), ["shown.jpg"]);
    }

    #[test]
    fn lists_names_starting_with_a_dot_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        for name in [".hidden.jpg", "shown.jpg"] {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        fs::create_dir(dir.path().join(".thumbnails")).unwrap();

        let listing = list_with_hidden(dir.path()).unwrap();

        assert_eq!(names(&listing), [".hidden.jpg", ".thumbnails", "shown.jpg"]);
    }

    #[test]
    fn fails_for_a_missing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");

        let error = list(&missing).unwrap_err();

        assert!(error.to_string().contains(&missing.display().to_string()));
    }

    #[test]
    fn fails_for_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("photo.jpg");
        fs::write(&file, "x").unwrap();

        assert!(list(&file).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn fails_for_a_folder_it_may_not_read() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

        let result = list(&locked);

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

        let result = list(&folder);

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

        let listing = list(&links).unwrap();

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

        assert_eq!(names(&list(dir.path()).unwrap()), ["shown.jpg"]);
        // Asking for hidden entries shows the hidden file, but system files stay out.
        assert_eq!(
            names(&list_with_hidden(dir.path()).unwrap()),
            ["hidden.jpg", "shown.jpg"]
        );
    }
}
