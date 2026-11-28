//! The line at the bottom: what the open folder holds.

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Role, SharedString, TestSupportExt as _, div, px};

use super::Browser;
use super::state::Contents;

impl Browser {
    pub(super) fn render_status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let summary = SharedString::from(summary(self.state.read(cx).contents()));
        let theme = cx.theme();
        h_flex()
            .flex_none()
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

    use rawexporter_core::browse::{Entry, EntryKind};
    use rawexporter_core::format::ImageFormat;

    use super::*;

    fn entry(name: &str, kind: EntryKind) -> Entry {
        Entry {
            path: PathBuf::from(name),
            name: name.to_owned(),
            kind,
            size: None,
            modified: None,
        }
    }

    #[test]
    fn counts_folders_and_images() {
        let image = EntryKind::Image(ImageFormat::Arw);
        let contents = Contents::Loaded {
            entries: vec![
                entry("Selects", EntryKind::Folder),
                entry("a.arw", image),
                entry("b.arw", image),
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
}
