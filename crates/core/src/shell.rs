//! Windows' own windows for files: Explorer with files selected, the Properties window, and the
//! app Windows opens a kind of file with.
//!
//! The shell is asked for each from a thread of this module's own, kept from the first call for
//! as long as the app runs: the Properties window stays open in this process after the call, and
//! may still need the thread that asked for it. Elsewhere than on Windows there's none of them,
//! and each fails.

use std::path::{Path, PathBuf};

use anyhow::Result;
#[cfg(not(windows))]
use anyhow::bail;

#[cfg(windows)]
pub(crate) mod windows;

/// What opening a file does, as a double-click in Explorer would, for the app to say before it
/// asks Windows to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opener {
    /// It opens in the app Windows has for its kind of file, by the app's name.
    App(String),
    /// It's of a kind Windows knows, and opens as Windows has it, with no app it names: a
    /// shortcut, say, which opens what it points to.
    UnnamedApp,
    /// It's a program, or a script Windows runs as one: opening it runs it.
    Program,
    /// Windows has no app for its kind of file, so it asks which app to open it with.
    NoApp,
}

/// What opening the file at `path` would do, from its name and Windows' settings alone: which app
/// it opens in, or that it runs. A program is a file with one of the extensions Windows runs by
/// name, those `PATHEXT` lists. Returns once the shell has said, so call it off the UI thread.
pub fn opener(path: &Path) -> Result<Opener> {
    #[cfg(windows)]
    {
        windows::opener(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        bail!("opening files in their apps is only on Windows")
    }
}

/// Opens the file at `path` as a double-click in Explorer does: in the app Windows has for its
/// kind of file, running it if it's a program, and for a kind with none, once Windows has asked
/// which app to use. Returns once the shell has been asked, so call it off the UI thread. A file
/// that isn't there fails, naming it, and opens nothing. Once asked, the shell says itself what
/// goes wrong, in a window of its own, as it does for Explorer, so that isn't an error here, nor
/// is the user cancelling its question.
pub fn open(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        windows::open(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        bail!("opening files in their apps is only on Windows")
    }
}

/// Opens an Explorer window on `folder` with `items`, which are in it, selected. With no items,
/// it opens the folder alone. Returns once Explorer has been asked, so call it off the UI thread.
/// A folder or item that isn't there fails, naming it, and opens nothing.
pub fn show_in_explorer(folder: &Path, items: &[PathBuf]) -> Result<()> {
    #[cfg(windows)]
    {
        windows::show_in_explorer(folder, items)
    }
    #[cfg(not(windows))]
    {
        let _ = (folder, items);
        bail!("Explorer is only on Windows")
    }
}

/// Opens Windows' Properties window for `paths`: the one of a file or folder, or for several,
/// the one Explorer shows for them together. It stays open on its own after this returns, until
/// it's closed or the app quits. Several have to be in one folder. Returns once the shell has
/// been asked, so call it off the UI thread. A file that isn't there fails, naming it, and opens
/// nothing; no paths open nothing either.
pub fn show_properties(paths: &[PathBuf]) -> Result<()> {
    #[cfg(windows)]
    {
        windows::show_properties(paths)
    }
    #[cfg(not(windows))]
    {
        let _ = paths;
        bail!("the Properties window is only on Windows")
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use std::{fs, slice};

    use super::*;

    #[test]
    fn elsewhere_there_is_neither() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("DSC00001.ARW");
        fs::write(&photo, "not a real photo").unwrap();

        assert!(show_in_explorer(dir.path(), slice::from_ref(&photo)).is_err());
        assert!(show_in_explorer(dir.path(), &[]).is_err());
        assert!(show_properties(slice::from_ref(&photo)).is_err());
        assert!(show_properties(&[photo.clone(), dir.path().join("DSC00001.HIF")]).is_err());
        assert!(opener(&photo).is_err());
        assert!(open(&photo).is_err());
    }
}
