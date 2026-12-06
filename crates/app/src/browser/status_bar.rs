//! The line at the bottom: what the open folder holds, or the job under way, how many thumbnails
//! are left to make, and what's selected.

use gpui_kit::component::button::Button;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, ClickEvent, Context, Role, SharedString, TestSupportExt as _, Window, div, px,
};

use super::Browser;
use super::details_table::format_size;
use super::job::Job;
use super::state::{BrowserState, Contents, ViewMode};

impl Browser {
    pub(super) fn render_status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        // "Loading…" waits as long as the content pane's notice does.
        let quick_load = matches!(state.contents(), Contents::Loading) && !self.show_loading;
        let summary = if quick_load {
            SharedString::default()
        } else {
            self.folder_summary.clone()
        };
        let progress = SharedString::from(match state.view() {
            ViewMode::Thumbnails => thumbnail_progress(self.grid.read(cx).pending()),
            ViewMode::Details => String::new(),
        });
        let selection = self.selection_summary.clone();
        // A job under way shows in place of what the folder holds.
        let start = match &self.job {
            Some(running) => job_status(
                &running.job,
                cx.listener(|browser, _: &ClickEvent, _, cx| browser.cancel_job(cx)),
            )
            .into_any_element(),
            None => div()
                .id("status-summary")
                .role(Role::Status)
                .test_support()
                .aria_label(summary.clone())
                .child(summary)
                .into_any_element(),
        };
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .justify_between()
            .gap_4()
            .h(px(26.))
            .px_3()
            .border_t_1()
            .border_color(theme.status_bar_border)
            .bg(theme.status_bar)
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(start)
            .child(
                h_flex()
                    .flex_none()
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

/// The job under way, as the status bars show it: what it's doing, a bar of how far it's got, and
/// Cancel, whose click goes to `on_cancel`, reading "Cancelling…" once pressed.
pub(crate) fn job_status(
    job: &Job,
    on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let text = SharedString::from(job.text());
    let cancelling = job.is_cancelling();
    h_flex()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .id("status-job")
                .min_w_0()
                .truncate()
                .role(Role::Status)
                .test_support()
                .aria_label(text.clone())
                .child(text),
        )
        .child(
            Progress::new("job-progress")
                .xsmall()
                .flex_none()
                .w(px(96.))
                .value(job.percent()),
        )
        .child(
            Button::new("job-cancel")
                .xsmall()
                .label(if cancelling {
                    "Cancelling…"
                } else {
                    "Cancel"
                })
                .disabled(cancelling)
                .on_click(on_cancel),
        )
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
pub(super) fn summary(contents: &Contents) -> String {
    match contents {
        Contents::Empty => String::new(),
        Contents::Loading => "Loading…".to_owned(),
        Contents::Failed(_) => "Can't read this folder".to_owned(),
        Contents::Loaded {
            entries,
            unreadable,
        } => {
            let folders = entries.iter().filter(|entry| entry.is_folder()).count();
            let images = entries.iter().filter(|entry| entry.is_image()).count();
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
pub(super) fn selection_summary(state: &BrowserState) -> String {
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
