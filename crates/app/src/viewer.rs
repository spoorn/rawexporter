//! The viewer: one photo of the open folder, in place of the browser, with a toolbar and a status
//! bar of its own. Left and Right, and the mouse's back and forward buttons, step through the
//! folder's photos in the browser's order, and Esc goes back to the browser, which has the last
//! photo seen selected. F11 shows the photo alone on black, filling the screen.
//!
//! Formats Side by Side shows the photo with the folder's other photos of the same name, such as
//! the HIF the camera wrote with an ARW, each in a cell of the pane with its name in a corner.
//! They zoom and pan together, and stepping goes from name to name.
//!
//! Delete asks the browser to delete the photos shown, or a cell's button the one in it. Once
//! they're gone, the next photo shows, or the previous one past the last.
//!
//! The file commands, such as Copy, Rename… and Properties, go to the browser too: from the
//! keys for the photo open, or the photos shown, and from the right-click menu for the photo
//! under the pointer. A photo renamed stays on screen under its new name.
//!
//! The photo starts fitted to the pane. The mouse wheel zooms around the pointer, as a touchpad's
//! pinch does, and a double-click switches between Fit and 100% at that point. Dragging pans, as
//! two fingers on a touchpad do. Zoom In, Zoom Out, Fit to Window and 100% are commands too.
//!
//! A photo shows first as the quick picture built into it, if it has one, then as a picture the
//! size it's fitted at. Zoomed in, it's drawn from its full picture, or below 50% from a copy of
//! that shrunk to the zoom. All are made in the background. Meanwhile the photos before and after
//! it get the picture Fit draws made ahead, so a step shows the next one at once. Stepping keeps
//! the last photos on screen until the next ones have pictures, so the pane doesn't flash empty in
//! between, and a held key decodes only the photos it stops on. Only the pictures the last frame
//! drew have copies on the GPU.

mod pictures;
mod state;

use std::mem;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, ContentMask, Context, Corners, CursorStyle, DispatchPhase,
    EventEmitter, FocusHandle, Focusable, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, NavigationDirection, PinchEvent, Pixels, Point, RenderImage, ScrollDelta,
    ScrollEvent, SharedString, Task, TestSupportExt as _, Window, black, canvas, div, point, px,
    size, white,
};
use imangoe_core::browse::Entry;

use crate::browser::{Job, job_status, notice};
use crate::commands::{
    self, ActualSize, Availability, ClosePhoto, ContextItem, ContextMenu, CopyAsJpeg, CopyFiles,
    CopyPath, CopyTo, DeletePhoto, FileAction, FirstPhoto, FitToWindow, LastPhoto, MoveTo,
    NextPhoto, PreviousPhoto, Redo, Rename, ShowInExplorer, ShowPhotoDetails, ShowProperties,
    ToggleFullScreen, ToggleSideBySide, Undo, VIEWER_CONTEXT, ZoomIn, ZoomOut,
};
use crate::settings::AppSettings;
use pictures::{First, Have, Picture, Wanted};
pub(crate) use state::LINES_PER_NOTCH;
use state::{Cell, ImageBounds, PictureSize, Zoom};
pub use state::{Step, ViewerState};

/// How long a photo may take to show before "Loading…" does, as in the browser.
const LOADING_NOTICE_DELAY: Duration = Duration::from_millis(300);
/// How long the pane has to keep its size before a picture is made for it, so resizing the
/// window doesn't decode the photo again at every step of the drag.
const RESIZE_SETTLE_DELAY: Duration = Duration::from_millis(150);
/// How long the zoom has to keep still before a copy of the full picture is made at its level,
/// so turning the wheel doesn't shrink the photo again at every notch.
const ZOOM_SETTLE_DELAY: Duration = Duration::from_millis(150);
/// Steps closer together than this pass photos by, as a held key does about every 30 ms; presses
/// come further apart. Nothing new is decoded until stepping has stopped this long, so a held key
/// decodes only the photo it stops on, though a photo made ahead still shows at once. The previews
/// decode in 25 to 55 ms, so going by whether the photo left had shown keeps up with a held key,
/// decoding nearly every photo it passes.
const STEP_SETTLE_DELAY: Duration = Duration::from_millis(100);

/// What the viewer tells the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewerEvent {
    /// It moved on to the photo at this path.
    Showing(PathBuf),
    /// The user asked to delete these photos, which the browser asks about first.
    Delete(Vec<PathBuf>),
    /// The user asked for a file command on these photos, which the browser runs: from the keys,
    /// on the photo open or those shown; from the menu, on the photo under the pointer.
    Act(FileAction, Vec<PathBuf>),
    /// The user pressed Cancel on the job the status bar shows.
    CancelJob,
    /// The user asked to undo the last change a file command made, or to redo it.
    Undo,
    Redo,
    /// It's done, and the browser shows the folder again.
    Close,
}

/// What the commands can do right now, which the browser knows, for the right-click menu.
pub type AvailabilityOf = Rc<dyn Fn(&App) -> Availability>;

/// A picture as a frame draws it: where in the pane, and the cell whose edges cut it off.
#[derive(Clone)]
struct PlacedPicture {
    image: Arc<RenderImage>,
    bounds: ImageBounds,
    cell: Cell,
}

/// The photos shown before a step, kept on screen where they were until the next ones have
/// pictures.
#[derive(Clone)]
struct Stale {
    pictures: Vec<PlacedPicture>,
    /// The names in the cells' corners, side by side.
    names: Vec<(Cell, SharedString)>,
}

/// A photo shown, or one next to those shown with what's been made of it ahead of a step there or
/// kept from the step away from it. A photo that isn't shown keeps only its size and the picture
/// Fit draws, which have no copy on the GPU.
struct Photo {
    path: PathBuf,
    /// Its upright size, once read.
    dimensions: Option<(u32, u32)>,
    /// The quick picture, or one fitted to its cell: what Fit draws.
    fitted: Option<Picture>,
    /// The photo at its full size, made once it's zoomed in past Fit.
    full: Option<Picture>,
    /// The full picture shrunk to the zoom, for below 50%.
    scaled: Option<Picture>,
    /// The last load that finished for it, so a picture that came out smaller than asked for
    /// isn't asked for again and again.
    loaded: Option<Wanted>,
    /// Why it can't be shown.
    error: Option<SharedString>,
}

impl Photo {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            dimensions: None,
            fitted: None,
            full: None,
            scaled: None,
            loaded: None,
            error: None,
        }
    }

    fn have(&self) -> Have {
        let side = |picture: &Option<Picture>| picture.as_ref().map(|picture| picture.side);
        Have {
            fitted: side(&self.fitted),
            full: side(&self.full),
            scaled: side(&self.scaled),
        }
    }

    fn has_picture(&self) -> bool {
        self.fitted.is_some() || self.full.is_some() || self.scaled.is_some()
    }

    /// Whether its cell is ready: it has a picture, or says why it can't.
    fn settled(&self) -> bool {
        self.has_picture() || self.error.is_some()
    }

    /// What's kept of it once it's no longer shown: what Fit draws of it.
    fn set_aside(self) -> Self {
        Self {
            full: None,
            scaled: None,
            loaded: self
                .loaded
                .filter(|loaded| matches!(loaded, Wanted::First | Wanted::Fitted(_))),
            ..self
        }
    }

    /// Takes what a load made for it while it's next to the photos shown. Only what Fit draws is
    /// kept: a full picture, or a copy of one, made while it was shown, is let go.
    fn take_ahead(&mut self, wanted: Wanted, made: Result<Made, SharedString>) {
        match (wanted, made) {
            (Wanted::First, Ok(Made::First(first))) => {
                self.loaded = Some(wanted);
                if first.size.0 == 0 || first.size.1 == 0 {
                    self.error = Some("the photo has no size".into());
                    return;
                }
                self.dimensions = Some(first.size);
                if let Some(picture) = first.picture {
                    self.fitted = Some(picture);
                }
            }
            (Wanted::Fitted(_), Ok(Made::Picture(picture))) => {
                self.loaded = Some(wanted);
                self.fitted = Some(picture);
            }
            (Wanted::First, Err(error)) => {
                self.loaded = Some(wanted);
                self.error = Some(error);
            }
            // A picture it has stays: better than nothing.
            (Wanted::Fitted(_), Err(error)) => {
                self.loaded = Some(wanted);
                if self.fitted.is_none() {
                    self.error = Some(error);
                }
            }
            _ => {}
        }
    }
}

/// What a load made: a photo's size with its quick picture, or a picture of it.
enum Made {
    First(First),
    Picture(Picture),
}

/// A picture being made in the background, and for which photo. Dropping it drops the result, but
/// a decode under way runs to its end.
struct Load {
    path: PathBuf,
    wanted: Wanted,
    _task: Task<()>,
}

pub struct Viewer {
    state: ViewerState,
    focus_handle: FocusHandle,
    /// The photos shown, in the order of their cells: the one open alone, or side by side with
    /// the others of its name.
    shown: Vec<Photo>,
    stale: Option<Stale>,
    /// The pictures the last frame drew, the only ones with copies on the GPU.
    drawn: Vec<Arc<RenderImage>>,
    /// The photos before and after those shown, with what's been made of them.
    neighbors: Vec<Photo>,
    /// The pictures being made, for the photos shown and their neighbors. A load for a photo
    /// stepped past is kept until it's done, its result dropped, and holds back making pictures
    /// ahead.
    loads: Vec<Load>,
    /// Waits until "Loading…" may show; replacing it starts the wait over.
    loading_notice: Option<Task<()>>,
    show_loading: bool,
    /// Waits for the pane to keep its size before a picture is made for it.
    resize_settle: Option<Task<()>>,
    /// Waits for the zoom to keep still before a copy is made at its level.
    zoom_settle: Option<Task<()>>,
    zoom_settled: bool,
    /// Waits for stepping to stop, after it passed photos by before they showed. Nothing is
    /// loaded meanwhile.
    step_settle: Option<Task<()>>,
    /// When the last step was.
    last_step: Option<Instant>,
    /// Which way stepping went last, Previous or Next: that neighbor's picture is made first.
    heading: Step,
    /// Where the pane is in the window, and the display's scale, as last drawn.
    pane: Option<(Bounds<Pixels>, f32)>,
    /// The largest quick picture worth having: the pane's longer side, in screen pixels.
    preview_cap: u32,
    /// Where the pointer last was, while the picture is dragged.
    drag: Option<Point<Pixels>>,
    /// The photo under the pointer when it last pressed the right button, which its menu's file
    /// commands act on.
    menu_photo: Option<PathBuf>,
    /// What the right-click menu can offer, as the browser says.
    availability: Option<AvailabilityOf>,
    /// The browser's job under way, which the status bar shows.
    job: Option<Job>,
    /// Every load started, with the photo it was for, for a test.
    #[cfg(test)]
    started: Vec<(PathBuf, Wanted)>,
}

impl EventEmitter<ViewerEvent> for Viewer {}

impl Viewer {
    /// Shows the photo `state` has open, with the others of its name if it's side by side. Until
    /// the pane is measured, quick pictures are made at most `preview_cap` pixels on their longer
    /// side: the window's, in screen pixels.
    pub fn new(state: ViewerState, preview_cap: u32, cx: &mut Context<Self>) -> Self {
        let mut viewer = Self {
            state,
            focus_handle: cx.focus_handle(),
            shown: Vec::new(),
            stale: None,
            drawn: Vec::new(),
            neighbors: Vec::new(),
            loads: Vec::new(),
            loading_notice: None,
            show_loading: false,
            resize_settle: None,
            zoom_settle: None,
            zoom_settled: true,
            step_settle: None,
            last_step: None,
            heading: Step::Next,
            pane: None,
            preview_cap: preview_cap.max(1),
            drag: None,
            menu_photo: None,
            availability: None,
            job: None,
            #[cfg(test)]
            started: Vec::new(),
        };
        viewer.sync_shown();
        viewer.start_loading_notice(cx);
        viewer.update_loading(cx);
        viewer
    }

    /// Gives the right-click menu what it can offer, as `availability` says.
    pub fn with_availability(mut self, availability: AvailabilityOf) -> Self {
        self.availability = Some(availability);
        self
    }

    /// Shows the browser's job under way, if there's one, in the status bar.
    pub fn with_job(mut self, job: Option<Job>) -> Self {
        self.job = job;
        self
    }

    /// Shows the browser's job as it is now, or none once it's done.
    pub fn set_job(&mut self, job: Option<Job>, cx: &mut Context<Self>) {
        if self.job != job {
            self.job = job;
            cx.notify();
        }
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

    /// Whether the photo is shown with the others of its name.
    pub fn is_side_by_side(&self) -> bool {
        self.state.is_side_by_side()
    }

    /// Whether the photos shown can be deleted: they're still in the folder.
    pub fn can_delete(&self) -> bool {
        self.state.position().is_some()
    }

    /// Asks to delete the photos shown: the one open, or side by side, those of its name.
    fn delete_shown(&mut self, cx: &mut Context<Self>) {
        self.act(FileAction::Delete, None, cx);
    }

    /// Asks the browser for a file command: on the photo `target` names, which is one of those
    /// shown, or on the photo open, for a command that takes one photo, and on all the photos
    /// shown for the others, as Delete does.
    fn act(&mut self, action: FileAction, target: Option<PathBuf>, cx: &mut Context<Self>) {
        if !self.can_delete() {
            return;
        }
        let shown: Vec<PathBuf> = self
            .state
            .shot()
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        let one = target
            .filter(|target| shown.contains(target))
            .unwrap_or_else(|| self.state.path().to_path_buf());
        let paths = match action {
            FileAction::Copy
            | FileAction::CopyAsJpeg
            | FileAction::Rename
            | FileAction::ShowProperties
            | FileAction::ShowPhotoDetails => vec![one],
            FileAction::CopyPath
            | FileAction::MoveTo
            | FileAction::CopyTo
            | FileAction::Delete
            | FileAction::ShowInExplorer => shown,
        };
        match action {
            FileAction::Delete => cx.emit(ViewerEvent::Delete(paths)),
            action => cx.emit(ViewerEvent::Act(action, paths)),
        }
    }

    /// The photo under a point of the window, for the right-click menu.
    fn photo_at(&self, position: Point<Pixels>) -> Option<PathBuf> {
        let (pane, _) = self.pane?;
        let at = position - pane.origin;
        self.state
            .photo_at(at.x.as_f32(), at.y.as_f32())
            .map(Path::to_path_buf)
    }

    /// The right-click menu, with `availability` as the browser gives it: the file commands, for
    /// the photo under the pointer, then the view.
    fn context_menu(
        &mut self,
        menu: PopupMenu,
        availability: Availability,
        cx: &mut Context<Self>,
    ) -> PopupMenu {
        let target = self.menu_photo.take();
        let viewer = cx.weak_entity();
        commands::context_menu(ContextMenu::Viewer, &availability)
            .into_iter()
            .fold(menu, |menu, item| match item {
                ContextItem::Separator => menu.separator(),
                ContextItem::Command {
                    label,
                    action,
                    disabled,
                    checked,
                } => match (FileAction::of(action.as_ref()), checked) {
                    // The action stays with the item for its key; the click does the rest.
                    (Some(file_action), _) => {
                        let (viewer, target) = (viewer.clone(), target.clone());
                        menu.item(
                            PopupMenuItem::new(label)
                                .action(action)
                                .disabled(disabled)
                                .on_click(move |_, _, cx| {
                                    let _ = viewer.update(cx, |viewer, cx| {
                                        viewer.act(file_action, target.clone(), cx);
                                    });
                                }),
                        )
                    }
                    (None, Some(checked)) => {
                        menu.menu_with_check_and_disabled(label, checked, action, disabled)
                    }
                    (None, None) => menu.menu_with_disabled(label, action, disabled),
                },
            })
    }

    /// Takes photos renamed, given as their old paths with their new ones, and the folder's
    /// entries with their new names. The photo open stays on screen as it was, under its new name.
    pub fn renamed(
        &mut self,
        renamed: &[(PathBuf, PathBuf)],
        entries: &[Entry],
        cx: &mut Context<Self>,
    ) {
        self.state.rename(renamed);
        let new_path = |path: &Path| {
            renamed
                .iter()
                .find(|(old, _)| old == path)
                .map(|(_, new)| new.clone())
        };
        for photo in self.shown.iter_mut().chain(&mut self.neighbors) {
            if let Some(new) = new_path(&photo.path) {
                photo.path = new;
            }
        }
        for load in &mut self.loads {
            if let Some(new) = new_path(&load.path) {
                load.path = new;
            }
        }
        self.update_entries(entries, cx);
    }

    /// Takes the folder's entries again, as listed after a refresh. The photo stays while it's
    /// listed. If it went away, as when the card it's on is taken out, another of its name shown
    /// with it takes its place. Without one, the viewer says so, and stepping goes on from its
    /// place.
    pub fn update_entries(&mut self, entries: &[Entry], cx: &mut Context<Self>) {
        let was_listed = self.state.position().is_some();
        let was_open = self.state.path().to_path_buf();
        self.state.update_entries(entries);
        if was_listed && self.state.position().is_none() {
            let gone: Vec<PathBuf> = self.shown.iter().map(|photo| photo.path.clone()).collect();
            self.loads.retain(|load| !gone.contains(&load.path));
            self.resize_settle = None;
            self.zoom_settle = None;
            self.drag = None;
            self.stale = None;
        }
        // A photo may have joined those shown, as a JPEG made of them, or left them. Back
        // again, as when the card is put back in, the photo loads from the start.
        self.sync_shown();
        // The photos next to it may be others now, as after sorting.
        self.keep_neighbors();
        self.prune();
        self.await_pictures(cx);
        self.update_loading(cx);
        // Another of its name took the place of the photo open: the browser selects it.
        if self.state.position().is_some() && self.state.path() != was_open {
            cx.emit(ViewerEvent::Showing(self.state.path().to_path_buf()));
        }
        cx.notify();
    }

    /// Takes the folder's entries once photos were deleted from it. Side by side, a photo of the
    /// name that's left shows as when another leaves it. Once the photos shown are all gone, the
    /// next photo shows, or the previous one past the last, and the viewer closes when no photo is
    /// left.
    pub fn deleted(&mut self, entries: &[Entry], cx: &mut Context<Self>) {
        let was_listed = self.state.position().is_some();
        self.update_entries(entries, cx);
        if !was_listed || self.state.position().is_some() {
            return;
        }
        // A step of its own, not one that passes photos by, however soon after the last.
        self.last_step = None;
        if self.can_step(Step::Next) {
            self.go(Step::Next, cx);
        } else if self.can_step(Step::Previous) {
            self.go(Step::Previous, cx);
        } else {
            cx.emit(ViewerEvent::Close);
        }
    }

    /// Frees the copies of the pictures on the GPU, as the viewer closes.
    pub fn release(&mut self, window: &mut Window) {
        self.loads.clear();
        self.shown.clear();
        self.neighbors.clear();
        self.stale = None;
        self.resize_settle = None;
        self.zoom_settle = None;
        self.step_settle = None;
        self.loading_notice = None;
        for image in self.drawn.drain(..) {
            let _ = window.drop_image(image);
        }
    }

    /// Moves on to another photo, unless `step` leads nowhere. What's on screen stays until the
    /// next photos have pictures, which they have at once if they were made ahead. The photos
    /// left are kept as neighbors, for a step back.
    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        let on_screen = self.on_screen();
        if !self.state.step(step) {
            return;
        }
        // A step soon after the last passes photos by, as a held key does: what's passed isn't
        // decoded, only the photos stepping stops on.
        let now = cx.background_executor().now();
        let passing = self
            .last_step
            .is_some_and(|last| now.saturating_duration_since(last) < STEP_SETTLE_DELAY);
        self.last_step = Some(now);
        self.heading = match step {
            Step::Previous | Step::First => Step::Previous,
            Step::Next | Step::Last => Step::Next,
        };

        let left: Vec<Photo> = mem::take(&mut self.shown)
            .into_iter()
            .map(Photo::set_aside)
            .collect();
        self.stale = on_screen;
        self.resize_settle = None;
        self.zoom_settle = None;
        self.zoom_settled = true;
        self.drag = None;
        self.start_loading_notice(cx);

        // The photos stepped to take what was made of them ahead, before the others next to
        // them are let go.
        self.sync_shown();
        for photo in left {
            self.neighbors
                .retain(|neighbor| neighbor.path != photo.path);
            self.neighbors.push(photo);
        }
        self.keep_neighbors();
        self.check_arrived();

        self.step_settle = passing.then(|| Self::settle_stepping(cx));
        self.update_loading(cx);
        cx.emit(ViewerEvent::Showing(self.state.path().to_path_buf()));
        cx.notify();
    }

    /// Makes the photos shown those the state shows, in its order. Each keeps what it has, or
    /// takes what was made of it as a neighbor; those no longer shown are let go.
    fn sync_shown(&mut self) {
        let paths: Vec<PathBuf> = self
            .state
            .shot()
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        let mut before = mem::take(&mut self.shown);
        for path in paths {
            let photo = if let Some(at) = before.iter().position(|photo| photo.path == path) {
                before.remove(at)
            } else if let Some(at) = self.neighbors.iter().position(|photo| photo.path == path) {
                self.neighbors.remove(at)
            } else {
                Photo::new(path)
            };
            // The state learns what was read of a photo before it was shown.
            match photo.dimensions {
                Some((width, height)) => self.state.set_dimensions(&photo.path, width, height),
                None if photo.error.is_some() => self.state.set_unreadable(&photo.path),
                None => {}
            }
            self.shown.push(photo);
        }
    }

    /// Once every photo shown has a picture or says why it can't, the last photos' pictures go,
    /// and so does "Loading…".
    fn check_arrived(&mut self) {
        if self.shown.iter().all(Photo::settled) {
            self.stale = None;
            self.loading_notice = None;
            self.show_loading = false;
        }
    }

    /// After photos joined those shown: "Loading…" shows in their cells if they take a while.
    fn await_pictures(&mut self, cx: &mut Context<Self>) {
        self.check_arrived();
        let waiting = self.loading_notice.is_some() || self.show_loading;
        if !waiting && !self.shown.iter().all(Photo::settled) {
            self.start_loading_notice(cx);
        }
    }

    /// The photos next to those shown, the ones stepping heads for first, each with how many
    /// photos are shown with it.
    fn neighbor_paths(&self) -> Vec<(PathBuf, usize)> {
        let back = match self.heading {
            Step::Previous => Step::Next,
            _ => Step::Previous,
        };
        let mut paths = Vec::new();
        for step in [self.heading, back] {
            let shot = self.state.destination_shot(step);
            let photos = shot.len();
            paths.extend(shot.into_iter().map(|path| (path.to_path_buf(), photos)));
        }
        paths
    }

    /// Lets go of what was made for photos no longer next to those shown.
    fn keep_neighbors(&mut self) {
        let next_to = self.neighbor_paths();
        self.neighbors
            .retain(|neighbor| next_to.iter().any(|(path, _)| path == &neighbor.path));
    }

    /// Waits for stepping to stop, then makes what's needed.
    fn settle_stepping(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |viewer, cx| {
            cx.background_executor().timer(STEP_SETTLE_DELAY).await;
            let _ = viewer.update(cx, |viewer, cx| {
                viewer.step_settle = None;
                viewer.update_loading(cx);
            });
        })
    }

    /// Steps from a toolbar button, leaving the keyboard with the viewer.
    fn go_from_toolbar(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.go(step, cx);
        window.focus(&self.focus_handle, cx);
    }

    /// Shows the photo with the others of its name, or alone, as Formats Side by Side does. It
    /// stays at the same zoom, and photos opened later are shown the same way.
    fn toggle_side_by_side(&mut self, cx: &mut Context<Self>) {
        let on = !self.state.is_side_by_side();
        self.state.set_side_by_side(on);
        AppSettings::update(cx, |settings| settings.side_by_side = on);
        self.sync_shown();
        // The photos next to it are others now, from name to name or from photo to photo.
        self.keep_neighbors();
        // Its cell is another size: what it no longer needs goes, and what it needs is made.
        self.prune();
        self.await_pictures(cx);
        self.update_loading(cx);
        cx.notify();
    }

    /// Toggles side by side from the toolbar, leaving the keyboard with the viewer.
    fn toggle_from_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_side_by_side(cx);
        window.focus(&self.focus_handle, cx);
    }

    fn has_picture(&self) -> bool {
        self.shown.iter().any(Photo::has_picture)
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

    /// After the zoom has changed: the pictures it no longer needs go, the full pictures are made
    /// if they're needed now, and once the zoom keeps still, copies at its level if those are.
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

    /// Where a point in the window is in the cell under it, or the nearest one: the photos zoom
    /// around the same point of each cell.
    fn local(&self, position: Point<Pixels>) -> Option<(f32, f32)> {
        let (pane, _) = self.pane?;
        let at = position - pane.origin;
        Some(self.state.in_cell(at.x.as_f32(), at.y.as_f32()))
    }

    /// A press starts a drag, if the photo is larger than its cell; a double-click switches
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

    /// The picture a copy of a photo at the zoom's level is made from: its full one, or its
    /// fitted one when the photo is so small that it's the full one.
    fn full_source(&self, photo: &Photo) -> Option<Picture> {
        let Some(PictureSize::Full(side)) = self.state.picture_size_of(&photo.path) else {
            return None;
        };
        photo
            .full
            .clone()
            .or_else(|| photo.fitted.clone().filter(|fitted| fitted.side >= side))
    }

    /// Starts making what's needed next, unless it's under way. What the photos shown need comes
    /// first, each making one picture at a time. Then the pictures Fit would draw of their
    /// neighbors are made, those stepping heads for first, one at a time and only while nothing
    /// else is being made. Nothing starts while stepping passes photos by.
    fn update_loading(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<Option<Wanted>> = self
            .shown
            .iter()
            .map(|photo| self.wanted_now(photo))
            .collect();
        // What the photos shown no longer need gives way, as a copy at a zoom left behind.
        let shown = &self.shown;
        self.loads.retain(|load| {
            shown
                .iter()
                .position(|photo| photo.path == load.path)
                .is_none_or(|at| wanted[at] == Some(load.wanted))
        });
        if self.step_settle.is_some() {
            return;
        }
        let mut busy = false;
        for (at, wanted) in wanted.into_iter().enumerate() {
            let Some(wanted) = wanted else {
                continue;
            };
            busy = true;
            let path = self.shown[at].path.clone();
            if !self.loads.iter().any(|load| load.path == path) {
                self.start(path, wanted, cx);
            }
        }
        if busy || !self.loads.is_empty() {
            return;
        }
        for (path, photos) in self.neighbor_paths() {
            if let Some(wanted) = self.wanted_ahead(&path, photos) {
                if !self.neighbors.iter().any(|neighbor| neighbor.path == path) {
                    self.neighbors.push(Photo::new(path.clone()));
                }
                self.start(path, wanted, cx);
                return;
            }
        }
    }

    /// What to make next for a photo shown, if it can be made now. A copy at the zoom's level
    /// waits for the zoom to keep still.
    fn wanted_now(&self, photo: &Photo) -> Option<Wanted> {
        if photo.error.is_some() {
            return None;
        }
        let wanted = pictures::wanted(&self.state, &photo.path, photo.have())?;
        let made = photo.loaded == Some(wanted);
        let unsettled = matches!(wanted, Wanted::Scaled(_)) && !self.zoom_settled;
        (!made && !unsettled).then_some(wanted)
    }

    /// What to make next for the neighbor at `path`, one of `photos` shown together.
    fn wanted_ahead(&self, path: &Path, photos: usize) -> Option<Wanted> {
        let Some(neighbor) = self.neighbors.iter().find(|neighbor| neighbor.path == path) else {
            return Some(Wanted::First);
        };
        if neighbor.error.is_some() {
            return None;
        }
        let fitted = neighbor.fitted.as_ref().map(|picture| picture.side);
        pictures::wanted_ahead(&self.state, photos, neighbor.dimensions, fitted)
            .filter(|&wanted| neighbor.loaded != Some(wanted))
    }

    /// Starts making `wanted` of the photo at `path`, in the background.
    fn start(&mut self, path: PathBuf, wanted: Wanted, cx: &mut Context<Self>) {
        let make = match wanted {
            Wanted::First => {
                let (path, cap) = (path.clone(), self.preview_cap);
                cx.background_spawn(
                    async move { pictures::load_first(&path, cap).map(Made::First) },
                )
            }
            Wanted::Fitted(side) | Wanted::Full(side) => {
                let path = path.clone();
                cx.background_spawn(
                    async move { pictures::load_sized(&path, side).map(Made::Picture) },
                )
            }
            Wanted::Scaled(side) => {
                let source = self
                    .shown
                    .iter()
                    .find(|photo| photo.path == path)
                    .and_then(|photo| self.full_source(photo));
                let Some(source) = source else {
                    return;
                };
                cx.background_spawn(async move {
                    pictures::shrink(&source, side)
                        .map(Made::Picture)
                        .ok_or_else(|| SharedString::from("the picture couldn't be shrunk"))
                })
            }
        };
        let task = cx.spawn({
            let path = path.clone();
            async move |viewer, cx| {
                let made = make.await;
                let _ = viewer.update(cx, |viewer, cx| viewer.loaded(&path, wanted, made, cx));
            }
        });
        #[cfg(test)]
        self.started.push((path.clone(), wanted));
        self.loads.push(Load {
            path,
            wanted,
            _task: task,
        });
    }

    /// Takes what a load made, for a photo shown or a neighbor. A photo stepped past gets
    /// nothing: its result is dropped.
    fn loaded(
        &mut self,
        path: &Path,
        wanted: Wanted,
        made: Result<Made, SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.loads
            .retain(|load| load.path != path || load.wanted != wanted);
        if let Some(at) = self.shown.iter().position(|photo| photo.path == path) {
            self.made(at, wanted, made);
        } else if let Some(neighbor) = self
            .neighbors
            .iter_mut()
            .find(|neighbor| neighbor.path == path)
        {
            neighbor.take_ahead(wanted, made);
        }
        self.update_loading(cx);
        cx.notify();
    }

    /// Takes what was made of the photo shown at `at`.
    fn made(&mut self, at: usize, wanted: Wanted, made: Result<Made, SharedString>) {
        let photo = &mut self.shown[at];
        photo.loaded = Some(wanted);
        match made {
            Ok(Made::First(first)) => {
                let (width, height) = first.size;
                self.state.set_dimensions(&photo.path, width, height);
                if self.state.size_of(&photo.path).is_none() {
                    // Without a size there's nothing to fit, and asking again would read the same.
                    photo.error = Some("the photo has no size".into());
                    self.state.set_unreadable(&photo.path);
                } else {
                    photo.dimensions = Some(first.size);
                    if let Some(picture) = first.picture {
                        photo.fitted = Some(picture);
                    }
                }
            }
            Ok(Made::Picture(picture)) => {
                match wanted {
                    Wanted::First | Wanted::Fitted(_) => photo.fitted = Some(picture),
                    Wanted::Full(_) => photo.full = Some(picture),
                    Wanted::Scaled(_) => photo.scaled = Some(picture),
                }
                self.prune();
            }
            Err(error) if wanted == Wanted::First || !photo.has_picture() => {
                photo.error = Some(error);
                if wanted == Wanted::First {
                    self.state.set_unreadable(&photo.path);
                }
            }
            // What's shown stays: better than nothing.
            Err(_) => {}
        }
        self.check_arrived();
    }

    /// Lets go of the pictures the zoom no longer needs: the full ones and their copies back at
    /// Fit, and a copy once the full picture is drawn as it is.
    fn prune(&mut self) {
        for photo in &mut self.shown {
            let dropped = match self.state.picture_size_of(&photo.path) {
                Some(PictureSize::Fitted(_)) => {
                    let full = photo.full.take().is_some();
                    let scaled = photo.scaled.take().is_some();
                    full || scaled
                }
                Some(PictureSize::Full(_)) => {
                    let full = photo.full.as_ref().map(|full| u64::from(full.side));
                    match (full, self.state.drawn_side_of(&photo.path)) {
                        (Some(full), Some(drawn)) if full <= u64::from(drawn) * 2 => {
                            photo.scaled.take().is_some()
                        }
                        _ => false,
                    }
                }
                None => false,
            };
            // What was let go can be made again when it's needed again.
            if dropped {
                photo.loaded = None;
            }
        }
    }

    /// Shows "Loading…" once the photos have gone without pictures for a while, in place of the
    /// last photos'.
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
    /// need other pictures, which are made once the size settles.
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

    /// The pictures to draw, and where in the pane: the photos', or else the last photos'.
    fn drawing(&self) -> Vec<PlacedPicture> {
        match &self.stale {
            Some(stale) => stale.pictures.clone(),
            None => self.placed_pictures(),
        }
    }

    /// The picture of each photo shown to draw at the zoom, in its cell.
    fn placed_pictures(&self) -> Vec<PlacedPicture> {
        self.shown
            .iter()
            .zip(self.state.cells())
            .filter_map(|(photo, cell)| {
                let (picture, at) = self.current(photo)?;
                Some(PlacedPicture {
                    image: picture.image.clone(),
                    bounds: ImageBounds {
                        left: cell.left + at.left,
                        top: cell.top + at.top,
                        ..at
                    },
                    cell,
                })
            })
            .collect()
    }

    /// What's on screen, to keep there through a step until the next photos have pictures.
    fn on_screen(&self) -> Option<Stale> {
        if let Some(stale) = &self.stale {
            return Some(stale.clone());
        }
        let pictures = self.placed_pictures();
        (!pictures.is_empty()).then(|| Stale {
            pictures,
            names: self.names(),
        })
    }

    /// The name of each photo shown with its cell, when there's more than one.
    fn names(&self) -> Vec<(Cell, SharedString)> {
        if self.shown.len() < 2 {
            return Vec::new();
        }
        self.shown
            .iter()
            .zip(self.state.cells())
            .map(|(photo, cell)| (cell, file_name(&photo.path).into()))
            .collect()
    }

    /// A photo's picture to draw at the zoom, and where in its cell: the sharpest that doesn't
    /// shimmer.
    fn current<'a>(&self, photo: &'a Photo) -> Option<(&'a Picture, ImageBounds)> {
        let bounds = self.state.bounds_of(&photo.path)?;
        let drawn = self.state.drawn_side_of(&photo.path)?;
        let pictures = [&photo.scaled, &photo.full, &photo.fitted];
        let sides = pictures.map(|picture| picture.as_ref().map(|picture| picture.side));
        let best = pictures[pictures::best(drawn, &sides)?].as_ref()?;
        Some((best, bounds))
    }

    /// Notes the pictures this frame draws, and gives back those the last frame drew that it
    /// doesn't: their copies on the GPU can go.
    fn swap_drawn(&mut self, now: &[PlacedPicture]) -> Vec<Arc<RenderImage>> {
        let now: Vec<Arc<RenderImage>> = now.iter().map(|picture| picture.image.clone()).collect();
        let before = mem::replace(&mut self.drawn, now);
        before
            .into_iter()
            .filter(|old| !self.drawn.iter().any(|new| new.id == old.id))
            .collect()
    }

    /// The photo open, among those shown.
    #[cfg(test)]
    fn open_photo(&self) -> Option<&Photo> {
        self.shown
            .iter()
            .find(|photo| photo.path == self.state.path())
    }

    /// The picture of the photo open, for a test.
    #[cfg(test)]
    pub fn picture(&self) -> Option<Arc<RenderImage>> {
        self.current(self.open_photo()?)
            .map(|(picture, _)| picture.image.clone())
    }

    /// The longer sides of the pictures the viewer has of the photo open, for a test.
    #[cfg(test)]
    pub fn pictures(&self) -> Have {
        self.open_photo().map(Photo::have).unwrap_or_default()
    }

    /// Each photo shown, as its file name, the longer sides of its pictures and the picture it
    /// draws, for a test.
    #[cfg(test)]
    pub fn shown(&self) -> Vec<(String, Have, Option<Arc<RenderImage>>)> {
        self.shown
            .iter()
            .map(|photo| {
                let picture = self
                    .current(photo)
                    .map(|(picture, _)| picture.image.clone());
                (file_name(&photo.path), photo.have(), picture)
            })
            .collect()
    }

    #[cfg(test)]
    pub fn state(&self) -> &ViewerState {
        &self.state
    }

    /// Every load started so far, each as the photo's file name and what was made of it, such as
    /// `b.png First`, for a test.
    #[cfg(test)]
    pub fn loads_started(&self) -> Vec<String> {
        self.started
            .iter()
            .map(|(path, wanted)| format!("{} {wanted:?}", file_name(path)))
            .collect()
    }

    /// Every photo besides those shown that the viewer keeps pictures of, as its file name and
    /// its fitted picture: the ones next to those shown, those stepping heads for first, and then
    /// any other, for a test.
    #[cfg(test)]
    pub fn neighbors(&self) -> Vec<(String, Option<Arc<RenderImage>>)> {
        let order: Vec<PathBuf> = self
            .neighbor_paths()
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        let mut kept: Vec<&Photo> = self.neighbors.iter().collect();
        kept.sort_by_key(|neighbor| {
            order
                .iter()
                .position(|path| path == &neighbor.path)
                .unwrap_or(usize::MAX)
        });
        kept.into_iter()
            .map(|neighbor| {
                let picture = neighbor
                    .fitted
                    .as_ref()
                    .map(|picture| picture.image.clone());
                (file_name(&neighbor.path), picture)
            })
            .collect()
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
                    ))
                    // Set apart from stepping, so a click that misses Next doesn't land on it.
                    .child(div().pl_3().child(tool_button(
                        "viewer-delete",
                        Lucide::Trash,
                        "Delete…",
                        self.can_delete(),
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            viewer.delete_shown(cx);
                            window.focus(&viewer.focus_handle, cx);
                        }),
                    ))),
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
                    ))
                    .child(
                        tool_button(
                            "viewer-side-by-side",
                            Lucide::Columns2,
                            "Formats Side by Side",
                            true,
                            cx.listener(|viewer, _: &ClickEvent, window, cx| {
                                viewer.toggle_from_toolbar(window, cx);
                            }),
                        )
                        .selected(self.is_side_by_side()),
                    )
                    .child(tool_button(
                        "viewer-full-screen",
                        Lucide::Maximize,
                        "Full Screen",
                        true,
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            window.toggle_fullscreen();
                            window.focus(&viewer.focus_handle, cx);
                            cx.notify();
                        }),
                    )),
            )
    }

    /// The pane the photos are drawn in: on the theme's background, or on black in full screen.
    fn render_picture(&self, full_screen: bool, cx: &Context<Self>) -> impl IntoElement {
        // The pane is measured as it's drawn, so the pictures go where the zoom and the pane's
        // size put them in this very frame, even while the window is resized.
        let viewer = cx.entity();
        let dragged = viewer.clone();
        let picture = canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                let (drawing, dropped) = viewer.update(cx, |viewer, cx| {
                    viewer.measure(bounds, scale, cx);
                    let drawing = viewer.drawing();
                    let dropped = viewer.swap_drawn(&drawing);
                    (drawing, dropped)
                });
                for image in dropped {
                    let _ = window.drop_image(image);
                }
                drawing
            },
            move |bounds, drawing, window, _| {
                let scale = window.scale_factor();
                for picture in drawing {
                    let at = placed(bounds, picture.bounds, scale);
                    // The whole picture is drawn, and the content mask of its cell, inside the
                    // pane's, hides what's outside. Asked to draw only the part inside, GPUI
                    // would cut that part out of the texture at whole photo pixels, so a
                    // zoomed-in picture would move in jumps: 16 screen pixels at 1600%.
                    let mask = ContentMask {
                        bounds: cell_in(bounds, picture.cell),
                    };
                    window.with_content_mask(Some(mask), |window| {
                        let _ =
                            window.paint_image(at, at, Corners::default(), picture.image, 0, false);
                    });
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
        let menu_viewer = cx.entity();
        let availability = self.availability.clone();
        div()
            .id("viewer-picture")
            .test_support()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(full_screen, |pane| pane.bg(black()))
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|viewer, event: &MouseDownEvent, _, cx| viewer.mouse_down(event, cx)),
            )
            // Before the menu opens: its file commands are for the photo under the pointer.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|viewer, event: &MouseDownEvent, _, _| {
                    viewer.menu_photo = viewer.photo_at(event.position);
                }),
            )
            .on_scroll(cx.listener(|viewer, event: &ScrollEvent, _, cx| viewer.scroll(event, cx)))
            .on_pinch(cx.listener(|viewer, event: &PinchEvent, _, cx| viewer.pinch(event, cx)))
            .child(picture)
            .children(self.render_overlays(cx))
            .context_menu(move |menu, _, cx| {
                // Read before the viewer is updated: the browser reads the viewer for it.
                let availability = availability
                    .as_ref()
                    .map(|availability| availability(cx))
                    .unwrap_or_default();
                menu_viewer.update(cx, |viewer, cx| viewer.context_menu(menu, availability, cx))
            })
    }

    /// What the pane shows over the pictures. A photo alone has nothing there, unless it can't be
    /// shown; side by side, each cell has the photo's name in its corner with a button to delete
    /// it, and anything it says in place of the photo.
    fn render_overlays(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        if self.state.position().is_none() {
            let gone = notice(
                None,
                "This photo is no longer in the folder.",
                None,
                None,
                cx,
            );
            return vec![whole_pane(gone)];
        }
        // The last photos' names stay with their pictures.
        if let Some(stale) = &self.stale {
            return stale
                .names
                .iter()
                .enumerate()
                .map(|(at, (cell, name))| cell_overlay(at, *cell, name.clone(), None, None))
                .collect();
        }
        let names = self.names();
        if names.is_empty() {
            return self
                .shown
                .iter()
                .filter_map(|photo| self.render_notice(photo, cx))
                .map(whole_pane)
                .collect();
        }
        self.shown
            .iter()
            .zip(names)
            .enumerate()
            .map(|(at, (photo, (cell, name)))| {
                let delete = self.render_cell_delete(at, photo, &name, cx);
                cell_overlay(at, cell, name, Some(delete), self.render_notice(photo, cx))
            })
            .collect()
    }

    /// The button by a cell's name that asks to delete the photo in it alone.
    fn render_cell_delete(
        &self,
        at: usize,
        photo: &Photo,
        name: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let path = photo.path.clone();
        let chip = ButtonCustomVariant::new(cx)
            .color(black().opacity(0.6))
            .foreground(white())
            .hover(black().opacity(0.8))
            .active(black().opacity(0.9));
        div()
            // The press stops here: on the pane it would start a drag, or twice, zoom.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Button::new(("viewer-cell-delete", at))
                    .icon(Lucide::Trash)
                    .custom(chip)
                    .xsmall()
                    .tooltip(format!("Delete {name}…"))
                    .on_click(cx.listener(move |viewer, _: &ClickEvent, window, cx| {
                        cx.emit(ViewerEvent::Delete(vec![path.clone()]));
                        window.focus(&viewer.focus_handle, cx);
                    })),
            )
            .into_any_element()
    }

    /// What a photo's cell says in place of the photo, when it can't show it.
    fn render_notice(&self, photo: &Photo, cx: &App) -> Option<AnyElement> {
        if let Some(error) = &photo.error {
            return Some(notice(
                Some(IconName::TriangleAlert),
                "Can't show this photo",
                Some(error.to_string()),
                None,
                cx,
            ));
        }
        (self.show_loading && !photo.has_picture())
            .then(|| notice(None, "Loading…", None, None, cx))
    }

    fn render_status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        // Side by side, the names of the photos shown.
        let shot = self.state.shot();
        let name = if shot.is_empty() {
            file_name(self.state.path())
        } else {
            let names: Vec<String> = shot.into_iter().map(file_name).collect();
            names.join(", ")
        };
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
        // The browser's job under way shows in place of the names, as in the browser.
        let start = match &self.job {
            Some(job) => job_status(
                job,
                cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ViewerEvent::CancelJob)),
            )
            .into_any_element(),
            None => status_text("viewer-name", name)
                .min_w_0()
                .truncate()
                .into_any_element(),
        };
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
            .child(start)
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Full screen, the photo is alone: no toolbar or status bar, and the browser hides the
        // menu bar.
        let full_screen = window.is_fullscreen();
        v_flex()
            .id("viewer")
            .key_context(VIEWER_CONTEXT)
            .track_focus(&self.focus_handle)
            // Esc leaves full screen too: the browser does that as the viewer closes.
            .on_action(cx.listener(|_, _: &ClosePhoto, _, cx| cx.emit(ViewerEvent::Close)))
            .on_action(cx.listener(|_, _: &ToggleFullScreen, window, cx| {
                window.toggle_fullscreen();
                cx.notify();
            }))
            .on_action(cx.listener(|viewer, _: &ToggleSideBySide, _, cx| {
                viewer.toggle_side_by_side(cx);
            }))
            .on_action(cx.listener(|viewer, _: &DeletePhoto, _, cx| viewer.delete_shown(cx)))
            .on_action(cx.listener(|viewer, _: &CopyFiles, _, cx| {
                viewer.act(FileAction::Copy, None, cx);
            }))
            .on_action(cx.listener(|viewer, _: &CopyAsJpeg, _, cx| {
                viewer.act(FileAction::CopyAsJpeg, None, cx);
            }))
            .on_action(cx.listener(|viewer, _: &CopyPath, _, cx| {
                viewer.act(FileAction::CopyPath, None, cx);
            }))
            .on_action(cx.listener(|viewer, _: &Rename, _, cx| {
                viewer.act(FileAction::Rename, None, cx);
            }))
            .on_action(cx.listener(|viewer, _: &MoveTo, _, cx| {
                viewer.act(FileAction::MoveTo, None, cx);
            }))
            .on_action(cx.listener(|viewer, _: &CopyTo, _, cx| {
                viewer.act(FileAction::CopyTo, None, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ShowInExplorer, _, cx| {
                viewer.act(FileAction::ShowInExplorer, None, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ShowProperties, _, cx| {
                viewer.act(FileAction::ShowProperties, None, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ShowPhotoDetails, _, cx| {
                viewer.act(FileAction::ShowPhotoDetails, None, cx);
            }))
            // Whatever the last change was, as in the folder: the browser keeps the history.
            .on_action(cx.listener(|_, _: &Undo, _, cx| cx.emit(ViewerEvent::Undo)))
            .on_action(cx.listener(|_, _: &Redo, _, cx| cx.emit(ViewerEvent::Redo)))
            // The mouse's back and forward buttons step, as they go back and forward in a browser.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|viewer, _: &MouseDownEvent, _, cx| viewer.go(Step::Previous, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|viewer, _: &MouseDownEvent, _, cx| viewer.go(Step::Next, cx)),
            )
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
            .when(!full_screen, |viewer| viewer.child(self.render_toolbar(cx)))
            .child(self.render_picture(full_screen, cx))
            .when(!full_screen, |viewer| {
                viewer.child(self.render_status_bar(cx))
            })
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

/// Something shown over the whole pane.
fn whole_pane(element: AnyElement) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(element)
        .into_any_element()
}

/// A cell of photos side by side, over the picture: the photo's file name in the corner, with the
/// button to delete it if it has one, and whatever the cell says in place of the photo. A test
/// reads the name as the cell's label.
fn cell_overlay(
    at: usize,
    cell: Cell,
    name: SharedString,
    delete: Option<AnyElement>,
    notice: Option<AnyElement>,
) -> AnyElement {
    div()
        .id(("viewer-cell", at))
        .test_support()
        .aria_label(name.clone())
        .absolute()
        .left(px(cell.left as f32))
        .top(px(cell.top as f32))
        .w(px(cell.width as f32))
        .h(px(cell.height as f32))
        .children(notice)
        .child(
            h_flex()
                .absolute()
                .top_2()
                .left_2()
                .gap_1()
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(black().opacity(0.6))
                        .text_color(white())
                        .text_xs()
                        .whitespace_nowrap()
                        .child(name),
                )
                .children(delete),
        )
        .into_any_element()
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

/// Where in the window a cell of the pane `pane` is.
fn cell_in(pane: Bounds<Pixels>, cell: Cell) -> Bounds<Pixels> {
    Bounds::new(
        point(
            pane.origin.x + px(cell.left as f32),
            pane.origin.y + px(cell.top as f32),
        ),
        size(px(cell.width as f32), px(cell.height as f32)),
    )
}

/// A photo's file name, as the status bar shows it.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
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
