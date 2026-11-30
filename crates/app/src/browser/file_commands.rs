//! The file commands: Cut, Copy, Paste, Copy as JPEG, Copy Path, Rename…, Move to…, Copy to…,
//! Delete…, Show in Explorer, Properties, Photo Details… and New Folder…, for what's selected
//! or, in the viewer, for the photos it says, and the right-click menus that offer them. Also
//! opening a file double-clicked in the folder tree in its app, once a dialog has asked.
//!
//! Everything that touches a file or asks Windows runs in the background; what became of it
//! shows in a notification, which takes the place of the last one, in the viewer too.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardItem, Context, SharedString, TestSupportExt as _, Window, div};
use imangoe_core::browse::{Entry, EntryKind, SortDirection, SortKey, SortOrder, shot_key};
use imangoe_core::clipboard::ClipboardFiles;
use imangoe_core::format::ImageFormat;
use imangoe_core::{details, fileops};

use super::Browser;
use super::job::{Job, JobKind};
use crate::commands::{
    self, ContextItem, ContextMenu, CutFiles, FileAction, NewFolder, PasteFiles,
};
use crate::move_by_format::{self, Kind, Scope};
use crate::name_dialog::{self, Named, Request};
use crate::open_file;
use crate::photo_details;
use crate::settings::{AppSettings, SavedSort};

/// Names the notification that says how a file command went.
struct FileNotice;

/// The clipboard's sequence number once the browser had cut files to it, to tell when something
/// else has been put there.
pub(super) struct CutOnClipboard {
    sequence: u32,
}

/// A paste under way: what it took from the clipboard, and how many photos.
pub(super) struct Pasting {
    files: ClipboardFiles,
    photos: usize,
}

/// The photos among `paths`, from the clipboard, as entries to paste, and the names of the rest,
/// which are left out: folders, and files the browser doesn't list. A photo no longer there is
/// kept, for the paste to say so.
fn photos_among(paths: &[PathBuf]) -> (Vec<Entry>, Vec<String>) {
    let mut photos = Vec::new();
    let mut left_out = Vec::new();
    for path in paths {
        let format = ImageFormat::from_path(path);
        let metadata = fs::metadata(path).ok();
        let is_folder = metadata.as_ref().is_some_and(fs::Metadata::is_dir);
        match format {
            Some(format) if !is_folder => photos.push(Entry {
                path: path.clone(),
                name: name_of(path),
                kind: EntryKind::Image(format),
                size: metadata.as_ref().map(fs::Metadata::len),
                modified: metadata.and_then(|metadata| metadata.modified().ok()),
            }),
            _ => left_out.push(name_of(path)),
        }
    }
    (photos, left_out)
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
    fn available<A: 'static>(&self, cx: &App) -> bool {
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

    /// Pastes the photos on the clipboard into the open folder: copies them, or moves them once
    /// they were cut. Folders, and files that aren't photos, are left out, and a cut pasted back
    /// into its own folder does nothing.
    pub(super) fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let can_paste = self.available::<PasteFiles>(cx);
        let Some(folder) = self.location(cx).filter(|_| can_paste) else {
            return;
        };
        let clipboard = self.system.clipboard.clone();
        let read = cx.background_spawn(async move {
            let files = clipboard.files()?;
            anyhow::Ok(files.map(|files| {
                let (photos, left_out) = photos_among(&files.paths);
                (files, photos, left_out)
            }))
        });
        self.asking = Some(cx.spawn_in(window, async move |browser, cx| {
            let result = read.await;
            let _ = browser.update_in(cx, |browser, window, cx| match result {
                Ok(Some((files, photos, left_out))) => {
                    browser.start_paste(files, photos, left_out, &folder, window, cx);
                }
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
        mut photos: Vec<Entry>,
        left_out: Vec<String>,
        folder: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Cut photos in this folder already stay as they are, as Explorer leaves them: moved
        // onto themselves, they'd take a number.
        let all = photos.len();
        if files.cut {
            photos.retain(|photo| photo.path.parent() != Some(folder));
            if photos.is_empty() && all > 0 {
                return;
            }
        }
        if photos.is_empty() {
            if !left_out.is_empty() {
                tell(
                    NotificationType::Info,
                    "Nothing to paste".to_owned(),
                    Some(format!("Only photos are pasted: {}", left_out.join(", "))),
                    window,
                    cx,
                );
            }
            return;
        }
        let kind = if files.cut {
            Kind::MoveTo
        } else {
            Kind::CopyTo
        };
        let bin = self.system.bin.clone();
        let dialog = move_by_format::open_paste(&photos, left_out, kind, folder, bin, window, cx);
        self.move_events = Some(cx.subscribe_in(&dialog, window, Self::on_move_event));
        self.pasting = Some(Pasting {
            files,
            photos: photos.len(),
        });
    }

    /// A paste has stopped. Photos cut and pasted leave the clipboard, as Explorer has them
    /// do, and a paste that went well closes and says so.
    pub(super) fn finish_paste(
        &mut self,
        cancelled: bool,
        troubles: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        if !cancelled && !troubles {
            window.close_dialog(cx);
            let photos = match pasting.photos {
                1 => "1 photo".to_owned(),
                count => format!("{count} photos"),
            };
            let verb = if pasting.files.cut { "Moved" } else { "Pasted" };
            tell(
                NotificationType::Success,
                format!("{verb} {photos} here"),
                None,
                window,
                cx,
            );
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
            let jpegs: Vec<PathBuf> = made
                .iter()
                .filter_map(|made| made.as_ref().ok())
                .cloned()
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
            others: others.iter().map(|other| other.name.clone()).collect(),
            taken,
            confirm: "Rename",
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
        let work = cx.background_spawn(async move { fileops::rename_all(&renames) });
        self.renaming = Some(cx.spawn_in(window, async move |browser, cx| {
            let result = work.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.renaming = None;
                match result {
                    Ok(news) => {
                        let renamed: Vec<(PathBuf, PathBuf)> = olds.into_iter().zip(news).collect();
                        browser.renamed(&renamed, cx);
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
    fn renamed(&mut self, renamed: &[(PathBuf, PathBuf)], cx: &mut Context<Self>) {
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

/// Says how Copy as JPEG went for `photos`, given what became of each, in order: the JPEG put on
/// the clipboard, or why none could be made.
fn said_how_jpegs_went(
    photos: &[PathBuf],
    made: Vec<anyhow::Result<PathBuf>>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut jpegs = Vec::new();
    let mut failed = Vec::new();
    for (photo, made) in photos.iter().zip(made) {
        match made {
            Ok(jpeg) => jpegs.push(jpeg),
            Err(error) => failed.push(format!("{}: {}", name_of(photo), reason(&error))),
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
            format!("Copied {} of {} photos to share", jpegs.len(), photos.len()),
        ),
    };
    let detail = if failed.is_empty() {
        "ready to paste".to_owned()
    } else if let ([], [only]) = (jpegs.as_slice(), failed.as_slice()) {
        // The title names the photo already.
        only.split_once(": ")
            .map_or(only.clone(), |(_, why)| why.to_owned())
    } else {
        failed.join("; ")
    };
    tell(kind, title, Some(detail), window, cx);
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

/// Why something failed, as a notification says it: the words of what went wrong, without
/// Windows' error number.
fn reason(error: &anyhow::Error) -> String {
    let text = error.root_cause().to_string();
    let text = match text.find(" (os error ") {
        Some(at) => text[..at].to_owned(),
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

/// A file's name as the part to edit and its extension, with the dot: `DSC01234` and `.ARW`.
fn split_extension(name: &str) -> (String, Option<String>) {
    match name.rfind('.') {
        Some(at) if at > 0 => (name[..at].to_owned(), Some(name[at..].to_owned())),
        _ => (name.to_owned(), None),
    }
}

/// `name`, or with a number added as `name (2)`, whichever is the first not in `taken`.
fn free_name(name: &str, taken: &[String]) -> String {
    let is_taken = |candidate: &str| {
        let lower = candidate.to_lowercase();
        taken.iter().any(|taken| taken.to_lowercase() == lower)
    };
    (1..)
        .map(|number| match number {
            1 => name.to_owned(),
            number => format!("{name} ({number})"),
        })
        .find(|candidate| !is_taken(candidate))
        .unwrap_or_else(|| name.to_owned())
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
    fn a_reason_reads_as_a_sentence_without_the_error_number() {
        let error = anyhow::anyhow!("access is denied. (os error 5)");
        assert_eq!(reason(&error), "Access is denied");
    }
}
