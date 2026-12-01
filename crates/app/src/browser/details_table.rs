//! Details mode: the current folder as a table of Name, Type, Size, Date modified, Dimensions
//! and Date taken. Clicking one of the first four headers sorts by it.
//!
//! Dimensions and Date taken come from the files' headers. They're read in the background for
//! the rows drawn, so they fill in after the listing shows, and can't be sorted by.
//!
//! The table's own row selection is off. Rows are selected through the browser's
//! [`Selection`](super::selection::Selection), which handles Ctrl and Shift clicks; each row
//! paints whether it's selected and handles its own clicks.
//!
//! The table opens its right-click menu itself, and asks for its items only after a press on a
//! row. The browser marks every right press as one on a row past the last before the rows see
//! it, so a press below them opens the folder's menu; one on a row selects it, unless it's
//! selected already, and opens the menu for the selection.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::mem;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::table::{Column, ColumnSort, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, ClickEvent, Context, Div, Entity, MouseButton, SharedString, Stateful, Window, div, px,
};
use imangoe_core::browse::{SortDirection, SortKey, SortOrder};
use imangoe_core::info::{DateTaken, ImageInfo, image_info};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::drag_drop::{DraggedEntry, NoPicture, SharedZones, Zone, mark};
use super::selection::Click;
use super::state::BrowserState;
use super::thumbnail_grid::CUT_OPACITY;
use super::{BuildMenu, OpenEntry, StartDrag};
use crate::commands::ContextMenu;
use crate::settings::{AppSettings, SavedSort};
use crate::thumbnails::FileVersion;

/// The row a right press marks before the rows see it: past the last, so the table asks for a
/// menu wherever the press is, and draws its own mark on no row.
pub const NO_ROW: usize = usize::MAX;

/// The columns in order: key, header, what the header sorts by, and starting width.
const COLUMNS: [(&str, &str, Option<SortKey>, f32); 6] = [
    ("name", "Name", Some(SortKey::Name), 320.),
    ("type", "Type", Some(SortKey::Type), 70.),
    ("size", "Size", Some(SortKey::Size), 90.),
    ("modified", "Date modified", Some(SortKey::Modified), 140.),
    ("dimensions", "Dimensions", None, 110.),
    ("taken", "Date taken", None, 140.),
];
const DIMENSIONS: usize = 4;
const TAKEN: usize = 5;

/// Shows the browser's entries; the rows are read from its state each time they're drawn.
pub struct DetailsTable {
    state: Entity<BrowserState>,
    open_entry: OpenEntry,
    /// Drags the selection out of the window, for a press on a row that moves.
    start_drag: StartDrag,
    /// Builds the right-click menu.
    build_menu: BuildMenu,
    /// Which menu the last right press opens: the folder's, unless it was on a row.
    menu: Rc<Cell<ContextMenu>>,
    /// Where files can be dropped: the folders' rows are marked there as they're drawn.
    zones: SharedZones,
    /// The images' details read so far, as of the file's version then.
    details: HashMap<PathBuf, Details>,
    /// The images whose details are being read, or will be once the frame is drawn.
    reading: HashSet<PathBuf>,
    /// The images whose details the frame being drawn asked for.
    to_read: Vec<(PathBuf, FileVersion)>,
    /// Changes with the folder, so details read for the last one are dropped.
    generation: u64,
}

struct Details {
    version: FileVersion,
    /// `None` when the file couldn't be read.
    info: Option<ImageInfo>,
}

impl DetailsTable {
    pub fn new(
        state: Entity<BrowserState>,
        open_entry: OpenEntry,
        start_drag: StartDrag,
        build_menu: BuildMenu,
        menu: Rc<Cell<ContextMenu>>,
        zones: SharedZones,
    ) -> Self {
        Self {
            state,
            open_entry,
            start_drag,
            build_menu,
            menu,
            zones,
            details: HashMap::new(),
            reading: HashSet::new(),
            to_read: Vec::new(),
            generation: 0,
        }
    }

    /// Starts over for another folder: the details read so far go, and those still being read
    /// are dropped when they arrive.
    pub fn folder_changed(&mut self) {
        self.details.clear();
        self.reading.clear();
        self.to_read.clear();
        self.generation += 1;
    }

    /// The details of the image in a row, if they've been read. Otherwise they're asked for,
    /// once: all those the frame asks for are read together in the background when it's drawn.
    fn details(&mut self, row_ix: usize, cx: &mut Context<TableState<Self>>) -> Option<ImageInfo> {
        let entry = self.state.read(cx).entries().get(row_ix)?;
        if !entry.is_image() {
            return None;
        }
        let version = FileVersion {
            size: entry.size,
            modified: entry.modified,
        };
        if let Some(known) = self.details.get(&entry.path)
            && known.version == version
        {
            return known.info;
        }
        let path = entry.path.clone();
        if self.reading.insert(path.clone()) {
            if self.to_read.is_empty() {
                cx.spawn(async move |table, cx| {
                    let _ = table.update(cx, |table, cx| table.delegate_mut().read_details(cx));
                })
                .detach();
            }
            self.to_read.push((path, version));
        }
        None
    }

    /// What has been read about the file at `path`: `None` until it's read, then the details,
    /// or `None` inside when the file couldn't be read.
    #[cfg(test)]
    pub fn details_of(&self, path: &std::path::Path) -> Option<Option<ImageInfo>> {
        self.details.get(path).map(|known| known.info)
    }

    /// Reads the details the last frame asked for, off the UI thread.
    fn read_details(&mut self, cx: &mut Context<TableState<Self>>) {
        let wanted = mem::take(&mut self.to_read);
        if wanted.is_empty() {
            return;
        }
        let generation = self.generation;
        let read = cx.background_spawn(async move {
            wanted
                .into_iter()
                .map(|(path, version)| {
                    let info = image_info(&path).ok();
                    (path, version, info)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |table, cx| {
            let read = read.await;
            let _ = table.update(cx, |table, cx| {
                let this = table.delegate_mut();
                if this.generation != generation {
                    return;
                }
                for (path, version, info) in read {
                    this.reading.remove(&path);
                    this.details.insert(path, Details { version, info });
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl TableDelegate for DetailsTable {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, cx: &App) -> usize {
        self.state.read(cx).entries().len()
    }

    /// Nothing, instead of the table's own empty icon: the browser draws its notice over the
    /// table, saying why it's empty, or nothing while a quick folder lists.
    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
    }

    fn column(&self, col_ix: usize, cx: &App) -> Column {
        let (key, name, sort_key, width) = COLUMNS[col_ix];
        let mut column = Column::new(key, name).width(px(width));
        if sort_key == Some(SortKey::Size) {
            column = column.text_right();
        }
        // Columns filled in later aren't sortable.
        let Some(sort_key) = sort_key else {
            return column;
        };
        let sort = self.state.read(cx).sort();
        match (sort.key == sort_key, sort.direction) {
            (true, SortDirection::Ascending) => column.ascending(),
            (true, SortDirection::Descending) => column.descending(),
            (false, _) => column.sortable(),
        }
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let Some(key) = COLUMNS[col_ix].2 else {
            return;
        };
        let order = match sort {
            ColumnSort::Ascending => SortOrder {
                key,
                direction: SortDirection::Ascending,
            },
            ColumnSort::Descending => SortOrder {
                key,
                direction: SortDirection::Descending,
            },
            // The header's third click turns its sort off: back to the default order.
            ColumnSort::Default => SortOrder::default(),
        };
        self.state.update(cx, |state, cx| {
            state.set_sort(order);
            cx.notify();
        });
        AppSettings::update(cx, |settings| settings.sort = SavedSort::of(order));
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let state = self.state.read(cx);
        let entry = state.entries().get(row_ix);
        let (selected, focused) = entry
            .map(|entry| {
                let selection = state.selection();
                (
                    selection.is_selected(&entry.path),
                    selection.is_focused(&entry.path),
                )
            })
            .unwrap_or_default();
        // A folder takes files dropped on it, and shows it while they're dragged over it.
        let folder = entry
            .filter(|entry| entry.is_folder())
            .map(|entry| entry.path.clone());
        let drop_target = folder
            .as_deref()
            .is_some_and(|folder| self.zones.borrow().is_target(folder));
        let zone = folder.map(|folder| mark(&self.zones, Some(Zone::Folder(folder)), None));
        let theme = cx.theme();
        let (selected_color, focus_color) = (theme.table_active, theme.table_active_border);
        let drop_color = theme.drop_target;

        let browser_state = self.state.clone();
        let right_clicked = self.state.clone();
        let open_entry = self.open_entry.clone();
        let start_drag = self.start_drag.clone();
        let menu = self.menu.clone();
        // The selection is painted as overlays, under the cells but above the row background,
        // so the table's hover color can't hide it.
        div()
            .id(("row", row_ix))
            .relative()
            .when(selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(selected_color),
                )
            })
            .when(focused, |row| {
                row.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .border_1()
                        .border_color(focus_color),
                )
            })
            .when(drop_target, |row| {
                row.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(drop_color)
                        .border_1()
                        .border_color(focus_color),
                )
            })
            .children(zone)
            .on_click(move |event: &ClickEvent, window, cx| {
                let modifiers = event.modifiers();
                let click = Click::from_modifiers(modifiers.secondary(cx), modifiers.shift);
                browser_state.update(cx, |state, cx| {
                    state.click(row_ix, click);
                    cx.notify();
                });
                if click == Click::Only && event.click_count() == 2 {
                    open_entry(row_ix, window, cx);
                }
            })
            // Before the table opens its menu, which it does as the press goes on.
            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                menu.set(ContextMenu::Selection);
                right_clicked.update(cx, |state, cx| {
                    state.right_click(row_ix);
                    cx.notify();
                });
            })
            // A press that moves drags it out, with the others selected; no click follows.
            .on_drag(DraggedEntry(row_ix), move |dragged, _, window, cx| {
                start_drag(dragged.0, window, cx);
                cx.new(|_| NoPicture)
            })
    }

    fn context_menu(
        &mut self,
        _: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        // The selection shows which row the menu is for; the table's own mark on it would stay
        // after the menu closes.
        cx.defer_in(window, |table, _, cx| table.set_right_clicked_row(None, cx));
        (self.build_menu)(self.menu.get(), menu, window, cx)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if matches!(col_ix, DIMENSIONS | TAKEN) {
            let info = self.details(row_ix, cx);
            let text = match col_ix {
                DIMENSIONS => info.map(|info| format!("{} × {}", info.width, info.height)),
                _ => info.and_then(|info| info.taken).map(format_taken),
            };
            return SharedString::from(text.unwrap_or_default()).into_any_element();
        }
        let Some(entry) = self.state.read(cx).entries().get(row_ix) else {
            return div().into_any_element();
        };
        match col_ix {
            0 => {
                let icon = if entry.is_folder() {
                    IconName::Folder
                } else {
                    IconName::File
                };
                // Cut to the clipboard: the icon fades, as in Explorer.
                let cut = self.state.read(cx).is_cut(&entry.path);
                h_flex()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .flex_none()
                            .when(cut, |icon| icon.opacity(CUT_OPACITY))
                            .child(
                                Icon::new(icon)
                                    .size_4()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .child(SharedString::from(entry.name.clone())),
                    )
                    .into_any_element()
            }
            1 => SharedString::from(entry.kind.label()).into_any_element(),
            2 => SharedString::from(entry.size.map(format_size).unwrap_or_default())
                .into_any_element(),
            _ => SharedString::from(entry.modified.map(format_modified).unwrap_or_default())
                .into_any_element(),
        }
    }
}

/// A file size in binary units, the way Explorer counts them: `820 KB`, `31.4 MB`.
pub(crate) fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.;
    const MB: f64 = KB * 1024.;
    const GB: f64 = MB * 1024.;
    let value = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else if value < MB {
        format!("{:.0} KB", value / KB)
    } else if value < GB {
        format!("{:.1} MB", value / MB)
    } else {
        format!("{:.1} GB", value / GB)
    }
}

/// A modification time in the computer's time zone, such as `2026-11-21 16:42`.
pub(crate) fn format_modified(time: SystemTime) -> String {
    format_time(time, TimeZone::system())
}

/// When a photo was taken, as the camera's clock said, such as `2026-08-02 16:10`.
pub(crate) fn format_taken(taken: DateTaken) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        taken.year, taken.month, taken.day, taken.hour, taken.minute
    )
}

fn format_time(time: SystemTime, zone: TimeZone) -> String {
    Timestamp::try_from(time)
        .map(|timestamp| {
            timestamp
                .to_zoned_datetime(zone)
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn formats_sizes_in_binary_units() {
        assert_eq!(format_size(0), "0 bytes");
        assert_eq!(format_size(1023), "1023 bytes");
        assert_eq!(format_size(1024), "1 KB");
        assert_eq!(format_size(820 * 1024), "820 KB");
        assert_eq!(format_size(32_900_000), "31.4 MB");
        assert_eq!(format_size(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn formats_times_to_the_minute() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);

        assert_eq!(format_time(time, TimeZone::UTC), "2023-11-14 22:13");
    }

    #[test]
    fn formats_the_date_taken_as_the_camera_wrote_it() {
        let taken = DateTaken {
            year: 2026,
            month: 8,
            day: 2,
            hour: 16,
            minute: 10,
            second: 52,
        };

        assert_eq!(format_taken(taken), "2026-08-02 16:10");
    }
}
