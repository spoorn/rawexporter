//! What the app asks of Windows besides its window: the Recycle Bin, the clipboard's files, with
//! a picture of one, Explorer's own windows, the apps that open files, dragging files out of the
//! window, and pinning the app to the taskbar; and the fills Removes are made with, LaMa's model
//! among them. The app's are the system's. Tests have their own, which touch nothing outside the
//! test and remember what they were asked.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use anyhow::Result;
use imangoe_core::clipboard::{self, ClipboardFiles, Shared};
use imangoe_core::dragdrop::{self, DragRequest, Ended};
use imangoe_core::grade::Edit;
use imangoe_core::retouch::{Engines, Patches};
use imangoe_core::shell::{self, Opener};
use imangoe_core::taskbar::{self, Pinning};

use crate::delete::{Bin, SystemBin};

/// Puts files on the clipboard, with a picture of one, and reads files from it.
pub trait Clipboard: Send + Sync {
    /// Puts `paths` on the clipboard as files, as Explorer's Copy does, or with `cut`, its Cut.
    /// With `picture`, one of them, a photo, a picture of it is promised too, for Paint and
    /// editors: it's made only when one asks. Returns the clipboard's sequence number after.
    fn copy_files(&self, paths: &[PathBuf], cut: bool, picture: Option<&Path>) -> Result<u32>;
    /// Starts on a JPEG to share of each photo at `paths`, for Copy as JPEG to put on the
    /// clipboard as files: it makes room for them first, so call it off the UI thread.
    fn jpegs(&self, paths: &[PathBuf]) -> Box<dyn Jpegs>;
    /// A JPEG to share of the photo at `path` as `edit` grades it, named as `DSC00273 edit.jpg`,
    /// for edit mode's Copy, its Removes' patches as `patches` keeps them or filled then, by the
    /// fill `engines` gives for each. It grades the whole photo, a second or more, so call it off
    /// the UI thread.
    fn edited_jpeg(
        &self,
        path: &Path,
        edit: &Edit,
        patches: &Patches,
        engines: &Engines,
    ) -> Result<PathBuf>;
    /// The files on the clipboard, if it holds any, and whether they were cut.
    fn files(&self) -> Result<Option<ClipboardFiles>>;
    /// Whether the clipboard holds files. Quick: it doesn't open the clipboard.
    fn has_files(&self) -> bool;
    /// A number that changes whenever anything is put on the clipboard.
    fn sequence(&self) -> u32;
    /// Empties the clipboard if it still holds `files`, as once files cut have been pasted.
    fn clear_files(&self, files: &ClipboardFiles) -> Result<()>;
}

/// The JPEGs Copy as JPEG makes of a few photos, one at a time.
pub trait Jpegs: Send {
    /// The JPEG to share of the photo at `path`, one of those it was started on, with what it's
    /// made of: one made of a HIF, or of the HIF of an ARW's shot beside it, else the camera's
    /// own for an ARW, and a JPEG or PNG as it is. An ARW and the HIF of its shot get the same.
    /// Slow for a HIF, so call it off the UI thread.
    fn make(&mut self, path: &Path) -> Result<Shared>;
}

impl Jpegs for clipboard::JpegBatch {
    fn make(&mut self, path: &Path) -> Result<Shared> {
        clipboard::JpegBatch::make(self, path)
    }
}

/// Opens Windows' own windows for files, and files in their apps.
pub trait Shell: Send + Sync {
    /// Opens Explorer on `folder` with `items` selected, or on the folder alone.
    fn show_in_explorer(&self, folder: &Path, items: &[PathBuf]) -> Result<()>;
    /// Opens the Properties window for `paths`.
    fn show_properties(&self, paths: &[PathBuf]) -> Result<()>;
    /// What opening the file at `path` would do, for the dialog that asks first.
    fn opener(&self, path: &Path) -> Result<Opener>;
    /// Opens the file at `path` in the app Windows has for it, as a double-click in Explorer does.
    fn open(&self, path: &Path) -> Result<()>;
}

/// Drags files out of the window, for another program to take.
pub trait Drag: Send + Sync {
    /// Starts dragging the files of `request` out of its window: Windows takes the mouse until
    /// they're dropped, from the UI thread's next message. `ended` is called on the UI thread once
    /// the program they were dropped on is done with them. Call it on the UI thread.
    fn start(&self, request: DragRequest, ended: Ended) -> Result<()>;
}

/// Whether the app is pinned to the taskbar once the user has answered Windows' question.
pub type PinAnswer = Pin<Box<dyn Future<Output = Result<bool>> + Send>>;

/// Pins the app to the taskbar, as Windows lets an app ask the user to.
pub trait Taskbar: Send + Sync {
    /// Whether the app can ask to be pinned, and whether it is. Asks the shell, so call it off the
    /// UI thread.
    fn pinning(&self) -> Pinning;
    /// Asks Windows to pin the app, which asks the user first, and gives the answer to wait for.
    /// Call it on the UI thread, with the window in front: Windows takes the request from there.
    fn request_pin(&self) -> Result<PinAnswer>;
}

/// The clipboard and Explorer of the system.
pub struct SystemClipboard;

impl Clipboard for SystemClipboard {
    fn copy_files(&self, paths: &[PathBuf], cut: bool, picture: Option<&Path>) -> Result<u32> {
        clipboard::put_files(paths, cut, picture)
    }

    fn jpegs(&self, paths: &[PathBuf]) -> Box<dyn Jpegs> {
        Box::new(clipboard::JpegBatch::new(paths, &clipboard::temp_folder()))
    }

    fn edited_jpeg(
        &self,
        path: &Path,
        edit: &Edit,
        patches: &Patches,
        engines: &Engines,
    ) -> Result<PathBuf> {
        let folder = clipboard::temp_folder();
        clipboard::edited_jpeg_for(path, edit, &folder, Some(patches), engines)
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

    fn opener(&self, path: &Path) -> Result<Opener> {
        shell::opener(path)
    }

    fn open(&self, path: &Path) -> Result<()> {
        shell::open(path)
    }
}

pub struct SystemDrag;

impl Drag for SystemDrag {
    fn start(&self, request: DragRequest, ended: Ended) -> Result<()> {
        dragdrop::start_drag(request, ended)
    }
}

pub struct SystemTaskbar;

impl Taskbar for SystemTaskbar {
    fn pinning(&self) -> Pinning {
        taskbar::pinning()
    }

    fn request_pin(&self) -> Result<PinAnswer> {
        Ok(Box::pin(taskbar::request_pin()?))
    }
}

/// Everything the browser asks of the system.
#[derive(Clone)]
pub struct System {
    pub bin: Arc<dyn Bin>,
    pub clipboard: Arc<dyn Clipboard>,
    pub shell: Arc<dyn Shell>,
    pub drag: Arc<dyn Drag>,
    pub taskbar: Arc<dyn Taskbar>,
    /// The fills Removes are made with: the fill built in, and LaMa from its model.
    pub engines: Arc<Engines>,
}

impl System {
    /// The system's own, with LaMa's model where [`lama_model`] says.
    pub fn real() -> Self {
        Self {
            bin: Arc::new(SystemBin),
            clipboard: Arc::new(SystemClipboard),
            shell: Arc::new(SystemShell),
            drag: Arc::new(SystemDrag),
            taskbar: Arc::new(SystemTaskbar),
            engines: Arc::new(Engines::with_lama_file(lama_model())),
        }
    }
}

/// The folder LaMa's model is in, and its file there.
const MODELS: &str = "models";
const LAMA_MODEL: &str = "lama_fp16.onnx";

/// Where LaMa's model is: `models\lama_fp16.onnx` beside the executable, as the installer puts it;
/// or for a build run from the repository's `target` folder, as `just dev` and `just release`
/// run, the repository's `models`, where `just models` puts it. Where neither has it, beside the
/// executable, which says where it isn't.
pub fn lama_model() -> PathBuf {
    let exe = std::env::current_exe().ok();
    let beside = exe
        .as_deref()
        .and_then(Path::parent)
        .map(|folder| folder.join(MODELS).join(LAMA_MODEL));
    if let Some(beside) = beside.as_ref().filter(|path| path.is_file()) {
        return beside.clone();
    }
    // `crates/app`'s folder, two up from which is the repository.
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent);
    if let (Some(repository), Some(exe)) = (repository, &exe)
        && exe.starts_with(repository.join("target"))
    {
        return repository.join(MODELS).join(LAMA_MODEL);
    }
    beside.unwrap_or_else(|| Path::new(MODELS).join(LAMA_MODEL))
}

#[cfg(test)]
pub mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    use imangoe_core::dragdrop::DragEnd;
    use imangoe_core::retouch::fill::Inpaint;

    use super::*;

    /// Dragging for tests: it takes no mouse, and remembers what it was asked to drag, until a
    /// test ends the drag as the program the files were dropped on would.
    #[derive(Default)]
    pub struct TestDrag {
        started: Mutex<Vec<Dragged>>,
        ended: Mutex<Option<Ended>>,
    }

    /// What a [`TestDrag`] was asked to drag.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Dragged {
        pub paths: Vec<PathBuf>,
        /// The picture under the pointer's size, if it has one.
        pub picture: Option<(u32, u32)>,
    }

    impl TestDrag {
        pub fn new() -> Arc<Self> {
            Arc::new(Self::default())
        }

        /// What it was asked to drag, in order.
        pub fn started(&self) -> Vec<Dragged> {
            self.started.lock().unwrap().clone()
        }

        /// Ends the drag under way as `end` says, as the program the files were dropped on does
        /// once it's done with them.
        pub fn end(&self, end: Result<DragEnd, String>) {
            if let Some(ended) = self.ended.lock().unwrap().take() {
                ended(end);
            }
        }
    }

    impl Drag for TestDrag {
        fn start(&self, request: DragRequest, ended: Ended) -> Result<()> {
            self.started.lock().unwrap().push(Dragged {
                paths: request.paths,
                picture: request.picture.map(|picture| picture.dimensions()),
            });
            *self.ended.lock().unwrap() = Some(ended);
            Ok(())
        }
    }

    /// A clipboard for tests: it holds files as the system's would, with the photo whose picture
    /// was promised, and remembers the photos asked for as JPEGs, which it gives as they are, or
    /// as a test says.
    #[derive(Default)]
    pub struct TestClipboard {
        files: Mutex<Option<ClipboardFiles>>,
        picture: Mutex<Option<PathBuf>>,
        as_jpeg: Arc<Mutex<Vec<PathBuf>>>,
        edited: Mutex<Vec<(PathBuf, Edit)>>,
        sequence: AtomicU32,
        failing: Mutex<Vec<(PathBuf, String)>>,
        shared: Mutex<Vec<(PathBuf, Shared)>>,
    }

    /// The JPEGs a [`TestClipboard`] makes: the photos themselves, but for those it can't make
    /// and those a test gave JPEGs of their own.
    struct TestJpegs {
        asked: Arc<Mutex<Vec<PathBuf>>>,
        failing: Vec<(PathBuf, String)>,
        shared: Vec<(PathBuf, Shared)>,
    }

    impl Jpegs for TestJpegs {
        fn make(&mut self, path: &Path) -> Result<Shared> {
            self.asked.lock().unwrap().push(path.to_path_buf());
            if let Some((_, reason)) = self.failing.iter().find(|(failing, _)| failing == path) {
                anyhow::bail!("{reason}");
            }
            let given = self.shared.iter().find(|(photo, _)| photo == path);
            Ok(given.map_or_else(
                || Shared {
                    jpeg: path.to_path_buf(),
                    made_of: clipboard::MadeOf::Photo,
                },
                |(_, shared)| shared.clone(),
            ))
        }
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

        /// The photos asked for as JPEGs of an edit, with the edit, in order.
        pub fn edited(&self) -> Vec<(PathBuf, Edit)> {
            self.edited.lock().unwrap().clone()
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

        /// From now on, the JPEG of the photo at `path` is `shared`, as one made of the HIF of
        /// an ARW's shot is.
        pub fn share_as(&self, path: &Path, shared: Shared) {
            let mut given = self.shared.lock().unwrap();
            given.push((path.to_path_buf(), shared));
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

        fn jpegs(&self, _: &[PathBuf]) -> Box<dyn Jpegs> {
            Box::new(TestJpegs {
                asked: self.as_jpeg.clone(),
                failing: self.failing.lock().unwrap().clone(),
                shared: self.shared.lock().unwrap().clone(),
            })
        }

        /// Makes no file: it gives the name the JPEG would have, beside the photo.
        fn edited_jpeg(
            &self,
            path: &Path,
            edit: &Edit,
            _: &Patches,
            _: &Engines,
        ) -> Result<PathBuf> {
            let edited = (path.to_path_buf(), edit.clone());
            self.edited.lock().unwrap().push(edited);
            if let Some((_, reason)) = self
                .failing
                .lock()
                .unwrap()
                .iter()
                .find(|(failing, _)| failing == path)
            {
                anyhow::bail!("{reason}");
            }
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            Ok(path.with_file_name(format!("{stem} edit.jpg")))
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

    /// What a test's Explorer was asked to show, or to open.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Shown {
        Explorer(PathBuf, Vec<PathBuf>),
        Properties(Vec<PathBuf>),
        /// A file opened in its app.
        Opened(PathBuf),
    }

    /// Explorer for tests: it opens nothing, and remembers what it was asked. Files have no app,
    /// but for the kinds a test gives one.
    #[derive(Default)]
    pub struct TestShell {
        shown: Mutex<Vec<Shown>>,
        openers: Mutex<Vec<(String, Opener)>>,
    }

    impl TestShell {
        pub fn new() -> Arc<Self> {
            Arc::new(Self::default())
        }

        pub fn shown(&self) -> Vec<Shown> {
            self.shown.lock().unwrap().clone()
        }

        /// From now on, opening a file with `extension`, such as `psd`, does what `opener` says.
        pub fn opens_with(&self, extension: &str, opener: Opener) {
            let mut openers = self.openers.lock().unwrap();
            openers.push((extension.to_lowercase(), opener));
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

        fn opener(&self, path: &Path) -> Result<Opener> {
            let extension = path
                .extension()
                .map(|extension| extension.to_string_lossy().to_lowercase());
            let openers = self.openers.lock().unwrap();
            let opener = openers
                .iter()
                .rev()
                .find(|(known, _)| Some(known) == extension.as_ref())
                .map_or(Opener::NoApp, |(_, opener)| opener.clone());
            Ok(opener)
        }

        fn open(&self, path: &Path) -> Result<()> {
            let shown = Shown::Opened(path.to_path_buf());
            self.shown.lock().unwrap().push(shown);
            Ok(())
        }
    }

    /// The taskbar for tests: it says what a test says of it, that the app can't ask at first, as
    /// a build run from where no installer put it, and counts the requests, each answered as a
    /// test says: yes at first, which pins the app.
    pub struct TestTaskbar {
        pinning: Mutex<Pinning>,
        answer: Mutex<Result<bool, String>>,
        requests: AtomicU32,
    }

    impl TestTaskbar {
        pub fn new() -> Arc<Self> {
            Arc::new(Self {
                pinning: Mutex::new(Pinning::Unavailable),
                answer: Mutex::new(Ok(true)),
                requests: AtomicU32::new(0),
            })
        }

        /// From now on, the taskbar says `pinning`, as once the user has pinned or unpinned the
        /// app themselves.
        pub fn set_pinning(&self, pinning: Pinning) {
            *self.pinning.lock().unwrap() = pinning;
        }

        /// From now on, a request is answered `answer`: whether the app is pinned, or why
        /// Windows couldn't ask.
        pub fn answer(&self, answer: Result<bool, String>) {
            *self.answer.lock().unwrap() = answer;
        }

        /// How many requests it was given.
        pub fn requests(&self) -> u32 {
            self.requests.load(Ordering::Relaxed)
        }
    }

    impl Taskbar for TestTaskbar {
        fn pinning(&self) -> Pinning {
            *self.pinning.lock().unwrap()
        }

        fn request_pin(&self) -> Result<PinAnswer> {
            self.requests.fetch_add(1, Ordering::Relaxed);
            let answer = self.answer.lock().unwrap().clone();
            if answer == Ok(true) {
                self.set_pinning(Pinning::Pinned);
            }
            Ok(Box::pin(std::future::ready(
                answer.map_err(anyhow::Error::msg),
            )))
        }
    }

    /// LaMa for tests: a model that fills its hole with the mean color of the rest of the
    /// picture it's given, counting how often it's asked, so a Remove of a square from one color
    /// leaves that color, as LaMa's would.
    #[derive(Default)]
    pub struct TestLama {
        asked: AtomicU32,
    }

    impl TestLama {
        pub fn new() -> Arc<Self> {
            Arc::new(Self::default())
        }

        /// The fills a test's browser makes Removes with: the fill built in, and LaMa as this.
        pub fn engines(self: &Arc<Self>) -> Arc<Engines> {
            Arc::new(Engines::with_lama(self.clone()))
        }

        /// How many holes it was asked to fill.
        pub fn asked(&self) -> u32 {
            self.asked.load(Ordering::Relaxed)
        }
    }

    impl Inpaint for TestLama {
        fn inpaint(&self, image: Vec<f32>, hole: Vec<f32>) -> Result<Vec<f32>> {
            self.asked.fetch_add(1, Ordering::Relaxed);
            let plane = hole.len();
            let known: Vec<usize> = (0..plane).filter(|&at| hole[at] < 0.5).collect();
            let mean = |channel: usize| {
                let sum: f64 = known
                    .iter()
                    .map(|&at| f64::from(image[channel * plane + at]))
                    .sum();
                (sum / known.len().max(1) as f64 * 255.0) as f32
            };
            let means = [mean(0), mean(1), mean(2)];
            Ok((0..image.len())
                .map(|at| {
                    if hole[at % plane] > 0.5 {
                        means[at / plane]
                    } else {
                        image[at] * 255.0
                    }
                })
                .collect())
        }
    }
}
