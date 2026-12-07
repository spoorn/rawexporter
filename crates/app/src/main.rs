//! Desktop browser and viewer for Sony a6700 photos.

// Release builds are GUI programs with no console window. Debug builds keep the console, so
// logs and panics show up when the app is started from a terminal.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod browser;
mod commands;
mod delete;
mod destination;
mod dialogs;
mod launch;
mod move_by_format;
mod name_dialog;
mod open_file;
mod photo_details;
mod save_dialog;
mod settings;
mod system;
mod themes;
mod thumbnails;
mod transfer;
mod viewer;

use std::ffi::OsString;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use imangoe_core::clipboard;
use imangoe_core::thumbnail::ThumbnailCache;

use browser::Browser;
use settings::AppSettings;
use system::System;

const APP_NAME: &str = "imangoe";

/// The app's AppUserModelID, which Windows knows its windows by on the taskbar, and which the
/// installer gives its Start menu entry and file types too: Windows pins the app by it, and takes
/// a request to pin it only with such an entry. A debug build keeps the ID Windows makes up from
/// its path, so on the taskbar it's an app of its own, which can't ask to be pinned.
const APP_ID: &str = "Spoorn.Imangoe";

/// Set to `1` to open the window without activating it, so it doesn't take keyboard focus from
/// the app in front. Meant for automated visual checks.
const NO_FOCUS_ENV: &str = "IMANGOE_NO_FOCUS";

fn main() {
    // A photo, folder or drive to open, as Explorer's Open with gives one.
    let argument = std::env::args_os().nth(1);
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            // Before any window shows, as Windows wants it.
            if !cfg!(debug_assertions) {
                cx.set_app_identity(APP_ID, APP_NAME);
            }
            gpui_kit::init(cx);
            themes::init(cx);
            AppSettings::init(settings::settings_file(), cx);
            commands::init(cx);
            // What Copy as JPEG left for pasting can go once it's a day old.
            cx.background_executor()
                .spawn(async {
                    let folder = clipboard::temp_folder();
                    let _ = clipboard::remove_old(&folder, Duration::from_secs(24 * 60 * 60));
                })
                .detach();
            // An accent dragged in the color picker that's waiting to be saved is, and a photo's
            // picture a copy promised is made before the app goes, so it can still be pasted
            // after.
            cx.on_app_quit(|cx| {
                AppSettings::save(cx);
                clipboard::shutdown();
                async {}
            })
            .detach();
            if let Err(error) = open_main_window(argument, cx) {
                eprintln!("error: unable to open the main window: {error:#}");
                cx.quit();
            }
        });
    // Should the event loop end without quitting the app first: the same, once. It does nothing
    // the second time.
    clipboard::shutdown();
}

/// Opens the window on what `argument`, the first on the command line, names, or else on the
/// folder the settings say.
fn open_main_window(argument: Option<OsString>, cx: &mut App) -> gpui_kit::Result<()> {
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
    let mut launch = launch::launch(argument, || AppSettings::get(cx).start_folder());
    // The installer's note to pin the app to the taskbar. A debug build, which Windows can't pin,
    // leaves it for the installed app.
    if !cfg!(debug_assertions) {
        launch.pin_to_taskbar = launch::pin_note().is_some_and(|note| launch::take_note(&note));
    }
    let thumbnail_cache = thumbnails::cache_dir()
        .map(|dir| Arc::new(ThumbnailCache::new(dir, thumbnails::DISK_CACHE_LIMIT)));
    gpui_kit::open_window(options, cx, |window, cx| {
        let browser =
            cx.new(|cx| Browser::new(launch, thumbnail_cache, System::real(), window, cx));
        // Files dropped on the window go where the browser says, as in Explorer.
        browser::take_drops(&browser, window, cx);
        browser
    })?;
    Ok(())
}

fn no_focus_requested() -> bool {
    std::env::var_os(NO_FOCUS_ENV).is_some_and(|value| value == "1")
}
