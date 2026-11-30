//! What the app asks of Windows besides its window: the Recycle Bin, the clipboard's files, with
//! a picture of one, and Explorer's own windows. The app's are the system's. Tests have their own,
//! which touch nothing outside the test and remember what they were asked.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use imangoe_core::clipboard::{self, ClipboardFiles};
use imangoe_core::shell;

use crate::delete::{Bin, SystemBin};

/// Puts files on the clipboard, with a picture of one, and reads files from it.
pub trait Clipboard: Send + Sync {
    /// Puts `paths` on the clipboard as files, as Explorer's Copy does, or with `cut`, its Cut.
    /// With `picture`, one of them, a photo, a picture of it is promised too, for Paint and
    /// editors: it's made only when one asks. Returns the clipboard's sequence number after.
    fn copy_files(&self, paths: &[PathBuf], cut: bool, picture: Option<&Path>) -> Result<u32>;
    /// Makes a JPEG of each photo at `paths` to share, the camera's own for an ARW, one made of
    /// a HIF, a JPEG or PNG as it is, and puts those made on the clipboard as files. Gives what
    /// became of each, in order, or why they couldn't be put on the clipboard. Slow for a HIF, so
    /// call it off the UI thread.
    fn copy_as_jpeg(&self, paths: &[PathBuf]) -> Result<Vec<Result<PathBuf>>>;
    /// The files on the clipboard, if it holds any, and whether they were cut.
    fn files(&self) -> Result<Option<ClipboardFiles>>;
    /// Whether the clipboard holds files. Quick: it doesn't open the clipboard.
    fn has_files(&self) -> bool;
    /// A number that changes whenever anything is put on the clipboard.
    fn sequence(&self) -> u32;
    /// Empties the clipboard if it still holds `files`, as once files cut have been pasted.
    fn clear_files(&self, files: &ClipboardFiles) -> Result<()>;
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
    fn copy_files(&self, paths: &[PathBuf], cut: bool, picture: Option<&Path>) -> Result<u32> {
        clipboard::put_files(paths, cut, picture)
    }

    fn copy_as_jpeg(&self, paths: &[PathBuf]) -> Result<Vec<Result<PathBuf>>> {
        let made = clipboard::jpegs_for(paths, &clipboard::temp_folder());
        let jpegs: Vec<PathBuf> = made
            .iter()
            .filter_map(|made| made.as_ref().ok())
            .cloned()
            .collect();
        if !jpegs.is_empty() {
            clipboard::put_files(&jpegs, false, None)?;
        }
        Ok(made)
    }

    fn files(&self) -> Result<Option<ClipboardFiles>> {
        clipboard::files()
    }

    fn has_files(&self) -> bool {
        clipboard::has_files()
    }

    fn sequence(&self) -> u32 {
        clipboard::sequence_number()
    }

    fn clear_files(&self, files: &ClipboardFiles) -> Result<()> {
        clipboard::clear_files(files)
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
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A clipboard for tests: it holds files as the system's would, with the photo whose picture
    /// was promised, and remembers the photos asked for as JPEGs, which it gives as they are.
    #[derive(Default)]
    pub struct TestClipboard {
        files: Mutex<Option<ClipboardFiles>>,
        picture: Mutex<Option<PathBuf>>,
        as_jpeg: Mutex<Vec<PathBuf>>,
        sequence: AtomicU32,
        failing: Mutex<Vec<(PathBuf, String)>>,
    }

    impl TestClipboard {
        pub fn new() -> Arc<Self> {
            Arc::new(Self::default())
        }

        /// The files on the clipboard now.
        pub fn held(&self) -> Option<ClipboardFiles> {
            self.files.lock().unwrap().clone()
        }

        /// The photo whose picture goes with the files on the clipboard, if one does.
        pub fn picture(&self) -> Option<PathBuf> {
            self.picture.lock().unwrap().clone()
        }

        /// The photos asked for as JPEGs, in order.
        pub fn as_jpeg(&self) -> Vec<PathBuf> {
            self.as_jpeg.lock().unwrap().clone()
        }

        /// Puts files on the clipboard as another program would, Explorer's Copy or with `cut`
        /// its Cut.
        pub fn put_from_elsewhere(&self, paths: &[PathBuf], cut: bool) {
            self.hold(Some(ClipboardFiles {
                paths: paths.to_vec(),
                cut,
            }));
        }

        /// From now on, no JPEG can be made of the photo at `path`, for `reason`.
        pub fn fail(&self, path: &Path, reason: &str) {
            let mut failing = self.failing.lock().unwrap();
            failing.push((path.to_path_buf(), reason.to_owned()));
        }

        fn hold(&self, files: Option<ClipboardFiles>) -> u32 {
            *self.files.lock().unwrap() = files;
            *self.picture.lock().unwrap() = None;
            self.sequence.fetch_add(1, Ordering::Relaxed) + 1
        }
    }

    impl Clipboard for TestClipboard {
        fn copy_files(&self, paths: &[PathBuf], cut: bool, picture: Option<&Path>) -> Result<u32> {
            let sequence = self.hold(Some(ClipboardFiles {
                paths: paths.to_vec(),
                cut,
            }));
            *self.picture.lock().unwrap() = picture.map(Path::to_path_buf);
            Ok(sequence)
        }

        fn copy_as_jpeg(&self, paths: &[PathBuf]) -> Result<Vec<Result<PathBuf>>> {
            self.as_jpeg.lock().unwrap().extend(paths.iter().cloned());
            let failing = self.failing.lock().unwrap().clone();
            let made: Vec<Result<PathBuf>> = paths
                .iter()
                .map(
                    |path| match failing.iter().find(|(failing, _)| failing == path) {
                        Some((_, reason)) => Err(anyhow::anyhow!("{reason}")),
                        None => Ok(path.clone()),
                    },
                )
                .collect();
            let jpegs: Vec<PathBuf> = made
                .iter()
                .filter_map(|made| made.as_ref().ok())
                .cloned()
                .collect();
            if !jpegs.is_empty() {
                self.hold(Some(ClipboardFiles {
                    paths: jpegs,
                    cut: false,
                }));
            }
            Ok(made)
        }

        fn files(&self) -> Result<Option<ClipboardFiles>> {
            Ok(self.held())
        }

        fn has_files(&self) -> bool {
            self.files.lock().unwrap().is_some()
        }

        fn sequence(&self) -> u32 {
            self.sequence.load(Ordering::Relaxed)
        }

        fn clear_files(&self, files: &ClipboardFiles) -> Result<()> {
            if self.held().as_ref() == Some(files) {
                self.hold(None);
            }
            Ok(())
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
