//! Details mode: the current folder as a table of Name, Type, Size and Date modified. Clicking a
//! column header sorts by it.
//!
//! The table's own row selection is off. Rows are selected through the browser's
//! [`Selection`](super::selection::Selection), which handles Ctrl and Shift clicks; each row
//! paints whether it's selected and handles its own clicks.

use std::time::SystemTime;

use gpui_kit::component::table::{Column, ColumnSort, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClickEvent, Context, Div, Entity, SharedString, Stateful, Window, div, px};
use imangoe_core::browse::{SortDirection, SortKey, SortOrder};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::OpenEntry;
use super::selection::Click;
use super::state::BrowserState;

/// The columns in order: key, header, what the header sorts by, and starting width.
const COLUMNS: [(&str, &str, SortKey, f32); 4] = [
    ("name", "Name", SortKey::Name, 360.),
    ("type", "Type", SortKey::Type, 90.),
    ("size", "Size", SortKey::Size, 100.),
    ("modified", "Date modified", SortKey::Modified, 170.),
];

/// Shows the browser's entries; the rows are read from its state each time they're drawn.
pub struct DetailsTable {
    state: Entity<BrowserState>,
    open_entry: OpenEntry,
}

impl DetailsTable {
    pub fn new(state: Entity<BrowserState>, open_entry: OpenEntry) -> Self {
        Self { state, open_entry }
    }
}

impl TableDelegate for DetailsTable {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, cx: &App) -> usize {
        self.state.read(cx).entries().len()
    }

    fn column(&self, col_ix: usize, cx: &App) -> Column {
        let (key, name, sort_key, width) = COLUMNS[col_ix];
        let mut column = Column::new(key, name).width(px(width));
        if sort_key == SortKey::Size {
            column = column.text_right();
        }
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
        let key = COLUMNS[col_ix].2;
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
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let state = self.state.read(cx);
        let (selected, focused) = state
            .entries()
            .get(row_ix)
            .map(|entry| {
                let selection = state.selection();
                (
                    selection.is_selected(&entry.path),
                    selection.is_focused(&entry.path),
                )
            })
            .unwrap_or_default();
        let theme = cx.theme();
        let (selected_color, focus_color) = (theme.table_active, theme.table_active_border);

        let browser_state = self.state.clone();
        let open_entry = self.open_entry.clone();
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
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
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
                h_flex()
                    .gap_2()
                    .min_w_0()
                    .child(
                        Icon::new(icon)
                            .size_4()
                            .flex_none()
                            .text_color(cx.theme().muted_foreground),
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
pub(super) fn format_size(bytes: u64) -> String {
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
fn format_modified(time: SystemTime) -> String {
    format_time(time, TimeZone::system())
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
}
