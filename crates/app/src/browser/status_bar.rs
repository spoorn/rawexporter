//! The line at the bottom: what the open folder holds, how many thumbnails are left to make, and
//! what's selected.

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Role, SharedString, TestSupportExt as _, div, px};

use super::Browser;
use super::details_table::format_size;
use super::state::{BrowserState, Contents, ViewMode};

impl Browser {
    pub(super) fn render_status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        // "Loading…" waits as long as the content pane's notice does.
        let quick_load = matches!(state.contents(), Contents::Loading) && !self.show_loading;
        let summary = SharedString::from(if quick_load {
            String::new()
        } else {
            summary(state.contents())
        });
        let progress = SharedString::from(match state.view() {
            ViewMode::Thumbnails => thumbnail_progress(self.grid.read(cx).pending()),
            ViewMode::Details => String::new(),
        });
        let selection = SharedString::from(selection_summary(state));
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .justify_between()
            .h(px(26.))
            .px_3()
            .border_t_1()
            .border_color(theme.status_bar_border)
            .bg(theme.status_bar)
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .id("status-summary")
                    .role(Role::Status)
                    .test_support()
                    .aria_label(summary.clone())
                    .child(summary),
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(
                        div()
                            .id("status-thumbnails")
                            .test_support()
                            .aria_label(progress.clone())
                            .child(progress),
                    )
                    .child(
                        div()
                            .id("status-selection")
                            .test_support()
                            .aria_label(selection.clone())
                            .child(selection),
                    ),
            )
    }
}

/// How many thumbnails are left to make, such as `Loading thumbnails: 12 left`; empty when there
/// are none.
fn thumbnail_progress(pending: usize) -> String {
    if pending == 0 {
        String::new()
    } else {
        format!("Loading thumbnails: {pending} left")
    }
}

/// Describes what's shown, such as `2 folders, 6 images`.
fn summary(contents: &Contents) -> String {
    match contents {
        Contents::Empty => String::new(),
        Contents::Loading => "Loading…".to_owned(),
        Contents::Failed(_) => "Can't read this folder".to_owned(),
        Contents::Loaded {
            entries,
            unreadable,
        } => {
            let folders = entries.iter().filter(|entry| entry.is_folder()).count();
            let images = entries.len() - folders;
            let mut text = format!(
                "{}, {}",
                count(folders, "folder", "folders"),
                count(images, "image", "images")
            );
            if *unreadable > 0 {
                text += &format!(", {unreadable} couldn't be read");
            }
            text
        }
    }
}

/// Describes the selection, such as `2 selected (62.8 MB)`; empty when nothing is selected.
/// Folders have no size, so only the images count toward it.
fn selection_summary(state: &BrowserState) -> String {
    let selection = state.selection();
    if selection.is_empty() {
        return String::new();
    }
    let bytes: u64 = selection
        .selected_entries(state.entries())
        .filter_map(|entry| entry.size)
        .sum();
    if bytes == 0 {
        format!("{} selected", selection.len())
    } else {
        format!("{} selected ({})", selection.len(), format_size(bytes))
    }
}

fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {many}")
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use imangoe_core::browse::{Entry, EntryKind, Listing};
    use imangoe_core::format::ImageFormat;

    use super::*;
    use crate::browser::selection::Click;

    fn entry(name: &str, kind: EntryKind, size: Option<u64>) -> Entry {
        Entry {
            path: PathBuf::from(name),
            name: name.to_owned(),
            kind,
            size,
            modified: None,
        }
    }

    #[test]
    fn counts_folders_and_images() {
        let image = EntryKind::Image(ImageFormat::Arw);
        let contents = Contents::Loaded {
            entries: vec![
                entry("Selects", EntryKind::Folder, None),
                entry("a.arw", image, Some(1)),
                entry("b.arw", image, Some(1)),
            ],
            unreadable: 0,
        };

        assert_eq!(summary(&contents), "1 folder, 2 images");
    }

    #[test]
    fn mentions_entries_that_could_not_be_read() {
        let contents = Contents::Loaded {
            entries: Vec::new(),
            unreadable: 3,
        };

        assert_eq!(
            summary(&contents),
            "0 folders, 0 images, 3 couldn't be read"
        );
    }

    #[test]
    fn counts_the_thumbnails_left_to_make() {
        assert_eq!(thumbnail_progress(0), "");
        assert_eq!(thumbnail_progress(12), "Loading thumbnails: 12 left");
    }

    #[test]
    fn sums_the_size_of_the_selected_images() {
        let image = EntryKind::Image(ImageFormat::Arw);
        let mut state = BrowserState::default();
        let request = state.navigate(PathBuf::from(r"C:\Photos"));
        let entries = vec![
            entry("Selects", EntryKind::Folder, None),
            entry("a.arw", image, Some(30 * 1024 * 1024)),
            entry("b.arw", image, Some(2 * 1024 * 1024)),
        ];
        state.finish_load(
            request.generation,
            Ok(Listing {
                entries,
                unreadable: 0,
            }),
        );
        assert_eq!(selection_summary(&state), "");

        state.click(0, Click::Only);
        assert_eq!(selection_summary(&state), "1 selected");

        state.select_all();
        assert_eq!(selection_summary(&state), "3 selected (32.0 MB)");
    }
}
