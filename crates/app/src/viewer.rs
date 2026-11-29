//! The viewer: one photo of the open folder, in place of the browser, with a toolbar and a status
//! bar of its own. Left and Right step through the folder's photos in the browser's order, and
//! Esc goes back to the browser, which has the last photo seen selected.
//!
//! The photo starts fitted to the pane. The mouse wheel zooms around the pointer, as a touchpad's
//! pinch does, and a double-click switches between Fit and 100% at that point. Dragging pans, as
//! two fingers on a touchpad do. Zoom In, Zoom Out, Fit to Window and 100% are commands too.
//!
//! A photo shows first as the quick picture built into it, if it has one, then as a picture the
//! size it's fitted at. Zoomed in, it's drawn from its full picture, or below 50% from a copy of
//! that shrunk to the zoom. All are made in the background. Stepping keeps the last photo on
//! screen until the next one has a picture, so the pane doesn't flash empty in between. Only the
//! picture the last frame drew has a copy on the GPU.

mod pictures;
mod state;

use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, Corners, CursorStyle, DispatchPhase,
    EventEmitter, FocusHandle, Focusable, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PinchEvent, Pixels, Point, RenderImage, ScrollDelta, ScrollEvent, SharedString,
    Task, TestSupportExt as _, Window, canvas, div, point, px, size,
};
use imangoe_core::browse::Entry;

use crate::browser::notice;
use crate::commands::{
    self, ActualSize, ClosePhoto, FirstPhoto, FitToWindow, LastPhoto, NextPhoto, PreviousPhoto,
    VIEWER_CONTEXT, ZoomIn, ZoomOut,
};
use pictures::{First, Have, Picture, Wanted};
use state::{ImageBounds, PictureSize, Zoom};
pub use state::{Step, ViewerState};

/// How long a photo may take to show before "Loading…" does, as in the browser.
const LOADING_NOTICE_DELAY: Duration = Duration::from_millis(300);
/// How long the pane has to keep its size before a picture is made for it, so resizing the
/// window doesn't decode the photo again at every step of the drag.
const RESIZE_SETTLE_DELAY: Duration = Duration::from_millis(150);
/// How long the zoom has to keep still before a copy of the full picture is made at its level,
/// so turning the wheel doesn't shrink the photo again at every notch.
const ZOOM_SETTLE_DELAY: Duration = Duration::from_millis(150);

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
    /// The quick picture, or one fitted to the pane: what Fit draws.
    fitted: Option<Picture>,
    /// The photo at its full size, made once it's zoomed in past Fit.
    full: Option<Picture>,
    /// The full picture shrunk to the zoom, for below 50%.
    scaled: Option<Picture>,
    stale: Option<Stale>,
    /// The picture the last frame drew, the only one with a copy on the GPU.
    drawn: Option<Arc<RenderImage>>,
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
    resize_settle: Option<Task<()>>,
    /// Waits for the zoom to keep still before a copy is made at its level.
    zoom_settle: Option<Task<()>>,
    zoom_settled: bool,
    /// Where the pane is in the window, and the display's scale, as last drawn.
    pane: Option<(Bounds<Pixels>, f32)>,
    /// The largest quick picture worth having: the pane's longer side, in screen pixels.
    preview_cap: u32,
    /// Where the pointer last was, while the picture is dragged.
    drag: Option<Point<Pixels>>,
}

impl EventEmitter<ViewerEvent> for Viewer {}

impl Viewer {
    /// Shows the photo `state` has open. Until the pane is measured, quick pictures are made at
    /// most `preview_cap` pixels on their longer side: the window's, in screen pixels.
    pub fn new(state: ViewerState, preview_cap: u32, cx: &mut Context<Self>) -> Self {
        let mut viewer = Self {
            state,
            focus_handle: cx.focus_handle(),
            fitted: None,
            full: None,
            scaled: None,
            stale: None,
            drawn: None,
            loading: None,
            loaded: None,
            error: None,
            loading_notice: None,
            show_loading: false,
            resize_settle: None,
            zoom_settle: None,
            zoom_settled: true,
            pane: None,
            preview_cap: preview_cap.max(1),
            drag: None,
        };
        viewer.start_loading_notice(cx);
        viewer.update_loading(cx);
        viewer
    }

    /// Whether `step` goes to another photo.
    pub fn can_step(&self, step: Step) -> bool {
        self.state.destination(step).is_some()
    }

    pub fn can_zoom_in(&self) -> bool {
        self.state.can_zoom_in()
    }

    pub fn can_zoom_out(&self) -> bool {
        self.state.can_zoom_out()
    }

    /// Whether the photo is fitted to the pane.
    pub fn is_fitted(&self) -> bool {
        self.state.zoom() == Zoom::Fit
    }

    pub fn is_actual_size(&self) -> bool {
        self.state.is_actual_size()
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
                self.resize_settle = None;
                self.zoom_settle = None;
                self.loading_notice = None;
                self.show_loading = false;
                self.error = None;
                self.drag = None;
                self.forget_pictures();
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

    /// Frees the copy of the picture on the GPU, as the viewer closes.
    pub fn release(&mut self, window: &mut Window) {
        self.loading = None;
        self.resize_settle = None;
        self.zoom_settle = None;
        self.loading_notice = None;
        self.forget_pictures();
        if let Some(image) = self.drawn.take() {
            let _ = window.drop_image(image);
        }
    }

    /// Moves on to another photo, unless `step` leads nowhere. What's on screen stays until the
    /// next photo has a picture.
    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        let shown = self.drawing();
        if !self.state.step(step) {
            return;
        }
        self.forget_pictures();
        self.stale = shown.map(|(image, bounds)| Stale { image, bounds });
        self.error = None;
        self.loading = None;
        self.loaded = None;
        self.resize_settle = None;
        self.zoom_settle = None;
        self.zoom_settled = true;
        self.drag = None;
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

    fn forget_pictures(&mut self) {
        self.fitted = None;
        self.full = None;
        self.scaled = None;
        self.stale = None;
    }

    fn has_picture(&self) -> bool {
        self.fitted.is_some() || self.full.is_some() || self.scaled.is_some()
    }

    /// Changes the zoom, as a command does.
    fn zoom(&mut self, change: impl FnOnce(&mut ViewerState), cx: &mut Context<Self>) {
        change(&mut self.state);
        self.zoomed(cx);
    }

    /// Changes the zoom from a toolbar button, leaving the keyboard with the viewer.
    fn zoom_from_toolbar(
        &mut self,
        change: impl FnOnce(&mut ViewerState),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.zoom(change, cx);
        window.focus(&self.focus_handle, cx);
    }

    /// After the zoom has changed: the pictures it no longer needs go, the full picture is made if
    /// it's needed now, and once the zoom keeps still, a copy at its level if that's needed.
    fn zoomed(&mut self, cx: &mut Context<Self>) {
        self.prune();
        self.zoom_settled = false;
        self.zoom_settle = Some(cx.spawn(async move |viewer, cx| {
            cx.background_executor().timer(ZOOM_SETTLE_DELAY).await;
            let _ = viewer.update(cx, |viewer, cx| {
                viewer.zoom_settled = true;
                viewer.update_loading(cx);
            });
        }));
        self.update_loading(cx);
        cx.notify();
    }

    /// Where a point in the window is in the pane.
    fn local(&self, position: Point<Pixels>) -> Option<(f32, f32)> {
        let (pane, _) = self.pane?;
        let at = position - pane.origin;
        Some((at.x.as_f32(), at.y.as_f32()))
    }

    /// A press starts a drag, if the photo is larger than the pane; a double-click switches
    /// between Fit and 100% at its point.
    fn mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.click_count == 2 {
            self.drag = None;
            let anchor = self.local(event.position);
            self.zoom(|state| state.toggle_actual_size(anchor), cx);
        } else if self.state.can_pan() {
            self.drag = Some(event.position);
            cx.notify();
        }
    }

    /// Moves the picture with the pointer while it's dragged.
    fn drag_to(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(from) = self.drag else {
            return;
        };
        // Let go of outside the window, the button can come up without an event to say so.
        if event.pressed_button != Some(MouseButton::Left) {
            self.end_drag(cx);
            return;
        }
        self.drag = Some(event.position);
        let moved = event.position - from;
        self.state.pan_by(moved.x.as_f32(), moved.y.as_f32());
        cx.notify();
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    /// The mouse wheel zooms around the pointer; two fingers on a touchpad pan.
    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        match event.delta {
            ScrollDelta::Lines(lines) => {
                if lines.y != 0.0 {
                    let anchor = self.local(event.position);
                    self.zoom(|state| state.zoom_wheel(lines.y, anchor), cx);
                }
            }
            ScrollDelta::Pixels(pixels) => {
                self.state.pan_by(pixels.x.as_f32(), pixels.y.as_f32());
                cx.notify();
            }
        }
    }

    /// A touchpad's pinch zooms around the pointer, where Windows reports it.
    fn pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let anchor = self.local(event.position);
        self.zoom(|state| state.zoom_by(1.0 + event.delta, anchor), cx);
    }

    fn have(&self) -> Have {
        let side = |picture: &Option<Picture>| picture.as_ref().map(|picture| picture.side);
        Have {
            fitted: side(&self.fitted),
            full: side(&self.full),
            scaled: side(&self.scaled),
        }
    }

    /// The picture a copy at the zoom's level is made from: the full one, or the fitted one when
    /// the photo is so small that it's the full one.
    fn full_source(&self) -> Option<Picture> {
        let Some(PictureSize::Full(side)) = self.state.picture_size() else {
            return None;
        };
        self.full
            .clone()
            .or_else(|| self.fitted.clone().filter(|fitted| fitted.side >= side))
    }

    /// Starts making what the photo needs next, unless that's under way or was just made. A copy
    /// at the zoom's level waits for the zoom to keep still.
    fn update_loading(&mut self, cx: &mut Context<Self>) {
        if self.error.is_some() {
            return;
        }
        let Some(wanted) = pictures::wanted(&self.state, self.have()) else {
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
        if matches!(wanted, Wanted::Scaled(_)) && !self.zoom_settled {
            self.loading = None;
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
            Wanted::Fitted(side) | Wanted::Full(side) => {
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
            Wanted::Scaled(side) => {
                let Some(source) = self.full_source() else {
                    return;
                };
                let shrink = cx.background_spawn(async move {
                    pictures::shrink(&source, side)
                        .ok_or_else(|| SharedString::from("the picture couldn't be shrunk"))
                });
                cx.spawn(async move |viewer, cx| {
                    let picture = shrink.await;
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
                        self.fitted = Some(picture);
                        self.arrived();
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
                match wanted {
                    Wanted::First | Wanted::Fitted(_) => self.fitted = Some(picture),
                    Wanted::Full(_) => self.full = Some(picture),
                    Wanted::Scaled(_) => self.scaled = Some(picture),
                }
                self.arrived();
                self.prune();
                self.update_loading(cx);
            }
            Err(error) if !self.has_picture() => self.fail(error),
            // What's shown stays: better than nothing.
            Err(_) => {}
        }
        cx.notify();
    }

    /// The photo has a picture: the last photo's goes, and so does "Loading…".
    fn arrived(&mut self) {
        self.stale = None;
        self.loading_notice = None;
        self.show_loading = false;
    }

    fn fail(&mut self, error: SharedString) {
        self.error = Some(error);
        self.stale = None;
        self.loading_notice = None;
        self.show_loading = false;
    }

    /// Lets go of the pictures the zoom no longer needs: the full one and its copy back at Fit,
    /// and the copy once the full one is drawn as it is.
    fn prune(&mut self) {
        let dropped = match self.state.picture_size() {
            Some(PictureSize::Fitted(_)) => {
                let full = self.full.take().is_some();
                let scaled = self.scaled.take().is_some();
                full || scaled
            }
            Some(PictureSize::Full(_)) => {
                let full = self.full.as_ref().map(|full| u64::from(full.side));
                match (full, self.state.drawn_side()) {
                    (Some(full), Some(drawn)) if full <= u64::from(drawn) * 2 => {
                        self.scaled.take().is_some()
                    }
                    _ => false,
                }
            }
            None => false,
        };
        // What was let go can be made again when it's needed again.
        if dropped {
            self.loaded = None;
        }
    }

    /// Shows "Loading…" once the photo has gone without a picture for a while, in place of the
    /// last photo's.
    fn start_loading_notice(&mut self, cx: &mut Context<Self>) {
        self.show_loading = false;
        self.loading_notice = Some(cx.spawn(async move |viewer, cx| {
            cx.background_executor().timer(LOADING_NOTICE_DELAY).await;
            let _ = viewer.update(cx, |viewer, cx| {
                viewer.show_loading = true;
                viewer.stale = None;
                cx.notify();
            });
        }));
    }

    /// Takes where the pane is and the display's scale, measured as it's drawn. A new size can
    /// need another picture, which is made once the size settles.
    fn measure(&mut self, pane: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) {
        let first = self.pane.is_none();
        let resized = self
            .pane
            .is_none_or(|(before, before_scale)| before.size != pane.size || before_scale != scale);
        self.pane = Some((pane, scale));
        if !resized {
            return;
        }
        let (width, height) = (pane.size.width.as_f32(), pane.size.height.as_f32());
        self.state.resize(width, height, scale);
        self.preview_cap = ((width.max(height) * scale).ceil() as u32).max(1);
        self.prune();
        if first || !self.has_picture() {
            self.resize_settle = None;
            self.update_loading(cx);
        } else {
            self.resize_settle = Some(cx.spawn(async move |viewer, cx| {
                cx.background_executor().timer(RESIZE_SETTLE_DELAY).await;
                let _ = viewer.update(cx, |viewer, cx| viewer.update_loading(cx));
            }));
        }
        cx.notify();
    }

    /// The picture to draw, and where in the pane: the photo's, or else the last photo's.
    fn drawing(&self) -> Option<(Arc<RenderImage>, ImageBounds)> {
        self.current()
            .map(|(picture, bounds)| (picture.image.clone(), bounds))
            .or_else(|| {
                self.stale
                    .as_ref()
                    .map(|stale| (stale.image.clone(), stale.bounds))
            })
    }

    /// The photo's picture to draw at the zoom, and where: the sharpest that doesn't shimmer.
    fn current(&self) -> Option<(&Picture, ImageBounds)> {
        let bounds = self.state.bounds()?;
        let drawn = self.state.drawn_side()?;
        let pictures = [&self.scaled, &self.full, &self.fitted];
        let sides = pictures.map(|picture| picture.as_ref().map(|picture| picture.side));
        let best = pictures[pictures::best(drawn, &sides)?].as_ref()?;
        Some((best, bounds))
    }

    /// Notes the picture this frame draws, and gives back the one the last frame drew if that's
    /// another: its copy on the GPU can go.
    fn swap_drawn(&mut self, now: Option<&Arc<RenderImage>>) -> Option<Arc<RenderImage>> {
        if self.drawn.as_ref().map(|image| image.id) == now.map(|image| image.id) {
            return None;
        }
        mem::replace(&mut self.drawn, now.cloned())
    }

    /// The picture of the photo shown, for a test.
    #[cfg(test)]
    pub fn picture(&self) -> Option<Arc<RenderImage>> {
        self.current().map(|(picture, _)| picture.image.clone())
    }

    /// The longer sides of the pictures the viewer has of the photo, for a test.
    #[cfg(test)]
    pub fn pictures(&self) -> Have {
        self.have()
    }

    #[cfg(test)]
    pub fn state(&self) -> &ViewerState {
        &self.state
    }

    fn render_toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let zoom = SharedString::from(self.state.scale().map(zoom_label).unwrap_or_default());
        h_flex()
            .flex_none()
            .justify_between()
            .gap_1()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_1()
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
                    )),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(tool_button(
                        "viewer-zoom-out",
                        Lucide::ZoomOut,
                        "Zoom Out",
                        self.can_zoom_out(),
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            viewer.zoom_from_toolbar(|state| state.zoom_out(None), window, cx);
                        }),
                    ))
                    .child(
                        div()
                            .w(px(48.))
                            .text_center()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(zoom),
                    )
                    .child(tool_button(
                        "viewer-zoom-in",
                        Lucide::ZoomIn,
                        "Zoom In",
                        self.can_zoom_in(),
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            viewer.zoom_from_toolbar(|state| state.zoom_in(None), window, cx);
                        }),
                    ))
                    .child(text_button(
                        "viewer-fit",
                        "Fit",
                        "Fit to Window",
                        self.is_fitted(),
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            viewer.zoom_from_toolbar(
                                |state| state.set_zoom(Zoom::Fit, None),
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(text_button(
                        "viewer-actual-size",
                        "100%",
                        "100%",
                        self.is_actual_size(),
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            viewer.zoom_from_toolbar(|state| state.zoom_to(1.0, None), window, cx);
                        }),
                    )),
            )
    }

    fn render_picture(&self, cx: &Context<Self>) -> impl IntoElement {
        // The pane is measured as it's drawn, so the picture goes where the zoom and the pane's
        // size put it in this very frame, even while the window is resized.
        let viewer = cx.entity();
        let dragged = viewer.clone();
        let picture = canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                let (drawing, dropped) = viewer.update(cx, |viewer, cx| {
                    viewer.measure(bounds, scale, cx);
                    let drawing = viewer.drawing();
                    let dropped = viewer.swap_drawn(drawing.as_ref().map(|(image, _)| image));
                    (drawing, dropped)
                });
                if let Some(image) = dropped {
                    let _ = window.drop_image(image);
                }
                drawing
            },
            move |bounds, drawing, window, _| {
                if let Some((image, at)) = drawing {
                    let placed = placed(bounds, at, window.scale_factor());
                    // The whole picture is drawn, and the pane's content mask hides what's outside
                    // it. Asked to draw only the part inside the pane, GPUI would cut that part out
                    // of the texture at whole photo pixels, so a zoomed-in picture would move in
                    // jumps: 16 screen pixels at 1600%.
                    let _ = window.paint_image(placed, placed, Corners::default(), image, 0, false);
                }
                // A drag goes on wherever the pointer goes, until the button is let go.
                let viewer = dragged.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        viewer.update(cx, |viewer, cx| viewer.drag_to(event, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                        dragged.update(cx, |viewer, cx| viewer.end_drag(cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let cursor = if self.drag.is_some() {
            CursorStyle::ClosedHand
        } else if self.state.can_pan() {
            CursorStyle::OpenHand
        } else {
            CursorStyle::Arrow
        };
        div()
            .id("viewer-picture")
            .test_support()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|viewer, event: &MouseDownEvent, _, cx| viewer.mouse_down(event, cx)),
            )
            .on_scroll(cx.listener(|viewer, event: &ScrollEvent, _, cx| viewer.scroll(event, cx)))
            .on_pinch(cx.listener(|viewer, event: &PinchEvent, _, cx| viewer.pinch(event, cx)))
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
        (self.show_loading && !self.has_picture()).then(|| notice(None, "Loading…", None, None, cx))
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
            // The keys zoom around the middle of the pane.
            .on_action(cx.listener(|viewer, _: &ZoomIn, _, cx| {
                viewer.zoom(|state| state.zoom_in(None), cx);
            }))
            .on_action(cx.listener(|viewer, _: &ZoomOut, _, cx| {
                viewer.zoom(|state| state.zoom_out(None), cx);
            }))
            .on_action(cx.listener(|viewer, _: &FitToWindow, _, cx| {
                viewer.zoom(|state| state.set_zoom(Zoom::Fit, None), cx);
            }))
            .on_action(cx.listener(|viewer, _: &ActualSize, _, cx| {
                viewer.zoom(|state| state.zoom_to(1.0, None), cx);
            }))
            .size_full()
            .child(self.render_toolbar(cx))
            .child(self.render_picture(cx))
            .child(self.render_status_bar(cx))
    }
}

/// A toolbar button for a command, with its label and key in a tooltip.
fn tool_button(
    id: &'static str,
    icon: impl Into<Icon>,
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

/// A toolbar button with a word on it, for a command; `selected` while what it does is so.
fn text_button(
    id: &'static str,
    label: &'static str,
    command: &'static str,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .label(label)
        .ghost()
        .small()
        .selected(selected)
        .tooltip(commands::tooltip(command))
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

/// Where in the window to draw a picture placed `at` in the pane `pane`, on a display with `scale`
/// screen pixels per logical one. Its corner goes on a whole screen pixel: GPUI rounds each edge to
/// one, so a corner half a pixel off would stretch a picture drawn at its own size by a pixel, and
/// blur it.
fn placed(pane: Bounds<Pixels>, at: ImageBounds, scale: f32) -> Bounds<Pixels> {
    let scale = f64::from(scale);
    let snap = |value: f64| px(((value * scale).round() / scale) as f32);
    Bounds::new(
        point(
            snap(f64::from(pane.origin.x.as_f32()) + at.left),
            snap(f64::from(pane.origin.y.as_f32()) + at.top),
        ),
        size(px(at.width as f32), px(at.height as f32)),
    )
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
    fn puts_the_picture_on_whole_screen_pixels() {
        let pane = Bounds::new(point(px(0.), px(69.)), size(px(1280.), px(705.)));
        // A 1548 by 1032 copy centered in a pane 705 high is half a pixel off; it's drawn on a
        // whole pixel, at its own size.
        let at = ImageBounds {
            left: -134.0,
            top: -163.5,
            width: 1548.0,
            height: 1032.0,
        };
        let drawn = placed(pane, at, 1.0);
        assert_eq!(drawn.origin, point(px(-134.), px(-95.)));
        assert_eq!(drawn.size, size(px(1548.), px(1032.)));

        // At 150%, a whole screen pixel is two thirds of a logical one.
        let drawn = placed(pane, ImageBounds { left: 0.4, ..at }, 1.5);
        assert!((drawn.origin.x.as_f32() * 1.5 - 1.0).abs() < 1e-4);
        assert_eq!(drawn.size, size(px(1548.), px(1032.)));
    }

    #[test]
    fn says_the_zoom_as_a_percentage() {
        assert_eq!(zoom_label(1.0), "100%");
        assert_eq!(zoom_label(0.2616), "26%");
        assert_eq!(zoom_label(0.0612), "6.1%");
        assert_eq!(zoom_label(0.0999), "10%");
        assert_eq!(zoom_label(4.0), "400%");
    }
}
