//! Help > Pin to Taskbar: Windows asks the user, and says beforehand whether the app may ask, as
//! the installed app alone may, and whether it's pinned. The browser looks again as the window
//! comes back to the front, as the user may have pinned or unpinned it on the taskbar meanwhile.

use gpui_kit::component::notification::NotificationType;
use gpui_kit::{App, AppContext as _, Context, Window};
use imangoe_core::taskbar::Pinning;

use super::Browser;
use super::file_commands::{reason, tell};
use crate::commands::PinToTaskbar;

impl Browser {
    /// Whether Pin to Taskbar can run: Windows takes a request, the app isn't pinned, and none is
    /// under way, as Windows takes one at a time.
    pub(super) fn can_pin(&self) -> bool {
        self.pinning == Pinning::Unpinned && self.pinning_request.is_none()
    }

    /// Looks again, in the background, at whether the app can ask to be pinned to the taskbar,
    /// and whether it is: at start, as the window comes back to the front, and once Windows has
    /// answered a request.
    pub(super) fn taskbar_may_have_changed(&mut self, cx: &mut Context<Self>) {
        let taskbar = self.system.taskbar.clone();
        let look = cx.background_spawn(async move { taskbar.pinning() });
        self.looking_at_taskbar = Some(cx.spawn(async move |browser, cx| {
            let pinning = look.await;
            let _ = browser.update(cx, |browser, cx| {
                browser.pinning = pinning;
                browser.update_menus(cx);
            });
        }));
    }

    /// Asks Windows to pin the app to the taskbar, which asks the user, and says how it went. The
    /// request goes from here, the UI thread, with the window in front, as Windows wants it.
    pub(super) fn pin_to_taskbar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.available::<PinToTaskbar>(cx) {
            return;
        }
        let answer = match self.system.taskbar.request_pin() {
            Ok(answer) => answer,
            Err(error) => {
                tell_answer(Err(error), window, cx);
                return;
            }
        };
        self.pinning_request = Some(cx.spawn_in(window, async move |browser, cx| {
            let answer = answer.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.pinning_request = None;
                tell_answer(answer, window, cx);
                browser.taskbar_may_have_changed(cx);
            });
        }));
        self.update_menus(cx);
    }
}

/// Says how a request to pin the app went: pinned, not, as when the user said no, or why Windows
/// couldn't ask.
fn tell_answer(answer: anyhow::Result<bool>, window: &mut Window, cx: &mut App) {
    let (kind, title, detail) = match answer {
        Ok(true) => (
            NotificationType::Success,
            "Pinned imangoe to the taskbar",
            None,
        ),
        Ok(false) => (
            NotificationType::Info,
            "imangoe wasn't pinned to the taskbar",
            None,
        ),
        Err(error) => (
            NotificationType::Error,
            "Couldn't pin imangoe to the taskbar",
            Some(reason(&error)),
        ),
    };
    tell(kind, title.to_owned(), detail, window, cx);
}
