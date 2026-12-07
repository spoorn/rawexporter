//! The browser's model: the current folder, the history around it, its contents, their order, how
//! they're shown and the selection.
//!
//! It contains no UI code, so its behavior is tested directly. The `Browser` view asks it for a
//! [`LoadRequest`] whenever the folder changes, lists that folder off the UI thread, and hands the
//! result back through [`BrowserState::finish_load`].

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use imangoe_core::browse::{Entry, EntryKind, Listing, SortOrder, sort_entries};
use imangoe_core::fileops;
use imangoe_core::format::ImageFormat;
use serde::{Deserialize, Serialize};

use super::selection::{Click, Layout, Movement, Selection};

/// How the content pane shows the folder. Both modes show the same entries and selection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    #[default]
    Thumbnails,
    Details,
}

/// What the content pane shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Contents {
    /// No folder has been opened yet.
    #[default]
    Empty,
    Loading,
    Loaded {
        entries: Vec<Entry>,
        unreadable: usize,
    },
    /// The folder couldn't be read; the message says why.
    Failed(String),
}

/// A folder to list. The generation identifies the request, so that a listing arriving after the
/// user has moved on is ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadRequest {
    pub path: PathBuf,
    pub generation: u64,
}

#[derive(Debug, Default)]
pub struct BrowserState {
    location: Option<PathBuf>,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    contents: Contents,
    sort: SortOrder,
    view: ViewMode,
    generation: u64,
    selection: Selection,
    /// The entries to select once the listing arrives: the folder the user just came from, or
    /// what an undo put back.
    select_on_load: Vec<PathBuf>,
    /// The photo to open in the viewer once the listing arrives: one double-clicked in the folder
    /// tree before its folder was listed.
    open_on_load: Option<PathBuf>,
    /// The photo the browser is to open in the viewer, once, now its folder is listed.
    open: Option<PathBuf>,
    /// A photo the browser was to open that its folder doesn't list, as a hidden one while hidden
    /// files are off, or one gone since, for the browser to say why, once.
    unlisted: Option<PathBuf>,
    /// A row the view should scroll into view.
    reveal: Option<usize>,
    /// Counts the changes to the contents.
    contents_version: u64,
    /// The entries cut to the clipboard, which the views draw faded until they're pasted, or
    /// the clipboard holds something else.
    cut: HashSet<PathBuf>,
}

impl BrowserState {
    pub fn location(&self) -> Option<&Path> {
        self.location.as_deref()
    }

    pub fn contents(&self) -> &Contents {
        &self.contents
    }

    /// Changes whenever the contents or their order do, so the viewer, which steps through its
    /// own list of the photos, can tell when to take a new one.
    pub fn contents_version(&self) -> u64 {
        self.contents_version
    }

    /// The current folder's entries in display order; empty until they have loaded.
    pub fn entries(&self) -> &[Entry] {
        match &self.contents {
            Contents::Loaded { entries, .. } => entries,
            _ => &[],
        }
    }

    pub fn sort(&self) -> SortOrder {
        self.sort
    }

    pub fn view(&self) -> ViewMode {
        self.view
    }

    /// Shows the folder in another mode. The entries, their order and the selection stay.
    pub fn set_view(&mut self, view: ViewMode) {
        self.view = view;
    }

    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// The row of the focused entry, which the keyboard moves from.
    pub fn focus_index(&self) -> Option<usize> {
        self.selection.focus_index(self.entries())
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn can_go_up(&self) -> bool {
        self.parent().is_some()
    }

    /// Opens `path`, putting the current folder in the back history. Opening the current folder
    /// again refreshes it instead.
    pub fn navigate(&mut self, path: PathBuf) -> LoadRequest {
        if self.location.as_ref() == Some(&path) {
            return self.reload(path);
        }
        let previous = self.location.replace(path.clone());
        if let Some(previous) = &previous {
            self.back.push(previous.clone());
        }
        self.forward.clear();
        self.open(path, previous)
    }

    pub fn back(&mut self) -> Option<LoadRequest> {
        let path = self.back.pop()?;
        let previous = self.location.replace(path.clone());
        if let Some(previous) = &previous {
            self.forward.push(previous.clone());
        }
        Some(self.open(path, previous))
    }

    pub fn forward(&mut self) -> Option<LoadRequest> {
        let path = self.forward.pop()?;
        let previous = self.location.replace(path.clone());
        if let Some(previous) = &previous {
            self.back.push(previous.clone());
        }
        Some(self.open(path, previous))
    }

    /// Opens the parent folder as a new step in the history; `None` at the top of a drive.
    pub fn up(&mut self) -> Option<LoadRequest> {
        let parent = self.parent()?.to_path_buf();
        Some(self.navigate(parent))
    }

    /// Lists the current folder again. What's shown, and what's selected, stay until the new
    /// listing arrives.
    pub fn refresh(&mut self) -> Option<LoadRequest> {
        let path = self.location.clone()?;
        Some(self.reload(path))
    }

    /// Lists the current folder again, as [`BrowserState::refresh`] does, and selects the entry
    /// at `path` once it's listed: a folder just made in it.
    pub fn refresh_selecting(&mut self, path: PathBuf) -> Option<LoadRequest> {
        self.refresh_selecting_all(vec![path])
    }

    /// Lists the current folder again, as [`BrowserState::refresh`] does, and selects the
    /// entries at `paths` once it's listed: what an undo put back in it.
    pub fn refresh_selecting_all(&mut self, paths: Vec<PathBuf>) -> Option<LoadRequest> {
        let request = self.refresh()?;
        self.select_on_load = paths;
        Some(request)
    }

    /// Opens the folder of the photo at `photo`, as [`BrowserState::navigate`] does, to select the
    /// photo once it's listed, and have the browser open it then ([`BrowserState::take_open`]).
    /// `None` for a path in no folder.
    pub fn navigate_to_photo(&mut self, photo: PathBuf) -> Option<LoadRequest> {
        let folder = photo.parent()?.to_path_buf();
        let request = self.navigate(folder);
        self.open_when_listed(photo);
        Some(request)
    }

    /// Selects the photo at `photo` once the folder being listed is, and has the browser open it
    /// then ([`BrowserState::take_open`]). Opening another folder first forgets it.
    pub fn open_when_listed(&mut self, photo: PathBuf) {
        self.select_on_load = vec![photo.clone()];
        self.open_on_load = Some(photo);
    }

    /// The photo to open in the viewer, once: one asked for before its folder was listed, now it
    /// is.
    pub fn take_open(&mut self) -> Option<PathBuf> {
        self.open.take()
    }

    /// A photo asked to open that its folder, now listed, doesn't list, once.
    pub fn take_unlisted(&mut self) -> Option<PathBuf> {
        self.unlisted.take()
    }

    /// Shows a finished listing, sorted. Returns false, changing nothing, when the request is out
    /// of date because the user has moved on since. A listing sorted already, as the browser
    /// sorts one off the UI thread, takes a single pass to check.
    pub fn finish_load(&mut self, generation: u64, result: Result<Listing, String>) -> bool {
        if generation != self.generation {
            return false;
        }
        self.contents_version += 1;
        let mut select = std::mem::take(&mut self.select_on_load);
        let open = self.open_on_load.take();
        self.contents = match result {
            Ok(listing) => {
                let mut entries = listing.entries;
                sort_entries(&mut entries, self.sort);
                // Gone since, or never a photo the folder shows, it isn't opened, and the browser
                // says why. One named in another case, as typed after `imangoe` in a terminal, is
                // the photo Windows would open for it, selected as the folder lists it.
                self.open = open.and_then(|photo| {
                    let Some(listed) = listed_photo(&entries, &photo) else {
                        self.unlisted = Some(photo);
                        return None;
                    };
                    for path in select.iter_mut().filter(|path| **path == photo) {
                        path.clone_from(&listed);
                    }
                    Some(listed)
                });
                self.selection.retain(&entries);
                if self.selection.select_paths(&entries, &select) {
                    self.reveal = self.selection.focus_index(&entries);
                }
                Contents::Loaded {
                    entries,
                    unreadable: listing.unreadable,
                }
            }
            Err(message) => Contents::Failed(message),
        };
        true
    }

    /// Takes the entries at `paths` out of what's shown, as once they're deleted, without listing
    /// the folder again. The others keep their order and their selection. When nothing else stays
    /// selected and the focus went with them, the entry that takes the focused one's place is
    /// selected, or the last one past the end, so the next can be deleted at once. Returns false,
    /// changing nothing, when none of them is shown.
    pub fn remove_entries(&mut self, paths: &[PathBuf]) -> bool {
        let Contents::Loaded { entries, .. } = &mut self.contents else {
            return false;
        };
        let before = entries.len();
        let focus = self.selection.focus_index(entries);
        // Looked up rather than searched for, as thousands can go at once.
        let gone: HashSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
        // Where the focus lands: the first entry after the focused one that stays.
        let next = focus.map(|focus| {
            entries[..focus]
                .iter()
                .filter(|entry| !gone.contains(entry.path.as_path()))
                .count()
        });
        entries.retain(|entry| !gone.contains(entry.path.as_path()));
        if entries.len() == before {
            return false;
        }
        self.selection.retain(entries);
        if self.selection.is_empty()
            && let Some(next) = next
            && !entries.is_empty()
        {
            let index = next.min(entries.len() - 1);
            self.selection.click(entries, index, Click::Only);
            self.reveal = Some(index);
        }
        self.contents_version += 1;
        true
    }

    /// Gives entries the new paths they've been renamed to, given with their old ones, without
    /// listing the folder again, and sorts them again. They stay selected if they were. A file
    /// renamed to a name the browser doesn't list, as one without a photo's extension, leaves.
    /// Returns false, changing nothing, when none of them is shown.
    pub fn rename_entries(&mut self, renamed: &[(PathBuf, PathBuf)]) -> bool {
        let Contents::Loaded { entries, .. } = &mut self.contents else {
            return false;
        };
        let mut changed = false;
        entries.retain_mut(|entry| {
            let Some((_, new)) = renamed.iter().find(|(old, _)| *old == entry.path) else {
                return true;
            };
            changed = true;
            entry.path = new.clone();
            entry.name = new
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            match entry.kind {
                EntryKind::Folder | EntryKind::File => true,
                EntryKind::Image(_) => match ImageFormat::from_path(new) {
                    Some(format) => {
                        entry.kind = EntryKind::Image(format);
                        true
                    }
                    None => false,
                },
            }
        });
        if !changed {
            return false;
        }
        sort_entries(entries, self.sort);
        self.selection.rename(renamed);
        self.selection.retain(entries);
        self.reveal = self.selection.focus_index(entries);
        self.contents_version += 1;
        true
    }

    /// Changes the selection the way a right-click on the entry at `index` does: it selects the
    /// entry alone unless it's selected already.
    pub fn right_click(&mut self, index: usize) {
        if let Contents::Loaded { entries, .. } = &self.contents {
            self.selection.right_click(entries, index);
        }
    }

    /// Selects nothing, as a click on the space between the entries does.
    pub fn clear_selection(&mut self) {
        self.selection.clear();
    }

    /// The entries at `paths` were cut to the clipboard, in place of any cut before.
    pub fn set_cut(&mut self, paths: &[PathBuf]) {
        self.cut = paths.iter().cloned().collect();
    }

    /// Nothing is cut any more. Returns false, changing nothing, when nothing was.
    pub fn clear_cut(&mut self) -> bool {
        if self.cut.is_empty() {
            return false;
        }
        self.cut.clear();
        true
    }

    /// Whether the entry at `path` was cut to the clipboard.
    pub fn is_cut(&self, path: &Path) -> bool {
        self.cut.contains(path)
    }

    /// Changes the sort order, re-sorting what's shown. The selection stays with its entries.
    pub fn set_sort(&mut self, sort: SortOrder) {
        self.sort = sort;
        if let Contents::Loaded { entries, .. } = &mut self.contents {
            sort_entries(entries, sort);
            self.contents_version += 1;
        }
        self.reveal = self.focus_index();
    }

    /// Changes the selection the way a click on the row at `index` does.
    pub fn click(&mut self, index: usize, click: Click) {
        if let Contents::Loaded { entries, .. } = &self.contents {
            self.selection.click(entries, index, click);
        }
    }

    /// Selects only the entry at `path`, as a click on it does, and asks the view to scroll it
    /// into view: the photo the viewer shows, so Esc comes back to it. Returns false, changing
    /// nothing, when the folder doesn't list it.
    pub fn select_path(&mut self, path: &Path) -> bool {
        let Contents::Loaded { entries, .. } = &self.contents else {
            return false;
        };
        let Some(index) = entries.iter().position(|entry| entry.path == path) else {
            return false;
        };
        self.selection.click(entries, index, Click::Only);
        self.reveal = Some(index);
        true
    }

    /// Moves the focus with the keyboard, selecting what it lands on, or extending the selection
    /// to it. `layout` is how the view arranges the entries. Returns the new focused entry.
    pub fn move_focus(
        &mut self,
        movement: Movement,
        layout: Layout,
        extend: bool,
    ) -> Option<usize> {
        let Contents::Loaded { entries, .. } = &self.contents else {
            return None;
        };
        let row = self
            .selection
            .move_focus(entries, movement, layout, extend)?;
        self.reveal = Some(row);
        Some(row)
    }

    pub fn select_all(&mut self) {
        if let Contents::Loaded { entries, .. } = &self.contents {
            self.selection.select_all(entries);
        }
    }

    /// The row the view should scroll into view, once.
    pub fn take_reveal(&mut self) -> Option<usize> {
        self.reveal.take()
    }

    fn parent(&self) -> Option<&Path> {
        self.location.as_deref()?.parent()
    }

    /// Starts listing a newly opened folder. Whatever was shown and selected goes; if the folder
    /// holds the one the user came from, that gets selected once listed.
    fn open(&mut self, path: PathBuf, came_from: Option<PathBuf>) -> LoadRequest {
        self.contents = Contents::Loading;
        self.contents_version += 1;
        self.selection.clear();
        self.select_on_load = came_from.into_iter().collect();
        self.open_on_load = None;
        self.open = None;
        self.unlisted = None;
        self.reveal = None;
        self.reload(path)
    }

    fn reload(&mut self, path: PathBuf) -> LoadRequest {
        self.generation += 1;
        LoadRequest {
            path,
            generation: self.generation,
        }
    }
}

/// Where `entries` list the photo at `photo`: there, or else at its name in another case, which
/// Windows takes for the same name. A folder that keeps case, as one made for Linux can, may hold
/// both, so the one named comes first.
fn listed_photo(entries: &[Entry], photo: &Path) -> Option<PathBuf> {
    let photos = || entries.iter().filter(|entry| entry.is_image());
    photos()
        .find(|entry| entry.path == photo)
        .or_else(|| photos().find(|entry| fileops::same_path(&entry.path, photo)))
        .map(|entry| entry.path.clone())
}

#[cfg(test)]
mod tests {
    use imangoe_core::browse::{EntryKind, SortDirection, SortKey};
    use imangoe_core::format::ImageFormat;

    use super::*;

    fn path(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    fn image(name: &str, size: u64) -> Entry {
        Entry {
            path: path(&format!(r"C:\Photos\{name}")),
            name: name.to_owned(),
            kind: EntryKind::Image(ImageFormat::Jpeg),
            size: Some(size),
            modified: None,
        }
    }

    fn folder(parent: &str, name: &str) -> Entry {
        Entry {
            path: Path::new(parent).join(name),
            name: name.to_owned(),
            kind: EntryKind::Folder,
            size: None,
            modified: None,
        }
    }

    fn listing(entries: Vec<Entry>) -> Result<Listing, String> {
        Ok(Listing {
            entries,
            unreadable: 0,
        })
    }

    fn names(state: &BrowserState) -> Vec<&str> {
        state
            .entries()
            .iter()
            .map(|entry| entry.name.as_str())
            .collect()
    }

    fn selected(state: &BrowserState) -> Vec<&str> {
        state
            .selection()
            .selected_entries(state.entries())
            .map(|entry| entry.name.as_str())
            .collect()
    }

    /// A state showing `C:\Photos` with images a.jpg (size 1), b.jpg (2) and c.jpg (3).
    fn photos() -> BrowserState {
        let mut state = BrowserState::default();
        let request = state.navigate(path(r"C:\Photos"));
        state.finish_load(
            request.generation,
            listing(vec![
                image("c.jpg", 3),
                image("a.jpg", 1),
                image("b.jpg", 2),
            ]),
        );
        state
    }

    #[test]
    fn starts_empty_with_nowhere_to_go() {
        let state = BrowserState::default();

        assert_eq!(state.location(), None);
        assert_eq!(state.contents(), &Contents::Empty);
        assert!(!state.can_go_back());
        assert!(!state.can_go_forward());
        assert!(!state.can_go_up());
    }

    #[test]
    fn navigating_shows_loading_and_records_history() {
        let mut state = BrowserState::default();

        let request = state.navigate(path(r"C:\Photos"));
        assert_eq!(request.path, path(r"C:\Photos"));
        assert_eq!(state.contents(), &Contents::Loading);
        assert!(!state.can_go_back());

        state.navigate(path(r"C:\Photos\2026"));
        assert_eq!(state.location(), Some(Path::new(r"C:\Photos\2026")));
        assert!(state.can_go_back());
        assert!(!state.can_go_forward());
    }

    #[test]
    fn goes_back_and_forward_through_the_history() {
        let mut state = BrowserState::default();
        state.navigate(path(r"C:\A"));
        state.navigate(path(r"C:\B"));
        state.navigate(path(r"C:\C"));

        assert_eq!(state.back().unwrap().path, path(r"C:\B"));
        assert_eq!(state.back().unwrap().path, path(r"C:\A"));
        assert_eq!(state.back(), None);
        assert_eq!(state.forward().unwrap().path, path(r"C:\B"));
        assert_eq!(state.location(), Some(Path::new(r"C:\B")));
        assert!(state.can_go_back());
        assert!(state.can_go_forward());
        assert_eq!(state.forward().unwrap().path, path(r"C:\C"));
        assert_eq!(state.forward(), None);
    }

    #[test]
    fn navigating_after_going_back_drops_the_forward_history() {
        let mut state = BrowserState::default();
        state.navigate(path(r"C:\A"));
        state.navigate(path(r"C:\B"));
        state.back();

        state.navigate(path(r"C:\D"));

        assert!(!state.can_go_forward());
        assert_eq!(state.back().unwrap().path, path(r"C:\A"));
    }

    #[test]
    fn goes_up_until_the_top_of_the_drive() {
        let mut state = BrowserState::default();
        state.navigate(path(r"C:\Photos\2026"));

        assert_eq!(state.up().unwrap().path, path(r"C:\Photos"));
        assert_eq!(state.up().unwrap().path, path(r"C:\"));
        assert!(!state.can_go_up());
        assert_eq!(state.up(), None);
        // Each step up is a step in the history.
        assert_eq!(state.back().unwrap().path, path(r"C:\Photos"));
    }

    #[test]
    fn refreshing_keeps_the_folder_history_and_contents() {
        let mut state = BrowserState::default();
        state.navigate(path(r"C:\A"));
        let request = state.navigate(path(r"C:\B"));
        state.finish_load(request.generation, listing(vec![image("x.jpg", 1)]));

        let refresh = state.refresh().unwrap();

        assert_eq!(refresh.path, path(r"C:\B"));
        assert_ne!(refresh.generation, request.generation);
        assert_eq!(names(&state), ["x.jpg"]);
        assert!(state.can_go_back());
        assert!(!state.can_go_forward());
    }

    #[test]
    fn refreshing_needs_a_folder() {
        assert_eq!(BrowserState::default().refresh(), None);
    }

    #[test]
    fn opening_the_current_folder_again_refreshes_it() {
        let mut state = BrowserState::default();
        let first = state.navigate(path(r"C:\A"));
        state.finish_load(first.generation, listing(vec![image("x.jpg", 1)]));

        let again = state.navigate(path(r"C:\A"));

        assert_ne!(again.generation, first.generation);
        assert!(!state.can_go_back());
        assert_eq!(names(&state), ["x.jpg"]);
    }

    #[test]
    fn ignores_listings_of_folders_the_user_has_left() {
        let mut state = BrowserState::default();
        let left = state.navigate(path(r"C:\A"));
        let current = state.navigate(path(r"C:\B"));

        assert!(!state.finish_load(left.generation, listing(vec![image("a.jpg", 1)])));
        assert_eq!(state.contents(), &Contents::Loading);
        assert!(state.finish_load(current.generation, listing(vec![image("b.jpg", 1)])));
        assert_eq!(names(&state), ["b.jpg"]);
    }

    #[test]
    fn sorts_listings_and_resorts_on_request() {
        let mut state = photos();
        assert_eq!(names(&state), ["a.jpg", "b.jpg", "c.jpg"]);

        state.set_sort(SortOrder {
            key: SortKey::Size,
            direction: SortDirection::Descending,
        });

        assert_eq!(names(&state), ["c.jpg", "b.jpg", "a.jpg"]);
    }

    #[test]
    fn shows_why_a_folder_could_not_be_read() {
        let mut state = BrowserState::default();
        let request = state.navigate(path(r"E:\"));

        state.finish_load(
            request.generation,
            Err("the device is not ready".to_owned()),
        );

        assert_eq!(
            state.contents(),
            &Contents::Failed("the device is not ready".to_owned())
        );
        assert!(state.entries().is_empty());
    }

    #[test]
    fn the_selection_survives_a_re_sort() {
        let mut state = photos();
        state.click(0, Click::Only);
        state.click(1, Click::Toggle);
        assert_eq!(selected(&state), ["a.jpg", "b.jpg"]);
        assert_eq!(state.focus_index(), Some(1));

        state.set_sort(SortOrder {
            key: SortKey::Size,
            direction: SortDirection::Descending,
        });

        assert_eq!(selected(&state), ["b.jpg", "a.jpg"]);
        // The focus moved with its entry, and the view is asked to keep it in sight.
        assert_eq!(state.focus_index(), Some(1));
        assert_eq!(state.take_reveal(), Some(1));
        assert_eq!(state.take_reveal(), None);
    }

    #[test]
    fn the_keyboard_moves_the_selection_and_asks_to_reveal_it() {
        let mut state = photos();
        let list = Layout::list(10);

        assert_eq!(state.move_focus(Movement::Down, list, false), Some(0));
        assert_eq!(state.move_focus(Movement::Down, list, true), Some(1));

        assert_eq!(selected(&state), ["a.jpg", "b.jpg"]);
        assert_eq!(state.take_reveal(), Some(1));
    }

    #[test]
    fn switching_modes_keeps_the_entries_and_the_selection() {
        let mut state = photos();
        assert_eq!(state.view(), ViewMode::Thumbnails);
        state.click(1, Click::Only);

        state.set_view(ViewMode::Details);

        assert_eq!(state.view(), ViewMode::Details);
        assert_eq!(names(&state), ["a.jpg", "b.jpg", "c.jpg"]);
        assert_eq!(selected(&state), ["b.jpg"]);
        assert_eq!(state.focus_index(), Some(1));
    }

    #[test]
    fn select_all_selects_every_entry() {
        let mut state = photos();

        state.select_all();

        assert_eq!(selected(&state), ["a.jpg", "b.jpg", "c.jpg"]);
    }

    #[test]
    fn opening_another_folder_clears_the_selection() {
        let mut state = photos();
        state.click(0, Click::Only);

        state.navigate(path(r"C:\Other"));

        assert!(state.selection().is_empty());
    }

    #[test]
    fn refreshing_keeps_the_selection_of_entries_still_there() {
        let mut state = photos();
        state.click(0, Click::Only);
        state.click(2, Click::Toggle);

        let request = state.refresh().unwrap();
        assert_eq!(selected(&state), ["a.jpg", "c.jpg"]);
        state.finish_load(
            request.generation,
            listing(vec![image("a.jpg", 1), image("b.jpg", 2)]),
        );

        assert_eq!(selected(&state), ["a.jpg"]);
    }

    #[test]
    fn going_up_selects_the_folder_the_user_came_from() {
        let mut state = BrowserState::default();
        state.navigate(path(r"C:\Photos\2026"));

        let request = state.up().unwrap();
        state.finish_load(
            request.generation,
            listing(vec![
                folder(r"C:\Photos", "2025"),
                folder(r"C:\Photos", "2026"),
                image("a.jpg", 1),
            ]),
        );

        assert_eq!(selected(&state), ["2026"]);
        assert_eq!(state.focus_index(), Some(1));
        assert_eq!(state.take_reveal(), Some(1));
    }

    #[test]
    fn opens_a_photo_once_its_folder_is_listed() {
        let mut state = BrowserState::default();
        state.navigate(path(r"C:\Trips"));

        let request = state.navigate_to_photo(path(r"C:\Photos\b.jpg")).unwrap();
        assert_eq!(request.path, path(r"C:\Photos"));
        assert_eq!(state.take_open(), None);
        state.finish_load(
            request.generation,
            listing(vec![image("a.jpg", 1), image("b.jpg", 2)]),
        );

        assert_eq!(selected(&state), ["b.jpg"]);
        assert_eq!(state.take_reveal(), Some(1));
        assert_eq!(state.take_open(), Some(path(r"C:\Photos\b.jpg")));
        // Once.
        assert_eq!(state.take_open(), None);
        assert!(state.can_go_back());
    }

    #[test]
    fn a_photo_to_open_is_forgotten_once_gone_or_left_behind() {
        let mut state = BrowserState::default();

        // Gone from its folder by the time it's listed, or hidden from it: the browser says so,
        // once.
        let request = state
            .navigate_to_photo(path(r"C:\Photos\gone.jpg"))
            .unwrap();
        state.finish_load(request.generation, listing(vec![image("a.jpg", 1)]));
        assert_eq!(state.take_open(), None);
        assert_eq!(state.take_unlisted(), Some(path(r"C:\Photos\gone.jpg")));
        assert_eq!(state.take_unlisted(), None);

        // Another folder opened before it's listed: nothing to say.
        let request = state.navigate_to_photo(path(r"C:\Photos2\a.jpg")).unwrap();
        let other = state.navigate(path(r"C:\Photos"));
        state.finish_load(request.generation, listing(vec![image("a.jpg", 1)]));
        state.finish_load(other.generation, listing(vec![image("a.jpg", 1)]));
        assert_eq!(state.take_open(), None);
        assert_eq!(state.take_unlisted(), None);

        // Its folder couldn't be listed, which the folder's notice says.
        let request = state.navigate_to_photo(path(r"E:\DCIM\a.jpg")).unwrap();
        state.finish_load(request.generation, Err("no card".to_owned()));
        assert_eq!(state.take_open(), None);
        assert_eq!(state.take_unlisted(), None);
    }

    #[test]
    fn opens_a_photo_of_the_folder_being_listed_once_it_is() {
        let mut state = BrowserState::default();
        let request = state.navigate(path(r"C:\Photos"));

        state.open_when_listed(path(r"C:\Photos\a.jpg"));
        state.finish_load(request.generation, listing(vec![image("a.jpg", 1)]));

        assert_eq!(selected(&state), ["a.jpg"]);
        assert_eq!(state.take_open(), Some(path(r"C:\Photos\a.jpg")));
    }

    #[test]
    fn opens_a_photo_named_in_another_case_as_its_folder_lists_it() {
        let mut state = BrowserState::default();

        // As typed after `imangoe` in a terminal.
        let request = state.navigate_to_photo(path(r"c:\photos\B.JPG")).unwrap();
        state.finish_load(
            request.generation,
            listing(vec![image("a.jpg", 1), image("b.jpg", 2)]),
        );

        assert_eq!(selected(&state), ["b.jpg"]);
        assert_eq!(state.take_reveal(), Some(1));
        assert_eq!(state.take_open(), Some(path(r"C:\Photos\b.jpg")));

        // Of two names in a folder that keeps case, the one named.
        let request = state.navigate_to_photo(path(r"C:\Photos\B.jpg")).unwrap();
        state.finish_load(
            request.generation,
            listing(vec![image("b.jpg", 1), image("B.jpg", 2)]),
        );
        assert_eq!(selected(&state), ["B.jpg"]);
        assert_eq!(state.take_open(), Some(path(r"C:\Photos\B.jpg")));
    }

    #[test]
    fn selects_an_entry_by_path_and_asks_to_reveal_it() {
        let mut state = photos();
        state.select_all();

        assert!(state.select_path(Path::new(r"C:\Photos\c.jpg")));

        assert_eq!(selected(&state), ["c.jpg"]);
        assert_eq!(state.focus_index(), Some(2));
        assert_eq!(state.take_reveal(), Some(2));
        // One the folder doesn't list changes nothing.
        assert!(!state.select_path(Path::new(r"C:\Photos\gone.jpg")));
        assert_eq!(selected(&state), ["c.jpg"]);
        assert_eq!(state.take_reveal(), None);
    }

    #[test]
    fn deleted_entries_leave_without_a_new_listing() {
        let mut state = photos();
        state.click(0, Click::Only);
        state.click(1, Click::Toggle);
        let listed = state.contents_version();

        assert!(state.remove_entries(&[path(r"C:\Photos\a.jpg")]));

        assert_eq!(names(&state), ["b.jpg", "c.jpg"]);
        assert_eq!(selected(&state), ["b.jpg"]);
        assert_eq!(state.focus_index(), Some(0));
        assert_ne!(state.contents_version(), listed);
        // Gone already: nothing changes.
        let removed = state.contents_version();
        assert!(!state.remove_entries(&[path(r"C:\Photos\a.jpg")]));
        assert_eq!(state.contents_version(), removed);
    }

    #[test]
    fn deleting_the_selection_selects_the_entry_that_takes_its_place() {
        let mut state = photos();
        state.click(1, Click::Only);

        assert!(state.remove_entries(&[path(r"C:\Photos\b.jpg")]));

        assert_eq!(names(&state), ["a.jpg", "c.jpg"]);
        assert_eq!(selected(&state), ["c.jpg"]);
        assert_eq!(state.take_reveal(), Some(1));
        // The last one gone: the one before it.
        state.remove_entries(&[path(r"C:\Photos\c.jpg")]);
        assert_eq!(selected(&state), ["a.jpg"]);
        // Nothing left to select.
        state.remove_entries(&[path(r"C:\Photos\a.jpg")]);
        assert!(state.selection().is_empty());
    }

    #[test]
    fn a_right_click_selects_what_it_is_on_unless_that_is_selected() {
        let mut state = photos();
        state.click(0, Click::Only);
        state.click(1, Click::Toggle);

        // On a selected entry: the selection stays, with the focus there.
        state.right_click(0);
        assert_eq!(selected(&state), ["a.jpg", "b.jpg"]);
        assert_eq!(state.focus_index(), Some(0));

        // On another: that alone.
        state.right_click(2);
        assert_eq!(selected(&state), ["c.jpg"]);
        assert_eq!(state.focus_index(), Some(2));

        state.clear_selection();
        assert!(state.selection().is_empty());
        assert_eq!(state.focus_index(), None);
    }

    #[test]
    fn remembers_what_was_cut_until_told_otherwise() {
        let mut state = photos();
        let (a, b) = (path(r"C:\Photos\a.jpg"), path(r"C:\Photos\b.jpg"));

        state.set_cut(&[a.clone(), b.clone()]);
        assert!(state.is_cut(&a) && state.is_cut(&b));
        assert!(!state.is_cut(&path(r"C:\Photos\c.jpg")));

        // Another cut takes its place.
        state.set_cut(std::slice::from_ref(&b));
        assert!(!state.is_cut(&a));
        assert!(state.clear_cut());
        assert!(!state.is_cut(&b));
        assert!(!state.clear_cut());
    }

    #[test]
    fn renamed_entries_keep_their_selection_and_take_their_place_in_the_order() {
        let mut state = photos();
        state.click(0, Click::Only);
        let listed = state.contents_version();

        assert!(state.rename_entries(&[(path(r"C:\Photos\a.jpg"), path(r"C:\Photos\z.jpg"))]));

        assert_eq!(names(&state), ["b.jpg", "c.jpg", "z.jpg"]);
        assert_eq!(selected(&state), ["z.jpg"]);
        assert_eq!(state.focus_index(), Some(2));
        assert_eq!(state.take_reveal(), Some(2));
        assert_ne!(state.contents_version(), listed);
        // Renamed to a name the browser doesn't list: it leaves.
        state.rename_entries(&[(path(r"C:\Photos\b.jpg"), path(r"C:\Photos\b.txt"))]);
        assert_eq!(names(&state), ["c.jpg", "z.jpg"]);
        // Not shown: nothing changes.
        let renamed = state.contents_version();
        assert!(!state.rename_entries(&[(path(r"C:\Photos\x.jpg"), path(r"C:\Photos\y.jpg"))]));
        assert_eq!(state.contents_version(), renamed);
    }

    #[test]
    fn counts_the_changes_to_the_contents() {
        let mut state = photos();
        let listed = state.contents_version();

        // The selection and the view aren't the contents.
        state.click(0, Click::Only);
        state.set_view(ViewMode::Details);
        assert_eq!(state.contents_version(), listed);

        state.set_sort(SortOrder {
            key: SortKey::Size,
            direction: SortDirection::Descending,
        });
        let sorted = state.contents_version();
        assert_ne!(sorted, listed);

        // A refresh changes them once its listing arrives.
        let request = state.refresh().unwrap();
        assert_eq!(state.contents_version(), sorted);
        state.finish_load(request.generation, listing(vec![image("a.jpg", 1)]));
        assert_ne!(state.contents_version(), sorted);
    }
}
