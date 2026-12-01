//! The dialog that asks before an edit that hasn't been saved is left: Save as JPEG…, Discard, or
//! Keep Editing. Enter saves, and Esc keeps editing.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClickEvent, Context, SharedString, TestSupportExt as _, Window, div, px};

/// What the user said to do with the edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Save it as a JPEG first, as Save as JPEG… does.
    Save,
    /// Leave it.
    Discard,
}

type OnAnswer = Rc<dyn Fn(Answer, &mut Window, &mut App)>;

struct UnsavedDialog {
    on_answer: OnAnswer,
    /// It was answered; the dialog is closing.
    answered: bool,
}

impl UnsavedDialog {
    /// Hands over the answer, once.
    fn answer(&mut self, answer: Answer, window: &mut Window, cx: &mut App) {
        if self.answered {
            return;
        }
        self.answered = true;
        window.close_dialog(cx);
        (self.on_answer)(answer, window, cx);
    }
}

impl Render for UnsavedDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let note = SharedString::from(
            "The photo itself never changes: the edit is kept only as a JPEG saved beside it.",
        );
        v_flex()
            .gap_4()
            .child(
                div()
                    .id("unsaved-note")
                    .test_support()
                    .aria_label(note.clone())
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(note),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("unsaved-keep")
                            .label("Keep Editing")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("unsaved-discard")
                            .label("Discard")
                            .on_click(cx.listener(|dialog, _: &ClickEvent, window, cx| {
                                dialog.answer(Answer::Discard, window, cx);
                            })),
                    )
                    .child(
                        Button::new("unsaved-save")
                            .label("Save as JPEG…")
                            .primary()
                            .on_click(cx.listener(|dialog, _: &ClickEvent, window, cx| {
                                dialog.answer(Answer::Save, window, cx);
                            })),
                    ),
            )
    }
}

/// Asks what to do with an edit of the photo named `name` that hasn't been saved, and hands the
/// answer to `on_answer`. Keep Editing, or Esc, closes the dialog without one.
pub fn ask(
    name: &str,
    on_answer: impl Fn(Answer, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    // Made before the dialog opens: its builder can run again.
    let dialog = cx.new(|_| UnsavedDialog {
        on_answer: Rc::new(on_answer),
        answered: false,
    });
    let question = SharedString::from(format!("Save your edit of {name}?"));
    window.open_dialog(cx, move |base, _, _| {
        let on_ok = dialog.clone();
        base.title(
            div()
                .id("unsaved-question")
                .test_support()
                .aria_label(question.clone())
                .child(question.clone()),
        )
        .width(px(460.))
        .close_button(false)
        // It comes and goes at once, so Save's name dialog can open right after it.
        .entrance(DialogEntrance::None)
        .on_ok(move |_, window, cx| {
            on_ok.update(cx, |dialog, cx| dialog.answer(Answer::Save, window, cx));
            false
        })
        .child(dialog.clone())
    });
}
