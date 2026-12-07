//! Pinning the app to the taskbar, as Windows lets an app ask the user to: whether the app can
//! ask now, and whether it's pinned, and the request, which Windows asks the user about.
//!
//! Windows takes such a request from a desktop app since builds 26100.7705 and 26200.7705, of
//! 2026, before which it wanted a token from Microsoft the app doesn't have. It takes it only from
//! an app with a Start menu entry of its AppUserModelID, which the installer makes: run from
//! elsewhere, the app can't ask.

use std::future::Future;

use anyhow::Result;

#[cfg(windows)]
mod windows;

/// Whether the app can ask to be pinned to the taskbar now, or is pinned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pinning {
    /// Windows doesn't take the request: this build can't pin a desktop app at its request, the
    /// app has no Start menu entry, or the taskbar takes no pins, as a policy can have it.
    #[default]
    Unavailable,
    /// The app is on the taskbar.
    Pinned,
    /// The app isn't, and may ask to be.
    Unpinned,
}

/// Whether the app can ask to be pinned to the taskbar, and whether it is. Asks the shell, so call
/// it off the UI thread. Elsewhere than on Windows, it can't.
pub fn pinning() -> Pinning {
    #[cfg(windows)]
    {
        windows::pinning()
    }
    #[cfg(not(windows))]
    {
        Pinning::Unavailable
    }
}

/// Asks Windows to pin the app to the taskbar, which asks the user first, and gives what to wait
/// for: whether the app is pinned once the user has answered, at once for one pinned already.
/// Windows takes the request from the UI thread alone, with the app's window in front.
pub fn request_pin() -> Result<impl Future<Output = Result<bool>> + Send + 'static> {
    #[cfg(windows)]
    {
        windows::request_pin()
    }
    #[cfg(not(windows))]
    {
        Err::<std::future::Ready<Result<bool>>, _>(anyhow::anyhow!(
            "only Windows has a taskbar to pin the app to"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tests_cannot_ask_to_be_pinned() {
        // They have no Start menu entry, which Windows wants of an app that asks, and elsewhere
        // than on Windows there's no taskbar. On Windows this asks the shell, as the app does.
        assert_eq!(pinning(), Pinning::Unavailable);
    }
}
