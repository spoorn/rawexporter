//! The viewer: one photo of the open folder, in place of the browser, with a toolbar and a status
//! bar of its own. Left and Right step through the folder's photos in the browser's order, and
//! Esc goes back to the browser, which has the last photo seen selected.
//!
//! A photo shows first as the quick picture built into it, if it has one, then as a picture the
//! size it's drawn at, both loaded in the background. Stepping keeps the last photo on screen
//! until the next one has a picture, so the pane doesn't flash empty in between.

mod pictures;
mod state;

use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, Corners, EventEmitter, FocusHandle, Focusable,
    Pixels, RenderImage, SharedString, Size, Task, TestSupportExt as _, Window, canvas, div, point,
    px, size,
};
use imangoe_core::browse::Entry;

use crate::browser::notice;
use crate::commands::{
    self, ClosePhoto, FirstPhoto, LastPhoto, NextPhoto, PreviousPhoto, VIEWER_CONTEXT,
};
use pictures::{First, Picture, Wanted};
use state::ImageBounds;
pub use state::{Step, ViewerState};

/// How long a photo may take to show before "Loading…" does, as in the browser.
const LOADING_NOTICE_DELAY: Duration = Duration::from_millis(300);
/// How long the pane has to keep its size before a picture is made for it, so resizing the
/// window doesn't decode the photo again at every step of the drag.
const RESIZE_SETTLE_DELAY: Duration = Duration::from_millis(150);

/// What the viewer tells the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewerEvent {
    /// It moved on to the photo at this path.
    Showing(PathBuf),
    /// It's done, and the browser shows the folder again.
    Close,
}

/// The photo shown before a step, kept on screen where it was until the next one has a picture.
struct Stale {
    image: Arc<RenderImage>,
    bounds: ImageBounds,
}

pub struct Viewer {
    state: ViewerState,
    focus_handle: FocusHandle,
    /// The sharpest picture of the photo loaded so far.
    picture: Option<Picture>,
    stale: Option<Stale>,
    /// Pictures no longer shown, whose copies on the GPU go when the next frame is drawn.
    retired: Vec<Arc<RenderImage>>,
    /// The load under way, and what it's for. Replacing it drops its result.
    loading: Option<(Wanted, Task<()>)>,
    /// The last load that finished for this photo, so a picture that came out smaller than
    /// asked for isn't asked for again and again.
    loaded: Option<Wanted>,
    /// Why the photo can't be shown.
    error: Option<SharedString>,
    /// Waits until "Loading…" may show; replacing it starts the wait over.
    loading_notice: Option<Task<()>>,
    show_loading: bool,
    /// Waits for the pane to keep its size before a picture is made for it.
    settle: Option<Task<()>>,
    /// The pane's size and the display's scale, as last drawn.
    pane: Option<(Size<Pixels>, f32)>,
    /// The largest quick picture worth having: the pane's longer side, in screen pixels.
    preview_cap: u32,
}

impl EventEmitter<ViewerEvent> for Viewer {}

impl Viewer {
    /// Shows the photo `state` has open. Until the pane is measured, quick pictures are made at
    /// most `preview_cap` pixels on their longer side: the window's, in screen pixels.
    pub fn new(state: ViewerState, preview_cap: u32, cx: &mut Context<Self>) -> Self {
        let mut viewer = Self {
            state,
            focus_handle: cx.focus_handle(),
            picture: None,
            stale: None,
            retired: Vec::new(),
            loading: None,
            loaded: None,
            error: None,
            loading_notice: None,
            show_loading: false,
            settle: None,
            pane: None,
            preview_cap: preview_cap.max(1),
        };
        viewer.start_loading_notice(cx);
        viewer.update_loading(cx);
        viewer
    }

    /// Whether `step` goes to another photo.
    pub fn can_step(&self, step: Step) -> bool {
        self.state.destination(step).is_some()
    }

    /// Takes the folder's entries again, as listed after a refresh. The photo stays while it's
    /// listed. If it went away, as when the card it's on is taken out, the viewer says so, and
    /// stepping goes on from its place.
    pub fn update_entries(&mut self, entries: &[Entry], cx: &mut Context<Self>) {
        let was_listed = self.state.position().is_some();
        self.state.update_entries(entries);
        match (was_listed, self.state.position().is_some()) {
            (true, false) => {
                self.loading = None;
                self.loaded = None;
                self.settle = None;
                self.loading_notice = None;
                self.show_loading = false;
                self.error = None;
                self.retire_pictures();
            }
            // Back again, as when the card is put back in: it loads from the start.
            (false, true) => {
                self.start_loading_notice(cx);
                self.update_loading(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Frees the copies of the pictures on the GPU, as the viewer closes.
    pub fn release(&mut self, window: &mut Window) {
        self.loading = None;
        self.settle = None;
        self.loading_notice = None;
        self.retire_pictures();
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
    }

    /// Moves on to another photo, unless `step` leads nowhere. The one shown stays on screen
    /// until the next one has a picture.
    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        let shown = self.state.bounds();
        if !self.state.step(step) {
            return;
        }
        if let Some(picture) = self.picture.take() {
            if let Some(stale) = self.stale.take() {
                self.retired.push(stale.image);
            }
            match shown {
                Some(bounds) => {
                    self.stale = Some(Stale {
                        image: picture.image,
                        bounds,
                    });
                }
                None => self.retired.push(picture.image),
            }
        }
        self.error = None;
        self.loading = None;
        self.loaded = None;
        self.settle = None;
        self.start_loading_notice(cx);
        self.update_loading(cx);
        cx.emit(ViewerEvent::Showing(self.state.path().to_path_buf()));
        cx.notify();
    }

    /// Steps from a toolbar button, leaving the keyboard with the viewer.
    fn go_from_toolbar(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.go(step, cx);
        window.focus(&self.focus_handle, cx);
    }

    fn retire_pictures(&mut self) {
        if let Some(picture) = self.picture.take() {
            self.retired.push(picture.image);
        }
        if let Some(stale) = self.stale.take() {
            self.retired.push(stale.image);
        }
    }

    /// Starts loading what the photo needs next, unless that's under way or was just loaded.
    fn update_loading(&mut self, cx: &mut Context<Self>) {
        if self.error.is_some() {
            return;
        }
        let have = self.picture.as_ref().map(|picture| picture.side);
        let Some(wanted) = pictures::wanted(&self.state, have) else {
            self.loading = None;
            return;
        };
        let under_way = self
            .loading
            .as_ref()
            .is_some_and(|(loading, _)| *loading == wanted);
        if under_way || self.loaded == Some(wanted) {
            return;
        }
        let path = self.state.path().to_path_buf();
        let task = match wanted {
            Wanted::First => {
                let cap = self.preview_cap;
                let load = cx.background_spawn({
                    let path = path.clone();
                    async move { pictures::load_first(&path, cap) }
                });
                cx.spawn(async move |viewer, cx| {
                    let first = load.await;
                    let _ = viewer.update(cx, |viewer, cx| viewer.first_loaded(&path, first, cx));
                })
            }
            Wanted::Side(side) => {
                let load = cx.background_spawn({
                    let path = path.clone();
                    async move { pictures::load_sized(&path, side) }
                });
                cx.spawn(async move |viewer, cx| {
                    let picture = load.await;
                    let _ = viewer.update(cx, |viewer, cx| {
                        viewer.picture_loaded(&path, wanted, picture, cx);
                    });
                })
            }
        };
        self.loading = Some((wanted, task));
    }

    fn first_loaded(
        &mut self,
        path: &Path,
        first: Result<First, SharedString>,
        cx: &mut Context<Self>,
    ) {
        if path != self.state.path() {
            return;
        }
        self.loading = None;
        self.loaded = Some(Wanted::First);
        match first {
            Ok(first) => {
                let (width, height) = first.size;
                self.state.set_dimensions(path, width, height);
                if self.state.dimensions().is_none() {
                    // Without a size there's nothing to fit, and asking again would read the same.
                    self.fail("the photo has no size".into());
                } else {
                    if let Some(picture) = first.picture {
                        self.show(picture);
                    }
                    self.update_loading(cx);
                }
            }
            Err(error) => self.fail(error),
        }
        cx.notify();
    }

    fn picture_loaded(
        &mut self,
        path: &Path,
        wanted: Wanted,
        picture: Result<Picture, SharedString>,
        cx: &mut Context<Self>,
    ) {
        if path != self.state.path() {
            return;
        }
        self.loading = None;
        self.loaded = Some(wanted);
        match picture {
            Ok(picture) => {
                self.show(picture);
                self.update_loading(cx);
            }
            Err(error) if self.picture.is_none() => self.fail(error),
            // The quick picture shown stays: better than none.
            Err(_) => {}
        }
        cx.notify();
    }

    fn show(&mut self, picture: Picture) {
        if let Some(old) = self.picture.replace(picture) {
            self.retired.push(old.image);
        }
        if let Some(stale) = self.stale.take() {
            self.retired.push(stale.image);
        }
        self.loading_notice = None;
        self.show_loading = false;
    }

    fn fail(&mut self, error: SharedString) {
        self.error = Some(error);
        if let Some(stale) = self.stale.take() {
            self.retired.push(stale.image);
        }
        self.loading_notice = None;
        self.show_loading = false;
    }

    /// Shows "Loading…" once the photo has gone without a picture for a while, in place of the
    /// last photo's.
    fn start_loading_notice(&mut self, cx: &mut Context<Self>) {
        self.show_loading = false;
        self.loading_notice = Some(cx.spawn(async move |viewer, cx| {
            cx.background_executor().timer(LOADING_NOTICE_DELAY).await;
            let _ = viewer.update(cx, |viewer, cx| {
                viewer.show_loading = true;
                if let Some(stale) = viewer.stale.take() {
                    viewer.retired.push(stale.image);
                }
                cx.notify();
            });
        }));
    }

    /// Takes the pane's size and the display's scale, measured as it's drawn. A new size can
    /// need another picture, which is made once the size settles.
    fn measure(&mut self, pane: Size<Pixels>, scale: f32, cx: &mut Context<Self>) {
        if self.pane == Some((pane, scale)) {
            return;
        }
        let first = self.pane.is_none();
        self.pane = Some((pane, scale));
        let (width, height) = (pane.width.as_f32(), pane.height.as_f32());
        self.state.resize(width, height, scale);
        self.preview_cap = ((width.max(height) * scale).ceil() as u32).max(1);
        if first || self.picture.is_none() {
            self.settle = None;
            self.update_loading(cx);
        } else {
            self.settle = Some(cx.spawn(async move |viewer, cx| {
                cx.background_executor().timer(RESIZE_SETTLE_DELAY).await;
                let _ = viewer.update(cx, |viewer, cx| viewer.update_loading(cx));
            }));
        }
        cx.notify();
    }

    /// The picture to draw and where in the pane: the photo's, or else the last photo's.
    fn drawing(&self) -> Option<(Arc<RenderImage>, ImageBounds)> {
        if let (Some(picture), Some(bounds)) = (&self.picture, self.state.bounds()) {
            return Some((picture.image.clone(), bounds));
        }
        self.stale
            .as_ref()
            .map(|stale| (stale.image.clone(), stale.bounds))
    }

    /// The picture of the photo shown, for a test.
    #[cfg(test)]
    pub fn picture(&self) -> Option<Arc<RenderImage>> {
        self.picture.as_ref().map(|picture| picture.image.clone())
    }

    fn render_toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        h_flex()
            .flex_none()
            .gap_1()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(tool_button(
                "viewer-close",
                IconName::Close,
                "Close Photo",
                true,
                cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ViewerEvent::Close)),
            ))
            .child(tool_button(
                "viewer-previous",
                IconName::ChevronLeft,
                "Previous Photo",
                self.can_step(Step::Previous),
                cx.listener(|viewer, _: &ClickEvent, window, cx| {
                    viewer.go_from_toolbar(Step::Previous, window, cx);
                }),
            ))
            .child(tool_button(
                "viewer-next",
                IconName::ChevronRight,
                "Next Photo",
                self.can_step(Step::Next),
                cx.listener(|viewer, _: &ClickEvent, window, cx| {
                    viewer.go_from_toolbar(Step::Next, window, cx);
                }),
            ))
    }

    fn render_picture(&self, cx: &Context<Self>) -> impl IntoElement {
        // The pane is measured as it's drawn, so the picture goes where the zoom and the pane's
        // size put it in this very frame, even while the window is resized.
        let viewer = cx.entity();
        let picture = canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                let (drawing, retired) = viewer.update(cx, |viewer, cx| {
                    viewer.measure(bounds.size, scale, cx);
                    (viewer.drawing(), mem::take(&mut viewer.retired))
                });
                for image in retired {
                    let _ = window.drop_image(image);
                }
                drawing
            },
            |bounds, drawing, window, _| {
                let Some((image, at)) = drawing else {
                    return;
                };
                let placed = Bounds::new(
                    point(
                        bounds.origin.x + px(at.left as f32),
                        bounds.origin.y + px(at.top as f32),
                    ),
                    size(px(at.width as f32), px(at.height as f32)),
                );
                // Only the part inside the pane is drawn.
                let _ = window.paint_image(bounds, placed, Corners::default(), image, 0, false);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .id("viewer-picture")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(picture)
            .children(
                self.render_notice(cx)
                    .map(|notice| div().absolute().top_0().left_0().size_full().child(notice)),
            )
    }

    /// What the pane says in place of the photo, when it can't show it.
    fn render_notice(&self, cx: &App) -> Option<AnyElement> {
        if self.state.position().is_none() {
            return Some(notice(
                None,
                "This photo is no longer in the folder.",
                None,
                None,
                cx,
            ));
        }
        if let Some(error) = &self.error {
            return Some(notice(
                Some(IconName::TriangleAlert),
                "Can't show this photo",
                Some(error.to_string()),
                None,
                cx,
            ));
        }
        (self.show_loading && self.picture.is_none())
            .then(|| notice(None, "Loading…", None, None, cx))
    }

    fn render_status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let name = self
            .state
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let place = self
            .state
            .position()
            .map(|(at, of)| format!("{at} / {of}"))
            .unwrap_or_default();
        let dimensions = self
            .state
            .dimensions()
            .map(|(width, height)| format!("{width} × {height}"))
            .unwrap_or_default();
        let zoom = self.state.scale().map(zoom_label).unwrap_or_default();
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .justify_between()
            .gap_4()
            .h(px(26.))
            .px_3()
            .border_t_1()
            .border_color(theme.status_bar_border)
            .bg(theme.status_bar)
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(status_text("viewer-name", name).min_w_0().truncate())
            .child(
                h_flex()
                    .flex_none()
                    .gap_4()
                    .child(status_text("viewer-dimensions", dimensions))
                    .child(status_text("viewer-zoom", zoom))
                    .child(status_text("viewer-place", place)),
            )
    }
}

impl Focusable for Viewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("viewer")
            .key_context(VIEWER_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|_, _: &ClosePhoto, _, cx| cx.emit(ViewerEvent::Close)))
            .on_action(cx.listener(|viewer, _: &PreviousPhoto, _, cx| {
                viewer.go(Step::Previous, cx);
            }))
            .on_action(cx.listener(|viewer, _: &NextPhoto, _, cx| viewer.go(Step::Next, cx)))
            .on_action(cx.listener(|viewer, _: &FirstPhoto, _, cx| viewer.go(Step::First, cx)))
            .on_action(cx.listener(|viewer, _: &LastPhoto, _, cx| viewer.go(Step::Last, cx)))
            .size_full()
            .child(self.render_toolbar(cx))
            .child(self.render_picture(cx))
            .child(self.render_status_bar(cx))
    }
}

/// A toolbar button for a command, with its label and key in a tooltip.
fn tool_button(
    id: &'static str,
    icon: IconName,
    command: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .icon(icon)
        .ghost()
        .small()
        .tooltip(commands::tooltip(command))
        .disabled(!enabled)
        .on_click(on_click)
}

/// Text in the status bar, which a test can read as its label.
fn status_text(id: &'static str, text: String) -> impl IntoElement + Styled {
    let text = SharedString::from(text);
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .child(text)
}

/// The zoom as a percentage of the photo's own size, such as `26%`, with a decimal below 10%.
fn zoom_label(scale: f64) -> String {
    let percent = scale * 100.0;
    if percent < 9.95 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_the_zoom_as_a_percentage() {
        assert_eq!(zoom_label(1.0), "100%");
        assert_eq!(zoom_label(0.2616), "26%");
        assert_eq!(zoom_label(0.0612), "6.1%");
        assert_eq!(zoom_label(0.0999), "10%");
        assert_eq!(zoom_label(4.0), "400%");
    }
}
