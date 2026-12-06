//! The selection in the open folder: the selected entries, the anchor that Shift extends from,
//! and the focused entry that the keyboard moves. Entries are identified by path, so the
//! selection survives re-sorting and refreshing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use imangoe_core::browse::Entry;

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
    /// To the entry before, as Left does in Thumbnails mode.
    Previous,
    /// To the entry after, as Right does in Thumbnails mode.
    Next,
    /// A row up. In Details mode a row is one entry.
    Up,
    /// A row down.
    Down,
    PageUp,
    PageDown,
    First,
    Last,
}

/// How a view lays out the entries, which decides where the keys move the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Entries per row: one in Details mode.
    pub columns: usize,
    /// How many rows Page Up and Page Down move.
    pub page_rows: usize,
}

impl Layout {
    /// One entry per row, as in Details mode.
    pub fn list(page_rows: usize) -> Self {
        Self {
            columns: 1,
            page_rows,
        }
    }
}

/// What a view of the folder showed: the first entry in view, and the focused entry if it was in
/// view too. Taken before the layout changes, as when switching modes, so the same entries stay
/// in view after.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InView {
    pub first: usize,
    pub focus: Option<usize>,
}

impl InView {
    /// The row to scroll to the top of a view with `columns` entries per row and room for `rows`
    /// whole rows. The row of the first entry goes to the top, unless that would hide the focus;
    /// then the view moves just far enough to show it.
    pub fn top_row(self, columns: usize, rows: usize) -> usize {
        let (columns, rows) = (columns.max(1), rows.max(1));
        let top = self.first / columns;
        let Some(focus) = self.focus.map(|focus| focus / columns) else {
            return top;
        };
        if focus < top {
            focus
        } else if focus >= top + rows {
            focus + 1 - rows
        } else {
            top
        }
    }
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

    /// Whether the entry at `path` has the focus. Cheaper than finding the focus among all the
    /// entries, for drawing the ones in view.
    pub fn is_focused(&self, path: &Path) -> bool {
        self.focus.as_deref() == Some(path)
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
    /// Shift held, the selection runs from the anchor to the new focus. `layout` is how the view
    /// arranges the entries. Returns the new focus.
    pub fn move_focus(
        &mut self,
        entries: &[Entry],
        movement: Movement,
        layout: Layout,
        extend: bool,
    ) -> Option<usize> {
        let target = target_index(self.focus_index(entries), entries.len(), movement, layout)?;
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

    /// Changes the selection the way a right-click on the entry at `index` does, as in Explorer:
    /// on an entry that isn't selected, it selects that alone; on one that is, the selection
    /// stays, and the focus moves to it.
    pub fn right_click(&mut self, entries: &[Entry], index: usize) {
        let Some(entry) = entries.get(index) else {
            return;
        };
        if self.selected.contains(&entry.path) {
            self.focus = Some(entry.path.clone());
        } else {
            self.select_only(entries, index);
        }
    }

    /// Selects the entries at `paths` that `entries` has, alone, the first of them shown taking
    /// the focus. Returns false, changing nothing, when it has none of them.
    pub fn select_paths(&mut self, entries: &[Entry], paths: &[PathBuf]) -> bool {
        // Looked up rather than searched for: an undo can put thousands back.
        let paths: HashSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let chosen: Vec<&Entry> = entries
            .iter()
            .filter(|entry| paths.contains(entry.path.as_path()))
            .collect();
        let Some(first) = chosen.first() else {
            return false;
        };
        self.anchor = Some(first.path.clone());
        self.focus = Some(first.path.clone());
        self.selected = chosen.into_iter().map(|entry| entry.path.clone()).collect();
        true
    }

    /// Follows entries that have been renamed, given as their old paths with their new ones.
    pub fn rename(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        let new_path = |path: &PathBuf| {
            renamed
                .iter()
                .find(|(old, _)| old == path)
                .map(|(_, new)| new.clone())
        };
        self.selected = self
            .selected
            .iter()
            .map(|path| new_path(path).unwrap_or_else(|| path.clone()))
            .collect();
        for path in [&mut self.anchor, &mut self.focus].into_iter().flatten() {
            if let Some(new) = new_path(path) {
                *path = new;
            }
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
///
/// Up and Down stay in the column, and do nothing on the first and last rows. When the row below
/// is too short to have that column, Down goes to its last entry, as in Explorer; so do Page Down
/// and the last row.
fn target_index(
    focus: Option<usize>,
    len: usize,
    movement: Movement,
    layout: Layout,
) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let columns = layout.columns.max(1);
    let page = columns * layout.page_rows.max(1);
    let Some(index) = focus.map(|index| index.min(last)) else {
        return Some(if movement == Movement::Last { last } else { 0 });
    };
    // The same column `rows` rows down, or the last entry if that's past it but on a lower row.
    let down = |rows: usize| {
        let target = index + rows * columns;
        if target <= last {
            target
        } else if index / columns < last / columns {
            (last - last % columns + index % columns).min(last)
        } else {
            index
        }
    };
    Some(match movement {
        Movement::First => 0,
        Movement::Last => last,
        Movement::Previous => index.saturating_sub(1),
        Movement::Next => (index + 1).min(last),
        Movement::Up => index.checked_sub(columns).unwrap_or(index),
        Movement::Down => down(1),
        Movement::PageUp => index.checked_sub(page).unwrap_or(index % columns),
        Movement::PageDown => down(layout.page_rows.max(1)),
    })
}

#[cfg(test)]
mod tests {
    use imangoe_core::browse::EntryKind;
    use imangoe_core::format::ImageFormat;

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
        assert!(selection.is_focused(&entries[2].path));
        assert!(!selection.is_focused(&entries[0].path));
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

    /// Moves the focus by each movement in turn, returning where it landed each time.
    fn moves(
        selection: &mut Selection,
        entries: &[Entry],
        layout: Layout,
        movements: &[Movement],
    ) -> Vec<Option<usize>> {
        movements
            .iter()
            .map(|&movement| selection.move_focus(entries, movement, layout, false))
            .collect()
    }

    #[test]
    fn the_keyboard_moves_the_focus_within_bounds() {
        use Movement::{Down, First, Last, PageDown, PageUp, Up};
        let entries = entries(&["a", "b", "c", "d", "e", "f"]);
        let mut selection = Selection::default();

        let landed = moves(
            &mut selection,
            &entries,
            Layout::list(2),
            &[
                Down, Up, PageDown, PageDown, PageDown, Down, PageUp, First, Last,
            ],
        );

        let landed: Vec<usize> = landed.into_iter().flatten().collect();
        assert_eq!(landed, [0, 0, 2, 4, 5, 5, 3, 0, 5]);
        assert_eq!(selected(&selection, &entries), ["f"]);
        assert_eq!(
            Selection::default().move_focus(&[], Movement::Down, Layout::list(2), false),
            None
        );
    }

    #[test]
    fn the_arrow_keys_move_through_a_grid() {
        use Movement::{Down, Next, Previous, Up};
        // Four to a row: a b c d / e f g h / i j
        let entries = entries(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]);
        let grid = Layout {
            columns: 4,
            page_rows: 2,
        };
        let mut selection = Selection::default();
        selection.click(&entries, 1, Click::Only);

        let landed = moves(
            &mut selection,
            &entries,
            grid,
            &[Down, Down, Down, Up, Up, Up, Next, Next, Next, Previous],
        );

        // Down and Up stop at the last and first rows; Right from d goes on to e.
        let landed: Vec<usize> = landed.into_iter().flatten().collect();
        assert_eq!(landed, [5, 9, 9, 5, 1, 1, 2, 3, 4, 3]);
    }

    #[test]
    fn down_goes_to_the_last_entry_when_the_row_below_is_short() {
        let entries = entries(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]);
        let grid = Layout {
            columns: 4,
            page_rows: 2,
        };
        let mut selection = Selection::default();
        selection.click(&entries, 7, Click::Only);

        assert_eq!(
            selection.move_focus(&entries, Movement::Down, grid, false),
            Some(9)
        );
    }

    #[test]
    fn page_keys_move_a_screenful_of_rows_and_keep_the_column() {
        use Movement::{PageDown, PageUp};
        let entries = entries(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]);
        let grid = Layout {
            columns: 4,
            page_rows: 2,
        };
        let mut selection = Selection::default();
        selection.click(&entries, 1, Click::Only);

        let landed = moves(&mut selection, &entries, grid, &[PageDown, PageUp, PageUp]);

        // b to j two rows down, back two rows to b, and the first row stays.
        let landed: Vec<usize> = landed.into_iter().flatten().collect();
        assert_eq!(landed, [9, 1, 1]);
        selection.click(&entries, 6, Click::Only);
        assert_eq!(
            selection.move_focus(&entries, Movement::PageUp, grid, false),
            Some(2)
        );
    }

    #[test]
    fn shift_with_the_keyboard_extends_from_the_anchor() {
        let entries = entries(&["a", "b", "c", "d"]);
        let mut selection = Selection::default();
        selection.click(&entries, 1, Click::Only);

        selection.move_focus(&entries, Movement::Down, Layout::list(1), true);
        selection.move_focus(&entries, Movement::Down, Layout::list(1), true);
        assert_eq!(selected(&selection, &entries), ["b", "c", "d"]);

        selection.move_focus(&entries, Movement::First, Layout::list(1), true);
        assert_eq!(selected(&selection, &entries), ["a", "b"]);
    }

    #[test]
    fn keeps_the_first_entry_in_view_at_the_top() {
        let in_view = InView {
            first: 10,
            focus: None,
        };

        // Ten to a row puts entry 10 on row 1; one to a row, on row 10.
        assert_eq!(in_view.top_row(10, 3), 1);
        assert_eq!(in_view.top_row(1, 3), 10);
    }

    #[test]
    fn keeps_the_focus_in_view_too() {
        let in_view = |focus| InView {
            first: 10,
            focus: Some(focus),
        };

        // In view with the first entry at the top: nothing moves.
        assert_eq!(in_view(12).top_row(1, 3), 10);
        // Below that: just far enough to show it at the bottom.
        assert_eq!(in_view(20).top_row(1, 3), 18);
        // Four to a row, with room for two rows: entry 22 is on row 5, so rows 4 and 5 show.
        assert_eq!(in_view(22).top_row(4, 2), 4);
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
