//! Dragging files out of the folder, and dropping files into it, from Explorer or from the app
//! itself, as Explorer does.
//!
//! A press on a tile or a row that moves drags the selection, folders too, or the entry pressed
//! alone if it isn't selected: GPUI notices the drag, and Windows takes it from there through
//! `core::dragdrop`, with the photo's thumbnail under the pointer. Whatever the files are dropped
//! on decides what to do with them. Once it's done, the folder is listed again.
//!
//! Files dragged over the window go where they're dropped: into a folder's tile or row, or a
//! drive or folder in the tree, which is highlighted meanwhile, or anywhere else in the folder's
//! pane, into the open folder. Each view marks those places as it draws them ([`DropZones`]),
//! and the window's hit test, of the frame last drawn, says which is under the pointer, so a
//! dialog in front refuses the drop. What a drop does is Explorer's rule, `dragdrop::verdict`;
//! it runs as a paste does, in the transfer dialog. Near the top or bottom of the grid, the table
//! or the tree, the view scrolls, and a folder in the tree a drag stays over expands.

use std::cell::RefCell;
use std::mem;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::NotificationType;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, AsyncWindowContext, Bounds, Context, Entity, ExternalPaths, FileDropEvent, Hitbox,
    HitboxBehavior, InputEvent as _, Modifiers, MouseButton, MouseUpEvent, Pixels, Point,
    RenderImage, ScrollHandle, Task, UniformListScrollHandle, WeakEntity, Window, canvas, point,
    px,
};
use image::RgbaImage;
use imangoe_core::dragdrop::{self, Answer, Drag, DragEnd, DragRequest, DropHandler, Keys};
use imangoe_core::thumbnail::swap_red_and_blue;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::state::{Contents, ViewMode};
use super::{Browser, file_commands};

/// How close to the top or bottom of a list a drag has to be for it to scroll.
const SCROLL_EDGE: f32 = 28.;

/// How often a list scrolls during a drag, and how far each time at most, and at least.
const SCROLL_TICK: Duration = Duration::from_millis(30);
const SCROLL_MOST: f32 = 18.;
const SCROLL_LEAST: f32 = 3.;

/// How long a drag stays over a folder in the tree before it expands.
pub const EXPAND_DELAY: Duration = Duration::from_millis(1000);

/// Where dragged files can be dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Zone {
    /// The open folder's pane, between and around its entries: into the open folder.
    Open,
    /// A folder's tile or row in the open folder.
    Folder(PathBuf),
    /// A drive or folder in the folder tree.
    TreeFolder(PathBuf),
}

impl Zone {
    /// The folder the zone is, highlighted while a drag is over it; none for the open folder's
    /// pane, which isn't.
    fn folder(&self) -> Option<&Path> {
        match self {
            Self::Open => None,
            Self::Folder(path) | Self::TreeFolder(path) => Some(path),
        }
    }
}

/// A list that scrolls when a drag nears its top or bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroller {
    /// The open folder's: the thumbnail grid or the Details table, whichever is on.
    Contents,
    Tree,
}

/// A place the views drew, by the hitbox the window hit-tests it with.
struct Place {
    hitbox: Hitbox,
    zone: Option<Zone>,
    scroller: Option<Scroller>,
}

/// Where dragged files can be dropped, and the lists that scroll for a drag, as the views drew
/// them in the last frames, and the folder a drag is over, which they highlight.
#[derive(Default)]
pub struct DropZones {
    /// The places drawn in the frame being drawn, and in the one before, which the window
    /// hit-tests until this one is drawn.
    drawn: Vec<Place>,
    before: Vec<Place>,
    /// The folder a drag is over, which its tile, row or tree row highlights.
    target: Option<PathBuf>,
}

/// The browser's [`DropZones`], which its views mark as they draw.
pub type SharedZones = Rc<RefCell<DropZones>>;

impl DropZones {
    /// A frame is being drawn: the places drawn before the last frame go.
    pub fn new_frame(&mut self) {
        self.before = mem::take(&mut self.drawn);
    }

    /// Whether the folder at `path` is the one a drag is over.
    pub fn is_target(&self, path: &Path) -> bool {
        self.target.as_deref() == Some(path)
    }

    /// The folder a drag is over, for a test.
    #[cfg(test)]
    pub fn target(&self) -> Option<PathBuf> {
        self.target.clone()
    }

    /// The zone at `position`, and the list there with its bounds, as the window last drew them:
    /// a folder's tile or row before the pane it's in. Nothing in front of them, as a dialog,
    /// lets the pointer through.
    fn at(&self, position: Point<Pixels>, window: &Window) -> Found {
        let mut found = Found::default();
        for place in self.drawn.iter().chain(&self.before) {
            if !place.hitbox.bounds.contains(&position)
                || !place.hitbox.is_hovered_at(position, window)
            {
                continue;
            }
            if let Some(zone) = &place.zone
                && found.zone.as_ref().is_none_or(|known| *known == Zone::Open)
            {
                found.zone = Some(zone.clone());
            }
            if let Some(scroller) = place.scroller {
                found.scroller = Some((scroller, place.hitbox.bounds));
            }
        }
        found
    }
}

/// What's under the pointer.
#[derive(Default)]
struct Found {
    zone: Option<Zone>,
    scroller: Option<(Scroller, Bounds<Pixels>)>,
}

/// Marks the element it's the last child of, which has to be `relative`, as `zone`, where
/// dragged files can be dropped, or as a list that scrolls for a drag, or both.
pub fn mark(
    zones: &SharedZones,
    zone: Option<Zone>,
    scroller: Option<Scroller>,
) -> impl IntoElement + use<> {
    let zones = zones.clone();
    canvas(
        move |bounds, window, _| {
            // Under nothing, for the hit test only: it keeps no event from anything else.
            let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
            zones.borrow_mut().drawn.push(Place {
                hitbox,
                zone,
                scroller,
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Files dragged over the window, as the browser hears of them.
#[derive(Debug, Clone, PartialEq)]
pub struct FilesDragged {
    pub paths: Vec<PathBuf>,
    pub keys: Keys,
    /// The effects the program they come from allows, as `dragdrop`'s bits.
    pub allowed: u32,
    /// Where the pointer is in the window.
    pub position: Point<Pixels>,
}

/// GPUI's drag that starts a drag out, which Windows takes over at once: it carries nothing, and
/// draws nothing under the pointer.
pub struct DraggedEntry(pub usize);

/// What GPUI draws under the pointer for a [`DraggedEntry`]: nothing, as Windows draws the
/// picture.
pub struct NoPicture;

impl Render for NoPicture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::div()
    }
}

/// A list scrolling for a drag.
struct AutoScroll {
    scroller: Scroller,
    /// How far each step goes, down for positive.
    step: Pixels,
    _task: Task<()>,
}

/// A folder in the tree a drag is over, which expands if the drag stays.
struct Expanding {
    folder: PathBuf,
    _task: Task<()>,
}

/// What the browser keeps of a drag over it.
#[derive(Default)]
pub struct DragOver {
    scrolling: Option<AutoScroll>,
    expanding: Option<Expanding>,
}

impl Browser {
    /// GPUI noticed a press on the entry at `index` move: drags the selection out of the window,
    /// or the entry alone if it isn't selected, as a right-click selects it.
    pub(super) fn start_drag(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.right_click(index);
            cx.notify();
        });
        // GPUI's drag, which noticed this, ends at once: Windows has the files now, and the
        // mouse, so GPUI never hears the button go up. The press that started it is no click: a
        // button let go outside every element has GPUI forget it, here and in what's around it,
        // which a later right-click would otherwise take for a click.
        window.defer(cx, |window, cx| {
            cx.stop_active_drag(window);
            let nowhere = MouseUpEvent {
                button: MouseButton::Left,
                position: point(px(-100_000.), px(-100_000.)),
                modifiers: Modifiers::default(),
                click_count: 1,
            };
            window.dispatch_event(nowhere.to_platform_input(), cx);
        });
        // Whatever the files are dropped on could move them while a job works on them.
        if self.busy() {
            file_commands::tell(
                NotificationType::Info,
                "Dragging waits for the job under way".to_owned(),
                Some("try again once it's done".to_owned()),
                window,
                cx,
            );
            return;
        }
        let paths: Vec<PathBuf> = self
            .state
            .read(cx)
            .selection()
            .selected_entries(self.state.read(cx).entries())
            .map(|entry| entry.path.clone())
            .collect();
        // A drag before this one may still wait for the program it went to, which may never say
        // it's done: this one takes its place.
        if paths.is_empty() {
            return;
        }
        let pressed = self.state.read(cx).entries().get(index);
        let thumbnail = pressed
            .filter(|entry| entry.is_image())
            .and_then(|entry| self.grid.read(cx).picture_of(&entry.path));
        let picture = thumbnail
            .as_deref()
            .and_then(rgba_of)
            .map(|thumbnail| dragdrop::drag_picture(&thumbnail, paths.len()));
        let request = DragRequest {
            paths,
            picture,
            window: window_handle(window).unwrap_or_default(),
        };
        let (ended, end) = async_channel::bounded(1);
        let started = self.system.drag.start(
            request,
            Box::new(move |result| {
                let _ = ended.try_send(result);
            }),
        );
        match started {
            Ok(()) => {
                self.dragging = Some(cx.spawn_in(window, async move |browser, cx| {
                    let Ok(result) = end.recv().await else {
                        return;
                    };
                    let _ = browser.update_in(cx, |browser, window, cx| {
                        browser.drag_ended(result, window, cx);
                    });
                }));
            }
            Err(error) => file_commands::tell(
                NotificationType::Error,
                "Couldn't drag the files".to_owned(),
                Some(format!("{error:#}")),
                window,
                cx,
            ),
        }
    }

    /// A drag out is over: whatever took the files may have moved them away, so the folder is
    /// listed again.
    fn drag_ended(
        &mut self,
        result: Result<DragEnd, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dragging = None;
        match result {
            Ok(DragEnd {
                originals_kept: true,
            }) => file_commands::tell(
                NotificationType::Info,
                "The originals stay".to_owned(),
                Some(
                    "The program the files were dropped on copied them, and asked for the \
                     originals to be removed, which the app doesn't do."
                        .to_owned(),
                ),
                window,
                cx,
            ),
            Ok(_) => {}
            Err(reason) => file_commands::tell(
                NotificationType::Error,
                "Couldn't drag the files".to_owned(),
                Some(reason),
                window,
                cx,
            ),
        }
        self.refresh(cx);
    }

    /// Files are dragged over the window: what a drop at the pointer would do. The folder they'd
    /// go into is highlighted, a list near its top or bottom scrolls, and a folder in the tree
    /// that the drag stays over expands.
    pub(super) fn drag_over(
        &mut self,
        drag: &FilesDragged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Answer {
        let (found, answer) = self.judge(drag, window, cx);
        self.highlight_target(found.zone.as_ref(), answer.effect.is_some(), cx);
        self.scroll_near_edge(found.scroller, drag.position, cx);
        self.expand_after_a_while(found.zone.as_ref(), cx);
        answer
    }

    /// The drag left the window, or ended.
    pub(super) fn drag_left(&mut self, cx: &mut Context<Self>) {
        self.drag_over = DragOver::default();
        self.highlight_target(None, false, cx);
    }

    /// Files were dropped on the window: they're moved or copied where they were dropped, as
    /// [`Browser::drag_over`] said they would be.
    pub(super) fn dropped(
        &mut self,
        drag: &FilesDragged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Answer {
        let (found, answer) = self.judge(drag, window, cx);
        self.drag_left(cx);
        let into = found.zone.and_then(|zone| self.folder_of(&zone, cx));
        if let (Some(effect), Some(into)) = (answer.effect, into) {
            let copies = effect == dragdrop::Effect::Copy;
            self.take_dropped(drag.paths.clone(), into, copies, window, cx);
        }
        answer
    }

    /// What's under the pointer, and what a drop there would do. Nothing is taken while a
    /// photo is open, a dialog is, or a job that changes files runs.
    fn judge(&self, drag: &FilesDragged, window: &mut Window, cx: &mut App) -> (Found, Answer) {
        if self.viewer.is_some() || self.busy() || window.has_active_dialog(cx) {
            return (Found::default(), Answer::none());
        }
        let found = self.drop_zones.borrow().at(drag.position, window);
        let Some(into) = found
            .zone
            .as_ref()
            .and_then(|zone| self.folder_of(zone, cx))
        else {
            return (found, Answer::none());
        };
        let verdict = dragdrop::verdict(&drag.paths, &into, drag.keys, drag.allowed);
        let name = into.file_name().map_or_else(
            || into.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let answer = Answer {
            effect: verdict.effect(),
            description: verdict.description(&name),
        };
        (found, answer)
    }

    /// The folder files dropped in `zone` go into. The open folder's pane takes them only once
    /// it's listed.
    fn folder_of(&self, zone: &Zone, cx: &App) -> Option<PathBuf> {
        match zone {
            Zone::Open => {
                let state = self.state.read(cx);
                let listed = matches!(state.contents(), Contents::Loaded { .. });
                state.location().filter(|_| listed).map(Path::to_path_buf)
            }
            Zone::Folder(path) | Zone::TreeFolder(path) => Some(path.clone()),
        }
    }

    /// Highlights the folder of `zone`, where a drop would go, if it takes the files.
    fn highlight_target(&mut self, zone: Option<&Zone>, takes: bool, cx: &mut Context<Self>) {
        let target = zone
            .and_then(Zone::folder)
            .filter(|_| takes)
            .map(Path::to_path_buf);
        let mut zones = self.drop_zones.borrow_mut();
        if zones.target == target {
            return;
        }
        zones.target = target;
        drop(zones);
        self.grid.update(cx, |_, cx| cx.notify());
        self.table.update(cx, |_, cx| cx.notify());
        self.tree.update(cx, |_, cx| cx.notify());
    }

    /// Scrolls the list the pointer is over while it's near its top or bottom, faster the
    /// nearer, and stops once it isn't.
    fn scroll_near_edge(
        &mut self,
        scroller: Option<(Scroller, Bounds<Pixels>)>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let step = scroller.and_then(|(scroller, bounds)| {
            let above = (position.y - bounds.top()).as_f32();
            let below = (bounds.bottom() - position.y).as_f32();
            let speed = |distance: f32| {
                let near = 1. - (distance / SCROLL_EDGE).clamp(0., 1.);
                px(SCROLL_LEAST + (SCROLL_MOST - SCROLL_LEAST) * near)
            };
            if above < SCROLL_EDGE {
                Some((scroller, -speed(above)))
            } else if below < SCROLL_EDGE {
                Some((scroller, speed(below)))
            } else {
                None
            }
        });
        let Some((scroller, step)) = step else {
            self.drag_over.scrolling = None;
            return;
        };
        if let Some(scrolling) = &mut self.drag_over.scrolling
            && scrolling.scroller == scroller
        {
            scrolling.step = step;
            return;
        }
        let task = cx.spawn(async move |browser, cx| {
            loop {
                cx.background_executor().timer(SCROLL_TICK).await;
                let going = browser.update(cx, |browser, cx| browser.scroll_step(cx));
                if !matches!(going, Ok(true)) {
                    break;
                }
            }
        });
        self.drag_over.scrolling = Some(AutoScroll {
            scroller,
            step,
            _task: task,
        });
    }

    /// Scrolls the list a drag is near the edge of by a step. Says whether to go on.
    fn scroll_step(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(scrolling) = &self.drag_over.scrolling else {
            return false;
        };
        let (scroller, step) = (scrolling.scroller, scrolling.step);
        match scroller {
            Scroller::Tree => {
                let handle = self.tree.read(cx).scroll_handle();
                if scroll_by(&handle, step) {
                    self.tree.update(cx, |_, cx| cx.notify());
                }
            }
            Scroller::Contents => match self.state.read(cx).view() {
                ViewMode::Thumbnails => {
                    let handle = self.grid.read(cx).scroll_handle();
                    if scroll_by(&handle, step) {
                        self.grid.update(cx, |_, cx| cx.notify());
                    }
                }
                ViewMode::Details => {
                    let handle = self.table.read(cx).vertical_scroll_handle.clone();
                    if scroll_by(&handle, step) {
                        self.table.update(cx, |_, cx| cx.notify());
                    }
                }
            },
        }
        true
    }

    /// Expands the folder in the tree that `zone` is, once a drag has stayed over it a while.
    fn expand_after_a_while(&mut self, zone: Option<&Zone>, cx: &mut Context<Self>) {
        let folder = match zone {
            Some(Zone::TreeFolder(folder)) => folder.clone(),
            _ => {
                self.drag_over.expanding = None;
                return;
            }
        };
        if self
            .drag_over
            .expanding
            .as_ref()
            .is_some_and(|expanding| expanding.folder == folder)
        {
            return;
        }
        let expand = folder.clone();
        let task = cx.spawn(async move |browser, cx| {
            cx.background_executor().timer(EXPAND_DELAY).await;
            let _ = browser.update(cx, |browser, cx| {
                browser
                    .tree
                    .update(cx, |tree, cx| tree.expand_path(&expand, cx));
            });
        });
        self.drag_over.expanding = Some(Expanding {
            folder,
            _task: task,
        });
    }
}

/// Scrolls the list of `handle` down by `step`, or up for less than zero, as far as it goes.
/// Says whether it moved.
fn scroll_by(handle: &UniformListScrollHandle, step: Pixels) -> bool {
    let base: ScrollHandle = handle.0.borrow().base_handle.clone();
    let (offset, most) = (base.offset(), base.max_offset());
    // The offset is how far the list's top is above the view: zero at the top, less below.
    let y = (offset.y - step).clamp(-most.y, px(0.));
    if y == offset.y {
        return false;
    }
    base.set_offset(point(offset.x, y));
    true
}

/// The thumbnail `picture`, a GPUI picture of BGRA pixels, as RGBA pixels.
fn rgba_of(picture: &RenderImage) -> Option<RgbaImage> {
    let size = picture.size(0);
    let mut pixels = picture.as_bytes(0)?.to_vec();
    swap_red_and_blue(&mut pixels);
    RgbaImage::from_raw(
        u32::try_from(size.width.0).ok()?,
        u32::try_from(size.height.0).ok()?,
        pixels,
    )
}

/// The handle Windows knows `window` by, if it's a Windows window; none in tests.
pub fn window_handle(window: &Window) -> Option<isize> {
    // Not GPUI's own handle of the window, which has the same name.
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// Files are dragged over the window, at `drag`'s point in its pixels: GPUI hears of them, so
/// nothing shows as hovered meanwhile, and the browser says what a drop there would do.
pub fn over_window(
    browser: &Entity<Browser>,
    drag: &Drag<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Answer {
    let dragged = dragged(drag, window);
    let event = if drag.entered {
        FileDropEvent::Entered {
            position: dragged.position,
            paths: ExternalPaths(drag.paths.iter().cloned().collect()),
        }
    } else {
        FileDropEvent::Pending {
            position: dragged.position,
        }
    };
    window.dispatch_event(event.to_platform_input(), cx);
    browser.update(cx, |browser, cx| browser.drag_over(&dragged, window, cx))
}

/// The drag left the window, or ended.
pub fn left_window(browser: &Entity<Browser>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
    browser.update(cx, |browser, cx| browser.drag_left(cx));
}

/// Files were dropped on the window: the browser takes them.
pub fn dropped_on_window(
    browser: &Entity<Browser>,
    drag: &Drag<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Answer {
    let dragged = dragged(drag, window);
    // GPUI's drag ends, without its drop, which would bring the window to the front.
    window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
    browser.update(cx, |browser, cx| browser.dropped(&dragged, window, cx))
}

/// `drag` as the browser hears of it, its point in the window's logical pixels.
fn dragged(drag: &Drag<'_>, window: &Window) -> FilesDragged {
    let scale = window.scale_factor().max(f32::EPSILON);
    FilesDragged {
        paths: drag.paths.to_vec(),
        keys: drag.keys,
        allowed: drag.allowed,
        position: point(px(drag.x as f32 / scale), px(drag.y as f32 / scale)),
    }
}

/// The app's window as Windows' drop target asks it, on the UI thread, outside GPUI's own
/// handling of events: each question goes to the browser in an update of the window, which
/// fails, refusing the drop, should GPUI be busy.
struct BrowserDrops {
    browser: WeakEntity<Browser>,
    cx: RefCell<AsyncWindowContext>,
}

impl BrowserDrops {
    fn with<R>(&self, ask: impl FnOnce(&Entity<Browser>, &mut Window, &mut App) -> R) -> Option<R> {
        let browser = self.browser.upgrade()?;
        let mut cx = self.cx.try_borrow_mut().ok()?;
        cx.update(|window, cx| ask(&browser, window, cx)).ok()
    }
}

impl DropHandler for BrowserDrops {
    fn over(&self, drag: &Drag<'_>) -> Answer {
        self.with(|browser, window, cx| over_window(browser, drag, window, cx))
            .unwrap_or_default()
    }

    fn leave(&self) {
        self.with(left_window);
    }

    fn dropped(&self, drag: &Drag<'_>) -> Answer {
        self.with(|browser, window, cx| dropped_on_window(browser, drag, window, cx))
            .unwrap_or_default()
    }
}

/// Has `browser`, in `window`, take files dropped on the window, in place of GPUI, which takes
/// every drop as a copy. A window that isn't Windows', as in tests, takes none.
pub fn take_drops(browser: &Entity<Browser>, window: &mut Window, cx: &mut App) {
    let Some(handle) = window_handle(window) else {
        return;
    };
    let handler = BrowserDrops {
        browser: browser.downgrade(),
        cx: RefCell::new(window.to_async(cx)),
    };
    if let Err(error) = dragdrop::register_drop_target(handle, Box::new(handler)) {
        eprintln!("error: {error:#}");
    }
}
