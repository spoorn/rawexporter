//! The file commands: Copy Image, Copy Path, Rename…, Move to…, Copy to…, Delete…, Show in
//! Explorer, Properties, Photo Details… and New Folder…, for what's selected or, in the viewer,
//! for the photos it says, and the right-click menus that offer them.
//!
//! Everything that touches a file or asks Windows runs in the background; what became of it
//! shows in a notification, which takes the place of the last one, in the viewer too.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardItem, Context, SharedString, TestSupportExt as _, Window, div};
use imangoe_core::browse::{Entry, SortDirection, SortKey, SortOrder, shot_key};
use imangoe_core::{details, fileops};

use super::Browser;
use crate::commands::{self, ContextItem, ContextMenu, FileAction};
use crate::move_by_format::{self, Kind, Scope};
use crate::name_dialog::{self, Named, Request};
use crate::photo_details;
use crate::settings::{AppSettings, SavedSort};

/// Names the notification that says how a file command went.
struct FileNotice;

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
            .filter(|entry| !entry.is_folder())
            .map(|entry| entry.path.clone())
            .collect();
        match action {
            FileAction::CopyImage => {
                if let [photo] = photos.as_slice() {
                    self.copy_image(photo.clone(), window, cx);
                }
            }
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
                let photos: Vec<Entry> = selected.into_iter().filter(|e| !e.is_folder()).collect();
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
            (FileAction::CopyImage, [photo]) => self.copy_image(photo.clone(), window, cx),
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

    /// Puts the photo at `path` on the clipboard as a picture, decoded in the background. Asked
    /// again meanwhile, the newer photo goes there instead.
    fn copy_image(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = name_of(&path);
        let clipboard = self.system.clipboard.clone();
        let work = cx.background_spawn(async move { clipboard.copy_image(&path) });
        self.copying = Some(cx.spawn_in(window, async move |browser, cx| {
            let result = work.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.copying = None;
                match result {
                    Ok((width, height)) => tell(
                        NotificationType::Success,
                        format!("Copied {name}"),
                        Some(format!("{width} × {height}, ready to paste")),
                        window,
                        cx,
                    ),
                    Err(error) => tell(
                        NotificationType::Error,
                        format!("Couldn't copy {name}"),
                        Some(reason(&error)),
                        window,
                        cx,
                    ),
                }
            });
        }));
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
                    !other.is_folder() && other.path != entry.path && shot_key(&other.path) == key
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
        let folder = entry.is_folder();
        let work = cx.background_spawn(async move { fileops::rename_all(&renames) });
        self.renaming = Some(cx.spawn_in(window, async move |browser, cx| {
            let result = work.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.renaming = None;
                match result {
                    Ok(news) => {
                        let renamed: Vec<(PathBuf, PathBuf)> = olds.into_iter().zip(news).collect();
                        browser.renamed(&renamed, folder, cx);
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
    /// photo the viewer shows stays on screen; a folder renamed shows in the tree under its name.
    fn renamed(&mut self, renamed: &[(PathBuf, PathBuf)], folder: bool, cx: &mut Context<Self>) {
        let changed = self.state.update(cx, |state, cx| {
            let changed = state.rename_entries(renamed);
            if changed {
                cx.notify();
            }
            changed
        });
        if folder {
            let news: Vec<PathBuf> = renamed.iter().map(|(_, new)| new.clone()).collect();
            self.tree.update(cx, |tree, cx| tree.show_made(&news, cx));
        }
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
            .filter(|entry| !entry.is_folder())
            .map(|entry| entry.path.clone())
            .collect();
        let folders = state.entries().len() - photos.len();
        if !photos.is_empty() && self.deleting.is_none() && self.renaming.is_none() {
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

/// Says how a file command went, in a notification that takes the place of the last one. A test
/// reads it as the title, and the detail after a colon.
fn tell(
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

fn name_of(path: &Path) -> String {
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
