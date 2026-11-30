//! What the app asks of Windows besides its window: the Recycle Bin, a picture on the clipboard,
//! and Explorer's own windows. The app's are the system's. Tests have their own, which touch
//! nothing outside the test and remember what they were asked.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use imangoe_core::{clipboard, shell};

use crate::delete::{Bin, SystemBin};

/// Puts photos on the clipboard as pictures.
pub trait Clipboard: Send + Sync {
    /// Decodes the photo at `path` and puts it on the clipboard, returning its size the right way
    /// up. Slow for a full-size photo, so call it off the UI thread.
    fn copy_image(&self, path: &Path) -> Result<(u32, u32)>;
}

/// Opens Windows' own windows for files.
pub trait Shell: Send + Sync {
    /// Opens Explorer on `folder` with `items` selected, or on the folder alone.
    fn show_in_explorer(&self, folder: &Path, items: &[PathBuf]) -> Result<()>;
    /// Opens the Properties window for `paths`.
    fn show_properties(&self, paths: &[PathBuf]) -> Result<()>;
}

/// The clipboard and Explorer of the system.
pub struct SystemClipboard;

impl Clipboard for SystemClipboard {
    fn copy_image(&self, path: &Path) -> Result<(u32, u32)> {
        let picture = clipboard::picture(path)?;
        clipboard::put(&picture)?;
        Ok((picture.width, picture.height))
    }
}

pub struct SystemShell;

impl Shell for SystemShell {
    fn show_in_explorer(&self, folder: &Path, items: &[PathBuf]) -> Result<()> {
        shell::show_in_explorer(folder, items)
    }

    fn show_properties(&self, paths: &[PathBuf]) -> Result<()> {
        shell::show_properties(paths)
    }
}

/// Everything the browser asks of the system.
#[derive(Clone)]
pub struct System {
    pub bin: Arc<dyn Bin>,
    pub clipboard: Arc<dyn Clipboard>,
    pub shell: Arc<dyn Shell>,
}

impl System {
    /// The system's own.
    pub fn real() -> Self {
        Self {
            bin: Arc::new(SystemBin),
            clipboard: Arc::new(SystemClipboard),
            shell: Arc::new(SystemShell),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::sync::Mutex;

    use anyhow::bail;

    use super::*;

    /// A clipboard that remembers the photos put on it, and says each is 30x20.
    #[derive(Default)]
    pub struct TestClipboard {
        copied: Mutex<Vec<PathBuf>>,
        failing: Mutex<Option<String>>,
    }

    impl TestClipboard {
        pub fn new() -> Arc<Self> {
            Arc::new(Self::default())
        }

        /// The photos copied, in order.
        pub fn copied(&self) -> Vec<PathBuf> {
            self.copied.lock().unwrap().clone()
        }

        /// From now on, copying fails for `reason`.
        pub fn fail(&self, reason: &str) {
            *self.failing.lock().unwrap() = Some(reason.to_owned());
        }
    }

    impl Clipboard for TestClipboard {
        fn copy_image(&self, path: &Path) -> Result<(u32, u32)> {
            if let Some(reason) = self.failing.lock().unwrap().clone() {
                bail!("{reason}");
            }
            self.copied.lock().unwrap().push(path.to_path_buf());
            Ok((30, 20))
        }
    }

    /// What a test's Explorer was asked to show.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Shown {
        Explorer(PathBuf, Vec<PathBuf>),
        Properties(Vec<PathBuf>),
    }

    /// Explorer for tests: it opens nothing, and remembers what it was asked.
    #[derive(Default)]
    pub struct TestShell {
        shown: Mutex<Vec<Shown>>,
    }

    impl TestShell {
        pub fn new() -> Arc<Self> {
            Arc::new(Self::default())
        }

        pub fn shown(&self) -> Vec<Shown> {
            self.shown.lock().unwrap().clone()
        }
    }

    impl Shell for TestShell {
        fn show_in_explorer(&self, folder: &Path, items: &[PathBuf]) -> Result<()> {
            let shown = Shown::Explorer(folder.to_path_buf(), items.to_vec());
            self.shown.lock().unwrap().push(shown);
            Ok(())
        }

        fn show_properties(&self, paths: &[PathBuf]) -> Result<()> {
            let shown = Shown::Properties(paths.to_vec());
            self.shown.lock().unwrap().push(shown);
            Ok(())
        }
    }
}
