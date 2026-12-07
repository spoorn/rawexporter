//! What the app opens as it starts. Its command line can name a photo, as Explorer's Open with
//! gives one, a folder or a drive, or anything typed after `imangoe` in a terminal or the Run box:
//! the browser opens a folder there, and for a photo its folder, with the photo in the viewer once
//! that's listed. With nothing named, it opens the folder the settings say, and so it does with
//! something it can't open, which a notification says why.
//!
//! What's named is looked at before the window opens, as the folder the settings say is.
//!
//! The installer may have left a note too, `pin-to-taskbar`, as the user ticked Pin to the taskbar:
//! Windows takes the request to pin the app from the app alone, its window in front.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use imangoe_core::fileops::{self, Found};
use imangoe_core::format::ImageFormat;

use crate::destination;

/// What the browser opens as it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// A folder or a drive.
    Folder(PathBuf),
    /// A photo: its folder, then the photo in the viewer once that's listed, as for one
    /// double-clicked in the folder tree.
    Photo(PathBuf),
}

/// What the app opens as it starts, what its command line named that it can't open, and whether
/// it's to ask to be pinned to the taskbar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// What the browser opens: nothing, when the settings name no folder that's there.
    pub start: Option<Start>,
    /// What the command line named that can't be opened, which a notification says as the
    /// window opens.
    pub unopened: Option<Unopened>,
    /// The installer's note said to pin the app to the taskbar: the app asks Windows once
    /// Windows takes the request, its window in front.
    pub pin_to_taskbar: bool,
}

/// What the app was asked to open and can't, and why: what its command line names, or a photo its
/// folder doesn't list once that's listed, as one opened from Explorer that's hidden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unopened {
    pub path: PathBuf,
    pub why: Why,
}

/// Why the app can't open what it was asked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Nothing is there, though its drive is.
    NotThere,
    /// Its drive isn't there, as a card that's been taken out.
    NoDrive,
    /// A file, but not one of the photos the browser shows.
    NotAPhoto,
    /// A photo its folder doesn't list while hidden files are off: hidden, or with a name that
    /// starts with a dot.
    Hidden,
    /// A photo its folder doesn't list with hidden files on: Windows marks it as a system file.
    System,
}

impl Unopened {
    /// What the notification says, as `Couldn't open notes.txt`.
    pub fn title(&self) -> String {
        format!("Couldn't open {}", name_of(&self.path))
    }

    /// Why, as the notification says it under its title.
    pub fn detail(&self) -> String {
        match self.why {
            Why::NotThere => format!("{} isn't there", self.path.display()),
            Why::NoDrive => format!("{} isn't there", drive_of(&self.path).display()),
            Why::NotAPhoto => "It isn't an ARW, HEIF, JPEG or PNG photo".to_owned(),
            Why::Hidden => {
                "It's hidden: Show hidden files and folders, in Settings, shows it".to_owned()
            }
            Why::System => {
                "Windows marks it as a system file, which the app doesn't show".to_owned()
            }
        }
    }
}

/// What the app opens as it starts: what `argument`, the first on its command line, names, or
/// else the folder `usual` gives, the one the settings say, which is only looked at then. Of
/// several photos dropped on the app's shortcut, the first is the one named.
pub fn launch(argument: Option<OsString>, usual: impl FnOnce() -> Option<PathBuf>) -> Launch {
    let named = argument.and_then(path_of).map(|path| {
        let found = fileops::what_is_at(&path);
        to_open(path, found)
    });
    let unopened = match named {
        Some(Ok(start)) => {
            return Launch {
                start: Some(start),
                unopened: None,
                pin_to_taskbar: false,
            };
        }
        Some(Err(unopened)) => Some(unopened),
        None => None,
    };
    Launch {
        start: usual().map(Start::Folder),
        unopened,
        pin_to_taskbar: false,
    }
}

/// Where the installer leaves its note that the user ticked Pin to the taskbar:
/// `%LOCALAPPDATA%\imangoe\pin-to-taskbar`, an empty file.
pub fn pin_note() -> Option<PathBuf> {
    dirs::data_local_dir().map(|folder| folder.join("imangoe").join("pin-to-taskbar"))
}

/// Takes the note at `note`: whether it was there, removing it, so it's taken once, by one window
/// of the app alone.
pub fn take_note(note: &Path) -> bool {
    fs::remove_file(note).is_ok()
}

/// The full path `argument` names; `None` for an empty one. A path in quotes that ends in `\`, as
/// a drive is given, `"E:\"`, comes as `E:"`: the rules for a command line take `\"` for a quote
/// in the argument. A path can't hold a quote, so one at the end is that `\`. A relative path is
/// from the folder the app was started in, and a folder's path loses a `\` at its end, as the path
/// bar shows it.
fn path_of(argument: OsString) -> Option<PathBuf> {
    if argument.is_empty() {
        return None;
    }
    let mended = argument
        .to_str()
        .and_then(|text| text.strip_suffix('"'))
        .map(|text| PathBuf::from(format!("{text}\\")));
    let path = mended.unwrap_or_else(|| PathBuf::from(argument));
    Some(destination::full(&path).components().collect())
}

/// What to open for `path`, given what's there.
fn to_open(path: PathBuf, found: Found) -> Result<Start, Unopened> {
    let photo = ImageFormat::from_path(&path).is_some();
    let why = match found {
        Found::Folder => return Ok(Start::Folder(path)),
        Found::File if photo => return Ok(Start::Photo(path)),
        Found::File => Why::NotAPhoto,
        Found::Nothing | Found::FileAbove => Why::NotThere,
        Found::NoDrive => Why::NoDrive,
        // It couldn't be looked at, as on a card in a reader that isn't ready, or in a folder the
        // user may not read: the browser tries all the same, and says why it can't list the
        // folder, or the viewer why it can't show the photo.
        Found::Unknown if photo => return Ok(Start::Photo(path)),
        Found::Unknown => return Ok(Start::Folder(path)),
    };
    Err(Unopened { path, why })
}

/// The name of the file or folder at `path`, or for a drive, which has none, its path.
fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// The drive `path` is on, as `E:\`.
fn drive_of(path: &Path) -> &Path {
    path.ancestors().last().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// The folder the settings say, in these tests.
    fn usual() -> Option<PathBuf> {
        Some(PathBuf::from(r"C:\Usual"))
    }

    /// What the app opens with `argument` on its command line.
    fn launched(argument: &Path) -> Launch {
        launch(Some(argument.as_os_str().to_owned()), usual)
    }

    fn opens(start: Start) -> Launch {
        Launch {
            start: Some(start),
            unopened: None,
            pin_to_taskbar: false,
        }
    }

    /// The folder the settings say, saying why `path` can't be opened.
    fn refuses(path: &Path, why: Why) -> Launch {
        Launch {
            start: usual().map(Start::Folder),
            unopened: Some(Unopened {
                path: path.to_path_buf(),
                why,
            }),
            pin_to_taskbar: false,
        }
    }

    #[test]
    fn opens_the_folder_or_photo_named() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Selects")).unwrap();
        fs::create_dir(dir.path().join("Trip.jpg")).unwrap();
        fs::write(dir.path().join("DSC00001.ARW"), "raw").unwrap();

        let selects = dir.path().join("Selects");
        assert_eq!(launched(&selects), opens(Start::Folder(selects)));
        let raw = dir.path().join("DSC00001.ARW");
        assert_eq!(launched(&raw), opens(Start::Photo(raw)));
        // In another case, as typed in a terminal: Windows opens it all the same, and so does
        // the browser once the folder is listed.
        let typed = dir.path().join("dsc00001.arw");
        assert_eq!(launched(&typed), opens(Start::Photo(typed)));
        // A folder is a folder, whatever its name.
        let folder = dir.path().join("Trip.jpg");
        assert_eq!(launched(&folder), opens(Start::Folder(folder)));
    }

    #[test]
    fn opens_the_folder_the_settings_say_with_what_cannot_be_opened() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("notes.txt"), "a note").unwrap();

        let notes = dir.path().join("notes.txt");
        assert_eq!(launched(&notes), refuses(&notes, Why::NotAPhoto));
        let gone = dir.path().join("DSC00002.ARW");
        assert_eq!(launched(&gone), refuses(&gone, Why::NotThere));
        // Nor is its folder.
        let gone = dir.path().join("Selects").join("DSC00002.ARW");
        assert_eq!(launched(&gone), refuses(&gone, Why::NotThere));
    }

    #[test]
    fn opens_the_folder_the_settings_say_with_nothing_named() {
        let usually = Launch {
            start: usual().map(Start::Folder),
            unopened: None,
            pin_to_taskbar: false,
        };

        assert_eq!(launch(None, usual), usually);
        assert_eq!(launch(Some(OsString::new()), usual), usually);
        // With no folder the settings say that's there either, nothing.
        assert_eq!(
            launch(None, || None),
            Launch {
                start: None,
                unopened: None,
                pin_to_taskbar: false,
            }
        );
    }

    #[test]
    fn takes_the_installers_note_once() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("pin-to-taskbar");
        assert!(!take_note(&note));

        fs::write(&note, "").unwrap();

        assert!(take_note(&note));
        assert!(!note.exists());
        // As by another window of the app.
        assert!(!take_note(&note));
    }

    #[test]
    fn looks_at_the_folder_the_settings_say_only_when_it_is_opened() {
        let dir = tempfile::tempdir().unwrap();

        let launched = launch(Some(dir.path().as_os_str().to_owned()), || {
            panic!("the folder the settings say was looked at")
        });

        assert_eq!(launched, opens(Start::Folder(dir.path().to_path_buf())));
    }

    #[test]
    fn takes_the_path_as_windows_gives_it() {
        let path = |argument: &str| {
            path_of(OsString::from(argument)).map(|path| path.display().to_string())
        };
        let shown = |path: &str| Some(path.to_owned());

        // A drive in quotes, `"E:\"`, comes as `E:"`.
        assert_eq!(path(r#"E:""#), shown(r"E:\"));
        assert_eq!(path(r#"D:\Photos""#), shown(r"D:\Photos"));
        assert_eq!(path(r"D:\Photos\"), shown(r"D:\Photos"));
        assert_eq!(path("D:/Photos/Trip"), shown(r"D:\Photos\Trip"));
        assert_eq!(
            path(r"\\nas\photos\DSC00001.ARW"),
            shown(r"\\nas\photos\DSC00001.ARW")
        );
        // A relative path is from where the app was started.
        let started_in = std::env::current_dir().unwrap();
        let from_there = |path: &Path| Some(path.display().to_string());
        assert_eq!(
            path("DSC00001.ARW"),
            from_there(&started_in.join("DSC00001.ARW"))
        );
        assert_eq!(path(".."), from_there(started_in.parent().unwrap()));
        assert_eq!(path(""), None);
    }

    #[test]
    fn opens_what_cannot_be_looked_at_all_the_same() {
        let raw = PathBuf::from(r"E:\DCIM\100MSDCF\DSC00001.ARW");
        let folder = PathBuf::from(r"E:\DCIM\100MSDCF");

        assert_eq!(
            to_open(raw.clone(), Found::Unknown),
            Ok(Start::Photo(raw.clone()))
        );
        assert_eq!(
            to_open(folder.clone(), Found::Unknown),
            Ok(Start::Folder(folder))
        );
        // A file in the way of its folder, or a card taken out.
        let refused = |found| to_open(raw.clone(), found).map_err(|unopened| unopened.why);
        assert_eq!(refused(Found::FileAbove), Err(Why::NotThere));
        assert_eq!(refused(Found::NoDrive), Err(Why::NoDrive));
    }

    #[test]
    fn says_what_cannot_be_opened_and_why() {
        let said = |path: &str, why| {
            let unopened = Unopened {
                path: PathBuf::from(path),
                why,
            };
            format!("{}: {}", unopened.title(), unopened.detail())
        };

        assert_eq!(
            said(r"D:\Notes\notes.txt", Why::NotAPhoto),
            "Couldn't open notes.txt: It isn't an ARW, HEIF, JPEG or PNG photo"
        );
        assert_eq!(
            said(r"D:\Photos\DSC00002.ARW", Why::NotThere),
            r"Couldn't open DSC00002.ARW: D:\Photos\DSC00002.ARW isn't there"
        );
        assert_eq!(
            said(r"E:\DCIM\100MSDCF\DSC00001.ARW", Why::NoDrive),
            r"Couldn't open DSC00001.ARW: E:\ isn't there"
        );
        assert_eq!(
            said(r"Q:\", Why::NoDrive),
            r"Couldn't open Q:\: Q:\ isn't there"
        );
        assert_eq!(
            said(r"\\nas\photos\Trip", Why::NoDrive),
            r"Couldn't open Trip: \\nas\photos\ isn't there"
        );
    }
}
