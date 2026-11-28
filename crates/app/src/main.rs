//! Desktop browser and viewer for Sony a6700 photos.
//!
//! For now this opens one empty window, which proves the GPUI Kit toolchain builds and runs.
//! The explorer is built on it in later steps.

// Release builds are GUI programs with no console window. Debug builds keep the console, so
// logs and panics show up when the app is started from a terminal.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Subscription, TestSupportExt as _, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, px, size,
};

const APP_NAME: &str = "rawexporter";

/// Set to `1` to open the window without activating it, so it doesn't take keyboard focus from
/// the app in front. Meant for automated visual checks.
const NO_FOCUS_ENV: &str = "RAWEXPORTER_NO_FOCUS";

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        if let Err(error) = open_main_window(cx) {
            eprintln!("error: unable to open the main window: {error:#}");
            cx.quit();
        }
    });
}

fn open_main_window(cx: &mut App) -> gpui_kit::Result<()> {
    let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(APP_NAME.into()),
            ..Default::default()
        }),
        focus: !no_focus_requested(),
        window_min_size: Some(size(px(640.), px(400.))),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| Explorer::new(window, cx))
    })?;
    Ok(())
}

fn no_focus_requested() -> bool {
    std::env::var_os(NO_FOCUS_ENV).is_some_and(|value| value == "1")
}

/// The main window's content. Empty until the explorer is built.
struct Explorer {
    _appearance: Subscription,
}

impl Explorer {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Follow the Windows light or dark setting, now and whenever it changes.
        Theme::sync_system_appearance(Some(window), cx);
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            Theme::sync_system_appearance(Some(window), cx);
        });
        Self {
            _appearance: appearance,
        }
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .id("explorer")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.background)
            .text_color(theme.muted_foreground)
            .child(APP_NAME)
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Bounds, TestAppContext, WindowBounds, WindowOptions, point, px, size,
    };

    use super::Explorer;

    #[gpui_kit::test]
    fn opens_the_main_view(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let window = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(800.), px(600.)),
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Explorer::new(window, cx))
            })
            .expect("open the main view in a test window")
            .0
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let view = window.find("explorer");
            assert!(view.visible());
            assert!(view.bounds().size.width > px(0.));
            assert!(view.bounds().size.height > px(0.));
        })
        .expect("update the test window");
    }
}
