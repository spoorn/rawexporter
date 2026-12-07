//! The path above the contents: a button for each folder in the path, which turns into a text
//! field for typing a path when the empty part of the bar is clicked.

use std::path::{Component, Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, Subscription, TestSupportExt as _,
    Window, div, px,
};

/// Asks the browser to open a folder.
pub enum PathBarEvent {
    Open(PathBuf),
}

pub struct PathBar {
    path: Option<PathBuf>,
    input: Entity<InputState>,
    editing: bool,
    _input_events: Subscription,
}

impl EventEmitter<PathBarEvent> for PathBar {}

impl PathBar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Type a folder path and press Enter")
        });
        let input_events = cx.subscribe_in(&input, window, Self::on_input_event);
        Self {
            path: None,
            input,
            editing: false,
            _input_events: input_events,
        }
    }

    pub fn set_path(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.path = path;
        self.editing = false;
        cx.notify();
    }

    fn start_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self
            .path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.editing = true;
        cx.notify();
    }

    fn on_input_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::PressEnter { .. } => {
                let text = input.read(cx).value().trim().to_owned();
                self.editing = false;
                if !text.is_empty() {
                    cx.emit(PathBarEvent::Open(PathBuf::from(text)));
                }
                cx.notify();
            }
            InputEvent::Blur => {
                self.editing = false;
                cx.notify();
            }
            _ => {}
        }
    }
}

impl Render for PathBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.editing {
            return Input::new(&self.input).h(px(30.)).into_any_element();
        }

        let theme = cx.theme();
        let mut items: Vec<AnyElement> = Vec::new();
        let segments = self.path.as_deref().map(segments).unwrap_or_default();
        for (index, (label, path)) in segments.into_iter().enumerate() {
            if index > 0 {
                items.push(
                    Icon::new(IconName::ChevronRight)
                        .size_3()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .into_any_element(),
                );
            }
            items.push(
                Button::new(("path-segment", index))
                    .label(label)
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                        cx.emit(PathBarEvent::Open(path.clone()));
                    }))
                    .into_any_element(),
            );
        }

        h_flex()
            .id("path-bar")
            .w_full()
            .h(px(30.))
            .px_1()
            .gap_0p5()
            .overflow_hidden()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .children(items)
            .child(
                div()
                    .id("path-bar-edit")
                    .test_support()
                    .flex_1()
                    .h_full()
                    .cursor_text()
                    .on_click(cx.listener(|bar, _: &ClickEvent, window, cx| {
                        bar.start_editing(window, cx);
                    })),
            )
            .into_any_element()
    }
}

/// The folders in `path` from the drive down, each with the path that opens it. The drive and
/// the root folder after it make one segment: `C:` opens `C:\`.
fn segments(path: &Path) -> Vec<(String, PathBuf)> {
    let mut segments: Vec<(String, PathBuf)> = Vec::new();
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if component == Component::RootDir
            && let Some((_, opens)) = segments.last_mut()
        {
            *opens = current.clone();
            continue;
        }
        let label = component.as_os_str().to_string_lossy().into_owned();
        segments.push((label, current.clone()));
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels_and_paths(path: &str) -> Vec<(String, String)> {
        segments(Path::new(path))
            .into_iter()
            .map(|(label, path)| (label, path.display().to_string()))
            .collect()
    }

    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        expected
            .iter()
            .map(|(label, path)| ((*label).to_owned(), (*path).to_owned()))
            .collect()
    }

    #[test]
    fn splits_a_drive_path_into_folders() {
        assert_eq!(
            labels_and_paths(r"C:\Users\gluser\Pictures"),
            pairs(&[
                ("C:", r"C:\"),
                ("Users", r"C:\Users"),
                ("gluser", r"C:\Users\gluser"),
                ("Pictures", r"C:\Users\gluser\Pictures"),
            ])
        );
    }

    #[test]
    fn keeps_a_drive_root_as_one_segment() {
        assert_eq!(labels_and_paths(r"E:\"), pairs(&[("E:", r"E:\")]));
    }

    #[test]
    fn splits_a_network_path() {
        assert_eq!(
            labels_and_paths(r"\\nas\photos\2026"),
            pairs(&[
                (r"\\nas\photos", r"\\nas\photos\"),
                ("2026", r"\\nas\photos\2026")
            ])
        );
    }
}
