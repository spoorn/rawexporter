//! The bar above the panes: back, forward, up and refresh, then the path.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClickEvent, Context, Window, div};

use super::Browser;
use crate::commands;

impl Browser {
    pub(super) fn render_toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let (can_go_back, can_go_forward, can_go_up, has_folder) = (
            state.can_go_back(),
            state.can_go_forward(),
            state.can_go_up(),
            state.location().is_some(),
        );
        let border = cx.theme().border;

        // Each button hands the keyboard back to the contents, as Explorer does.
        h_flex()
            .flex_none()
            .gap_1()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(border)
            .child(nav_button(
                "back",
                IconName::ArrowLeft,
                commands::tooltip("Back"),
                can_go_back,
                cx.listener(|browser, _: &ClickEvent, window, cx| {
                    browser.go_back(cx);
                    browser.focus_contents(window, cx);
                }),
            ))
            .child(nav_button(
                "forward",
                IconName::ArrowRight,
                commands::tooltip("Forward"),
                can_go_forward,
                cx.listener(|browser, _: &ClickEvent, window, cx| {
                    browser.go_forward(cx);
                    browser.focus_contents(window, cx);
                }),
            ))
            .child(nav_button(
                "up",
                IconName::ArrowUp,
                commands::tooltip("Up"),
                can_go_up,
                cx.listener(|browser, _: &ClickEvent, window, cx| {
                    browser.go_up(cx);
                    browser.focus_contents(window, cx);
                }),
            ))
            .child(nav_button(
                "refresh",
                IconName::RefreshCw,
                commands::tooltip("Refresh"),
                has_folder,
                cx.listener(|browser, _: &ClickEvent, window, cx| {
                    browser.refresh(cx);
                    browser.focus_contents(window, cx);
                }),
            ))
            .child(div().flex_1().min_w_0().child(self.path_bar.clone()))
    }
}

fn nav_button(
    id: &'static str,
    icon: IconName,
    tooltip: String,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .icon(icon)
        .ghost()
        .small()
        .tooltip(tooltip)
        .disabled(!enabled)
        .on_click(on_click)
}
