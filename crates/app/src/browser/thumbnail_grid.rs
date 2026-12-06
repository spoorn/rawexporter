//! Thumbnails mode: the open folder as a grid of thumbnails, folders first, in rows that fill the
//! pane's width. Only the rows in view are drawn. Their thumbnails are made first, in the
//! background, then those of the rows around them, and kept in a [`ThumbnailStore`] within its
//! memory budget. Only the thumbnails in view have a copy on the GPU. A [`ThumbnailCache`] keeps
//! them on disk, for the next time.
//!
//! Each tile fits its thumbnail into a space as wide as the tile size, 3:2 by default, the
//! camera's shape, or square: see [`ThumbnailShape`]. With Ctrl held, the mouse wheel makes the
//! tiles larger or smaller instead of scrolling, and the grid tells the browser the size it came
//! to ([`ThumbnailGridEvent`]), for the slider and the settings.
//!
//! As in Details mode, the tiles paint the browser's
//! [`Selection`](super::selection::Selection) and handle their own clicks, and the browser handles
//! the keys. A click between the tiles selects nothing. A right-click on a tile selects it, unless
//! it's selected already, and opens the menu for the selection; between the tiles, it opens the
//! menu for the folder.

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, DispatchPhase, Entity, EventEmitter, FocusHandle,
    Focusable, HitboxBehavior, ImageId, MouseButton, MouseDownEvent, Pixels, Point, RenderImage,
    ScrollDelta, ScrollEvent, ScrollStrategy, SharedString, Size, TestSupportExt as _,
    UniformListDecoration, UniformListScrollHandle, WeakEntity, Window, canvas, div, img, px, size,
    transparent_black, uniform_list,
};
use imangoe_core::browse::{Entry, EntryKind};
use imangoe_core::thumbnail::{Job, ThumbnailCache, ThumbnailQueue, ThumbnailRequest};
use serde::{Deserialize, Serialize};

use super::drag_drop::{DraggedEntry, NoPicture, SharedZones, Zone, mark};
use super::selection::{Click, InView, Layout};
use super::state::BrowserState;
use super::{BuildMenu, OpenEntry, StartDrag};
use crate::commands::{ContextMenu, GRID_KEY_CONTEXT};
use crate::settings::{DEFAULT_THUMBNAIL_SIZE, THUMBNAIL_SIZES};
use crate::thumbnails::{self, FileVersion, MEMORY_BUDGET, Made, ThumbnailStore};
use crate::viewer::LINES_PER_NOTCH;

/// The width of the space each thumbnail is fitted into, in logical pixels: the size the grid
/// starts with, and the size slider's range. How high it is depends on the [`ThumbnailShape`].
pub const DEFAULT_TILE_SIZE: f32 = DEFAULT_THUMBNAIL_SIZE as f32;
pub const MIN_TILE_SIZE: f32 = *THUMBNAIL_SIZES.start() as f32;
pub const MAX_TILE_SIZE: f32 = *THUMBNAIL_SIZES.end() as f32;
/// How far each step of the thumbnail size slider goes, in logical pixels. The sizes the wheel
/// comes to are on the same steps.
pub const TILE_SIZE_STEP: f32 = 8.;
/// How far a notch of the mouse wheel with Ctrl held changes the tile size: two steps of the
/// slider, so 14 notches go from the smallest tiles to the largest.
const WHEEL_NOTCH_SIZE: f32 = 2. * TILE_SIZE_STEP;

/// Space at the grid's left and right.
const GRID_PADDING: f32 = 8.;
/// More space at the right, where the scrollbar is drawn over the grid.
const SCROLLBAR_ROOM: f32 = 8.;
/// Space around each tile, between it and its neighbors.
const TILE_MARGIN: f32 = 3.;
/// The width of each tile's border, `border_1`, which shows the focus.
const TILE_BORDER: f32 = 1.;
/// Space inside a tile, around its picture and name.
const TILE_PADDING: f32 = 6.;
/// Space between a tile's picture and its name.
const NAME_GAP: f32 = 4.;
/// The height of a tile's name: one line.
const NAME_HEIGHT: f32 = 20.;
/// How opaque the picture of an entry cut to the clipboard is drawn, as Explorer fades its icon.
pub const CUT_OPACITY: f32 = 0.45;

/// The shape of the space a tile fits its thumbnail into, which is as wide as the tile size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThumbnailShape {
    /// The camera's shape: a landscape fills the space, and a portrait is as high as one.
    #[default]
    ThreeByTwo,
    /// As in Explorer: a portrait is as large as a landscape, which leaves room above it.
    Square,
}

impl ThumbnailShape {
    /// How high the space is in tiles `tile_size` wide, in whole logical pixels.
    fn picture_height(self, tile_size: f32) -> f32 {
        match self {
            Self::ThreeByTwo => (tile_size * 2. / 3.).round(),
            Self::Square => tile_size,
        }
    }
}

/// What the grid tells the browser.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ThumbnailGridEvent {
    /// The mouse wheel, turned with Ctrl held, changed the tile size to this.
    TileSizeChanged(f32),
}

pub struct ThumbnailGrid {
    state: Entity<BrowserState>,
    open_entry: OpenEntry,
    /// Drags the selection out of the window, for a press on a tile that moves.
    start_drag: StartDrag,
    /// Builds the right-click menu.
    build_menu: BuildMenu,
    /// Where files can be dropped: the folders' tiles are marked there as they're drawn.
    zones: SharedZones,
    /// Which menu the last right-click opens: the folder's, unless it was on a tile.
    menu: Rc<Cell<ContextMenu>>,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    tile_size: f32,
    shape: ThumbnailShape,
    /// What the wheel has turned with Ctrl held towards its next notch.
    wheel: WheelTurns,
    /// The content pane's size, which the browser measures on every frame, in either mode.
    pane: Size<Pixels>,
    /// Entries per row, as the grid was last drawn.
    drawn_columns: usize,
    /// The size thumbnails are made at, for the tile size and the display's scale.
    side: u32,
    /// The rows in view, and the entries in them, as the grid was last drawn.
    visible_rows: Range<usize>,
    visible_entries: Range<usize>,
    store: ThumbnailStore,
    queue: ThumbnailQueue,
    /// Thumbnails kept on disk; none in tests that don't ask for it.
    cache: Option<Arc<ThumbnailCache>>,
    /// The pictures the frame being drawn shows so far.
    drawing: HashMap<ImageId, Weak<RenderImage>>,
    /// The pictures the last frame showed, which have a copy on the GPU. Those the store has let
    /// go no longer upgrade; their copies went with them.
    on_gpu: HashMap<ImageId, Weak<RenderImage>>,
}

impl ThumbnailGrid {
    pub fn new(
        state: Entity<BrowserState>,
        open_entry: OpenEntry,
        start_drag: StartDrag,
        build_menu: BuildMenu,
        zones: SharedZones,
        cache: Option<Arc<ThumbnailCache>>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            state,
            open_entry,
            start_drag,
            build_menu,
            zones,
            menu: Rc::new(Cell::new(ContextMenu::Folder)),
            focus_handle: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            tile_size: DEFAULT_TILE_SIZE,
            shape: ThumbnailShape::default(),
            wheel: WheelTurns::default(),
            pane: Size::default(),
            drawn_columns: 1,
            side: thumbnail_side(DEFAULT_TILE_SIZE, 1.),
            visible_rows: 0..0,
            visible_entries: 0..0,
            store: ThumbnailStore::new(MEMORY_BUDGET),
            queue: ThumbnailQueue::new(workers()),
            cache,
            drawing: HashMap::new(),
            on_gpu: HashMap::new(),
        }
    }

    /// How the keys move through the grid: a row is a row of tiles, and a page what fits in the
    /// pane, less a row to keep some context.
    pub fn layout(&self) -> Layout {
        Layout {
            columns: self.columns(),
            page_rows: self.rows_in_view().saturating_sub(1).max(1),
        }
    }

    /// What the grid shows: the first entry in view, and the focus if it's in view.
    pub fn in_view(&self, cx: &App) -> InView {
        let focus = self
            .state
            .read(cx)
            .focus_index()
            .filter(|focus| self.visible_entries.contains(focus));
        InView {
            first: self.visible_entries.start,
            focus,
        }
    }

    /// How many thumbnails wait to be made or are being made.
    pub fn pending(&self) -> usize {
        self.queue.waiting() + self.queue.running()
    }

    /// Scrolls the entry at `index` into view, unless it already is.
    pub fn reveal(&self, index: usize) {
        self.scroll
            .scroll_to_item(index / self.columns(), ScrollStrategy::Nearest);
    }

    /// Scrolls so the entries `in_view` describes are in view, after the layout changed.
    pub fn show(&self, in_view: InView) {
        let top = in_view.top_row(self.columns(), self.rows_in_view());
        // Strict, or a row already partly in view would stay where it is.
        self.scroll.scroll_to_item_strict(top, ScrollStrategy::Top);
    }

    /// Frees the GPU copies of the thumbnails shown, as the grid is hidden. They come back when
    /// they're drawn again.
    pub fn hide(&mut self, window: &mut Window) {
        self.drawing.clear();
        for image in self.on_gpu.drain().filter_map(|(_, image)| image.upgrade()) {
            let _ = window.drop_image(image);
        }
    }

    /// Starts over for another folder: back to the top, and the thumbnails still being made for
    /// the last one are dropped when they're done.
    pub fn folder_changed(&mut self) {
        self.queue.reset();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.visible_rows = 0..0;
        self.visible_entries = 0..0;
    }

    /// Gives the files that couldn't be shown another try, as on a refresh.
    pub fn retry_failures(&mut self) {
        self.store.forget_failures();
    }

    /// Changes the tile size, keeping the same entries in view.
    pub fn set_tile_size(&mut self, size: f32, cx: &mut Context<Self>) {
        let size = size.clamp(MIN_TILE_SIZE, MAX_TILE_SIZE);
        if size == self.tile_size {
            return;
        }
        let in_view = self.in_view(cx);
        self.tile_size = size;
        self.show(in_view);
        cx.notify();
    }

    /// The tile size, which the wheel may have changed since the slider last did.
    pub fn tile_size(&self) -> f32 {
        self.tile_size
    }

    /// Takes a turn of the wheel with Ctrl held, `lines` as Windows counts them, up for larger.
    /// Each notch makes the tiles larger or smaller by two steps of the slider, keeping the same
    /// entries in view, and tells the browser the size they came to. Turns too small for a notch,
    /// as a touchpad's are, add up.
    fn turn_wheel(&mut self, lines: f32, cx: &mut Context<Self>) {
        let notches = self.wheel.notches(lines);
        if notches == 0 {
            return;
        }
        let size = wheel_size(self.tile_size, notches);
        if size != self.tile_size {
            self.set_tile_size(size, cx);
            cx.emit(ThumbnailGridEvent::TileSizeChanged(size));
        }
    }

    /// Changes the shape of the tiles, keeping the same entries in view.
    pub fn set_shape(&mut self, shape: ThumbnailShape, cx: &mut Context<Self>) {
        if shape == self.shape {
            return;
        }
        let in_view = self.in_view(cx);
        self.shape = shape;
        self.show(in_view);
        cx.notify();
    }

    /// The shape of the tiles, for the View menu's check mark.
    pub fn shape(&self) -> ThumbnailShape {
        self.shape
    }

    /// Takes the pane's size, which the browser measures while drawing. When that changes how
    /// many tiles fit in a row, the grid is drawn again with the same entries in view.
    pub fn set_pane_size(&mut self, size: Size<Pixels>, cx: &mut Context<Self>) {
        if size == self.pane {
            return;
        }
        let columns = self.columns();
        self.pane = size;
        if self.columns() != columns {
            // What's in view comes from the last frame drawn, before this size.
            let in_view = self.in_view(cx);
            self.show(in_view);
            cx.notify();
        }
    }

    /// Entries per row, for the pane's width and the tile size.
    fn columns(&self) -> usize {
        columns_for(self.pane.width.as_f32(), self.tile_size)
    }

    /// How many whole rows fit in the pane.
    fn rows_in_view(&self) -> usize {
        let rows = (self.pane.height.as_f32() / row_height(self.tile_size, self.shape)).floor();
        (rows as usize).max(1)
    }

    /// Takes the rows the list drew: frees the GPU copies of the thumbnails no longer in view, and
    /// asks for those the rows need.
    fn rows_drawn(&mut self, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let drawn = std::mem::take(&mut self.drawing);
        for (id, image) in self.on_gpu.drain() {
            if !drawn.contains_key(&id)
                && let Some(image) = image.upgrade()
            {
                let _ = window.drop_image(image);
            }
        }
        self.on_gpu = drawn;

        let len = self.state.read(cx).entries().len();
        let columns = self.drawn_columns;
        self.visible_entries = (rows.start * columns).min(len)..(rows.end * columns).min(len);
        self.visible_rows = rows;
        self.request_thumbnails(cx);
    }

    /// Asks for the thumbnails still missing: those of the rows in view first, then those of a
    /// screenful of rows below and above, as far as half the memory budget goes. What was asked
    /// for before and isn't among them is dropped, unless it's already being made.
    fn request_thumbnails(&mut self, cx: &mut Context<Self>) {
        let entries = self.state.read(cx).entries();
        let columns = self.drawn_columns.max(1);
        let rows = self.visible_rows.clone();
        let screen = rows.len().max(1);
        let below = rows.end..(rows.end + screen).min(entries.len().div_ceil(columns));
        let above = (rows.start.saturating_sub(screen)..rows.start).rev();
        // The rows in view are always asked for, however small the budget.
        let room = (self.store.capacity(self.side) / 2).max(rows.len() * columns);
        let mut wanted = Vec::new();
        let mut counted = 0;
        'rows: for row in rows.chain(below).chain(above) {
            let start = (row * columns).min(entries.len());
            let end = (start + columns).min(entries.len());
            for entry in &entries[start..end] {
                if !entry.is_image() {
                    continue;
                }
                counted += 1;
                if counted > room {
                    break 'rows;
                }
                if self.store.needs(&entry.path, version_of(entry), self.side) {
                    wanted.push(ThumbnailRequest {
                        path: entry.path.clone(),
                        size: entry.size,
                        modified: entry.modified,
                        max_side: self.side,
                    });
                }
            }
        }
        self.queue.want(wanted);
        self.start_jobs(cx);
    }

    /// Starts making as many of the wanted thumbnails as the workers allow.
    fn start_jobs(&mut self, cx: &mut Context<Self>) {
        while let Some(job) = self.queue.next_job() {
            let request = job.request.clone();
            let cache = self.cache.clone();
            let made =
                cx.background_spawn(async move { thumbnails::make(&request, cache.as_deref()) });
            cx.spawn(async move |grid, cx| {
                let made = made.await;
                let _ = grid.update(cx, |grid, cx| grid.finish(&job, made, cx));
            })
            .detach();
        }
    }

    /// Keeps a finished thumbnail, unless another folder has opened since, frees the GPU copies
    /// of those the store let go, and starts the next.
    fn finish(&mut self, job: &Job, made: Made, cx: &mut Context<Self>) {
        if self.queue.finish(job) {
            for image in self.store.insert(&job.request, made) {
                cx.drop_image(image, None);
            }
        }
        self.start_jobs(cx);
        cx.notify();
    }

    fn render_rows(
        &mut self,
        rows: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let state = self.state.read(cx);
        let (entries, selection) = (state.entries(), state.selection());
        let columns = self.drawn_columns;
        let scale = window.scale_factor();
        let height = row_height(self.tile_size, self.shape);
        let mut drawn = Vec::with_capacity(rows.len());
        for row in rows {
            let mut tiles = Vec::with_capacity(columns);
            for index in row * columns..(row + 1) * columns {
                tiles.push(match entries.get(index) {
                    Some(entry) => {
                        let looks = Looks {
                            selected: selection.is_selected(&entry.path),
                            focused: selection.is_focused(&entry.path),
                            cut: state.is_cut(&entry.path),
                            scale,
                        };
                        self.render_tile(index, entry, looks, cx)
                    }
                    // Fills out the last row, so its tiles line up with those above.
                    None => div().flex_1().min_w_0().into_any_element(),
                });
            }
            drawn.push(
                h_flex()
                    .id(("thumbnail-row", row))
                    .w_full()
                    .h(px(height))
                    .pl(px(GRID_PADDING))
                    .pr(px(GRID_PADDING + SCROLLBAR_ROOM))
                    .children(tiles)
                    .into_any_element(),
            );
        }
        drawn
    }

    fn render_tile(
        &mut self,
        index: usize,
        entry: &Entry,
        looks: Looks,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tile = self.tile_size;
        let picture_height = self.shape.picture_height(tile);
        // What the tile shows, what it says it shows, and the tooltip that explains it.
        let (picture, description, tooltip): (AnyElement, SharedString, Option<SharedString>) =
            match entry.kind {
                EntryKind::Folder => (
                    Icon::new(Lucide::Folder)
                        .size(px(tile * 0.5))
                        .text_color(cx.theme().muted_foreground)
                        .into_any_element(),
                    "Folder".into(),
                    None,
                ),
                // The folder lists no other files, but a file it did would show as one.
                EntryKind::File => (
                    Icon::new(Lucide::File)
                        .size(px(tile * 0.5))
                        .text_color(cx.theme().muted_foreground)
                        .into_any_element(),
                    "File".into(),
                    None,
                ),
                EntryKind::Image(_) => {
                    let found = self.store.lookup(&entry.path, version_of(entry));
                    match (found.picture, found.failure) {
                        (Some(image), _) => {
                            self.drawing.insert(image.id, Arc::downgrade(&image));
                            let room = size(tile, picture_height);
                            (picture(image, room, looks.scale), "Thumbnail".into(), None)
                        }
                        (None, Some(failure)) => {
                            let message =
                                SharedString::from(format!("Can't show this image: {failure}"));
                            (
                                placeholder(Lucide::ImageOff, tile, cx),
                                message.clone(),
                                Some(message),
                            )
                        }
                        (None, None) => (
                            placeholder(Lucide::Image, tile, cx),
                            "Loading thumbnail".into(),
                            None,
                        ),
                    }
                }
            };

        let theme = cx.theme();
        let (selected_color, focus_color, hover_color) = (
            theme.table_active,
            theme.table_active_border,
            theme.table_hover,
        );
        let name = SharedString::from(entry.name.clone());
        let browser_state = self.state.clone();
        let right_clicked = self.state.clone();
        let open_entry = self.open_entry.clone();
        let start_drag = self.start_drag.clone();
        let menu = self.menu.clone();
        // A folder takes files dropped on it, and shows it while they're dragged over it.
        let zone = entry
            .is_folder()
            .then(|| mark(&self.zones, Some(Zone::Folder(entry.path.clone())), None));
        let drop_target = self.zones.borrow().is_target(&entry.path);
        let drop_color = theme.drop_target;
        div()
            .id(("tile", index))
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .p(px(TILE_MARGIN))
            .test_support()
            .aria_label(name.clone())
            .aria_description(description)
            .aria_selected(looks.selected)
            .when_some(tooltip, |tile, tooltip| {
                tile.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .on_click(move |event: &ClickEvent, window, cx| {
                // Not the grid's: a click there selects nothing.
                cx.stop_propagation();
                let modifiers = event.modifiers();
                let click = Click::from_modifiers(modifiers.secondary(cx), modifiers.shift);
                browser_state.update(cx, |state, cx| {
                    state.click(index, click);
                    cx.notify();
                });
                if click == Click::Only && event.click_count() == 2 {
                    open_entry(index, window, cx);
                }
            })
            // Before the menu opens, which it does as the press goes on to the grid.
            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                menu.set(ContextMenu::Selection);
                right_clicked.update(cx, |state, cx| {
                    state.right_click(index);
                    cx.notify();
                });
            })
            // A press that moves drags it out, with the others selected; no click follows.
            .on_drag(DraggedEntry(index), move |dragged, _, window, cx| {
                start_drag(dragged.0, window, cx);
                cx.new(|_| NoPicture)
            })
            .child(
                v_flex()
                    // With an id, so GPUI draws the tile again as the pointer comes and goes.
                    // Without one, its hover color stays where the grid was last drawn.
                    .id("tile-box")
                    .size_full()
                    .p(px(TILE_PADDING))
                    .gap(px(NAME_GAP))
                    .rounded(theme.radius)
                    // Always a border, so the focus doesn't move the tile's contents.
                    .border_1()
                    .border_color(if looks.focused {
                        focus_color
                    } else {
                        transparent_black()
                    })
                    .when(looks.selected, |tile| tile.bg(selected_color))
                    .when(drop_target, |tile| {
                        tile.bg(drop_color).border_color(focus_color)
                    })
                    .when(!looks.selected, |tile| {
                        tile.hover(|tile| tile.bg(hover_color))
                    })
                    // At the bottom of its space, as in Explorer, so the name sits right under it.
                    .child(
                        div()
                            .w_full()
                            .h(px(picture_height))
                            .flex()
                            .items_end()
                            .justify_center()
                            .when(looks.cut, |space| space.opacity(CUT_OPACITY))
                            .child(picture),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(NAME_HEIGHT))
                            .text_sm()
                            .text_center()
                            .truncate()
                            .child(name),
                    ),
            )
            .children(zone)
            .into_any_element()
    }

    /// The thumbnail the grid has of the photo at `path`, if it has one, for the picture under
    /// the pointer as it's dragged.
    pub fn picture_of(&self, path: &std::path::Path) -> Option<Arc<RenderImage>> {
        self.store.picture(path)
    }

    /// The grid's scroll, for a drag near its top or bottom to scroll it.
    pub fn scroll_handle(&self) -> UniformListScrollHandle {
        self.scroll.clone()
    }

    /// How far down the grid is scrolled, for a test.
    #[cfg(test)]
    pub fn scrolled(&self) -> Pixels {
        -self.scroll.0.borrow().base_handle.offset().y
    }

    /// Lets a test give the store a smaller budget, before any thumbnails are made.
    #[cfg(test)]
    pub fn set_memory_budget(&mut self, budget: usize) {
        self.store = ThumbnailStore::new(budget);
    }
}

/// How a tile is drawn besides its entry.
#[derive(Clone, Copy)]
struct Looks {
    selected: bool,
    focused: bool,
    /// It was cut to the clipboard: its picture is faded, as in Explorer.
    cut: bool,
    /// The display's device pixels per logical pixel.
    scale: f32,
}

impl Focusable for ThumbnailGrid {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<ThumbnailGridEvent> for ThumbnailGrid {}

impl Render for ThumbnailGrid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.side = thumbnail_side(self.tile_size, window.scale_factor());
        self.drawn_columns = self.columns();
        let rows = self
            .state
            .read(cx)
            .entries()
            .len()
            .div_ceil(self.drawn_columns);
        if rows == 0 {
            // Nothing to draw, as while a folder loads, so the list won't report what it drew:
            // the last folder's thumbnails leave the GPU here.
            self.hide(window);
        }
        let (menu, build_menu) = (self.menu.clone(), self.build_menu.clone());
        let focus_handle = self.focus_handle.clone();
        let cleared = self.state.clone();
        div()
            .id("thumbnail-grid")
            .test_support()
            .key_context(GRID_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .child(ctrl_wheel(cx.weak_entity()))
            // Before the tiles see it: the folder's menu, unless the press is on a tile. The
            // grid takes the keyboard, which it gets back once the menu closes.
            .capture_any_mouse_down(move |event: &MouseDownEvent, window, cx| {
                if event.button == MouseButton::Right {
                    menu.set(ContextMenu::Folder);
                    window.focus(&focus_handle, cx);
                }
            })
            .on_click(move |event: &ClickEvent, _, cx| {
                let modifiers = event.modifiers();
                if !modifiers.secondary(cx) && !modifiers.shift {
                    cleared.update(cx, |state, cx| {
                        state.clear_selection();
                        cx.notify();
                    });
                }
            })
            .child(
                // Inside the grid's key context, so the menu shows the keys bound there.
                div()
                    .id("thumbnail-menu")
                    .size_full()
                    .child(
                        uniform_list(
                            "thumbnail-rows",
                            rows,
                            cx.processor(|grid, rows: Range<usize>, window, cx| {
                                grid.render_rows(rows, window, cx)
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .with_decoration(WatchRows(cx.weak_entity()))
                        .size_full(),
                    )
                    .context_menu({
                        let menu = self.menu.clone();
                        move |popup, window, cx| build_menu(menu.get(), popup, window, cx)
                    }),
            )
            .child(Scrollbar::vertical(&self.scroll))
    }
}

/// Tells the grid which rows the list drew, once the list knows: after it has laid itself out
/// and applied any scroll asked for. The rows the list draws itself, to measure them, would mislead.
struct WatchRows(WeakEntity<ThumbnailGrid>);

impl UniformListDecoration for WatchRows {
    fn compute(
        &self,
        visible_range: Range<usize>,
        _: Bounds<Pixels>,
        _: Point<Pixels>,
        _: Pixels,
        _: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let _ = self
            .0
            .update(cx, |grid, cx| grid.rows_drawn(visible_range, window, cx));
        div().into_any_element()
    }
}

/// Covers the grid to take the wheel turned over it with Ctrl held, before the list scrolls. The
/// list scrolls as the event bubbles up from it, and no listener of the grid's own would hear it
/// before then, so this one listens as the event goes down to the list, and stops it there.
fn ctrl_wheel(grid: WeakEntity<ThumbnailGrid>) -> impl IntoElement {
    canvas(
        // The pointer is over the grid while this is under it, unless something in front, such
        // as a dialog, keeps the mouse to itself.
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            // The lines a touchpad scrolls are counted as the list would count them.
            let line_height = window.line_height();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                // Not `is_hovered`, which is false after a key press until the mouse moves.
                if phase == DispatchPhase::Capture
                    && event.modifiers.secondary(cx)
                    && hitbox.should_handle_scroll(window)
                {
                    cx.stop_propagation();
                    let lines = lines_of(event.delta, line_height);
                    let _ = grid.update(cx, |grid, cx| grid.turn_wheel(lines, cx));
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// How far a scroll goes in lines, up for positive, as Windows counts a wheel's: a touchpad's
/// pixels in lines `line_height` high.
fn lines_of(delta: ScrollDelta, line_height: Pixels) -> f32 {
    match delta {
        ScrollDelta::Lines(lines) => lines.y,
        ScrollDelta::Pixels(pixels) => pixels.y.as_f32() / line_height.as_f32().max(1.),
    }
}

/// The turns of the wheel with Ctrl held, counted in notches. Windows may report a notch in
/// parts, as a touchpad does, or a wheel set to scroll a line at a time.
#[derive(Debug, Default)]
struct WheelTurns {
    /// The lines turned since the last whole notch, up for positive.
    lines: f32,
}

impl WheelTurns {
    /// Adds a turn of `lines`, up for positive, and takes the whole notches turned so far.
    /// Turning back drops what was turned the other way.
    fn notches(&mut self, lines: f32) -> i32 {
        if !lines.is_finite() {
            return 0;
        }
        if self.lines * lines < 0. {
            self.lines = 0.;
        }
        self.lines += lines;
        let notches = (self.lines / LINES_PER_NOTCH as f32).trunc();
        self.lines %= LINES_PER_NOTCH as f32;
        // A wheel set to scroll a screen at a time turns billions of lines a notch. The cast
        // saturates, and the size stops at the end of its range either way.
        notches as i32
    }
}

/// The tile size `notches` of the wheel come to from `size`, up for larger: two steps of the
/// slider a notch, on the slider's steps and within its range.
fn wheel_size(size: f32, notches: i32) -> f32 {
    let size = size + notches as f32 * WHEEL_NOTCH_SIZE;
    let steps = ((size - MIN_TILE_SIZE) / TILE_SIZE_STEP).round();
    (MIN_TILE_SIZE + steps * TILE_SIZE_STEP).clamp(MIN_TILE_SIZE, MAX_TILE_SIZE)
}

/// A file's size and modified time as listed.
fn version_of(entry: &Entry) -> FileVersion {
    FileVersion {
        size: entry.size,
        modified: entry.modified,
    }
}

/// A thumbnail, shrunk to fit `room`, in logical pixels, but never enlarged past its pixels.
fn picture(image: Arc<RenderImage>, room: Size<f32>, scale: f32) -> AnyElement {
    let pixels = image.size(0);
    let own = size(
        pixels.width.0 as f32 / scale,
        pixels.height.0 as f32 / scale,
    );
    let drawn = fitted(own, room);
    img(image)
        .w(px(drawn.width))
        .h(px(drawn.height))
        .into_any_element()
}

/// The size a picture of `own` size is drawn at in `room`: shrunk to fit, keeping its shape, but
/// never enlarged.
fn fitted(own: Size<f32>, room: Size<f32>) -> Size<f32> {
    let shrink = (room.width / own.width.max(1.))
        .min(room.height / own.height.max(1.))
        .min(1.);
    size(own.width * shrink, own.height * shrink)
}

/// A stand-in for a thumbnail: an icon in a muted box shaped like a 3:2 photo.
fn placeholder(icon: Lucide, tile: f32, cx: &App) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .w(px(tile * 0.9))
        .h(px(tile * 0.6))
        .items_center()
        .justify_center()
        .rounded(theme.radius)
        .bg(theme.muted)
        .text_color(theme.muted_foreground)
        .child(Icon::new(icon).size(px((tile * 0.2).clamp(16., 40.))))
        .into_any_element()
}

/// How many tiles of `tile_size` fit side by side in a pane `width` wide; at least one.
fn columns_for(width: f32, tile_size: f32) -> usize {
    let room = width - 2. * GRID_PADDING - SCROLLBAR_ROOM;
    let tile_width = tile_size + 2. * (TILE_MARGIN + TILE_BORDER + TILE_PADDING);
    // A negative count becomes zero.
    ((room / tile_width).floor() as usize).max(1)
}

/// The height of a row of tiles of `tile_size` and `shape`, with their names.
fn row_height(tile_size: f32, shape: ThumbnailShape) -> f32 {
    shape.picture_height(tile_size)
        + 2. * (TILE_MARGIN + TILE_BORDER + TILE_PADDING)
        + NAME_GAP
        + NAME_HEIGHT
}

/// The size to make thumbnails at for tiles of `tile_size` on a display with `scale` device
/// pixels per logical pixel: 256 pixels on the longer side, or 512 where that would look soft.
fn thumbnail_side(tile_size: f32, scale: f32) -> u32 {
    if tile_size * scale <= 256. { 256 } else { 512 }
}

/// How many thumbnails are made at once: one per processor core but one, kept for the UI, from
/// 2 to 16. On 28 cores, Windows made a folder's first ARW and HIF thumbnails 1.5 to 1.7 times as
/// fast with sixteen as with eight.
fn workers() -> usize {
    std::thread::available_parallelism()
        .map_or(4, |cores| cores.get())
        .saturating_sub(1)
        .clamp(2, 16)
}

#[cfg(test)]
mod tests {
    use gpui_kit::point;

    use super::*;

    #[test]
    fn fits_as_many_tiles_as_the_width_allows() {
        // A 160-pixel tile takes 180 with its margins, border and padding, and the grid keeps 24
        // to its sides.
        assert_eq!(columns_for(24. + 4. * 180., 160.), 4);
        assert_eq!(columns_for(24. + 4. * 180. - 1., 160.), 3);
        // However narrow the pane, a row holds a tile.
        assert_eq!(columns_for(50., 160.), 1);
        assert_eq!(columns_for(0., 160.), 1);
    }

    #[test]
    fn a_row_holds_the_tiles_and_their_names() {
        // A 3:2 tile is two thirds as high as wide, to the nearest pixel.
        assert_eq!(ThumbnailShape::ThreeByTwo.picture_height(96.), 64.);
        assert_eq!(ThumbnailShape::ThreeByTwo.picture_height(160.), 107.);
        assert_eq!(row_height(160., ThumbnailShape::ThreeByTwo), 151.);
        assert_eq!(row_height(160., ThumbnailShape::Square), 204.);
    }

    /// The size a picture `width` by `height` is drawn at in a tile of `shape` 160 pixels wide, to
    /// the nearest pixel.
    fn drawn(width: f32, height: f32, shape: ThumbnailShape) -> (f32, f32) {
        let room = size(160., shape.picture_height(160.));
        let drawn = fitted(size(width, height), room);
        (drawn.width.round(), drawn.height.round())
    }

    #[test]
    fn fits_a_thumbnail_to_its_tile_but_never_enlarges_it() {
        use ThumbnailShape::{Square, ThreeByTwo};
        // The camera's landscape fills a 3:2 tile, and a portrait is as high as one.
        assert_eq!(drawn(256., 171., ThreeByTwo), (160., 107.));
        assert_eq!(drawn(171., 256., ThreeByTwo), (71., 107.));
        // A square tile has room above a landscape, and a portrait is as large as one.
        assert_eq!(drawn(256., 171., Square), (160., 107.));
        assert_eq!(drawn(171., 256., Square), (107., 160.));
        // A wider picture fills the width either way.
        assert_eq!(drawn(256., 144., ThreeByTwo), (160., 90.));
        // A small one stays at its own size.
        assert_eq!(drawn(64., 48., ThreeByTwo), (64., 48.));
    }

    #[test]
    fn makes_thumbnails_sharp_enough_for_the_display() {
        assert_eq!(thumbnail_side(160., 1.), 256);
        assert_eq!(thumbnail_side(160., 1.5), 256);
        assert_eq!(thumbnail_side(160., 2.), 512);
        assert_eq!(thumbnail_side(320., 1.), 512);
    }

    /// The tile size the wheel comes to from `size`, turned with Ctrl held by each of `turns`, in
    /// lines.
    fn turned(size: f32, turns: &[f32]) -> f32 {
        let mut wheel = WheelTurns::default();
        turns
            .iter()
            .fold(size, |size, &lines| match wheel.notches(lines) {
                0 => size,
                notches => wheel_size(size, notches),
            })
    }

    #[test]
    fn a_notch_of_the_wheel_is_two_steps_of_the_slider() {
        // Windows turns three lines a notch, up for larger.
        assert_eq!(turned(160., &[3.]), 176.);
        assert_eq!(turned(160., &[-3.]), 144.);
        assert_eq!(turned(160., &[6.]), 192.);
        // A notch in parts, from a touchpad or a wheel set to scroll a line at a time.
        assert_eq!(turned(160., &[1., 1.]), 160.);
        assert_eq!(turned(160., &[1., 1., 1.]), 176.);
        assert_eq!(turned(160., &[0.5; 12]), 192.);
        // Turning back drops what was turned the other way.
        assert_eq!(turned(160., &[2., -1., -2.]), 144.);
        assert_eq!(turned(160., &[2., -1., 2.]), 160.);
    }

    #[test]
    fn the_wheel_keeps_the_size_on_the_sliders_steps_and_within_its_range() {
        // A size from elsewhere, as from a settings file written by hand, comes back to them.
        assert_eq!(turned(165., &[3.]), 184.);
        assert_eq!(turned(165., &[-3.]), 152.);
        // From the smallest tiles to the largest in 14 notches, and no further.
        assert_eq!(turned(96., &[3.; 13]), 304.);
        assert_eq!(turned(96., &[3.; 14]), 320.);
        assert_eq!(turned(320., &[3.]), 320.);
        assert_eq!(turned(104., &[-3.]), 96.);
        assert_eq!(turned(160., &[-300.]), 96.);
        // A wheel set to scroll a screen at a time goes to either end.
        assert_eq!(turned(160., &[u32::MAX as f32]), 320.);
        assert_eq!(turned(160., &[-(u32::MAX as f32)]), 96.);
        // What isn't a number turns nothing.
        assert_eq!(turned(160., &[f32::NAN, f32::INFINITY, 3.]), 176.);
    }

    #[test]
    fn counts_a_touchpads_scroll_in_lines() {
        let line = px(20.);
        assert_eq!(lines_of(ScrollDelta::Lines(point(0., 3.)), line), 3.);
        assert_eq!(
            lines_of(ScrollDelta::Pixels(point(px(0.), px(-60.))), line),
            -3.
        );
        // Only up and down count.
        assert_eq!(lines_of(ScrollDelta::Lines(point(3., 0.)), line), 0.);
    }
}
