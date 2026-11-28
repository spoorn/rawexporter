//! The selection in the open folder: the selected entries, the anchor that Shift extends from,
//! and the focused entry that the keyboard moves. Entries are identified by path, so the
//! selection survives re-sorting and refreshing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rawexporter_core::browse::Entry;

/// How a click changes the selection, from the modifier keys held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// A plain click: select only the clicked entry.
    Only,
    /// Ctrl+click: add or remove the clicked entry.
    Toggle,
    /// Shift+click: select from the anchor to the clicked entry.
    Range,
    /// Ctrl+Shift+click: add the range from the anchor to the clicked entry.
    AddRange,
}

impl Click {
    pub fn from_modifiers(control: bool, shift: bool) -> Self {
        match (control, shift) {
            (false, false) => Self::Only,
            (true, false) => Self::Toggle,
            (false, true) => Self::Range,
            (true, true) => Self::AddRange,
        }
    }
}

/// A keyboard movement of the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Movement {
    Previous,
    Next,
    PageUp,
    PageDown,
    First,
    Last,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    selected: HashSet<PathBuf>,
    anchor: Option<PathBuf>,
    focus: Option<PathBuf>,
}

impl Selection {
    pub fn is_selected(&self, path: &Path) -> bool {
        self.selected.contains(path)
    }

    pub fn len(&self) -> usize {
        self.selected.len()
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    /// Where the focused entry is in `entries`, if it's there.
    pub fn focus_index(&self, entries: &[Entry]) -> Option<usize> {
        let focus = self.focus.as_deref()?;
        index_of(entries, focus)
    }

    /// The selected entries, in display order.
    pub fn selected_entries<'a>(
        &'a self,
        entries: &'a [Entry],
    ) -> impl Iterator<Item = &'a Entry> + 'a {
        entries
            .iter()
            .filter(|entry| self.selected.contains(&entry.path))
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Changes the selection the way a click on the entry at `index` does.
    pub fn click(&mut self, entries: &[Entry], index: usize, click: Click) {
        match click {
            Click::Only => self.select_only(entries, index),
            Click::Toggle => self.toggle(entries, index),
            Click::Range => self.select_range(entries, index, false),
            Click::AddRange => self.select_range(entries, index, true),
        }
    }

    /// Moves the focus with the keyboard and selects what it lands on. With `extend`, as with
    /// Shift held, the selection runs from the anchor to the new focus. `page` is how far Page Up
    /// and Page Down move. Returns the new focus.
    pub fn move_focus(
        &mut self,
        entries: &[Entry],
        movement: Movement,
        page: usize,
        extend: bool,
    ) -> Option<usize> {
        let target = target_index(self.focus_index(entries), entries.len(), movement, page)?;
        if extend {
            self.select_range(entries, target, false);
        } else {
            self.select_only(entries, target);
        }
        Some(target)
    }

    pub fn select_all(&mut self, entries: &[Entry]) {
        self.selected = entries.iter().map(|entry| entry.path.clone()).collect();
        if self.focus_index(entries).is_none() {
            self.focus = entries.first().map(|entry| entry.path.clone());
            self.anchor.clone_from(&self.focus);
        }
    }

    /// Forgets entries that are no longer listed, as after a refresh.
    pub fn retain(&mut self, entries: &[Entry]) {
        let listed: HashSet<&Path> = entries.iter().map(|entry| entry.path.as_path()).collect();
        self.selected.retain(|path| listed.contains(path.as_path()));
        if self
            .anchor
            .as_deref()
            .is_some_and(|path| !listed.contains(path))
        {
            self.anchor = None;
        }
        if self
            .focus
            .as_deref()
            .is_some_and(|path| !listed.contains(path))
        {
            self.focus = None;
        }
    }

    fn select_only(&mut self, entries: &[Entry], index: usize) {
        let Some(entry) = entries.get(index) else {
            return;
        };
        self.selected.clear();
        self.selected.insert(entry.path.clone());
        self.anchor = Some(entry.path.clone());
        self.focus = Some(entry.path.clone());
    }

    fn toggle(&mut self, entries: &[Entry], index: usize) {
        let Some(entry) = entries.get(index) else {
            return;
        };
        if !self.selected.remove(&entry.path) {
            self.selected.insert(entry.path.clone());
        }
        self.anchor = Some(entry.path.clone());
        self.focus = Some(entry.path.clone());
    }

    /// Selects from the anchor to `index`, replacing the selection or, with `add`, adding to it.
    /// Without an anchor it starts one at `index`.
    fn select_range(&mut self, entries: &[Entry], index: usize, add: bool) {
        let Some(entry) = entries.get(index) else {
            return;
        };
        let anchor = match self
            .anchor
            .as_deref()
            .and_then(|path| index_of(entries, path))
        {
            Some(anchor) => anchor,
            None => {
                self.anchor = Some(entry.path.clone());
                index
            }
        };
        if !add {
            self.selected.clear();
        }
        let range = anchor.min(index)..=anchor.max(index);
        self.selected
            .extend(entries[range].iter().map(|entry| entry.path.clone()));
        self.focus = Some(entry.path.clone());
    }
}

fn index_of(entries: &[Entry], path: &Path) -> Option<usize> {
    entries.iter().position(|entry| entry.path == path)
}

/// Where a movement takes the focus. Without a focus, any movement but End starts at the top.
fn target_index(
    focus: Option<usize>,
    len: usize,
    movement: Movement,
    page: usize,
) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let page = page.max(1);
    Some(match (movement, focus) {
        (Movement::First, _) => 0,
        (Movement::Last, _) => last,
        (_, None) => 0,
        (Movement::Previous, Some(index)) => index.saturating_sub(1),
        (Movement::Next, Some(index)) => (index + 1).min(last),
        (Movement::PageUp, Some(index)) => index.saturating_sub(page),
        (Movement::PageDown, Some(index)) => (index + page).min(last),
    })
}

#[cfg(test)]
mod tests {
    use rawexporter_core::browse::EntryKind;
    use rawexporter_core::format::ImageFormat;

    use super::*;

    fn entries(names: &[&str]) -> Vec<Entry> {
        names
            .iter()
            .map(|name| Entry {
                path: PathBuf::from(format!(r"C:\Photos\{name}")),
                name: (*name).to_owned(),
                kind: EntryKind::Image(ImageFormat::Arw),
                size: Some(1),
                modified: None,
            })
            .collect()
    }

    fn selected<'a>(selection: &'a Selection, entries: &'a [Entry]) -> Vec<&'a str> {
        selection
            .selected_entries(entries)
            .map(|entry| entry.name.as_str())
            .collect()
    }

    #[test]
    fn a_plain_click_selects_only_the_clicked_entry() {
        let entries = entries(&["a", "b", "c"]);
        let mut selection = Selection::default();

        selection.click(&entries, 0, Click::Only);
        selection.click(&entries, 2, Click::Only);

        assert_eq!(selected(&selection, &entries), ["c"]);
        assert_eq!(selection.focus_index(&entries), Some(2));
    }

    #[test]
    fn ctrl_click_adds_and_removes_entries() {
        let entries = entries(&["a", "b", "c"]);
        let mut selection = Selection::default();
        selection.click(&entries, 0, Click::Only);

        selection.click(&entries, 2, Click::Toggle);
        assert_eq!(selected(&selection, &entries), ["a", "c"]);

        selection.click(&entries, 0, Click::Toggle);
        assert_eq!(selected(&selection, &entries), ["c"]);
        assert_eq!(selection.focus_index(&entries), Some(0));
    }

    #[test]
    fn shift_click_selects_from_the_anchor() {
        let entries = entries(&["a", "b", "c", "d", "e"]);
        let mut selection = Selection::default();
        selection.click(&entries, 1, Click::Only);

        selection.click(&entries, 3, Click::Range);
        assert_eq!(selected(&selection, &entries), ["b", "c", "d"]);

        // The anchor stays put, so a second Shift+click replaces the range.
        selection.click(&entries, 0, Click::Range);
        assert_eq!(selected(&selection, &entries), ["a", "b"]);
    }

    #[test]
    fn ctrl_shift_click_adds_a_range() {
        let entries = entries(&["a", "b", "c", "d", "e"]);
        let mut selection = Selection::default();
        selection.click(&entries, 0, Click::Only);
        selection.click(&entries, 3, Click::Toggle);

        selection.click(&entries, 4, Click::AddRange);

        assert_eq!(selected(&selection, &entries), ["a", "d", "e"]);
    }

    #[test]
    fn shift_click_without_an_anchor_selects_only_the_clicked_entry() {
        let entries = entries(&["a", "b", "c"]);
        let mut selection = Selection::default();

        selection.click(&entries, 1, Click::Range);

        assert_eq!(selected(&selection, &entries), ["b"]);
    }

    #[test]
    fn the_keyboard_moves_the_focus_within_bounds() {
        let entries = entries(&["a", "b", "c", "d", "e", "f"]);
        let mut selection = Selection::default();

        assert_eq!(
            selection.move_focus(&entries, Movement::Next, 2, false),
            Some(0)
        );
        assert_eq!(
            selection.move_focus(&entries, Movement::Previous, 2, false),
            Some(0)
        );
        assert_eq!(
            selection.move_focus(&entries, Movement::PageDown, 2, false),
            Some(2)
        );
        assert_eq!(
            selection.move_focus(&entries, Movement::PageDown, 9, false),
            Some(5)
        );
        assert_eq!(
            selection.move_focus(&entries, Movement::Next, 2, false),
            Some(5)
        );
        assert_eq!(
            selection.move_focus(&entries, Movement::PageUp, 2, false),
            Some(3)
        );
        assert_eq!(
            selection.move_focus(&entries, Movement::First, 2, false),
            Some(0)
        );
        assert_eq!(
            selection.move_focus(&entries, Movement::Last, 2, false),
            Some(5)
        );
        assert_eq!(selected(&selection, &entries), ["f"]);
        assert_eq!(
            Selection::default().move_focus(&[], Movement::Next, 2, false),
            None
        );
    }

    #[test]
    fn shift_with_the_keyboard_extends_from_the_anchor() {
        let entries = entries(&["a", "b", "c", "d"]);
        let mut selection = Selection::default();
        selection.click(&entries, 1, Click::Only);

        selection.move_focus(&entries, Movement::Next, 1, true);
        selection.move_focus(&entries, Movement::Next, 1, true);
        assert_eq!(selected(&selection, &entries), ["b", "c", "d"]);

        selection.move_focus(&entries, Movement::First, 1, true);
        assert_eq!(selected(&selection, &entries), ["a", "b"]);
    }

    #[test]
    fn select_all_selects_every_entry() {
        let entries = entries(&["a", "b", "c"]);
        let mut selection = Selection::default();

        selection.select_all(&entries);

        assert_eq!(selected(&selection, &entries), ["a", "b", "c"]);
        assert_eq!(selection.focus_index(&entries), Some(0));
    }

    #[test]
    fn forgets_entries_that_are_gone() {
        let before = entries(&["a", "b", "c"]);
        let mut selection = Selection::default();
        selection.click(&before, 0, Click::Only);
        selection.click(&before, 2, Click::Toggle);

        let after = entries(&["a", "b"]);
        selection.retain(&after);

        assert_eq!(selection.len(), 1);
        assert_eq!(selected(&selection, &after), ["a"]);
        assert_eq!(selection.focus_index(&after), None);
    }
}
