//! Deleting photos: where they go, the dialog that asks first, and the notification that says
//! which couldn't be deleted.
//!
//! The browser asks a [`Bin`] whether the folder's drive has a Recycle Bin, then opens the dialog,
//! which says where the photos would go: to the Recycle Bin, or for good. Offered a few, as the
//! photos of a name side by side, it lists them with a tick each, all ticked, so some can be
//! kept. Offered many, as a folder's selection, it says how many and their size instead.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClickEvent, Context, SharedString, TestSupportExt as _, Window, div};
use imangoe_core::delete::{self, Outcome};

use crate::browser::format_size;

/// Where deleted photos go. The app's is the system's; tests have one that never touches the real
/// Recycle Bin.
pub trait Bin: Send + Sync {
    /// Whether files in `folder` can go to the Recycle Bin.
    fn has_recycle_bin(&self, folder: &Path) -> bool;
    /// Moves files to the Recycle Bin, leaving those that can't go where they are.
    fn recycle(&self, paths: &[PathBuf]) -> Vec<Outcome>;
    /// Deletes files for good.
    fn delete_permanently(&self, paths: &[PathBuf]) -> Vec<Outcome>;
    /// Puts the file at `item` in the Recycle Bin, as [`Bin::recycle`] said it went there, back
    /// at `to`, where it was, never over anything there.
    fn restore(&self, item: &Path, to: &Path) -> anyhow::Result<()>;
}

/// The system's Recycle Bin.
pub struct SystemBin;

impl Bin for SystemBin {
    fn has_recycle_bin(&self, folder: &Path) -> bool {
        delete::has_recycle_bin(folder)
    }

    fn recycle(&self, paths: &[PathBuf]) -> Vec<Outcome> {
        delete::recycle(paths)
    }

    fn delete_permanently(&self, paths: &[PathBuf]) -> Vec<Outcome> {
        delete::delete_permanently(paths)
    }

    fn restore(&self, item: &Path, to: &Path) -> anyhow::Result<()> {
        delete::restore(item, to)
    }
}

/// What became of the one file `outcomes` are for, as [`Bin::recycle`] and
/// [`Bin::delete_permanently`] give them.
pub fn only(outcomes: Vec<Outcome>) -> Outcome {
    outcomes
        .into_iter()
        .next()
        .unwrap_or_else(|| Outcome::Failed("Windows didn't answer".to_owned()))
}

/// Where the photos would go, as the dialog says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// To the Recycle Bin.
    Recycle,
    /// For good: the drive has no Recycle Bin, as a camera's card in a reader hasn't.
    NoRecycleBin,
    /// For good: Windows wouldn't take them into the Recycle Bin, as when it's turned off.
    Refused,
}

impl Way {
    pub fn is_permanent(self) -> bool {
        self != Self::Recycle
    }
}

/// A photo the dialog offers to delete.
pub struct Offered {
    pub path: PathBuf,
    pub name: String,
    /// Its size, such as `24.1 MB`, if known.
    pub size: Option<String>,
    /// Its size in bytes, if known, for the size of many.
    pub bytes: Option<u64>,
}

/// More photos than this are summed up rather than listed with a tick each.
const LISTED: usize = 8;

/// Deletes the photos ticked, the way the dialog said.
type OnConfirm = Rc<dyn Fn(Vec<PathBuf>, Way, &mut Window, &mut App)>;

/// What the files an undo deletes for good are of, as the dialog says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopiesOf {
    /// Copies of files whose originals are in this folder, or in folders in it, as they were;
    /// `None` when they have no folder in common, as originals on two drives.
    Originals(Option<PathBuf>),
    /// JPEGs Save as JPEG made of photos, which stay as they are.
    Photos,
}

/// The copies an undo deletes for good, which the dialog asks about.
struct Copies {
    of: CopiesOf,
    /// How many others stay, as their originals have gone or changed since.
    kept: usize,
}

/// What the dialog holds: the photos offered, each ticked or not.
struct DeleteDialog {
    photos: Vec<(Offered, bool)>,
    way: Way,
    /// How many folders were selected with the photos; they stay.
    folders: usize,
    /// For the copies an undo removes, what they're of. They're offered all or none.
    copies: Option<Copies>,
    on_confirm: OnConfirm,
    /// The photos ticked were handed over, by Enter or the button; the dialog is closing.
    confirmed: bool,
}

impl DeleteDialog {
    fn question(&self) -> String {
        let of = self.copies.as_ref().map(|copies| &copies.of);
        let what = match (self.photos.as_slice(), of) {
            ([(photo, _)], None | Some(CopiesOf::Photos)) => photo.name.clone(),
            ([(photo, _)], Some(CopiesOf::Originals(_))) => format!("the copy {}", photo.name),
            (photos, Some(CopiesOf::Originals(_))) => format!("these {} copies", photos.len()),
            (photos, Some(CopiesOf::Photos)) => format!("these {} JPEGs", photos.len()),
            (photos, None) if photos.len() > LISTED => format!("these {} photos", photos.len()),
            _ => "these photos".to_owned(),
        };
        if self.way.is_permanent() {
            format!("Delete {what} permanently?")
        } else {
            format!("Move {what} to the Recycle Bin?")
        }
    }

    /// How many photos there are and their size, as `312 photos, 7.9 GB`, for many.
    fn amount(&self) -> String {
        let bytes: u64 = self
            .photos
            .iter()
            .filter_map(|(photo, _)| photo.bytes)
            .sum();
        let what = match self.copies.as_ref().map(|copies| &copies.of) {
            Some(CopiesOf::Originals(_)) => "copies",
            Some(CopiesOf::Photos) => "JPEGs",
            None => "photos",
        };
        format!("{} {what}, {}", self.photos.len(), format_size(bytes))
    }

    /// For the copies an undo removes, what stays: where their originals are, or the photos a
    /// JPEG was made of, and the copies left as their originals have gone or changed.
    fn copies_note(&self) -> Option<String> {
        let copies = self.copies.as_ref()?;
        let one = self.photos.len() == 1;
        let mut note = match (&copies.of, one) {
            (CopiesOf::Originals(Some(folder)), true) => {
                format!("The original stays in {}.", folder.display())
            }
            (CopiesOf::Originals(Some(folder)), false) => {
                format!("The originals stay in {}.", folder.display())
            }
            (CopiesOf::Originals(None), true) => "The original stays where it is.".to_owned(),
            (CopiesOf::Originals(None), false) => "The originals stay where they are.".to_owned(),
            (CopiesOf::Photos, true) => "The photo it was made from stays as it is.".to_owned(),
            (CopiesOf::Photos, false) => {
                "The photos they were made from stay as they are.".to_owned()
            }
        };
        match copies.kept {
            0 => {}
            1 => note.push_str(" 1 other copy stays, as its original has gone or changed."),
            kept => note.push_str(&format!(
                " {kept} other copies stay, as their originals have gone or changed."
            )),
        }
        Some(note)
    }

    /// What it says of the folders selected with the photos.
    fn folders_note(&self) -> Option<String> {
        match self.folders {
            0 => None,
            1 => Some("The folder selected stays where it is.".to_owned()),
            folders => Some(format!(
                "The {folders} folders selected stay where they are."
            )),
        }
    }

    fn note(&self) -> &'static str {
        match (self.way, self.photos.len() == 1) {
            (Way::Recycle, true) => "You can restore it from the Recycle Bin.",
            (Way::Recycle, false) => "You can restore them from the Recycle Bin.",
            (Way::NoRecycleBin, true) => "This drive has no Recycle Bin, so it can't be restored.",
            (Way::NoRecycleBin, false) => {
                "This drive has no Recycle Bin, so they can't be restored."
            }
            (Way::Refused, true) => {
                "Windows can't put it in the Recycle Bin, so it can't be restored."
            }
            (Way::Refused, false) => {
                "Windows can't put them in the Recycle Bin, so they can't be restored."
            }
        }
    }

    fn ticked(&self) -> Vec<PathBuf> {
        self.photos
            .iter()
            .filter(|(_, ticked)| *ticked)
            .map(|(photo, _)| photo.path.clone())
            .collect()
    }

    /// Hands over the photos ticked, once, unless none is. Returns whether the dialog can close.
    fn confirm(&mut self, window: &mut Window, cx: &mut App) -> bool {
        if self.confirmed {
            return true;
        }
        let ticked = self.ticked();
        if ticked.is_empty() {
            return false;
        }
        self.confirmed = true;
        (self.on_confirm)(ticked, self.way, window, cx);
        true
    }
}

impl Render for DeleteDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let note = [
            self.folders_note(),
            Some(self.note().to_owned()),
            self.copies_note(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
        let note = SharedString::from(note);
        let copies = self.copies.is_some();
        // Many are summed up: a list of hundreds of ticks would help no one keep a few. An undo's
        // copies go all or none, so they're summed up too.
        let summed_up = self.photos.len() > LISTED || (copies && self.photos.len() > 1);
        let amount = summed_up.then(|| {
            let amount = SharedString::from(self.amount());
            div()
                .id("delete-amount")
                .test_support()
                .aria_label(amount.clone())
                .child(amount)
        });
        // One photo is named in the question; a few are listed, to untick those to keep.
        let list = (!copies && self.photos.len() > 1 && self.photos.len() <= LISTED).then(|| {
            v_flex()
                .gap_2()
                .children(self.photos.iter().enumerate().map(|(at, (photo, ticked))| {
                    h_flex()
                        .justify_between()
                        .gap_4()
                        .child(
                            Checkbox::new(("delete-file", at))
                                .label(SharedString::from(photo.name.clone()))
                                .checked(*ticked)
                                .on_click(cx.listener(move |dialog, ticked: &bool, _, cx| {
                                    dialog.photos[at].1 = *ticked;
                                    cx.notify();
                                })),
                        )
                        .children(photo.size.clone().map(|size| {
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(SharedString::from(size))
                        }))
                }))
        });
        let confirm = Button::new("delete-confirm")
            .disabled(self.photos.iter().all(|(_, ticked)| !ticked))
            .on_click(cx.listener(|dialog, _: &ClickEvent, window, cx| {
                if dialog.confirm(window, cx) {
                    window.close_dialog(cx);
                }
            }));
        let confirm = if self.way.is_permanent() {
            confirm.label("Delete Permanently").danger()
        } else {
            confirm.label("Delete").primary()
        };
        v_flex()
            .gap_4()
            .children(amount)
            .children(list)
            .child(
                div()
                    .id("delete-note")
                    .test_support()
                    .aria_label(note.clone())
                    .text_sm()
                    .text_color(muted)
                    .child(note),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("delete-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(confirm),
            )
    }
}

/// Opens the dialog that asks before deleting `photos`, which go the `way` it says, and says the
/// `folders` selected with them stay. Enter or its button hands the photos ticked to
/// `on_confirm`; Esc or Cancel closes it.
pub fn open_dialog(
    photos: Vec<Offered>,
    way: Way,
    folders: usize,
    on_confirm: impl Fn(Vec<PathBuf>, Way, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog = DeleteDialog {
        photos: photos.into_iter().map(|photo| (photo, true)).collect(),
        way,
        folders,
        copies: None,
        on_confirm: Rc::new(on_confirm),
        confirmed: false,
    };
    open(dialog, window, cx);
}

/// Opens the dialog that asks before deleting `copies` for good, the copies an undo removes, as
/// their drive has no Recycle Bin or Windows wouldn't take them into it, as `way` says: copies
/// whose originals are there as they were, or JPEGs Save as JPEG made, as `of` says. They go all
/// or none; it says that `kept` others stay. Enter or its button runs `on_confirm`; Esc or
/// Cancel closes it.
pub fn open_copies_dialog(
    copies: Vec<Offered>,
    way: Way,
    of: CopiesOf,
    kept: usize,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog = DeleteDialog {
        photos: copies.into_iter().map(|copy| (copy, true)).collect(),
        way,
        folders: 0,
        copies: Some(Copies { of, kept }),
        on_confirm: Rc::new(move |_, _, window, cx| on_confirm(window, cx)),
        confirmed: false,
    };
    open(dialog, window, cx);
}

fn open(dialog: DeleteDialog, window: &mut Window, cx: &mut App) {
    // Made before the dialog opens: its builder can run again.
    let dialog = cx.new(|_| dialog);
    let question = SharedString::from(dialog.read(cx).question());
    window.open_dialog(cx, move |base, _, _| {
        let on_ok = dialog.clone();
        base.title(
            div()
                .id("delete-question")
                .test_support()
                .aria_label(question.clone())
                .child(question.clone()),
        )
        .close_button(false)
        // Culling goes Delete, Enter, Delete, Enter: the dialog comes and goes at once, rather
        // than sliding in and fading out.
        .entrance(DialogEntrance::None)
        .on_ok(move |_, window, cx| {
            // Closed here rather than by returning true: a dialog closed that way gives the
            // keyboard back only after its 250 ms exit animation, so the next Delete, or an arrow
            // to step, would go nowhere.
            if on_ok.update(cx, |dialog, cx| dialog.confirm(window, cx)) {
                window.close_dialog(cx);
            }
            false
        })
        .child(dialog.clone())
    });
}

/// Says in a notification which photos couldn't be deleted, and why. It takes the place of one
/// still showing.
pub fn report_failures(failed: &[(PathBuf, String)], window: &mut Window, cx: &mut App) {
    let (title, lines): (String, Vec<String>) = match failed {
        [(path, reason)] => (
            format!("Couldn't delete {}", file_name(path)),
            vec![sentence(reason)],
        ),
        _ => (
            format!("Couldn't delete {} photos", failed.len()),
            failed
                .iter()
                .map(|(path, reason)| format!("{}: {reason}", file_name(path)))
                .collect(),
        ),
    };
    let label = SharedString::from(lines.join("\n"));
    let lines: Vec<SharedString> = lines.into_iter().map(SharedString::from).collect();
    let note = Notification::new()
        .id::<DeleteFailed>()
        .with_type(NotificationType::Error)
        .title(title)
        .content(move |_, _, _| {
            v_flex()
                .id("delete-failure")
                .test_support()
                .aria_label(label.clone())
                .text_sm()
                .children(lines.iter().map(|line| div().child(line.clone())))
                .into_any_element()
        });
    window.push_notification(note, cx);
}

/// Names the notification that says which photos couldn't be deleted.
struct DeleteFailed;

/// A file's name, as the notification shows it.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// A reason as a sentence of its own, from a capital letter.
fn sentence(reason: &str) -> String {
    let mut chars = reason.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
pub mod tests {
    use std::fs;
    use std::io;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use imangoe_core::fileops;

    use super::*;

    /// A Recycle Bin for tests: a temp folder of its own that files are moved into, each into a
    /// folder of its own, so files of the same name don't meet, and can be put back. It can also
    /// play a drive without a Recycle Bin, a photo Windows won't take, and one that can't be
    /// deleted.
    pub struct TestBin {
        folder: tempfile::TempDir,
        /// How many files it has taken, for the name of the next one's folder.
        taken: AtomicUsize,
        no_recycle_bin: AtomicBool,
        refused: Mutex<Vec<PathBuf>>,
        failing: Mutex<Vec<(PathBuf, String)>>,
    }

    impl TestBin {
        pub fn new() -> Arc<Self> {
            Arc::new(Self {
                folder: tempfile::tempdir().unwrap(),
                taken: AtomicUsize::new(0),
                no_recycle_bin: AtomicBool::new(false),
                refused: Mutex::new(Vec::new()),
                failing: Mutex::new(Vec::new()),
            })
        }

        /// From now on, the drive has no Recycle Bin.
        pub fn without_recycle_bin(&self) {
            self.no_recycle_bin.store(true, Ordering::Relaxed);
        }

        /// Windows won't take the file at `path` into the Recycle Bin.
        pub fn refuse(&self, path: &Path) {
            self.refused.lock().unwrap().push(path.to_owned());
        }

        /// The file at `path` can't be deleted, for `reason`.
        pub fn fail(&self, path: &Path, reason: &str) {
            let mut failing = self.failing.lock().unwrap();
            failing.push((path.to_owned(), reason.to_owned()));
        }

        /// The names of the files in the Recycle Bin, in alphabetical order.
        pub fn recycled(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.folder.path())
                .unwrap()
                .flat_map(|item| fs::read_dir(item.unwrap().path()).unwrap())
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        fn failure(&self, path: &Path) -> Option<String> {
            let failing = self.failing.lock().unwrap();
            failing
                .iter()
                .find(|(failing, _)| failing == path)
                .map(|(_, reason)| reason.clone())
        }
    }

    impl Bin for TestBin {
        fn has_recycle_bin(&self, _: &Path) -> bool {
            !self.no_recycle_bin.load(Ordering::Relaxed)
        }

        fn recycle(&self, paths: &[PathBuf]) -> Vec<Outcome> {
            paths
                .iter()
                .map(|path| {
                    if let Some(reason) = self.failure(path) {
                        return Outcome::Failed(reason);
                    }
                    let refused = self.refused.lock().unwrap().contains(path);
                    if refused || !self.has_recycle_bin(path) {
                        return Outcome::NoRecycleBin;
                    }
                    if fs::symlink_metadata(path).is_err() {
                        return Outcome::Missing;
                    }
                    let taken = self.taken.fetch_add(1, Ordering::Relaxed);
                    let item = self.folder.path().join(taken.to_string());
                    fs::create_dir(&item).unwrap();
                    let into = item.join(path.file_name().unwrap());
                    match fs::rename(path, &into) {
                        Ok(()) => Outcome::Recycled { bin: Some(into) },
                        Err(error) if error.kind() == io::ErrorKind::NotFound => Outcome::Missing,
                        Err(error) => Outcome::Failed(error.to_string()),
                    }
                })
                .collect()
        }

        fn restore(&self, item: &Path, to: &Path) -> anyhow::Result<()> {
            match fileops::move_to(item, to)? {
                fileops::Outcome::Moved { .. } => Ok(()),
                fileops::Outcome::Skipped { .. } => {
                    anyhow::bail!("a file of that name is there now")
                }
                _ => anyhow::bail!("{}", delete::NOT_IN_BIN),
            }
        }

        fn delete_permanently(&self, paths: &[PathBuf]) -> Vec<Outcome> {
            paths
                .iter()
                .map(|path| match self.failure(path) {
                    Some(reason) => Outcome::Failed(reason),
                    None => delete::delete_permanently(std::slice::from_ref(path)).remove(0),
                })
                .collect()
        }
    }

    #[test]
    fn says_where_the_originals_of_copies_stay_in_one_folder_or_more() {
        let copies = |of: CopiesOf| {
            let copy = |name: &str| Offered {
                path: PathBuf::from(name),
                name: name.to_owned(),
                size: None,
                bytes: None,
            };
            DeleteDialog {
                photos: vec![(copy("a.ARW"), true), (copy("b.ARW"), true)],
                way: Way::NoRecycleBin,
                folders: 0,
                copies: Some(Copies { of, kept: 0 }),
                on_confirm: Rc::new(|_, _, _, _| {}),
                confirmed: false,
            }
        };
        let folder = PathBuf::from(r"C:\Trip");
        assert_eq!(
            copies(CopiesOf::Originals(Some(folder.clone()))).copies_note(),
            Some(format!("The originals stay in {}.", folder.display()))
        );
        // Originals on two drives have no folder in common: the dialog asks all the same.
        let dialog = copies(CopiesOf::Originals(None));
        assert_eq!(
            dialog.copies_note().as_deref(),
            Some("The originals stay where they are.")
        );
        assert_eq!(dialog.question(), "Delete these 2 copies permanently?");
    }

    #[test]
    fn a_reason_reads_as_a_sentence() {
        assert_eq!(
            sentence("it's read-only, as photos protected in the camera are"),
            "It's read-only, as photos protected in the camera are"
        );
        assert_eq!(sentence(""), "");
    }
}
