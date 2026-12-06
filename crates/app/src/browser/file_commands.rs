//! The file commands: Cut, Copy, Paste, Copy as JPEG, Copy Path, Rename…, Move to…, Copy to…,
//! Delete…, Show in Explorer, Properties, Photo Details… and New Folder…, for what's selected
//! or, in the viewer, for the photos it says, and the right-click menus that offer them. Also
//! edit mode's Save as JPEG… and Copy of the edit, and opening a file double-clicked in the
//! folder tree in its app, once a dialog has asked.
//!
//! Everything that touches a file or asks Windows runs in the background; what became of it
//! shows in a notification, which takes the place of the last one, in the viewer too.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardItem, Context, SharedString, TestSupportExt as _, Window, div};
use imangoe_core::browse::{Entry, SortDirection, SortKey, SortOrder, shot_key};
use imangoe_core::clipboard::{ClipboardFiles, MadeOf, Shared};
use imangoe_core::format::ImageFormat;
use imangoe_core::grade::{self, Edit};
use imangoe_core::undo::{self, Change, Stamp};
use imangoe_core::{details, fileops};

use super::Browser;
use super::job::{Job, JobKind};
use super::undo_stack::ActionKind;
use crate::commands::{
    self, ContextItem, ContextMenu, CutFiles, FileAction, NewFolder, PasteFiles,
};
use crate::move_by_format::{self, Kind, Scope};
use crate::name_dialog::{self, Named, Other, Request, Rules, free_file_name};
use crate::open_file;
use crate::photo_details;
use crate::save_dialog::{self, Chosen, Looked};
use crate::settings::{AppSettings, SavedSort};
use crate::transfer::{self, Origin};
use crate::viewer::SaveEdit;

/// The extension Save as JPEG gives its JPEGs.
const JPEG_EXTENSION: &str = ".jpg";

/// Names the notification that says how a file command went.
struct FileNotice;

/// The clipboard's sequence number once the browser had cut files to it, to tell when something
/// else has been put there.
pub(super) struct CutOnClipboard {
    sequence: u32,
}

/// A paste under way: what it took from the clipboard.
pub(super) struct Pasting {
    files: ClipboardFiles,
}

impl Browser {
    /// Builds a right-click menu. The folder's is for the folder, so it selects nothing first.
    pub(super) fn context_menu(
        &mut self,
        which: ContextMenu,
        menu: PopupMenu,
        cx: &mut Context<Self>,
    ) -> PopupMenu {
        if which == ContextMenu::Folder {
            self.state.update(cx, |state, cx| {
                state.clear_selection();
                cx.notify();
            });
        }
        let availability = self.availability(cx);
        commands::context_menu(which, &availability)
            .into_iter()
            .fold(menu, |menu, item| match item {
                ContextItem::Separator => menu.separator(),
                ContextItem::Command {
                    label,
                    action,
                    disabled,
                    checked: Some(checked),
                } => menu.menu_with_check_and_disabled(label, checked, action, disabled),
                ContextItem::Command {
                    label,
                    action,
                    disabled,
                    checked: None,
                } => menu.menu_with_disabled(label, action, disabled),
            })
    }

    /// The entries selected, in the order shown.
    fn selected(&self, cx: &App) -> Vec<Entry> {
        let state = self.state.read(cx);
        state
            .selection()
            .selected_entries(state.entries())
            .cloned()
            .collect()
    }

    /// The entries of the folder at `paths`, in the order shown.
    fn entries_at(&self, paths: &[PathBuf], cx: &App) -> Vec<Entry> {
        let state = self.state.read(cx);
        state
            .entries()
            .iter()
            .filter(|entry| paths.contains(&entry.path))
            .cloned()
            .collect()
    }

    /// Runs a file command from its key or a menu, on what's selected: a command for the folder
    /// takes the open folder when nothing is.
    pub(super) fn file_command(
        &mut self,
        action: FileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can(action, cx) {
            return;
        }
        let selected = self.selected(cx);
        let folders = selected.iter().filter(|entry| entry.is_folder()).count();
        let paths: Vec<PathBuf> = selected.iter().map(|entry| entry.path.clone()).collect();
        let photos: Vec<PathBuf> = selected
            .iter()
            .filter(|entry| entry.is_image())
            .map(|entry| entry.path.clone())
            .collect();
        match action {
            FileAction::Copy => {
                // One photo alone goes with its picture, as a photo viewer copies it.
                let picture = match (paths.as_slice(), photos.as_slice()) {
                    ([_], [photo]) => Some(photo.clone()),
                    _ => None,
                };
                self.copy_files(paths, false, picture, window, cx);
            }
            FileAction::CopyAsJpeg => self.copy_as_jpeg(photos, window, cx),
            FileAction::CopyPath => {
                let paths = if paths.is_empty() {
                    self.location(cx).into_iter().collect()
                } else {
                    paths
                };
                self.copy_paths(&paths, window, cx);
            }
            FileAction::Rename => {
                if let [path] = paths.as_slice() {
                    self.rename(path.clone(), window, cx);
                }
            }
            FileAction::MoveTo | FileAction::CopyTo => {
                let kind = if action == FileAction::CopyTo {
                    Kind::CopyTo
                } else {
                    Kind::MoveTo
                };
                let photos: Vec<Entry> = selected.into_iter().filter(Entry::is_image).collect();
                self.transfer(kind, photos, Scope::Selection { folders }, window, cx);
            }
            FileAction::Delete => self.ask_to_delete(photos, folders, window, cx),
            FileAction::ShowInExplorer => self.show_in_explorer(paths, window, cx),
            FileAction::ShowProperties => {
                let paths = if paths.is_empty() {
                    self.location(cx).into_iter().collect()
                } else {
                    paths
                };
                self.show_properties(paths, window, cx);
            }
            FileAction::ShowPhotoDetails => {
                if let [photo] = photos.as_slice() {
                    self.show_photo_details(photo.clone(), window, cx);
                }
            }
        }
    }

    /// Runs a file command the viewer asked for, on the photos it says.
    pub(super) fn viewer_command(
        &mut self,
        action: FileAction,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can(action, cx) {
            return;
        }
        match (action, paths.as_slice()) {
            (FileAction::Copy, [photo]) => {
                let picture = Some(photo.clone());
                self.copy_files(paths, false, picture, window, cx);
            }
            (FileAction::Copy, _) => self.copy_files(paths, false, None, window, cx),
            (FileAction::CopyAsJpeg, _) => self.copy_as_jpeg(paths, window, cx),
            (FileAction::CopyPath, _) => self.copy_paths(&paths, window, cx),
            (FileAction::Rename, [photo]) => self.rename(photo.clone(), window, cx),
            (FileAction::MoveTo | FileAction::CopyTo, _) => {
                let kind = if action == FileAction::CopyTo {
                    Kind::CopyTo
                } else {
                    Kind::MoveTo
                };
                let photos = self.entries_at(&paths, cx);
                self.transfer(kind, photos, Scope::Selection { folders: 0 }, window, cx);
            }
            (FileAction::Delete, _) => self.ask_to_delete(paths, 0, window, cx),
            (FileAction::ShowInExplorer, _) => self.show_in_explorer(paths, window, cx),
            (FileAction::ShowProperties, _) => self.show_properties(paths, window, cx),
            (FileAction::ShowPhotoDetails, [photo]) => {
                self.show_photo_details(photo.clone(), window, cx);
            }
            _ => {}
        }
    }

    /// Whether the command can run now, as its menu item says: a key does nothing when its item is
    /// greyed out.
    fn can(&self, action: FileAction, cx: &App) -> bool {
        let availability = self.availability(cx);
        commands::commands()
            .iter()
            .find(|command| FileAction::of(command.action().as_ref()) == Some(action))
            .is_some_and(|command| command.is_available(&availability))
    }

    fn location(&self, cx: &App) -> Option<PathBuf> {
        self.state.read(cx).location().map(Path::to_path_buf)
    }

    /// Whether the command whose action is `A` can run now, as its menu item says: a key does
    /// nothing when its item is greyed out.
    pub(super) fn available<A: 'static>(&self, cx: &App) -> bool {
        let availability = self.availability(cx);
        commands::commands()
            .iter()
            .find(|command| command.action().as_any().is::<A>())
            .is_some_and(|command| command.is_available(&availability))
    }

    /// Cuts what's selected to the clipboard: Copy, marked to move.
    pub(super) fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.available::<CutFiles>(cx) {
            let paths = self.selected(cx).into_iter().map(|e| e.path).collect();
            self.copy_files(paths, true, None, window, cx);
        }
    }

    /// Puts `paths` on the clipboard as files, as Explorer's Copy does, or with `cut`, as its
    /// Cut does: those then show faded until they're pasted, or the clipboard holds something
    /// else. With `picture`, one of them, a picture of that photo is promised too.
    fn copy_files(
        &mut self,
        paths: Vec<PathBuf>,
        cut: bool,
        picture: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let clipboard = self.system.clipboard.clone();
        let work = cx.background_spawn({
            let paths = paths.clone();
            async move { clipboard.copy_files(&paths, cut, picture.as_deref()) }
        });
        self.copying = Some(cx.spawn_in(window, async move |browser, cx| {
            let result = work.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.copying = None;
                let what = match paths.as_slice() {
                    [path] => name_of(path),
                    _ => format!("{} items", paths.len()),
                };
                match result {
                    Ok(sequence) => {
                        browser.forget_cut(cx);
                        if cut {
                            browser.state.update(cx, |state, cx| {
                                state.set_cut(&paths);
                                cx.notify();
                            });
                            browser.cut_on_clipboard = Some(CutOnClipboard { sequence });
                        }
                        let (verb, then) = if cut {
                            ("Cut", "paste to move")
                        } else {
                            ("Copied", "ready to paste")
                        };
                        tell(
                            NotificationType::Success,
                            format!("{verb} {what}"),
                            Some(format!("{then}{}", share_hint(&paths, cut))),
                            window,
                            cx,
                        );
                    }
                    Err(error) => tell(
                        NotificationType::Error,
                        format!("Couldn't copy {what}"),
                        Some(reason(&error)),
                        window,
                        cx,
                    ),
                }
                browser.update_menus(cx);
            });
        }));
    }

    /// Nothing shows as cut any more: the clipboard holds something else now.
    pub(super) fn forget_cut(&mut self, cx: &mut Context<Self>) {
        self.cut_on_clipboard = None;
        self.state.update(cx, |state, cx| {
            if state.clear_cut() {
                cx.notify();
            }
        });
    }

    /// Looks again at the clipboard, which another program may have changed while the window
    /// didn't have the keyboard: what was cut stops showing faded once something else is there,
    /// and Paste is offered while files are.
    pub(super) fn clipboard_may_have_changed(&mut self, cx: &mut Context<Self>) {
        let sequence = self.system.clipboard.sequence();
        if self
            .cut_on_clipboard
            .as_ref()
            .is_some_and(|cut| cut.sequence != sequence)
        {
            self.forget_cut(cx);
        }
        self.update_menus(cx);
    }

    /// Pastes what's on the clipboard into the open folder, as Explorer does: files of every
    /// kind, and folders with all that's in them, copied, or moved once they were cut, merging
    /// with what's there. A cut pasted back into its own folder does nothing.
    pub(super) fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let can_paste = self.available::<PasteFiles>(cx);
        let Some(folder) = self.location(cx).filter(|_| can_paste) else {
            return;
        };
        let clipboard = self.system.clipboard.clone();
        let read = cx.background_spawn(async move { clipboard.files() });
        self.asking = Some(cx.spawn_in(window, async move |browser, cx| {
            let result = read.await;
            let _ = browser.update_in(cx, |browser, window, cx| match result {
                Ok(Some(files)) => browser.start_paste(files, &folder, window, cx),
                Ok(None) => {}
                Err(error) => tell(
                    NotificationType::Error,
                    "Couldn't paste".to_owned(),
                    Some(reason(&error)),
                    window,
                    cx,
                ),
            });
        }));
    }

    fn start_paste(
        &mut self,
        files: ClipboardFiles,
        folder: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What was cut from this folder stays as it is, as Explorer leaves it: moved onto itself,
        // it would go nowhere.
        let mut paths = files.paths.clone();
        if files.cut {
            paths.retain(|path| {
                !path
                    .parent()
                    .is_some_and(|parent| fileops::same_path(parent, folder))
            });
        }
        if paths.is_empty() {
            return;
        }
        let copies = !files.cut;
        let into = folder.to_path_buf();
        let dialog = transfer::open(paths, into, copies, Origin::Paste, window, cx);
        self.move_events = Some(cx.subscribe_in(&dialog, window, Self::on_transfer_event));
        self.pasting = Some(Pasting { files });
    }

    /// Moves the files and folders at `paths` into the folder `into`, or with `copies`, copies
    /// them there, as dropped on it: in the dialog, which starts at once.
    pub(super) fn take_dropped(
        &mut self,
        paths: Vec<PathBuf>,
        into: PathBuf,
        copies: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = transfer::open(paths, into, copies, Origin::Drop, window, cx);
        self.move_events = Some(cx.subscribe_in(&dialog, window, Self::on_transfer_event));
    }

    /// A paste has stopped. What was cut and pasted leaves the clipboard, as Explorer has it.
    pub(super) fn finish_paste(&mut self, cancelled: bool, cx: &mut Context<Self>) {
        let Some(pasting) = self.pasting.take() else {
            return;
        };
        if pasting.files.cut && !cancelled {
            self.forget_cut(cx);
            let clipboard = self.system.clipboard.clone();
            let files = pasting.files.clone();
            let cleared = cx.background_spawn(async move { clipboard.clear_files(&files) });
            cx.spawn(async move |browser, cx| {
                let _ = cleared.await;
                let _ = browser.update(cx, |browser, cx| browser.update_menus(cx));
            })
            .detach();
        }
    }

    /// Puts a JPEG of each of the photos at `photos` on the clipboard as files, to share: a job,
    /// which makes them one at a time in the background, as the status bar shows. Cancel stops it
    /// between photos, and the clipboard keeps what it had. Those that can't be made are named in
    /// the notification; the rest go.
    fn copy_as_jpeg(&mut self, photos: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first) = photos.first() else {
            return;
        };
        if self.job.is_some() {
            return;
        }
        let mut job = Job::new(JobKind::MakingJpegs, photos.len());
        job.start_on(name_of(first));
        let what = match photos.as_slice() {
            [photo] => name_of(photo),
            _ => format!("{} photos", photos.len()),
        };
        let clipboard = self.system.clipboard.clone();
        let task = cx.spawn_in(window, async move |browser, cx| {
            let started = {
                let (clipboard, photos) = (clipboard.clone(), photos.clone());
                cx.background_spawn(async move { clipboard.jpegs(&photos) })
            };
            let mut batch = started.await;
            let mut made = Vec::new();
            for photo in &photos {
                let goes_on = browser.update(cx, |browser, cx| browser.job_goes_on(photo, cx));
                if !matches!(goes_on, Ok(true)) {
                    break;
                }
                let photo = photo.clone();
                let (back, jpeg) = cx
                    .background_spawn(async move {
                        let jpeg = batch.make(&photo);
                        (batch, jpeg)
                    })
                    .await;
                batch = back;
                made.push(jpeg);
                if browser
                    .update(cx, |browser, cx| browser.job_did_one(cx))
                    .is_err()
                {
                    return;
                }
            }
            // Cancel pressed while the last photo was made counts too.
            let cancelling = browser.update(cx, |browser, _| {
                let running = browser.job.as_ref();
                running.is_none_or(|running| running.job.is_cancelling())
            });
            let cancelled = made.len() < photos.len() || cancelling.unwrap_or(true);
            // The formats of a shot can share a JPEG, which goes once.
            let mut counted: HashSet<&Path> = HashSet::new();
            let jpegs: Vec<PathBuf> = made
                .iter()
                .filter_map(|made| made.as_ref().ok())
                .filter(|shared| counted.insert(shared.jpeg.as_path()))
                .map(|shared| shared.jpeg.clone())
                .collect();
            let put = if cancelled || jpegs.is_empty() {
                None
            } else {
                let work =
                    cx.background_spawn(async move { clipboard.copy_files(&jpegs, false, None) });
                Some(work.await)
            };
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.end_job(cx);
                match put {
                    _ if cancelled => tell(
                        NotificationType::Info,
                        "Copy as JPEG cancelled".to_owned(),
                        Some("nothing was copied".to_owned()),
                        window,
                        cx,
                    ),
                    Some(Err(error)) => tell(
                        NotificationType::Error,
                        format!("Couldn't copy {what}"),
                        Some(reason(&error)),
                        window,
                        cx,
                    ),
                    put => {
                        if put.is_some() {
                            // The clipboard holds the JPEGs now, rather than what was cut.
                            browser.forget_cut(cx);
                        }
                        said_how_jpegs_went(&photos, made, window, cx);
                    }
                }
            });
        });
        self.start_job(job, task, cx);
    }

    /// Puts a JPEG of the photo at `photo` as `edit` grades it on the clipboard, with its picture
    /// promised, for edit mode's Copy: a job, which grades the whole photo in the background.
    /// Cancel keeps the clipboard as it was.
    pub(super) fn copy_edit(
        &mut self,
        photo: PathBuf,
        edit: Edit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        let mut job = Job::new(JobKind::MakingJpegs, 1);
        job.start_on(name_of(&photo));
        let clipboard = self.system.clipboard.clone();
        let task = cx.spawn_in(window, async move |browser, cx| {
            let made = {
                let (clipboard, photo) = (clipboard.clone(), photo.clone());
                cx.background_spawn(async move { clipboard.edited_jpeg(&photo, &edit) })
                    .await
            };
            let cancelled = browser.update(cx, |browser, cx| {
                browser.job_did_one(cx);
                let running = browser.job.as_ref();
                running.is_none_or(|running| running.job.is_cancelling())
            });
            let cancelled = cancelled.unwrap_or(true);
            let put = match &made {
                Ok(jpeg) if !cancelled => {
                    let jpeg = jpeg.clone();
                    let work = cx.background_spawn(async move {
                        let paths = std::slice::from_ref(&jpeg);
                        clipboard.copy_files(paths, false, Some(jpeg.as_path()))
                    });
                    Some(work.await)
                }
                _ => None,
            };
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.end_job(cx);
                match (made, put) {
                    _ if cancelled => tell(
                        NotificationType::Info,
                        "Copy cancelled".to_owned(),
                        Some("nothing was copied".to_owned()),
                        window,
                        cx,
                    ),
                    (Ok(jpeg), Some(Ok(_))) => {
                        // The clipboard holds the JPEG now, rather than what was cut.
                        browser.forget_cut(cx);
                        tell(
                            NotificationType::Success,
                            format!("Copied {}", name_of(&jpeg)),
                            Some("ready to paste".to_owned()),
                            window,
                            cx,
                        );
                    }
                    (Err(error), _) | (Ok(_), Some(Err(error))) => tell(
                        NotificationType::Error,
                        format!("Couldn't copy the edit of {}", name_of(&photo)),
                        Some(reason(&error)),
                        window,
                        cx,
                    ),
                    (Ok(_), None) => {}
                }
            });
        });
        self.start_job(job, task, cx);
    }

    /// Asks where to save the edit `save` asks to save, and under which name, then saves it as a
    /// JPEG of each of its photos, as the dialog ticks them: a job, which grades each whole photo
    /// in the background, and one action Undo can take back. The dialog starts in the folder the
    /// last save went to, once that's been looked at in the background, or else beside the
    /// photos. The viewer goes on as `save` says once every JPEG is saved.
    pub(super) fn save_edit(
        &mut self,
        save: SaveEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            tell_saving_waits(window, cx);
            return;
        }
        let Some(photo_folder) = save
            .photos
            .first()
            .and_then(|photo| photo.parent())
            .map(Path::to_path_buf)
        else {
            return;
        };
        let kept = AppSettings::get(cx).save_jpeg_folder.clone();
        let look =
            cx.background_spawn(async move { save_dialog::look_for_start(&photo_folder, &kept) });
        self.asking_where = Some(cx.spawn_in(window, async move |browser, cx| {
            let start = look.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.asking_where = None;
                // While a slow drive was looked at, the edit may have been left, or another
                // dialog opened, as the one asking whether to save it: then nothing opens.
                let editing = browser
                    .viewer
                    .as_ref()
                    .is_some_and(|viewer| viewer.read(cx).still_edits(&save));
                if editing && !window.has_active_dialog(cx) {
                    browser.ask_where_to_save(save, start, window, cx);
                }
            });
        }));
    }

    /// Opens the dialog that asks where to save the edit `save` asks to save, and under which
    /// name, starting in the folder `start` looked at.
    fn ask_where_to_save(
        &mut self,
        save: SaveEdit,
        start: Looked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(photo) = save.photos.first() else {
            return;
        };
        let (Some(photo_folder), Some(stem)) = (photo.parent(), photo.file_stem()) else {
            return;
        };
        let request = save_dialog::Request {
            photo_folder: photo_folder.to_path_buf(),
            stem: format!("{} edit", stem.to_string_lossy()),
            endings: edit_endings(&save.photos),
            others: save
                .photos
                .iter()
                .skip(1)
                .map(|photo| format!("Also save from {}", name_of(photo)))
                .collect(),
            start,
        };
        let browser = cx.weak_entity();
        save_dialog::open_dialog(
            request,
            move |chosen, window, cx| {
                let _ = browser.update(cx, |browser, cx| {
                    browser.start_saving(&save, &chosen, window, cx);
                });
            },
            window,
            cx,
        );
    }

    /// Saves the edit `save` asked to save as `chosen` says, as a JPEG of each photo ticked, one
    /// at a time, in the folder chosen, which is made first if it isn't there, and has the viewer
    /// go on as `save` said.
    fn start_saving(
        &mut self,
        save: &SaveEdit,
        chosen: &Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            tell_saving_waits(window, cx);
            return;
        }
        let endings = edit_endings(&save.photos);
        let ticked = std::iter::once(true).chain(chosen.others.iter().copied());
        let saves: Vec<(PathBuf, PathBuf)> = save
            .photos
            .iter()
            .zip(&endings)
            .zip(ticked)
            .filter(|(_, ticked)| *ticked)
            .map(|((photo, ending), _)| {
                let output = chosen.folder.join(format!("{}{ending}", chosen.name));
                (photo.clone(), output)
            })
            .collect();
        let Some((_, first)) = saves.first() else {
            return;
        };
        let mut job = Job::new(JobKind::SavingJpeg, saves.len());
        job.start_on(name_of(first));
        let edit = save.edit();
        let (save, folder) = (save.clone(), chosen.folder.clone());
        let task = cx.spawn_in(window, async move |browser, cx| {
            let making = {
                let folder = folder.clone();
                cx.background_spawn(async move { fileops::make_folders(&folder) })
            };
            let mut saved = Vec::new();
            let mut folders = Vec::new();
            match making.await {
                Ok(made) => {
                    folders = made;
                    for (photo, output) in &saves {
                        let goes_on =
                            browser.update(cx, |browser, cx| browser.job_goes_on(output, cx));
                        if !matches!(goes_on, Ok(true)) {
                            break;
                        }
                        let (photo, output, edit) = (photo.clone(), output.clone(), edit.clone());
                        let made = cx
                            .background_spawn(async move {
                                grade::save_jpeg(&photo, &edit, &output)?;
                                Ok::<_, anyhow::Error>((undo::made_file(&output), output))
                            })
                            .await;
                        saved.push(made);
                        if browser
                            .update(cx, |browser, cx| browser.job_did_one(cx))
                            .is_err()
                        {
                            return;
                        }
                    }
                }
                // With no folder to go to, none can be saved.
                Err(error) => {
                    let why = format!("couldn't make {}: {}", name_of(&folder), reason(&error));
                    saved = saves
                        .iter()
                        .map(|_| Err(anyhow::Error::msg(why.clone())))
                        .collect();
                }
            }
            // Folders made for JPEGs none of which were saved go again, as nothing was saved.
            if !saved.iter().any(Result::is_ok) && !folders.is_empty() {
                let made = std::mem::take(&mut folders);
                cx.background_spawn(async move { fileops::remove_folders_made(&made) })
                    .await;
            }
            let outputs: Vec<PathBuf> = saves.into_iter().map(|(_, output)| output).collect();
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.end_job(cx);
                browser.finish_saving(&outputs, folders, saved, &save, window, cx);
            });
        });
        self.start_job(job, task, cx);
    }

    /// Takes what became of the JPEGs at `outputs` of the edit `save` asked to save, as saving
    /// got to them, and of the `folders` made for them: those made join the folder and the tree,
    /// and the history, as one action, and a notification says how it went. The next save starts
    /// in the folder they went to. Once every one is saved, the edit counts as saved, and the
    /// viewer goes on as `save` said; otherwise it stays open, still to be saved.
    fn finish_saving(
        &mut self,
        outputs: &[PathBuf],
        folders: Vec<PathBuf>,
        saved: Vec<anyhow::Result<(Option<Change>, PathBuf)>>,
        save: &SaveEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut made = Vec::new();
        // The folders made first, so an undo, which goes from the last, removes them once the
        // JPEGs in them have gone.
        let mut changes: Vec<Change> = folders.iter().cloned().map(Change::MadeFolder).collect();
        let mut failed = Vec::new();
        for (output, saved) in outputs.iter().zip(&saved) {
            match saved {
                Ok((change, output)) => {
                    changes.extend(change.clone());
                    made.push(output.clone());
                }
                Err(error) => failed.push(format!("{}: {}", name_of(output), reason(error))),
            }
        }
        // An action that made no JPEG to take back is none.
        if changes.len() > folders.len() {
            self.record(ActionKind::SaveAsJpeg, changes, cx);
        }
        if let Some(went_to) = made.first().and_then(|jpeg| jpeg.parent()) {
            let shown: Vec<PathBuf> = folders.iter().chain(&made).cloned().collect();
            self.tree.update(cx, |tree, cx| tree.show_made(&shown, cx));
            // What was saved in the open folder, or a folder made in it, joins it.
            let location = self.location(cx);
            let here = shown.iter().any(|path| {
                path.parent()
                    .zip(location.as_deref())
                    .is_some_and(|(parent, location)| fileops::same_path(parent, location))
            });
            if here {
                self.refresh(cx);
            }
            if let Some(photo_folder) = save.photos.first().and_then(|photo| photo.parent()) {
                let keep = save_dialog::folder_to_keep(photo_folder, went_to);
                AppSettings::update(cx, |settings| settings.save_jpeg_folder = keep);
            }
        }
        let folder = outputs
            .first()
            .and_then(|output| output.parent())
            .map(|folder| format!("in {}", folder.display()));
        let jpegs = |count: usize| match count {
            1 => "1 JPEG".to_owned(),
            count => format!("{count} JPEGs"),
        };
        let (kind, title, detail) = if saved.len() < outputs.len() {
            (
                NotificationType::Info,
                "Saving cancelled".to_owned(),
                Some(format!("{} of {} saved", made.len(), jpegs(outputs.len()))),
            )
        } else if failed.is_empty() {
            let title = match made.as_slice() {
                [jpeg] => format!("Saved {}", name_of(jpeg)),
                made => format!("Saved {}", jpegs(made.len())),
            };
            (NotificationType::Success, title, folder)
        } else if let ([], [only]) = (made.as_slice(), outputs) {
            let why = failed
                .first()
                .and_then(|failure| failure.split_once(": "))
                .map(|(_, why)| why.to_owned());
            (
                NotificationType::Error,
                format!("Couldn't save {}", name_of(only)),
                why,
            )
        } else {
            let title = if made.is_empty() {
                format!("Couldn't save {}", jpegs(outputs.len()))
            } else {
                format!("Saved {} of {}", made.len(), jpegs(outputs.len()))
            };
            (NotificationType::Warning, title, Some(failed.join("; ")))
        };
        tell(kind, title, detail, window, cx);
        let all_saved = saved.len() == outputs.len() && failed.is_empty();
        if all_saved && let Some(viewer) = self.viewer.clone() {
            viewer.update(cx, |viewer, cx| viewer.saved(save, window, cx));
        }
        self.update_menus(cx);
    }

    /// Puts `paths` on the clipboard as text, each in quotes on a line of its own, as Explorer's
    /// Copy as Path does.
    fn copy_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let text = paths
            .iter()
            .map(|path| format!("\"{}\"", path.display()))
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.forget_cut(cx);
        self.update_menus(cx);
        let title = match paths {
            [path] => format!("Copied the path of {}", name_of(path)),
            _ => format!("Copied {} paths", paths.len()),
        };
        tell(NotificationType::Success, title, None, window, cx);
    }

    /// Asks for a new name for the photo or folder at `path`. A photo's extension stays, and the
    /// other files of its shot in the folder are offered to be renamed with it, so a RAW+HEIF
    /// pair stays a pair.
    fn rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let entries = state.entries();
        let Some(entry) = entries.iter().find(|entry| entry.path == path).cloned() else {
            return;
        };
        let others: Vec<Entry> = if entry.is_folder() {
            Vec::new()
        } else {
            let key = shot_key(&entry.path);
            entries
                .iter()
                .filter(|other| {
                    other.is_image() && other.path != entry.path && shot_key(&other.path) == key
                })
                .cloned()
                .collect()
        };
        let taken: Vec<String> = entries
            .iter()
            .filter(|other| other.path != entry.path && !others.contains(other))
            .map(|other| other.name.clone())
            .collect();
        let (name, extension) = if entry.is_folder() {
            (entry.name.clone(), None)
        } else {
            split_extension(&entry.name)
        };
        let request = Request {
            title: "Rename",
            name,
            extension,
            others: others
                .iter()
                .map(|other| Other {
                    label: format!("Also rename {}", other.name),
                    extension: split_extension(&other.name).1.unwrap_or_default(),
                })
                .collect(),
            taken,
            confirm: "Rename",
            rules: Rules::File,
        };
        let browser = cx.weak_entity();
        name_dialog::open_dialog(
            request,
            move |named, window, cx| {
                let _ = browser.update(cx, |browser, cx| {
                    browser.rename_to(&entry, &others, named, window, cx);
                });
            },
            window,
            cx,
        );
    }

    /// Renames `entry`, and those of `others` ticked, to the name given, in the background.
    fn rename_to(
        &mut self,
        entry: &Entry,
        others: &[Entry],
        named: Named,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.renaming.is_some() {
            return;
        }
        let new_name = |old: &str| {
            if entry.is_folder() {
                named.name.clone()
            } else {
                let (_, extension) = split_extension(old);
                format!("{}{}", named.name, extension.unwrap_or_default())
            }
        };
        let renames: Vec<(PathBuf, String)> = std::iter::once(entry)
            .chain(
                others
                    .iter()
                    .zip(&named.others)
                    .filter(|(_, ticked)| **ticked)
                    .map(|(other, _)| other),
            )
            .map(|entry| (entry.path.clone(), new_name(&entry.name)))
            .filter(|(path, name)| path.file_name() != Some(OsStr::new(name)))
            .collect();
        if renames.is_empty() {
            return;
        }
        let olds: Vec<PathBuf> = renames.iter().map(|(path, _)| path.clone()).collect();
        let first = entry.name.clone();
        let work = cx.background_spawn(async move {
            let news = fileops::rename_all(&renames)?;
            // Each file as it is under its new name, so Undo can tell it from another given the
            // name since.
            let stamps: Vec<Option<Stamp>> = news.iter().map(|new| Stamp::read(new)).collect();
            anyhow::Ok((news, stamps))
        });
        self.renaming = Some(cx.spawn_in(window, async move |browser, cx| {
            let result = work.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.renaming = None;
                match result {
                    Ok((news, stamps)) => {
                        let renames: Vec<(PathBuf, PathBuf)> = olds.into_iter().zip(news).collect();
                        browser.renamed(&renames, cx);
                        let change = Change::Renamed { renames, stamps };
                        browser.record(ActionKind::Rename, vec![change], cx);
                    }
                    Err(error) => tell(
                        NotificationType::Error,
                        format!("Couldn't rename {first}"),
                        Some(reason(&error)),
                        window,
                        cx,
                    ),
                }
                browser.update_menus(cx);
            });
        }));
        self.update_menus(cx);
    }

    /// Shows entries under the new names they were given, without listing the folder again. A
    /// photo the viewer shows stays on screen, and the tree shows each under its new name.
    pub(super) fn renamed(&mut self, renamed: &[(PathBuf, PathBuf)], cx: &mut Context<Self>) {
        let changed = self.state.update(cx, |state, cx| {
            let changed = state.rename_entries(renamed);
            if changed {
                cx.notify();
            }
            changed
        });
        let news: Vec<PathBuf> = renamed.iter().map(|(_, new)| new.clone()).collect();
        self.tree.update(cx, |tree, cx| tree.show_made(&news, cx));
        let Some(viewer) = self.viewer.clone().filter(|_| changed) else {
            return;
        };
        let state = self.state.read(cx);
        let entries = state.entries().to_vec();
        self.viewer_contents = state.contents_version();
        viewer.update(cx, |viewer, cx| viewer.renamed(renamed, &entries, cx));
    }

    /// Opens the dialog that moves or copies `photos`, chosen as `scope` says, into one folder.
    fn transfer(
        &mut self,
        kind: Kind,
        photos: Vec<Entry>,
        scope: Scope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.location(cx) else {
            return;
        };
        if photos.is_empty() {
            return;
        }
        let bin = self.system.bin.clone();
        let dialog = move_by_format::open_dialog_to(folder, &photos, scope, kind, bin, window, cx);
        self.move_events = Some(cx.subscribe_in(&dialog, window, Self::on_move_event));
    }

    /// Asks before deleting every photo of the folder. Its folders stay.
    pub(super) fn delete_all_photos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let photos: Vec<PathBuf> = state
            .entries()
            .iter()
            .filter(|entry| entry.is_image())
            .map(|entry| entry.path.clone())
            .collect();
        let folders = state
            .entries()
            .iter()
            .filter(|entry| entry.is_folder())
            .count();
        if !photos.is_empty() {
            self.ask_to_delete(photos, folders, window, cx);
        }
    }

    /// Opens Explorer with `paths` selected, or with none, on the open folder.
    fn show_in_explorer(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = paths
            .first()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .or_else(|| self.location(cx))
        else {
            return;
        };
        let shell = self.system.shell.clone();
        let work = cx.background_spawn(async move { shell.show_in_explorer(&folder, &paths) });
        self.asking = Some(cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = work.await {
                let _ = cx.update(|window, cx| {
                    tell(
                        NotificationType::Error,
                        "Couldn't open Explorer".to_owned(),
                        Some(reason(&error)),
                        window,
                        cx,
                    );
                });
            }
        }));
    }

    /// Opens Windows' Properties window for `paths`.
    fn show_properties(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let what = match paths.as_slice() {
            [path] => name_of(path),
            _ => format!("{} items", paths.len()),
        };
        let shell = self.system.shell.clone();
        let work = cx.background_spawn(async move { shell.show_properties(&paths) });
        self.asking = Some(cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = work.await {
                let _ = cx.update(|window, cx| {
                    tell(
                        NotificationType::Error,
                        format!("Couldn't show the properties of {what}"),
                        Some(reason(&error)),
                        window,
                        cx,
                    );
                });
            }
        }));
    }

    /// Asks before opening the file at `path`, double-clicked in the folder tree, in the app
    /// Windows has for it, once Windows has said which app that is, or that it's a program.
    pub(super) fn ask_to_open(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.system.shell.clone();
        let asked = cx.background_spawn({
            let path = path.clone();
            async move { shell.opener(&path) }
        });
        self.opening = Some(cx.spawn_in(window, async move |browser, cx| {
            let opener = asked.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.opening = None;
                let name = name_of(&path);
                match opener {
                    Ok(opener) => {
                        let browser = cx.weak_entity();
                        open_file::open_dialog(
                            &name,
                            &opener,
                            move |window, cx| {
                                let _ = browser.update(cx, |browser, cx| {
                                    browser.open_in_app(path.clone(), window, cx);
                                });
                            },
                            window,
                            cx,
                        );
                    }
                    Err(error) => tell(
                        NotificationType::Error,
                        format!("Couldn't open {name}"),
                        Some(reason(&error)),
                        window,
                        cx,
                    ),
                }
            });
        }));
    }

    /// Opens the file at `path` in the app Windows has for it, as a double-click in Explorer
    /// does. Windows says itself what goes wrong once it's asked.
    fn open_in_app(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let shell = self.system.shell.clone();
        let work = cx.background_spawn({
            let path = path.clone();
            async move { shell.open(&path) }
        });
        self.opening = Some(cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = work.await {
                let _ = cx.update(|window, cx| {
                    tell(
                        NotificationType::Error,
                        format!("Couldn't open {}", name_of(&path)),
                        Some(reason(&error)),
                        window,
                        cx,
                    );
                });
            }
        }));
    }

    /// Reads what the photo at `path` says about itself, in the background, and shows it.
    fn show_photo_details(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let read = cx.background_spawn({
            let path = path.clone();
            async move { details::photo_details(&path) }
        });
        self.asking = Some(cx.spawn_in(window, async move |_, cx| {
            let result = read.await;
            let _ = cx.update(|window, cx| match result {
                Ok(details) => photo_details::open_dialog(&path, &details, window, cx),
                Err(error) => tell(
                    NotificationType::Error,
                    format!("Couldn't read the details of {}", name_of(&path)),
                    Some(reason(&error)),
                    window,
                    cx,
                ),
            });
        }));
    }

    /// Asks for a name and makes a folder of it in the open folder, then selects it there.
    pub(super) fn new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.available::<NewFolder>(cx) {
            return;
        }
        let Some(folder) = self.location(cx) else {
            return;
        };
        let taken: Vec<String> = self
            .state
            .read(cx)
            .entries()
            .iter()
            .map(|entry| entry.name.clone())
            .collect();
        let request = Request {
            title: "New Folder",
            name: free_name("New folder", &taken),
            extension: None,
            others: Vec::new(),
            taken,
            confirm: "Make Folder",
            rules: Rules::File,
        };
        let browser = cx.weak_entity();
        name_dialog::open_dialog(
            request,
            move |named, window, cx| {
                let _ = browser.update(cx, |browser, cx| {
                    browser.make_folder(folder.clone(), named.name, window, cx);
                });
            },
            window,
            cx,
        );
    }

    fn make_folder(
        &mut self,
        folder: PathBuf,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = cx.background_spawn(async move { fileops::new_folder(&folder, &name) });
        self.asking = Some(cx.spawn_in(window, async move |browser, cx| {
            let result = work.await;
            let _ = browser.update_in(cx, |browser, window, cx| match result {
                Ok(made) => {
                    browser.tree.update(cx, |tree, cx| {
                        tree.show_made(std::slice::from_ref(&made), cx)
                    });
                    let change = Change::MadeFolder(made.clone());
                    browser.record(ActionKind::NewFolder, vec![change], cx);
                    let request = browser.state.update(cx, |state, cx| {
                        cx.notify();
                        state.refresh_selecting(made)
                    });
                    if let Some(request) = request {
                        browser.load(request, cx);
                    }
                }
                Err(error) => tell(
                    NotificationType::Error,
                    "Couldn't make the folder".to_owned(),
                    Some(reason(&error)),
                    window,
                    cx,
                ),
            });
        }));
    }

    /// Sorts by `key`, the way it's sorted now, as a click on the column's header does.
    pub(super) fn sort_by(&mut self, key: SortKey, cx: &mut Context<Self>) {
        let direction = self.state.read(cx).sort().direction;
        self.set_sort(SortOrder { key, direction }, cx);
    }

    pub(super) fn sort_direction(&mut self, direction: SortDirection, cx: &mut Context<Self>) {
        let key = self.state.read(cx).sort().key;
        self.set_sort(SortOrder { key, direction }, cx);
    }

    fn set_sort(&mut self, order: SortOrder, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.set_sort(order);
            cx.notify();
        });
        AppSettings::update(cx, |settings| settings.sort = SavedSort::of(order));
    }
}

/// Says how Copy as JPEG went for `photos`, given what became of each, in order: the JPEGs put on
/// the clipboard, counted once each, as the formats of a shot share one, what an ARW's was made
/// of where that's not plain, and why the others couldn't be made.
fn said_how_jpegs_went(
    photos: &[PathBuf],
    made: Vec<anyhow::Result<Shared>>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut jpegs: Vec<PathBuf> = Vec::new();
    // Looked up rather than searched for, as thousands can be copied at once.
    let mut counted: HashSet<PathBuf> = HashSet::new();
    let copying: HashSet<&Path> = photos.iter().map(PathBuf::as_path).collect();
    let mut copied = 0;
    let mut failed = Vec::new();
    // The JPEGs of ARWs made of the HIF of their shot, which wasn't copied with them.
    let mut of_heifs: Vec<PathBuf> = Vec::new();
    // The ARWs whose HIF couldn't be read.
    let mut instead = Vec::new();
    for (photo, made) in photos.iter().zip(made) {
        let shared = match made {
            Ok(shared) => shared,
            Err(error) => {
                failed.push(format!("{}: {}", name_of(photo), reason(&error)));
                continue;
            }
        };
        copied += 1;
        if counted.insert(shared.jpeg.clone()) {
            jpegs.push(shared.jpeg.clone());
        }
        match shared.made_of {
            MadeOf::Heif(heif) if heif != *photo && !copying.contains(heif.as_path()) => {
                of_heifs.push(shared.jpeg);
            }
            MadeOf::CameraJpegInstead { heif, reason } => instead.push(format!(
                "the camera's JPEG of {}, as {} couldn't be read ({})",
                name_of(photo),
                name_of(&heif),
                tidy(&reason)
            )),
            _ => {}
        }
    }
    let (kind, title) = match (jpegs.as_slice(), failed.len()) {
        ([jpeg], 0) => (
            NotificationType::Success,
            format!("Copied {}", name_of(jpeg)),
        ),
        (_, 0) => (
            NotificationType::Success,
            format!("Copied {} photos to share", jpegs.len()),
        ),
        ([], _) => (
            NotificationType::Error,
            match photos {
                [photo] => format!("Couldn't make a JPEG of {}", name_of(photo)),
                _ => format!("Couldn't make JPEGs of {} photos", photos.len()),
            },
        ),
        (_, _) => (
            NotificationType::Warning,
            format!("Copied {copied} of {} photos to share", photos.len()),
        ),
    };
    // A JPEG less good than it could be draws the eye.
    let kind = match kind {
        NotificationType::Success if !instead.is_empty() => NotificationType::Warning,
        kind => kind,
    };
    let of_heifs = match of_heifs.as_slice() {
        [] => None,
        [_] if jpegs.len() == 1 => Some("made from its HIF".to_owned()),
        [jpeg] => Some(format!("{} made from its HIF", name_of(jpeg))),
        _ => Some(format!("{} made from their HIFs", of_heifs.len())),
    };
    let mut parts = Vec::new();
    if let ([], [only]) = (jpegs.as_slice(), failed.as_slice()) {
        // The title names the photo already.
        parts.push(
            only.split_once(": ")
                .map_or(only.clone(), |(_, why)| why.to_owned()),
        );
    } else if !failed.is_empty() {
        parts.push(failed.join("; "));
    }
    parts.extend(instead);
    match (failed.is_empty(), of_heifs) {
        (true, Some(of_heifs)) => parts.push(format!("{of_heifs}, ready to paste")),
        (true, None) => parts.push("ready to paste".to_owned()),
        (false, of_heifs) => parts.extend(of_heifs),
    }
    tell(kind, title, Some(parts.join("; ")), window, cx);
}

/// What to add when `paths` are copied, unless `cut`, with an ARW among them: a chat takes an ARW
/// pasted as its raw file, which it can't show and which is mostly over its limit, so Copy as
/// JPEG is the one for sharing. Empty otherwise.
fn share_hint(paths: &[PathBuf], cut: bool) -> &'static str {
    let arw = |path: &PathBuf| ImageFormat::from_path(path) == Some(ImageFormat::Arw);
    match paths {
        _ if cut || !paths.iter().any(arw) => "",
        [_] => ". To share it in a chat, Copy as JPEG (Ctrl+Shift+C) copies its JPEG instead",
        _ => ". To share them in a chat, Copy as JPEG (Ctrl+Shift+C) copies JPEGs instead",
    }
}

/// Says how a file command went, in a notification that takes the place of the last one. A test
/// reads it as the title, and the detail after a colon.
pub(super) fn tell(
    kind: NotificationType,
    title: String,
    detail: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let label = SharedString::from(match &detail {
        Some(detail) => format!("{title}: {detail}"),
        None => title.clone(),
    });
    let detail = detail.map(SharedString::from);
    let note = Notification::new()
        .id::<FileNotice>()
        .with_type(kind)
        .title(title)
        .content(move |_, _, _| {
            div()
                .id("file-notice")
                .test_support()
                .aria_label(label.clone())
                .text_sm()
                .children(detail.clone())
                .into_any_element()
        });
    window.push_notification(note, cx);
}

/// Says that Save as JPEG… waits until the job under way is done.
fn tell_saving_waits(window: &mut Window, cx: &mut App) {
    tell(
        NotificationType::Info,
        "Saving waits for the job under way".to_owned(),
        Some("try again once it's done".to_owned()),
        window,
        cx,
    );
}

/// Why something failed, as a notification says it: the words of what went wrong, without
/// Windows' error number.
fn reason(error: &anyhow::Error) -> String {
    tidy(&error.root_cause().to_string())
}

/// The words of what went wrong, `text`, as a notification says them: without Windows' error
/// number or a full stop, from a capital letter.
fn tidy(text: &str) -> String {
    let text = match text.find(" (os error ") {
        Some(at) => &text[..at],
        None => text,
    };
    let text = text.trim_end_matches('.');
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub(super) fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// What comes after the name typed in the names of the JPEGs of an edit of `photos`: `.jpg` for
/// one photo, and for each format of a shot, its format first, as ` ARW.jpg`, so each has a name
/// of its own.
fn edit_endings(photos: &[PathBuf]) -> Vec<String> {
    if photos.len() < 2 {
        return vec![JPEG_EXTENSION.to_owned()];
    }
    photos
        .iter()
        .map(|photo| {
            let format = photo
                .extension()
                .map(|extension| extension.to_string_lossy().to_uppercase())
                .unwrap_or_default();
            format!(" {format}{JPEG_EXTENSION}")
        })
        .collect()
}

/// A file's name as the part to edit and its extension, with the dot: `DSC01234` and `.ARW`.
fn split_extension(name: &str) -> (String, Option<String>) {
    match name.rfind('.') {
        Some(at) if at > 0 => (name[..at].to_owned(), Some(name[at..].to_owned())),
        _ => (name.to_owned(), None),
    }
}

/// `name`, or with a number added as `name (2)`, whichever is the first not in `taken`.
fn free_name(name: &str, taken: &[String]) -> String {
    free_file_name(name, &[String::new()], taken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_name_at_its_last_dot() {
        assert_eq!(
            split_extension("DSC01234.ARW"),
            ("DSC01234".to_owned(), Some(".ARW".to_owned()))
        );
        assert_eq!(
            split_extension("Lisbon.2026.jpg"),
            ("Lisbon.2026".to_owned(), Some(".jpg".to_owned()))
        );
        assert_eq!(split_extension(".hidden"), (".hidden".to_owned(), None));
        assert_eq!(split_extension("README"), ("README".to_owned(), None));
    }

    #[test]
    fn a_new_folder_takes_the_first_free_name() {
        let taken = ["new folder".to_owned(), "New folder (2)".to_owned()];
        assert_eq!(free_name("New folder", &[]), "New folder");
        assert_eq!(free_name("New folder", &taken), "New folder (3)");
    }

    #[test]
    fn an_edit_takes_the_first_name_free_with_its_extension() {
        let taken = [
            "DSC00273.ARW".to_owned(),
            "DSC00273 EDIT.JPG".to_owned(),
            "DSC00273 edit (2)".to_owned(),
        ];
        let jpeg = [".jpg".to_owned()];
        // A folder called `DSC00273 edit (2)` doesn't take `DSC00273 edit (2).jpg`.
        assert_eq!(
            free_file_name("DSC00273 edit", &jpeg, &taken),
            "DSC00273 edit (2)"
        );
        assert_eq!(
            free_file_name("DSC00274 edit", &jpeg, &taken),
            "DSC00274 edit"
        );
    }

    #[test]
    fn a_shot_saves_a_jpeg_of_each_format_under_one_free_name() {
        let photo = |name: &str| PathBuf::from(format!("/DCIM/{name}"));
        assert_eq!(edit_endings(&[photo("DSC00001.ARW")]), [".jpg"]);
        let endings = edit_endings(&[photo("DSC00001.ARW"), photo("DSC00001.hif")]);
        assert_eq!(endings, [" ARW.jpg", " HIF.jpg"]);

        // Free for one format only isn't free: each JPEG takes the name with its own.
        let taken = ["DSC00001 edit HIF.jpg".to_owned()];
        assert_eq!(
            free_file_name("DSC00001 edit", &endings, &taken),
            "DSC00001 edit (2)"
        );
    }

    #[test]
    fn a_reason_reads_as_a_sentence_without_the_error_number() {
        let error = anyhow::anyhow!("access is denied. (os error 5)");
        assert_eq!(reason(&error), "Access is denied");
    }
}
