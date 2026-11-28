//! The browser's model: the current folder, the history around it, its contents and their order.
//!
//! It contains no UI code, so its behavior is tested directly. The `Browser` view asks it for a
//! [`LoadRequest`] whenever the folder changes, lists that folder off the UI thread, and hands the
//! result back through [`BrowserState::finish_load`].

use std::path::{Path, PathBuf};

use rawexporter_core::browse::{Entry, Listing, SortOrder, sort_entries};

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
    generation: u64,
}

impl BrowserState {
    pub fn location(&self) -> Option<&Path> {
        self.location.as_deref()
    }

    pub fn contents(&self) -> &Contents {
        &self.contents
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
            return self.request(path, false);
        }
        if let Some(current) = self.location.replace(path.clone()) {
            self.back.push(current);
        }
        self.forward.clear();
        self.request(path, true)
    }

    pub fn back(&mut self) -> Option<LoadRequest> {
        let previous = self.back.pop()?;
        if let Some(current) = self.location.replace(previous.clone()) {
            self.forward.push(current);
        }
        Some(self.request(previous, true))
    }

    pub fn forward(&mut self) -> Option<LoadRequest> {
        let next = self.forward.pop()?;
        if let Some(current) = self.location.replace(next.clone()) {
            self.back.push(current);
        }
        Some(self.request(next, true))
    }

    /// Opens the parent folder as a new step in the history; `None` at the top of a drive.
    pub fn up(&mut self) -> Option<LoadRequest> {
        let parent = self.parent()?.to_path_buf();
        Some(self.navigate(parent))
    }

    /// Lists the current folder again. What's shown stays until the new listing arrives.
    pub fn refresh(&mut self) -> Option<LoadRequest> {
        let path = self.location.clone()?;
        Some(self.request(path, false))
    }

    /// Shows a finished listing. Returns false, changing nothing, when the request is out of
    /// date because the user has moved on since.
    pub fn finish_load(&mut self, generation: u64, result: Result<Listing, String>) -> bool {
        if generation != self.generation {
            return false;
        }
        self.contents = match result {
            Ok(listing) => {
                let mut entries = listing.entries;
                sort_entries(&mut entries, self.sort);
                Contents::Loaded {
                    entries,
                    unreadable: listing.unreadable,
                }
            }
            Err(message) => Contents::Failed(message),
        };
        true
    }

    /// Changes the sort order, re-sorting what's shown.
    pub fn set_sort(&mut self, sort: SortOrder) {
        self.sort = sort;
        if let Contents::Loaded { entries, .. } = &mut self.contents {
            sort_entries(entries, sort);
        }
    }

    fn parent(&self) -> Option<&Path> {
        self.location.as_deref()?.parent()
    }

    fn request(&mut self, path: PathBuf, show_loading: bool) -> LoadRequest {
        self.generation += 1;
        if show_loading {
            self.contents = Contents::Loading;
        }
        LoadRequest {
            path,
            generation: self.generation,
        }
    }
}

#[cfg(test)]
mod tests {
    use rawexporter_core::browse::{EntryKind, SortDirection, SortKey};
    use rawexporter_core::format::ImageFormat;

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
        let mut state = BrowserState::default();
        let request = state.navigate(path(r"C:\Photos"));
        state.finish_load(
            request.generation,
            listing(vec![image("b.jpg", 2), image("a.jpg", 1)]),
        );
        assert_eq!(names(&state), ["a.jpg", "b.jpg"]);

        state.set_sort(SortOrder {
            key: SortKey::Size,
            direction: SortDirection::Descending,
        });

        assert_eq!(names(&state), ["b.jpg", "a.jpg"]);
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
}
