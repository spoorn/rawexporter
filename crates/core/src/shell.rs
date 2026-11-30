//! Windows' own windows for files: Explorer with files selected, and the Properties window.
//!
//! The shell is asked for both from a thread of this module's own, kept from the first call for
//! as long as the app runs: the Properties window stays open in this process after the call, and
//! may still need the thread that asked for it. Elsewhere than on Windows there's neither, and
//! both fail.

use std::path::{Path, PathBuf};

use anyhow::Result;
#[cfg(not(windows))]
use anyhow::bail;

#[cfg(windows)]
mod windows;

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
        assert!(show_properties(&[photo, dir.path().join("DSC00001.HIF")]).is_err());
    }
}
