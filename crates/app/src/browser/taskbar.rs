//! Help > Pin to Taskbar: Windows asks the user, and says beforehand whether the app may ask, as
//! the installed app alone may, and whether it's pinned. The browser looks again as the window
//! comes back to the front, as the user may have pinned or unpinned it on the taskbar meanwhile.
//! The installer's Pin to the taskbar has the app ask by itself as it opens, once it may.

use std::time::Duration;

use gpui_kit::component::notification::NotificationType;
use gpui_kit::{App, AppContext as _, Context, Window};
use imangoe_core::taskbar::Pinning;

use super::Browser;
use super::file_commands::{reason, tell};
use crate::commands::PinToTaskbar;

/// How many more times the browser looks at the taskbar, `PIN_LOOK_EVERY` apart, while Windows
/// takes no request to pin the app the installer's note asked for: Windows takes a moment to know
/// of the Start menu entry the installer has just made, and takes no request without one. They
/// count only while the window is in front, which a request needs anyway.
pub(super) const PIN_LOOKS: u32 = 15;
pub(super) const PIN_LOOK_EVERY: Duration = Duration::from_secs(2);

impl Browser {
    /// Whether Pin to Taskbar can run: Windows takes a request, the app isn't pinned, and none is
    /// under way, as Windows takes one at a time.
    pub(super) fn can_pin(&self) -> bool {
        self.pinning == Pinning::Unpinned && self.pinning_request.is_none()
    }

    /// Looks again, in the background, at whether the app can ask to be pinned to the taskbar,
    /// and whether it is: at start, as the window comes back to the front, and once Windows has
    /// answered a request.
    pub(super) fn taskbar_may_have_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let taskbar = self.system.taskbar.clone();
        let look = cx.background_spawn(async move { taskbar.pinning() });
        self.looking_at_taskbar = Some(cx.spawn_in(window, async move |browser, cx| {
            let pinning = look.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.pinning = pinning;
                browser.update_menus(cx);
                browser.pin_as_installer_asked(window, cx);
            });
        }));
    }

    /// Asks Windows to pin the app as the installer's note said, once it may: Windows takes the
    /// request, and the window is in front, now or once it comes back to the front. While Windows
    /// takes none, it looks again, `PIN_LOOKS` times with the window in front, then says so: with
    /// the user away, it waits for the window to come back to the front. With the app pinned
    /// already, or asked through Help > Pin to Taskbar meanwhile, there's nothing to do.
    fn pin_as_installer_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(looks) = self.asked_to_pin else {
            return;
        };
        match self.pinning {
            Pinning::Pinned => {
                self.asked_to_pin = None;
                self.looking_again_to_pin = None;
            }
            Pinning::Unpinned => {
                if window.is_window_active() && self.can_pin() {
                    self.pin_to_taskbar(window, cx);
                }
            }
            // Looked at again as the window comes back to the front.
            Pinning::Unavailable if !window.is_window_active() => {}
            Pinning::Unavailable if looks > 0 => {
                self.asked_to_pin = Some(looks - 1);
                self.looking_again_to_pin = Some(cx.spawn_in(window, async move |browser, cx| {
                    cx.background_executor().timer(PIN_LOOK_EVERY).await;
                    let _ = browser.update_in(cx, |browser, window, cx| {
                        browser.taskbar_may_have_changed(window, cx);
                    });
                }));
            }
            Pinning::Unavailable => {
                self.asked_to_pin = None;
                tell(
                    NotificationType::Warning,
                    "Couldn't pin imangoe to the taskbar".to_owned(),
                    Some(
                        "Windows didn't let it ask; right-click its icon on the taskbar and \
                         choose Pin to taskbar"
                            .to_owned(),
                    ),
                    window,
                    cx,
                );
            }
        }
    }

    /// Asks Windows to pin the app to the taskbar, which asks the user, and says how it went. The
    /// request goes from here, the UI thread, with the window in front, as Windows wants it. It
    /// answers the installer's note too, whatever the user says.
    pub(super) fn pin_to_taskbar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.available::<PinToTaskbar>(cx) {
            return;
        }
        self.asked_to_pin = None;
        self.looking_again_to_pin = None;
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
                browser.taskbar_may_have_changed(window, cx);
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
