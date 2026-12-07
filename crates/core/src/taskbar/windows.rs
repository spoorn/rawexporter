//! The taskbar's pins through Windows' `TaskbarManager`, a Windows Runtime class. It needs no COM
//! set up on the thread: the `windows` crate joins the process's multithreaded apartment for it.

use std::ffi::c_void;
use std::future::Future;
use std::mem;

use anyhow::Result;
use windows::UI::Shell::{ITaskbarManagerDesktopAppSupportStatics, TaskbarManager};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::{factory, w};

use super::Pinning;

pub(super) fn pinning() -> Pinning {
    look().unwrap_or(Pinning::Unavailable)
}

/// What the taskbar says, in the order Microsoft's sample asks: whether this Windows takes a
/// desktop app's request, then whether the app is pinned, then whether it may ask now.
fn look() -> windows::core::Result<Pinning> {
    let for_desktop_apps = factory::<TaskbarManager, ITaskbarManagerDesktopAppSupportStatics>();
    if token_required() || for_desktop_apps.is_err() {
        return Ok(Pinning::Unavailable);
    }
    let manager = TaskbarManager::GetDefault()?;
    if manager.IsCurrentAppPinnedAsync()?.join()? {
        return Ok(Pinning::Pinned);
    }
    Ok(if manager.IsPinningAllowed()? {
        Pinning::Unpinned
    } else {
        Pinning::Unavailable
    })
}

/// Whether this build of Windows wants a token from Microsoft for a desktop app's request to pin,
/// as builds before 26100.7705 and 26200.7705 did: its value under Windows' limited access
/// features, read as Microsoft's own check reads it. The app has no token.
fn token_required() -> bool {
    let mut required = 0u32;
    let mut size = mem::size_of::<u32>() as u32;
    // SAFETY: the key's and the value's names are NUL-terminated wide strings, and `required` is
    // a DWORD of the size given, more than which Windows doesn't write.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModel\LimitedAccessFeatures\com.microsoft.windows.taskbar.pin"
            ),
            w!("4096B239A7295B635C090E647E867B5707DA6AB6CB78340B01FE4E0C8F4953D4"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut required).cast::<c_void>()),
            Some(&mut size),
        )
    };
    read.is_ok() && required != 0
}

pub(super) fn request_pin() -> Result<impl Future<Output = Result<bool>> + Send + 'static> {
    let request = TaskbarManager::GetDefault()?.RequestPinCurrentAppAsync()?;
    Ok(async move { Ok(request.await?) })
}
