//! Coloring a window's title bar through the Desktop Window Manager.

use std::ffi::c_void;
use std::mem;

use anyhow::{Context as _, Result};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows_sys::core::BOOL;

use super::TitleBar;

pub(super) fn color(window: isize, title_bar: TitleBar) -> Result<()> {
    let window = window as HWND;
    let dark: BOOL = title_bar.dark.into();
    set(window, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark)
        .context("Windows didn't take whether the title bar is dark")?;
    // Windows 11's alone: Windows 10 refuses them and keeps its own colors.
    for (attribute, color) in [
        (DWMWA_CAPTION_COLOR, title_bar.background),
        (DWMWA_TEXT_COLOR, title_bar.text),
        (DWMWA_BORDER_COLOR, title_bar.border),
    ] {
        let _ = set(window, attribute, &color.colorref());
    }
    Ok(())
}

/// Sets one of the window's attributes to `value`.
fn set<T>(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) -> Result<()> {
    // SAFETY: `value` points to a live `T` of the size given, which Windows only reads during the
    // call. A handle that's no longer a window's makes the call fail rather than touch anything.
    let result = unsafe {
        DwmSetWindowAttribute(
            window,
            attribute as u32,
            (value as *const T).cast::<c_void>(),
            mem::size_of::<T>() as u32,
        )
    };
    windows_core::HRESULT(result).ok()?;
    Ok(())
}
