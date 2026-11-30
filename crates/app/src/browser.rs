//! The explorer: the menu bar, a toolbar with the path, the folder tree, the open folder's
//! contents as thumbnails or in Details mode, and a status bar. It also deletes the photos the
//! viewer asks it to, once the user has said yes, and opens Move by Format on the folder's
//! photos or those selected.

mod details_table;
mod folder_tree;
mod path_bar;
mod selection;
mod state;
mod status_bar;
mod thumbnail_grid;
mod toolbar;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{
    ActiveTheme as _, FocusableExt as _, GlobalState, Icon, IconName, ResizablePanelEvent,
    ResizableState, Sizable as _, h_resizable, resizable_panel, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, Focusable as _, ScrollStrategy, SharedString,
    Subscription, Task, TestSupportExt as _, Window, canvas, div, px,
};
use imangoe_core::browse::{Entry, ListOptions, list_folder};
use imangoe_core::delete::Outcome;
use imangoe_core::thumbnail::ThumbnailCache;

use crate::commands::{
    self, APP_CONTEXT, Availability, BROWSER_CONTEXT, Exit, ExtendDown, ExtendFirst, ExtendLast,
    ExtendNext, ExtendPageDown, ExtendPageUp, ExtendPrevious, ExtendUp, GoBack, GoForward, GoUp,
    MoveAllByFormat, MoveSelectedByFormat, OpenSelected, OpenSettings, Refresh, SelectAll,
    SelectDown, SelectFirst, SelectLast, SelectNext, SelectPageDown, SelectPageUp, SelectPrevious,
    SelectUp, ShowDetails, ShowShortcuts, ShowThumbnails,
};
use crate::delete::{self, Bin, Offered, Way};
use crate::dialogs;
use crate::move_by_format::{self, MoveByFormat, MoveEvent, Scope};
use crate::settings::{self, AppSettings, Settings, TREE_WIDTHS};
use crate::viewer::{Step, Viewer, ViewerEvent, ViewerState};
use details_table::DetailsTable;
/// Move by Format counts its photos' sizes as the Details table does.
pub(crate) use details_table::format_size;
use folder_tree::{FolderTree, FolderTreeEvent};
use path_bar::{PathBar, PathBarEvent};
use selection::{InView, Layout, Movement};
pub use state::ViewMode;
use state::{BrowserState, Contents, LoadRequest};
use thumbnail_grid::{MAX_TILE_SIZE, MIN_TILE_SIZE, ThumbnailGrid};

/// Opens the entry at an index in the open folder, for a double-click in either view.
type OpenEntry = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// How far each step of the thumbnail size slider goes, in logical pixels.
const TILE_SIZE_STEP: f32 = 8.;

/// How long a folder may take to list before "Loading…" shows, so a quick one doesn't flash it.
const LOADING_NOTICE_DELAY: Duration = Duration::from_millis(300);

pub struct Browser {
    state: Entity<BrowserState>,
    tree: Entity<FolderTree>,
    path_bar: Entity<PathBar>,
    table: Entity<TableState<DetailsTable>>,
    grid: Entity<ThumbnailGrid>,
    size_slider: Entity<SliderState>,
    /// The folder tree and the contents side by side, and where the line between them is.
    panes: Entity<ResizableState>,
    /// The folder tree's width when the window opened.
    tree_width: f32,
    menu_bar: Entity<AppMenuBar>,
    /// What the menus last showed as available, to rebuild them only when that changes.
    availability: Option<Availability>,
    /// The settings last applied, to tell what changed.
    settings: Settings,
    /// Lists the open folder; replacing it drops the previous listing's result.
    listing: Option<Task<()>>,
    /// Waits until "Loading…" may show; replacing it starts the wait over.
    loading_notice: Option<Task<()>>,
    /// Whether the folder has taken long enough to list that "Loading…" shows.
    show_loading: bool,
    /// The folder the path bar and tree were last pointed at.
    shown_location: Option<PathBuf>,
    /// The photo open in place of the folder. The browser's views stay as they are behind it.
    viewer: Option<Entity<Viewer>>,
    /// Hears the viewer step through the folder and close, and watches it zoom, for the menus.
    viewer_events: Vec<Subscription>,
    /// The version of the contents the viewer last got.
    viewer_contents: u64,
    /// Where deleted photos go.
    bin: Arc<dyn Bin>,
    /// Finds out whether photos to delete would go to the Recycle Bin, before the dialog asks, or
    /// deletes them. One at a time.
    deleting: Option<Task<()>>,
    /// Hears the last Move by Format dialog say photos were moved, or a folder is to be opened.
    move_events: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl Browser {
    /// Opens the browser on `start`, keeping thumbnails on disk in `thumbnail_cache` and putting
    /// deleted photos in `bin`. The settings and key bindings have to be set up first:
    /// [`AppSettings::init`] and [`commands::init`].
    pub fn new(
        start: Option<PathBuf>,
        thumbnail_cache: Option<Arc<ThumbnailCache>>,
        bin: Arc<dyn Bin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        settings::apply_theme(Some(window), cx);
        let settings = AppSettings::get(cx).clone();

        // The folder shows the way it did when the app was last closed.
        let state = cx.new(|_| {
            let mut state = BrowserState::default();
            state.set_view(settings.view);
            state.set_sort(settings.sort.order());
            state
        });
        let tree = cx.new(|cx| FolderTree::new(list_options(&settings), cx));
        let path_bar = cx.new(|cx| PathBar::new(window, cx));
        let browser = cx.weak_entity();
        let open_entry: OpenEntry = Rc::new(move |index, window, cx| {
            let _ = browser.update(cx, |browser, cx| browser.open_entry(index, window, cx));
        });
        let table = cx.new(|cx| {
            TableState::new(
                DetailsTable::new(state.clone(), open_entry.clone()),
                window,
                cx,
            )
            .row_selectable(false)
            .col_selectable(false)
        });
        let tile_size = settings.thumbnail_size as f32;
        let grid = cx.new(|cx| {
            let mut grid = ThumbnailGrid::new(state.clone(), open_entry, thumbnail_cache, cx);
            grid.set_tile_size(tile_size, cx);
            grid
        });
        let size_slider = cx.new(|_| {
            SliderState::new()
                .min(MIN_TILE_SIZE)
                .max(MAX_TILE_SIZE)
                .step(TILE_SIZE_STEP)
                .default_value(tile_size)
        });
        let panes = cx.new(|_| ResizableState::default());
        GlobalState::global_mut(cx).set_app_menus(commands::menus(&Availability::default()));
        let menu_bar = AppMenuBar::new(cx);
        let subscriptions = vec![
            // The Windows light or dark setting matters while the theme follows it.
            cx.observe_window_appearance(window, |_, window, cx| {
                settings::apply_theme(Some(window), cx);
            }),
            cx.observe_global::<AppSettings>(Self::on_settings_changed),
            cx.observe(&state, Self::on_state_changed),
            // The status bar shows how many thumbnails are left to make.
            cx.observe(&grid, |_, _, cx| cx.notify()),
            cx.subscribe_in(&tree, window, Self::on_tree_event),
            cx.subscribe_in(&path_bar, window, Self::on_path_bar_event),
            cx.subscribe_in(&size_slider, window, Self::on_size_slider_event),
            // A drag of the line between the panes ends: keep the tree's width.
            cx.subscribe(&panes, |_, panes, _: &ResizablePanelEvent, cx| {
                if let Some(width) = panes.read(cx).sizes().first() {
                    let width = width.as_f32().round() as u32;
                    AppSettings::update(cx, |settings| settings.tree_width = width);
                }
            }),
        ];

        let tree_width = settings.tree_width as f32;
        let mut browser = Self {
            state,
            tree,
            path_bar,
            table,
            grid,
            size_slider,
            panes,
            tree_width,
            menu_bar,
            availability: None,
            settings,
            listing: None,
            loading_notice: None,
            show_loading: false,
            shown_location: None,
            viewer: None,
            viewer_events: Vec::new(),
            viewer_contents: 0,
            bin,
            deleting: None,
            move_events: None,
            _subscriptions: subscriptions,
        };
        browser.update_menus(cx);
        browser.focus_contents(window, cx);
        if let Some(start) = start {
            browser.navigate(start, cx);
        }
        browser
    }

    /// Gives the keyboard to the contents, in the mode that's on, so the arrow keys move the
    /// selection.
    fn focus_contents(&self, window: &mut Window, cx: &mut App) {
        let handle = match self.state.read(cx).view() {
            ViewMode::Thumbnails => self.grid.read(cx).focus_handle(cx),
            ViewMode::Details => self.table.read(cx).focus_handle(cx),
        };
        window.focus(&handle, cx);
    }

    fn navigate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let request = self.state.update(cx, |state, cx| {
            cx.notify();
            state.navigate(path)
        });
        self.load(request, cx);
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        let request = self.state.update(cx, |state, cx| {
            cx.notify();
            state.back()
        });
        if let Some(request) = request {
            self.load(request, cx);
        }
    }

    fn go_forward(&mut self, cx: &mut Context<Self>) {
        let request = self.state.update(cx, |state, cx| {
            cx.notify();
            state.forward()
        });
        if let Some(request) = request {
            self.load(request, cx);
        }
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        let request = self.state.update(cx, |state, cx| {
            cx.notify();
            state.up()
        });
        if let Some(request) = request {
            self.load(request, cx);
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, _| grid.retry_failures());
        let request = self.state.update(cx, |state, cx| {
            cx.notify();
            state.refresh()
        });
        if let Some(request) = request {
            self.load(request, cx);
        }
    }

    /// Lists a folder off the UI thread and shows the result, unless the user has moved on.
    fn load(&mut self, request: LoadRequest, cx: &mut Context<Self>) {
        self.show_loading = false;
        self.loading_notice = Some(cx.spawn(async move |browser, cx| {
            cx.background_executor().timer(LOADING_NOTICE_DELAY).await;
            let _ = browser.update(cx, |browser, cx| {
                browser.show_loading = true;
                cx.notify();
            });
        }));
        let path = request.path.clone();
        let options = list_options(AppSettings::get(cx));
        let listing = cx.background_spawn(async move {
            list_folder(&path, options).map_err(|error| format!("{error:#}"))
        });
        self.listing = Some(cx.spawn(async move |browser, cx| {
            let result = listing.await;
            let _ = browser.update(cx, |browser, cx| {
                browser.state.update(cx, |state, cx| {
                    if state.finish_load(request.generation, result) {
                        cx.notify();
                    }
                });
            });
        }));
    }

    /// Opens the entry at `index`: a folder in the browser, a photo in the viewer.
    fn open_entry(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, is_folder)) = self
            .state
            .read(cx)
            .entries()
            .get(index)
            .map(|entry| (entry.path.clone(), entry.is_folder()))
        else {
            return;
        };
        if is_folder {
            self.navigate(path, cx);
        } else {
            self.open_photo(&path, window, cx);
        }
    }

    fn open_selected(&mut self, _: &OpenSelected, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.state.read(cx).focus_index() {
            self.open_entry(index, window, cx);
        }
    }

    /// Opens the photo at `path` in the viewer, in place of the folder, with the keyboard. It's
    /// shown with the others of its name if that's how the viewer was left.
    fn open_photo(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let side_by_side = AppSettings::get(cx).side_by_side;
        let Some(photo) = ViewerState::open(state.entries(), path, side_by_side) else {
            return;
        };
        self.viewer_contents = state.contents_version();
        // Quick pictures larger than the window aren't worth having.
        let window_size = window.viewport_size();
        let longer = window_size.width.as_f32().max(window_size.height.as_f32());
        let preview_cap = (longer * window.scale_factor()).ceil() as u32;
        if let Some(open) = self.viewer.take() {
            open.update(cx, |open, _| open.release(window));
        }
        let viewer = cx.new(|cx| Viewer::new(photo, preview_cap, cx));
        self.viewer_events = vec![
            cx.subscribe_in(&viewer, window, Self::on_viewer_event),
            // The View menu checks Fit to Window or 100%, and greys out zooming past either end.
            cx.observe(&viewer, |browser, _, cx| browser.update_menus(cx)),
        ];
        window.focus(&viewer.read(cx).focus_handle(cx), cx);
        self.viewer = Some(viewer);
        self.update_menus(cx);
        cx.notify();
    }

    /// Closes the photo and shows the folder again, as it was, with the last photo seen selected
    /// and in view.
    fn close_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer.take() else {
            return;
        };
        // Full screen is for the photo: the folder goes back in the window.
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.viewer_events.clear();
        viewer.update(cx, |viewer, _| viewer.release(window));
        if let Some(index) = self.state.read(cx).focus_index() {
            self.reveal(index, cx);
        }
        self.focus_contents(window, cx);
        self.update_menus(cx);
        cx.notify();
    }

    fn on_viewer_event(
        &mut self,
        _: &Entity<Viewer>,
        event: &ViewerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // The selection follows, so Esc comes back to the last photo seen.
            ViewerEvent::Showing(path) => {
                self.state.update(cx, |state, cx| {
                    if state.select_path(path) {
                        cx.notify();
                    }
                });
                self.update_menus(cx);
            }
            ViewerEvent::Delete(paths) => self.ask_to_delete(paths.clone(), window, cx),
            ViewerEvent::Close => self.close_viewer(window, cx),
        }
    }

    /// Asks before deleting the photos at `paths`, once it's known whether they'd go to the
    /// Recycle Bin. One delete at a time: asked while one is under way, it does nothing.
    fn ask_to_delete(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = paths.first().and_then(|path| path.parent()) else {
            return;
        };
        if self.deleting.is_some() {
            return;
        }
        let (bin, folder) = (self.bin.clone(), folder.to_path_buf());
        let check = cx.background_spawn(async move { bin.has_recycle_bin(&folder) });
        self.deleting = Some(cx.spawn_in(window, async move |browser, cx| {
            let recycle_bin = check.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.deleting = None;
                let way = if recycle_bin {
                    Way::Recycle
                } else {
                    Way::NoRecycleBin
                };
                browser.offer_to_delete(paths, way, window, cx);
                browser.update_menus(cx);
            });
        }));
        self.update_menus(cx);
    }

    /// Opens the dialog that asks before deleting those of the photos at `paths` still in the
    /// folder, saying they'd go the `way` given.
    fn offer_to_delete(
        &mut self,
        paths: Vec<PathBuf>,
        way: Way,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = self.state.read(cx).entries();
        let photos: Vec<Offered> = paths
            .into_iter()
            .filter_map(|path| {
                let entry = entries.iter().find(|entry| entry.path == path)?;
                Some(Offered {
                    name: entry.name.clone(),
                    size: entry.size.map(format_size),
                    path,
                })
            })
            .collect();
        if photos.is_empty() {
            return;
        }
        let browser = cx.weak_entity();
        delete::open_dialog(
            photos,
            way,
            move |paths, way, window, cx| {
                let _ = browser.update(cx, |browser, cx| {
                    browser.delete_photos(paths, way.is_permanent(), window, cx);
                });
            },
            window,
            cx,
        );
    }

    /// Deletes the photos at `paths` in the background: to the Recycle Bin, or with
    /// `permanently`, for good.
    fn delete_photos(
        &mut self,
        paths: Vec<PathBuf>,
        permanently: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The dialog is modal, so nothing else can be under way. Were it, its result would be
        // lost with its task.
        if self.deleting.is_some() {
            return;
        }
        let bin = self.bin.clone();
        let work = cx.background_spawn({
            let paths = paths.clone();
            async move {
                if permanently {
                    bin.delete_permanently(&paths)
                } else {
                    bin.recycle(&paths)
                }
            }
        });
        self.deleting = Some(cx.spawn_in(window, async move |browser, cx| {
            let outcomes = work.await;
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.deleting = None;
                browser.finish_delete(paths, outcomes, window, cx);
            });
        }));
        self.update_menus(cx);
    }

    /// Takes what became of the photos at `paths`. Those gone leave the folder, and the viewer
    /// moves on from them. Those Windows wouldn't take into the Recycle Bin are offered for
    /// deleting for good, and a notification says why the others couldn't be deleted.
    fn finish_delete(
        &mut self,
        paths: Vec<PathBuf>,
        outcomes: Vec<Outcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut gone, mut refused, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        for (path, outcome) in paths.into_iter().zip(outcomes) {
            match outcome {
                Outcome::Deleted | Outcome::Missing => gone.push(path),
                Outcome::NoRecycleBin => refused.push(path),
                Outcome::Failed(reason) => failed.push((path, reason)),
            }
        }
        if !gone.is_empty() {
            self.forget_deleted(&gone, cx);
        }
        if !failed.is_empty() {
            delete::report_failures(&failed, window, cx);
        }
        if !refused.is_empty() {
            self.offer_to_delete(refused, Way::Refused, window, cx);
        }
        self.update_menus(cx);
    }

    /// Takes deleted photos out of the folder as shown, without listing it again, and gives the
    /// viewer what's left.
    fn forget_deleted(&mut self, gone: &[PathBuf], cx: &mut Context<Self>) {
        let removed = self.state.update(cx, |state, cx| {
            let removed = state.remove_entries(gone);
            if removed {
                cx.notify();
            }
            removed
        });
        if !removed {
            return;
        }
        let Some(viewer) = self.viewer.clone() else {
            return;
        };
        let state = self.state.read(cx);
        // The viewer gets the entries here, knowing photos were deleted, rather than when the
        // browser hears its state changed.
        let entries = state.entries().to_vec();
        self.viewer_contents = state.contents_version();
        viewer.update(cx, |viewer, cx| viewer.deleted(&entries, cx));
    }

    /// Opens Move by Format on the photos selected, with `selected`, or else on all the folder's.
    /// Folders selected with photos stay where they are.
    fn move_by_format(&mut self, selected: bool, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(folder) = state.location().map(Path::to_path_buf) else {
            return;
        };
        let (photos, scope): (Vec<Entry>, Scope) = if selected {
            let chosen: Vec<&Entry> = state
                .selection()
                .selected_entries(state.entries())
                .collect();
            let folders = chosen.iter().filter(|entry| entry.is_folder()).count();
            let photos = chosen.into_iter().filter(|entry| !entry.is_folder());
            (photos.cloned().collect(), Scope::Selection { folders })
        } else {
            let photos = state.entries().iter().filter(|entry| !entry.is_folder());
            (photos.cloned().collect(), Scope::Folder)
        };
        if photos.is_empty() {
            return;
        }
        let dialog =
            move_by_format::open_dialog(folder, &photos, scope, self.bin.clone(), window, cx);
        self.move_events = Some(cx.subscribe_in(&dialog, window, Self::on_move_event));
    }

    fn on_move_event(
        &mut self,
        _: &Entity<MoveByFormat>,
        event: &MoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // The photos moved leave the folder, and the folders made for them join it, in the
            // tree too. Nothing else lists it again: the browser doesn't watch the folder.
            MoveEvent::Finished(folders) => {
                self.refresh(cx);
                self.tree.update(cx, |tree, cx| tree.show_made(folders, cx));
            }
            MoveEvent::Open(folder) => {
                self.navigate(folder.clone(), cx);
                self.focus_contents(window, cx);
            }
        }
    }

    fn move_selection(&mut self, movement: Movement, extend: bool, cx: &mut Context<Self>) {
        let layout = match self.state.read(cx).view() {
            ViewMode::Thumbnails => self.grid.read(cx).layout(),
            // Page Up and Page Down move by a screenful of rows, less one to keep some context.
            ViewMode::Details => Layout::list(
                self.table
                    .read(cx)
                    .visible_range()
                    .rows()
                    .len()
                    .saturating_sub(1),
            ),
        };
        self.state.update(cx, |state, cx| {
            if state.move_focus(movement, layout, extend).is_some() {
                cx.notify();
            }
        });
    }

    /// Switches to another mode, with the same entries in view and the keyboard in the contents.
    fn show_view(&mut self, view: ViewMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.read(cx).view() != view {
            let in_view = self.in_view(cx);
            self.state.update(cx, |state, cx| {
                state.set_view(view);
                cx.notify();
            });
            AppSettings::update(cx, |settings| settings.view = view);
            match view {
                ViewMode::Thumbnails => self.grid.read(cx).show(in_view),
                ViewMode::Details => {
                    self.grid.update(cx, |grid, _| grid.hide(window));
                    // The last row the table drew may be cut off. One it never drew shows no
                    // rows; then the focus goes to the top.
                    let rows = self.table.read(cx).visible_range().rows().len();
                    let top = in_view.top_row(1, rows.saturating_sub(1));
                    self.table.update(cx, |table, cx| {
                        // Strict, or a row already partly in view would stay where it is.
                        table
                            .vertical_scroll_handle
                            .scroll_to_item_strict(top, ScrollStrategy::Top);
                        cx.notify();
                    });
                }
            }
        }
        self.focus_contents(window, cx);
    }

    /// What the mode that's on shows: the first entry in view, and the focus if it's in view.
    fn in_view(&self, cx: &App) -> InView {
        match self.state.read(cx).view() {
            ViewMode::Thumbnails => self.grid.read(cx).in_view(cx),
            ViewMode::Details => {
                let rows = self.table.read(cx).visible_range().rows().clone();
                let focus = self
                    .state
                    .read(cx)
                    .focus_index()
                    .filter(|focus| rows.contains(focus));
                InView {
                    first: rows.start,
                    focus,
                }
            }
        }
    }

    /// Scrolls the entry at `index` into view in the mode that's on, unless it already is.
    fn reveal(&self, index: usize, cx: &mut Context<Self>) {
        match self.state.read(cx).view() {
            ViewMode::Thumbnails => self.grid.read(cx).reveal(index),
            ViewMode::Details => self.reveal_row(index, cx),
        }
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.select_all();
            cx.notify();
        });
    }

    /// Scrolls the table so `row` is in view, unless it already is.
    fn reveal_row(&self, row: usize, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            let visible = table.visible_range().rows().clone();
            // The last row drawn may be cut off, so it doesn't count as in view.
            if row >= visible.start && row + 1 < visible.end {
                return;
            }
            let top = if row < visible.start || visible.is_empty() {
                row
            } else {
                (row + 2).saturating_sub(visible.len())
            };
            table.scroll_to_row(top, cx);
        });
    }

    /// What the menus offer right now. While a photo is open, that's only where the viewer can
    /// step to: the browser's commands wait until it closes.
    fn availability(&self, cx: &App) -> Availability {
        let state = self.state.read(cx);
        let thumbnails = state.view() == ViewMode::Thumbnails;
        if let Some(viewer) = &self.viewer {
            let viewer = viewer.read(cx);
            return Availability {
                thumbnails,
                viewing: true,
                previous_photo: viewer.can_step(Step::Previous),
                next_photo: viewer.can_step(Step::Next),
                first_photo: viewer.can_step(Step::First),
                last_photo: viewer.can_step(Step::Last),
                zoom_in: viewer.can_zoom_in(),
                zoom_out: viewer.can_zoom_out(),
                fitted: viewer.is_fitted(),
                actual_size: viewer.is_actual_size(),
                side_by_side: viewer.is_side_by_side(),
                delete: viewer.can_delete() && self.deleting.is_none(),
                ..Availability::default()
            };
        }
        let photo = |entry: &Entry| !entry.is_folder();
        Availability {
            open: state.focus_index().is_some(),
            back: state.can_go_back(),
            forward: state.can_go_forward(),
            up: state.can_go_up(),
            folder: state.location().is_some(),
            entries: !state.entries().is_empty(),
            photos: state.entries().iter().any(photo),
            selected_photos: state
                .selection()
                .selected_entries(state.entries())
                .any(photo),
            thumbnails,
            ..Availability::default()
        }
    }

    /// Rebuilds the menus when what they offer has changed. Rebuilding closes an open menu, so
    /// it isn't done otherwise.
    fn update_menus(&mut self, cx: &mut Context<Self>) {
        let availability = self.availability(cx);
        if self.availability == Some(availability) {
            return;
        }
        self.availability = Some(availability);
        GlobalState::global_mut(cx).set_app_menus(commands::menus(&availability));
        self.menu_bar.update(cx, |menu_bar, cx| menu_bar.reload(cx));
    }

    fn on_state_changed(&mut self, state: Entity<BrowserState>, cx: &mut Context<Self>) {
        let location = state.read(cx).location().map(Path::to_path_buf);
        if location != self.shown_location {
            self.shown_location = location.clone();
            self.path_bar
                .update(cx, |path_bar, cx| path_bar.set_path(location.clone(), cx));
            self.tree
                .update(cx, |tree, cx| tree.reveal(location.clone(), cx));
            self.table.update(cx, |table, cx| {
                table.delegate_mut().folder_changed();
                table.scroll_to_row(0, cx);
            });
            self.grid.update(cx, |grid, _| grid.folder_changed());
            if let Some(folder) = location {
                AppSettings::update(cx, |settings| settings.last_folder = Some(folder));
            }
        }
        if let Some(index) = state.update(cx, |state, _| state.take_reveal()) {
            self.reveal(index, cx);
        }
        self.update_viewer_entries(cx);
        self.update_menus(cx);
        self.table.update(cx, |_, cx| cx.notify());
        self.grid.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// Gives the viewer the folder's entries when they've changed, as after a card was taken out
    /// or the folder was sorted. It steps through them in their order.
    fn update_viewer_entries(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = self.viewer.clone() else {
            return;
        };
        let state = self.state.read(cx);
        let version = state.contents_version();
        // While a folder lists, it has no entries yet; the viewer waits for them.
        let listed = matches!(
            state.contents(),
            Contents::Loaded { .. } | Contents::Failed(_)
        );
        if version == self.viewer_contents || !listed {
            return;
        }
        self.viewer_contents = version;
        let entries = state.entries().to_vec();
        viewer.update(cx, |viewer, cx| viewer.update_entries(&entries, cx));
    }

    fn on_size_slider_event(
        &mut self,
        _: &Entity<SliderState>,
        event: &SliderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SliderEvent::Change(size) => {
                let size = size.end();
                self.grid
                    .update(cx, |grid, cx| grid.set_tile_size(size, cx));
            }
            // Kept once the slider is let go, not at every step of a drag. The keyboard goes back
            // to the thumbnails, as after a click on a toolbar button.
            SliderEvent::Release(size) => {
                let size = size.end().round() as u32;
                AppSettings::update(cx, |settings| settings.thumbnail_size = size);
                self.focus_contents(window, cx);
            }
        }
    }

    fn on_settings_changed(&mut self, cx: &mut Context<Self>) {
        let settings = AppSettings::get(cx).clone();
        if settings.theme != self.settings.theme {
            settings::apply_theme(None, cx);
        }
        if settings.show_hidden != self.settings.show_hidden {
            let options = list_options(&settings);
            let location = self.shown_location.clone();
            self.tree.update(cx, |tree, cx| {
                tree.set_options(options, cx);
                tree.reveal(location, cx);
            });
            self.refresh(cx);
        }
        self.settings = settings;
        cx.notify();
    }

    fn on_tree_event(
        &mut self,
        _: &Entity<FolderTree>,
        event: &FolderTreeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FolderTreeEvent::Open(path) => {
                self.navigate(path.clone(), cx);
                self.focus_contents(window, cx);
            }
            // The open folder may be on a card just taken out, or put back in. Then it's listed
            // again, and shown in the tree, whose nodes for that drive started over. Folders on
            // other drives stay as they are, in the tree too.
            FolderTreeEvent::DrivesChanged(drives) => {
                let location = self.shown_location.clone();
                let affected = location.as_deref().is_some_and(|location| {
                    drives
                        .iter()
                        .any(|drive| folder_tree::is_within(location, drive))
                });
                if affected {
                    self.tree.update(cx, |tree, cx| tree.reveal(location, cx));
                    self.refresh(cx);
                }
            }
        }
    }

    fn on_path_bar_event(
        &mut self,
        _: &Entity<PathBar>,
        event: &PathBarEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PathBarEvent::Open(path) = event;
        self.navigate(path.clone(), cx);
        self.focus_contents(window, cx);
    }

    fn render_menu_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .id("menu-bar")
            .test_support()
            .flex_none()
            .h(px(32.))
            .px_1()
            .py_0p5()
            .border_b_1()
            .border_color(theme.border)
            .child(self.menu_bar.clone())
    }

    fn render_contents(&self, cx: &Context<Self>) -> impl IntoElement {
        let notice = match self.state.read(cx).contents() {
            Contents::Empty => Some(notice(None, "Choose a folder on the left.", None, None, cx)),
            Contents::Loading if self.show_loading => {
                Some(notice(None, "Loading…", None, None, cx))
            }
            Contents::Loading => None,
            Contents::Failed(message) => {
                // As F5 does: a card put back in, or a drive woken, may answer now.
                let retry = Button::new("retry")
                    .label("Try again")
                    .small()
                    .tooltip(commands::tooltip("Refresh"))
                    .on_click(cx.listener(|browser, _: &ClickEvent, window, cx| {
                        browser.refresh(cx);
                        browser.focus_contents(window, cx);
                    }));
                Some(notice(
                    Some(IconName::TriangleAlert),
                    "Can't open this folder",
                    Some(message.clone()),
                    Some(retry),
                    cx,
                ))
            }
            Contents::Loaded { entries, .. } if entries.is_empty() => {
                Some(notice(None, "No folders or images here.", None, None, cx))
            }
            Contents::Loaded { .. } => None,
        };
        // The mode that's on stays while a notice shows over it, so it keeps the keyboard focus.
        let view = match self.state.read(cx).view() {
            ViewMode::Thumbnails => self.grid.clone().into_any_element(),
            ViewMode::Details => DataTable::new(&self.table)
                .stripe(false)
                .bordered(false)
                .focus_ring(false)
                .into_any_element(),
        };
        // Measures the pane for the grid on every frame, in either mode, so the grid knows how
        // many tiles fit in a row before it first shows.
        let grid = self.grid.clone();
        let measure = canvas(
            move |bounds, _, cx| grid.update(cx, |grid, cx| grid.set_pane_size(bounds.size, cx)),
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .relative()
            .size_full()
            .child(measure)
            .child(view)
            .children(
                notice.map(|notice| div().absolute().top_0().left_0().size_full().child(notice)),
            )
    }
}

/// How the settings say folders are listed.
fn list_options(settings: &Settings) -> ListOptions {
    ListOptions {
        show_hidden: settings.show_hidden,
    }
}

/// A message centered in the content pane, or in the viewer's, with an optional icon and detail
/// line. A test reads it as the title and the detail.
pub(crate) fn notice(
    icon: Option<IconName>,
    title: &'static str,
    detail: Option<String>,
    action: Option<Button>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let label = match &detail {
        Some(detail) => SharedString::from(format!("{title}: {detail}")),
        None => SharedString::from(title),
    };
    v_flex()
        .id("notice")
        .test_support()
        .aria_label(label)
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .p_4()
        .text_color(muted)
        .children(icon.map(|icon| Icon::new(icon).size_6()))
        .child(title)
        .children(detail.map(|detail| div().text_sm().child(SharedString::from(detail))))
        .children(action.map(|action| div().pt_2().child(action)))
        .into_any_element()
}

impl Browser {
    /// The folder: the toolbar, the tree and the contents, and the status bar, where the
    /// browser's keys work. The viewer takes their place while a photo is open.
    fn render_browsing(&self, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .id("browsing")
            .key_context(BROWSER_CONTEXT)
            .on_action(cx.listener(Self::open_selected))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| {
                this.move_selection(Movement::Previous, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| {
                this.move_selection(Movement::Next, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| {
                this.move_selection(Movement::Up, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| {
                this.move_selection(Movement::Down, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectPageUp, _, cx| {
                this.move_selection(Movement::PageUp, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectPageDown, _, cx| {
                this.move_selection(Movement::PageDown, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectFirst, _, cx| {
                this.move_selection(Movement::First, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectLast, _, cx| {
                this.move_selection(Movement::Last, false, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendPrevious, _, cx| {
                this.move_selection(Movement::Previous, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendNext, _, cx| {
                this.move_selection(Movement::Next, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendUp, _, cx| {
                this.move_selection(Movement::Up, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendDown, _, cx| {
                this.move_selection(Movement::Down, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendPageUp, _, cx| {
                this.move_selection(Movement::PageUp, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendPageDown, _, cx| {
                this.move_selection(Movement::PageDown, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendFirst, _, cx| {
                this.move_selection(Movement::First, true, cx);
            }))
            .on_action(cx.listener(|this, _: &ExtendLast, _, cx| {
                this.move_selection(Movement::Last, true, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| this.go_back(cx)))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| this.go_forward(cx)))
            .on_action(cx.listener(|this, _: &GoUp, _, cx| this.go_up(cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &ShowThumbnails, window, cx| {
                this.show_view(ViewMode::Thumbnails, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowDetails, window, cx| {
                this.show_view(ViewMode::Details, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveSelectedByFormat, window, cx| {
                this.move_by_format(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveAllByFormat, window, cx| {
                this.move_by_format(false, window, cx);
            }))
            .flex_1()
            .min_h_0()
            .child(self.render_toolbar(cx))
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("browser-panes")
                        .with_state(&self.panes)
                        .child(
                            resizable_panel()
                                .size(px(self.tree_width))
                                .size_range(
                                    px(*TREE_WIDTHS.start() as f32)..px(*TREE_WIDTHS.end() as f32),
                                )
                                .child(self.tree.clone()),
                        )
                        .child(resizable_panel().child(self.render_contents(cx))),
                ),
            )
            .child(self.render_status_bar(cx))
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        // A photo in full screen is shown alone, without the menu bar.
        let menu_bar = self.viewer.is_none() || !window.is_fullscreen();
        // The menu bar, then the folder or the photo open in its place. The commands here work
        // in either.
        v_flex()
            .id("browser")
            .key_context(APP_CONTEXT)
            .on_action(cx.listener(|_, _: &OpenSettings, window, cx| {
                dialogs::open_settings(window, cx);
            }))
            .on_action(cx.listener(|_, _: &ShowShortcuts, window, cx| {
                dialogs::open_shortcuts(window, cx);
            }))
            .on_action(cx.listener(|_, _: &Exit, window, _| window.remove_window()))
            .size_full()
            .bg(background)
            .text_color(foreground)
            .when(menu_bar, |root| root.child(self.render_menu_bar(cx)))
            .map(|root| match &self.viewer {
                Some(viewer) => root.child(div().flex_1().min_h_0().child(viewer.clone())),
                None => root.child(self.render_browsing(cx)),
            })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use gpui_kit::component::table::{ColumnSort, TableDelegate as _};
    use gpui_kit::component::{GlobalState, WindowExt as _};
    use gpui_kit::test::ClickOptions;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Bounds, ElementId, Entity, InputEvent as _, Modifiers,
        MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection,
        OwnedMenuItem, PinchEvent, Pixels, Point, RenderImage, ScrollDelta, ScrollEvent, Size,
        TestAppContext, TouchPhase, WindowBounds, WindowOptions, point, px, size,
    };
    use image::{Rgb, RgbImage, Rgba, RgbaImage};
    use tempfile::TempDir;

    use gpui_kit::component::slider::SliderEvent;
    use imangoe_core::info::ImageInfo;
    use imangoe_core::thumbnail::ThumbnailCache;

    use super::Browser;
    use super::folder_tree::FolderTreeEvent;
    use super::state::ViewMode;
    use crate::commands::{self, OpenSettings, ShowDetails, ShowShortcuts};
    use crate::delete::tests::TestBin;
    use crate::settings::{AppSettings, SavedConflict, SavedSort, SortBy};
    use crate::thumbnails::DISK_CACHE_LIMIT;
    use crate::thumbnails::tests::damage;

    /// Sets up what the app sets up before its window opens. The settings are kept in memory, so
    /// the test never touches the real settings file.
    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            AppSettings::init(None, cx);
            commands::init(cx);
        });
    }

    /// Opens a browser in a test window on `start`, with the folder listed and the thumbnails in
    /// view made. No thumbnails are kept on disk.
    fn open(start: &Path, cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Browser>) {
        init(cx);
        open_window(start, None, cx)
    }

    /// Opens another window, as [`open`] does, with thumbnails kept on disk in `cache`. Call
    /// [`init`] before the first.
    fn open_window(
        start: &Path,
        cache: Option<Arc<ThumbnailCache>>,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        open_window_sized(start, cache, size(px(1000.), px(700.)), cx)
    }

    /// Opens another window, as [`open_window`] does, `window_size` logical pixels in size.
    fn open_window_sized(
        start: &Path,
        cache: Option<Arc<ThumbnailCache>>,
        window_size: Size<Pixels>,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        open_window_with(start, cache, TestBin::new(), window_size, cx)
    }

    /// Opens another window, as [`open_window_sized`] does, putting deleted photos in `bin`.
    fn open_window_with(
        start: &Path,
        cache: Option<Arc<ThumbnailCache>>,
        bin: Arc<TestBin>,
        window_size: Size<Pixels>,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        let start = start.to_path_buf();
        let (window, browser) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    window_size,
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Browser::new(Some(start), cache, bin, window, cx))
            })
            .expect("open the browser in a test window")
        });
        settle(window, cx);
        (window, browser)
    }

    /// Opens a browser as [`open`] does, in Details mode.
    fn open_in_details(
        start: &Path,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        let (window, browser) = open(start, cx);
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(ShowDetails), cx);
        });
        (window, browser)
    }

    /// Lets the browser finish the work it started, such as a listing, and make the thumbnails
    /// that shows. The grid asks for thumbnails as it's drawn, so this draws a few times.
    fn settle(window: AnyWindowHandle, cx: &mut TestAppContext) {
        cx.run_until_parked();
        for _ in 0..3 {
            cx.update_window(window, |_, window, cx| window.render_frame(cx))
                .expect("draw the window");
            cx.run_until_parked();
        }
    }

    fn names(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let state = browser.read(cx).state.read(cx);
            state
                .entries()
                .iter()
                .map(|entry| entry.name.clone())
                .collect()
        })
    }

    fn focus(browser: &Entity<Browser>, cx: &TestAppContext) -> Option<usize> {
        cx.read(|cx| browser.read(cx).state.read(cx).focus_index())
    }

    /// Whether a photo is open in the viewer.
    fn viewing(browser: &Entity<Browser>, cx: &TestAppContext) -> bool {
        cx.read(|cx| browser.read(cx).viewer.is_some())
    }

    /// The picture the viewer shows of the photo it has open.
    fn viewer_picture(browser: &Entity<Browser>, cx: &TestAppContext) -> Arc<RenderImage> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).picture().expect("the photo's picture")
        })
    }

    /// The loads the viewer has started, such as `b.png First`.
    fn loads(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).loads_started()
        })
    }

    /// The photos next to the one open, the one stepping heads for first, with the pictures made
    /// ahead of a step to them.
    fn neighbors(
        browser: &Entity<Browser>,
        cx: &TestAppContext,
    ) -> Vec<(String, Option<Arc<RenderImage>>)> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).neighbors()
        })
    }

    fn neighbor_names(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<String> {
        neighbors(browser, cx)
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    /// Presses a key without letting what it starts run, as when keys come faster than pictures
    /// are made.
    fn press_now(key: &str, window: AnyWindowHandle, cx: &mut TestAppContext) {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .expect("press a key");
    }

    fn full_screen(window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, _| window.is_fullscreen())
            .expect("read the window")
    }

    /// Whether the window has a copy of `image` on the GPU.
    fn on_gpu(image: &RenderImage, window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, _| window.has_image_atlas_entry(image))
            .expect("read the window's atlas")
    }

    /// The viewer's zoom: screen pixels per photo pixel.
    fn zoom(browser: &Entity<Browser>, cx: &TestAppContext) -> f64 {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).state().scale().expect("a measured pane")
        })
    }

    /// Where the photo is drawn in the viewer's pane: its left, top, width and height.
    fn photo_bounds(browser: &Entity<Browser>, cx: &TestAppContext) -> (f64, f64, f64, f64) {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            let bounds = viewer.read(cx).state().bounds().expect("a measured pane");
            (bounds.left, bounds.top, bounds.width, bounds.height)
        })
    }

    /// The photo pixel drawn at a point in the viewer's pane.
    fn pixel_under(
        browser: &Entity<Browser>,
        (x, y): (f32, f32),
        cx: &TestAppContext,
    ) -> (f64, f64) {
        let (left, top, width, height) = photo_bounds(browser, cx);
        let (photo_width, photo_height) = cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer
                .read(cx)
                .state()
                .dimensions()
                .expect("the photo's size")
        });
        (
            (f64::from(x) - left) * f64::from(photo_width) / width,
            (f64::from(y) - top) * f64::from(photo_height) / height,
        )
    }

    fn close_to(actual: (f64, f64), expected: (f64, f64)) -> bool {
        (actual.0 - expected.0).abs() < 1e-3 && (actual.1 - expected.1).abs() < 1e-3
    }

    /// A point in the viewer's pane, in the window.
    fn in_pane(
        (x, y): (f32, f32),
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) -> Point<Pixels> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find("viewer-picture").bounds().origin + point(px(x), px(y))
        })
        .expect("find the viewer's pane")
    }

    /// Turns the mouse wheel, or scrolls with two fingers, at a point in the window.
    fn scroll_at(
        position: Point<Pixels>,
        delta: ScrollDelta,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) {
        act(window, cx, |window, cx| {
            let moved = MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Modifiers::default(),
            };
            window.dispatch_event(moved.to_platform_input(), cx);
            window.render_frame(cx);
            let scrolled = ScrollEvent {
                position,
                delta,
                ..Default::default()
            };
            window.dispatch_event(scrolled.to_platform_input(), cx);
        });
    }

    /// Pinches on a touchpad around a point in the window: 0.5 zooms in by half.
    fn pinch_at(
        position: Point<Pixels>,
        delta: f32,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) {
        act(window, cx, |window, cx| {
            let moved = MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Modifiers::default(),
            };
            window.dispatch_event(moved.to_platform_input(), cx);
            window.render_frame(cx);
            let pinched = PinchEvent {
                position,
                delta,
                modifiers: Modifiers::default(),
                phase: TouchPhase::Moved,
            };
            window.dispatch_event(pinched.to_platform_input(), cx);
        });
    }

    /// Opens a 1800 by 1200 PNG in a 500 by 350 window, 1000 by 700 screen pixels, where Fit is
    /// between 33% and 50%: zoomed in, it's drawn from its full picture at 50% and up, and below
    /// that from a copy of it shrunk to the zoom.
    fn open_large_photo(cx: &mut TestAppContext) -> (TempDir, AnyWindowHandle, Entity<Browser>) {
        let dir = tempfile::tempdir().unwrap();
        png(&dir.path().join("large.png"), 1800, 1200);
        init(cx);
        let (window, browser) = open_window_sized(dir.path(), None, size(px(500.), px(350.)), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        let fit = zoom(&browser, cx);
        assert!((1.0 / 3.0..0.5).contains(&fit), "Fit is {fit}");
        (dir, window, browser)
    }

    /// Whether the window shows an element with `id`, after drawing a frame.
    fn shows(id: impl Into<ElementId>, window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        let id = id.into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some_and(|element| element.visible())
        })
        .expect("look for an element")
    }

    /// The text of a status bar element, read the way assistive technology reads it.
    fn label(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) -> String {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).label().unwrap_or_default().to_owned()
        })
        .expect("read the status bar")
    }

    /// What a thumbnail tile shows, read the way assistive technology reads it: the entry's name,
    /// then what the tile has for it.
    fn tile(index: usize, window: AnyWindowHandle, cx: &mut TestAppContext) -> String {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let tile = window.find(("tile", index));
            format!(
                "{}: {}",
                tile.label().unwrap_or_default(),
                tile.description().unwrap_or_default()
            )
        })
        .expect("read a tile")
    }

    /// Runs `act` in the window, then lets the browser finish what that started.
    fn act(
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
    ) {
        cx.update_window(window, |_, window, cx| act(window, cx))
            .expect("act in the window");
        settle(window, cx);
    }

    /// The items of a menu, with `(x)` around the greyed-out ones and `✓ ` before a checked one.
    fn menu(name: &str, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let menus = GlobalState::global(cx).app_menus();
            let menu = menus
                .iter()
                .find(|menu| menu.name.as_ref() == name)
                .unwrap();
            menu.items
                .iter()
                .filter_map(|item| match item {
                    OwnedMenuItem::Action { name, disabled, .. } if *disabled => {
                        Some(format!("({name})"))
                    }
                    OwnedMenuItem::Action { name, checked, .. } if *checked => {
                        Some(format!("✓ {name}"))
                    }
                    OwnedMenuItem::Action { name, .. } => Some(name.clone()),
                    _ => None,
                })
                .collect()
        })
    }

    /// A folder with a subfolder, three images of 4, 2 and 1 bytes, and a file that isn't one.
    fn folder() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Selects")).unwrap();
        fs::write(dir.path().join("a.jpg"), "aaaa").unwrap();
        fs::write(dir.path().join("b.jpg"), "bb").unwrap();
        fs::write(dir.path().join("c.jpg"), "c").unwrap();
        fs::write(dir.path().join("notes.txt"), "not an image").unwrap();
        dir
    }

    /// Saves a small PNG of one color.
    fn png(path: &Path, width: u32, height: u32) {
        RgbaImage::from_pixel(width, height, Rgba([200, 60, 30, 255]))
            .save(path)
            .unwrap();
    }

    /// A folder with a subfolder, two small PNGs, a file that only claims to be a JPEG, and the
    /// cut-down a6700 HIF from core's test fixtures.
    fn photos() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Selects")).unwrap();
        png(&dir.path().join("a.png"), 30, 20);
        png(&dir.path().join("b.png"), 20, 30);
        fs::write(dir.path().join("broken.jpg"), "not a photo").unwrap();
        let hif = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../core/tests/fixtures/a6700.hif"
        );
        fs::copy(hif, dir.path().join("c.hif")).unwrap();
        dir
    }

    #[gpui_kit::test]
    fn browses_and_sorts_a_folder(cx: &mut TestAppContext) {
        let dir = folder();
        let (window, browser) = open_in_details(dir.path(), cx);

        assert_eq!(label("status-summary", window, cx), "1 folder, 3 images");
        assert_eq!(names(&browser, cx), ["Selects", "a.jpg", "b.jpg", "c.jpg"]);

        // Sort by size, largest first, the way the Size header's first click does.
        act(window, cx, |window, cx| {
            let table = browser.read(cx).table.clone();
            table.update(cx, |table, cx| {
                table
                    .delegate_mut()
                    .perform_sort(2, ColumnSort::Descending, window, cx);
            });
        });
        assert_eq!(names(&browser, cx), ["Selects", "a.jpg", "b.jpg", "c.jpg"]);
        act(window, cx, |window, cx| {
            let table = browser.read(cx).table.clone();
            table.update(cx, |table, cx| {
                table
                    .delegate_mut()
                    .perform_sort(2, ColumnSort::Ascending, window, cx);
            });
        });
        assert_eq!(names(&browser, cx), ["Selects", "c.jpg", "b.jpg", "a.jpg"]);

        // Open the folder by double-clicking its row, then go back.
        act(window, cx, |window, cx| {
            window.double_click(("row", 0_usize), cx);
        });
        let location = cx.read(|cx| {
            let state = browser.read(cx).state.read(cx);
            state.location().map(Path::to_path_buf)
        });
        assert_eq!(location, Some(dir.path().join("Selects")));
        assert_eq!(label("status-summary", window, cx), "0 folders, 0 images");

        act(window, cx, |window, cx| window.press("alt-left", cx));
        assert_eq!(label("status-summary", window, cx), "1 folder, 3 images");
        assert_eq!(names(&browser, cx), ["Selects", "c.jpg", "b.jpg", "a.jpg"]);
    }

    #[gpui_kit::test]
    fn selects_with_the_mouse_and_the_keyboard(cx: &mut TestAppContext) {
        let dir = folder();
        let (window, _) = open_in_details(dir.path(), cx);
        // Rows: Selects, a.jpg (4 bytes), b.jpg (2 bytes), c.jpg (1 byte).

        act(window, cx, |window, cx| window.click(("row", 1_usize), cx));
        assert_eq!(
            label("status-selection", window, cx),
            "1 selected (4 bytes)"
        );

        act(window, cx, |window, cx| {
            let control = Modifiers::secondary_key(cx);
            window.click_with_modifiers(("row", 3_usize), control, cx);
        });
        assert_eq!(
            label("status-selection", window, cx),
            "2 selected (5 bytes)"
        );

        // Shift+Up extends from the last clicked row, c.jpg, to b.jpg.
        act(window, cx, |window, cx| window.press("shift-up", cx));
        assert_eq!(
            label("status-selection", window, cx),
            "2 selected (3 bytes)"
        );

        act(window, cx, |window, cx| window.press("ctrl-a", cx));
        assert_eq!(
            label("status-selection", window, cx),
            "4 selected (7 bytes)"
        );

        act(window, cx, |window, cx| window.press("home", cx));
        assert_eq!(label("status-selection", window, cx), "1 selected");

        // Enter opens the selected folder; Backspace goes back up and selects it again.
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(label("status-summary", window, cx), "0 folders, 0 images");
        assert_eq!(label("status-selection", window, cx), "");

        act(window, cx, |window, cx| window.press("backspace", cx));
        assert_eq!(label("status-summary", window, cx), "1 folder, 3 images");
        assert_eq!(label("status-selection", window, cx), "1 selected");

        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(
            label("status-selection", window, cx),
            "1 selected (4 bytes)"
        );
    }

    #[gpui_kit::test]
    fn the_menus_grey_out_what_cannot_run(cx: &mut TestAppContext) {
        let dir = folder();
        let (window, _) = open(dir.path(), cx);

        // Just opened: nowhere to go back or forward to yet.
        assert_eq!(menu("Go", cx)[..3], ["(Back)", "(Forward)", "Up"]);

        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        assert_eq!(menu("Go", cx)[..3], ["Back", "(Forward)", "Up"]);

        act(window, cx, |window, cx| window.press("alt-left", cx));
        assert_eq!(menu("Go", cx)[..3], ["(Back)", "Forward", "Up"]);
        // No photo is open to step through.
        assert_eq!(
            menu("Go", cx)[3..],
            [
                "(Previous Photo)",
                "(Next Photo)",
                "(First Photo)",
                "(Last Photo)"
            ]
        );
    }

    #[gpui_kit::test]
    fn opens_the_settings_and_shortcuts_dialogs(cx: &mut TestAppContext) {
        let dir = folder();
        let (window, _) = open(dir.path(), cx);

        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(OpenSettings), cx);
        });
        act(window, cx, |window, cx| {
            assert!(window.has_active_dialog(cx));
            window.close_dialog(cx);
        });
        act(window, cx, |window, cx| {
            assert!(!window.has_active_dialog(cx));
            window.dispatch_action(Box::new(ShowShortcuts), cx);
        });
        act(window, cx, |window, cx| {
            assert!(window.has_active_dialog(cx))
        });
    }

    #[gpui_kit::test]
    fn shows_hidden_files_when_the_setting_is_on(cx: &mut TestAppContext) {
        let dir = folder();
        fs::write(dir.path().join(".hidden.jpg"), "hidden").unwrap();
        let (window, _) = open(dir.path(), cx);
        assert_eq!(label("status-summary", window, cx), "1 folder, 3 images");

        cx.update(|cx| AppSettings::update(cx, |settings| settings.show_hidden = true));
        cx.run_until_parked();

        assert_eq!(label("status-summary", window, cx), "1 folder, 4 images");
    }

    #[gpui_kit::test]
    fn remembers_the_last_folder(cx: &mut TestAppContext) {
        let dir = folder();
        let (window, _) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });

        let last_folder = cx.read(|cx| AppSettings::get(cx).last_folder.clone());

        assert_eq!(last_folder, Some(dir.path().join("Selects")));
    }

    #[gpui_kit::test]
    fn shows_thumbnails_of_the_folder(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, _) = open(dir.path(), cx);

        assert_eq!(label("status-summary", window, cx), "1 folder, 4 images");
        assert_eq!(tile(0, window, cx), "Selects: Folder");
        assert_eq!(tile(1, window, cx), "a.png: Thumbnail");
        assert_eq!(tile(2, window, cx), "b.png: Thumbnail");
        assert_eq!(
            tile(3, window, cx),
            "broken.jpg: Can't show this image: not a JPEG, PNG, HEIF or ARW image"
        );
        assert_eq!(tile(4, window, cx), "c.hif: Thumbnail");
        // All made, so nothing is left to report.
        assert_eq!(label("status-thumbnails", window, cx), "");
    }

    #[gpui_kit::test]
    fn the_arrow_keys_move_through_the_thumbnails(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c", "d", "e", "f", "g", "h", "i"] {
            png(&dir.path().join(format!("{name}.png")), 8, 8);
        }
        let (window, browser) = open(dir.path(), cx);
        let columns = cx.read(|cx| browser.read(cx).grid.read(cx).layout().columns);
        // The window has room for more than one tile in a row, and fewer than all nine.
        assert!((2..9).contains(&columns), "{columns} to a row");

        act(window, cx, |window, cx| window.click(("tile", 0_usize), cx));
        assert_eq!(focus(&browser, cx), Some(0));
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(focus(&browser, cx), Some(1));
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(focus(&browser, cx), Some(1 + columns));
        act(window, cx, |window, cx| window.press("left", cx));
        assert_eq!(focus(&browser, cx), Some(columns));

        // Shift+End selects from there to the last entry.
        act(window, cx, |window, cx| window.press("shift-end", cx));
        let selected = cx.read(|cx| browser.read(cx).state.read(cx).selection().len());
        assert_eq!(selected, 9 - columns);
    }

    #[gpui_kit::test]
    fn the_hover_highlight_follows_the_pointer(cx: &mut TestAppContext) {
        // Folders alone: a thumbnail made would draw the grid again whatever the pointer does.
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        let (window, browser) = open(dir.path(), cx);
        let grid = cx.read(|cx| browser.read(cx).grid.clone());
        let notified = Rc::new(Cell::new(0));
        let _counting = cx.update(|cx| {
            let notified = notified.clone();
            cx.observe(&grid, move |_, _| notified.set(notified.get() + 1))
        });
        let tile_bounds = |index: usize, cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.find(("tile", index)).bounds()
            })
            .expect("find a tile")
        };
        // Moves the pointer as `window.hover` does, but without drawing the window again after:
        // whether the grid asks to be drawn is what's tested.
        let grid_redraws_after_moving_to = |position: Point<Pixels>, cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, cx| window.render_frame(cx))
                .expect("draw the window");
            let before = notified.get();
            cx.update_window(window, |_, window, cx| {
                let moved = MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                };
                window.dispatch_event(moved.to_platform_input(), cx);
            })
            .expect("move the pointer");
            notified.get() > before
        };
        let (first, second) = (tile_bounds(0, cx), tile_bounds(1, cx));

        assert!(
            grid_redraws_after_moving_to(first.center(), cx),
            "onto a tile"
        );
        assert!(
            grid_redraws_after_moving_to(second.center(), cx),
            "onto the next"
        );
        let below = point(second.center().x, second.bottom() + px(20.));
        assert!(grid_redraws_after_moving_to(below, cx), "off the tiles");
    }

    #[gpui_kit::test]
    fn switching_modes_keeps_the_selection(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        // Entries: Selects, a.png, b.png, broken.jpg, c.hif.
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        act(window, cx, |window, cx| {
            let control = Modifiers::secondary_key(cx);
            window.click_with_modifiers(("tile", 2_usize), control, cx);
        });
        let selection = label("status-selection", window, cx);
        assert!(selection.starts_with("2 selected"), "{selection}");
        assert_eq!(menu("View", cx)[..2], ["✓ Thumbnails", "Details"]);

        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(ShowDetails), cx);
        });

        assert_eq!(label("status-selection", window, cx), selection);
        assert_eq!(menu("View", cx)[..2], ["Thumbnails", "✓ Details"]);
        // The table has the keyboard: Down goes from b.png, the focused entry, to broken.jpg.
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(focus(&browser, cx), Some(3));

        act(window, cx, |window, cx| window.press("ctrl-1", cx));
        let view = cx.read(|cx| browser.read(cx).state.read(cx).view());
        assert_eq!(view, ViewMode::Thumbnails);
        // And the grid has it back: Left goes to b.png.
        act(window, cx, |window, cx| window.press("left", cx));
        assert_eq!(focus(&browser, cx), Some(2));
    }

    #[gpui_kit::test]
    fn frees_thumbnails_beyond_the_memory_budget(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let photos_in = |folder: &str| -> Vec<PathBuf> {
            (1..=3)
                .map(|n| dir.path().join(folder).join(format!("{n}.png")))
                .collect()
        };
        for folder in ["A", "B"] {
            fs::create_dir(dir.path().join(folder)).unwrap();
            for path in photos_in(folder) {
                png(&path, 40, 30);
            }
        }
        let (window, browser) = open(dir.path(), cx);
        let grid = cx.read(|cx| browser.read(cx).grid.clone());
        // Room for three 40x30 thumbnails.
        cx.update(|cx| grid.update(cx, |grid, _| grid.set_memory_budget(3 * 40 * 30 * 4)));
        let thumbnails_of = |folder: &str, cx: &TestAppContext| -> Vec<Option<Arc<RenderImage>>> {
            cx.read(|cx| {
                let grid = grid.read(cx);
                photos_in(folder)
                    .iter()
                    .map(|path| grid.thumbnail_of(path))
                    .collect()
            })
        };
        let on_gpu = |image: &RenderImage, cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, _| window.has_image_atlas_entry(image))
                .expect("read the window's atlas")
        };

        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        let a: Vec<Arc<RenderImage>> = thumbnails_of("A", cx).into_iter().flatten().collect();
        assert_eq!(a.len(), 3, "A's thumbnails");
        assert!(a.iter().all(|image| on_gpu(image, cx)));

        // Out of view, they leave the GPU but stay in memory.
        act(window, cx, |window, cx| window.press("backspace", cx));
        assert!(thumbnails_of("A", cx).iter().all(Option::is_some));
        assert!(a.iter().all(|image| !on_gpu(image, cx)));

        // Going on to B makes three more, which leaves no room for A's.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });

        assert!(thumbnails_of("A", cx).iter().all(Option::is_none));
        let b: Vec<Arc<RenderImage>> = thumbnails_of("B", cx).into_iter().flatten().collect();
        assert_eq!(b.len(), 3, "B's thumbnails");
        assert!(b.iter().all(|image| on_gpu(image, cx)));
    }

    #[gpui_kit::test]
    fn details_mode_frees_the_thumbnails_on_the_gpu(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        let a_png = cx.read(|cx| {
            let grid = browser.read(cx).grid.read(cx);
            grid.thumbnail_of(&dir.path().join("a.png"))
                .expect("a.png's thumbnail")
        });
        let on_gpu = |cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, _| window.has_image_atlas_entry(&a_png))
                .expect("read the window's atlas")
        };
        assert!(on_gpu(cx));

        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(ShowDetails), cx);
        });
        assert!(!on_gpu(cx));

        act(window, cx, |window, cx| window.press("ctrl-1", cx));
        assert!(on_gpu(cx));
    }

    #[gpui_kit::test]
    fn reopening_a_folder_shows_the_thumbnails_kept_on_disk(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Photos");
        fs::create_dir(&folder).unwrap();
        let (a, b) = (folder.join("a.png"), folder.join("b.png"));
        png(&a, 30, 20);
        png(&b, 20, 30);
        let cache = Arc::new(ThumbnailCache::new(
            dir.path().join("thumbnails"),
            DISK_CACHE_LIMIT,
        ));
        init(cx);
        let (first, _) = open_window(&folder, Some(cache.clone()), cx);
        assert_eq!(tile(0, first, cx), "a.png: Thumbnail");
        assert_eq!(fs::read_dir(cache.dir()).unwrap().count(), 2);
        cx.update_window(first, |_, window, _| window.remove_window())
            .expect("close the first window");

        // a.png can't be read now, though it looks unchanged: only its thumbnail on disk can show
        // it. A new window has none in memory, as after a restart.
        damage(&a);
        let (second, browser) = open_window(&folder, Some(cache), cx);

        assert_eq!(tile(0, second, cx), "a.png: Thumbnail");
        assert_eq!(tile(1, second, cx), "b.png: Thumbnail");

        // b.png is replaced with a wider picture: it gets a new thumbnail, not the one kept.
        let modified = fs::metadata(&b).unwrap().modified().unwrap();
        png(&b, 40, 10);
        fs::OpenOptions::new()
            .write(true)
            .open(&b)
            .unwrap()
            .set_modified(modified + Duration::from_secs(60))
            .unwrap();
        act(second, cx, |window, cx| window.press("f5", cx));

        let thumbnail = cx.read(|cx| browser.read(cx).grid.read(cx).thumbnail_of(&b));
        let size = thumbnail.expect("b.png's new thumbnail").size(0);
        assert_eq!((size.width.0, size.height.0), (40, 10));
    }

    #[gpui_kit::test]
    fn shows_the_folder_the_way_it_was_left(cx: &mut TestAppContext) {
        let dir = folder();
        init(cx);
        cx.update(|cx| {
            AppSettings::update(cx, |settings| {
                settings.view = ViewMode::Details;
                settings.sort = SavedSort {
                    by: SortBy::Size,
                    descending: false,
                };
                settings.thumbnail_size = 224;
                settings.tree_width = 320;
            });
        });

        let (_, browser) = open_window(dir.path(), None, cx);

        let (view, tile_size, tree_width) = cx.read(|cx| {
            let browser = browser.read(cx);
            (
                browser.state.read(cx).view(),
                browser.grid.read(cx).tile_size(),
                browser.panes.read(cx).sizes().first().copied(),
            )
        });
        assert_eq!(view, ViewMode::Details);
        // Smallest first: c.jpg is 1 byte, a.jpg 4.
        assert_eq!(names(&browser, cx), ["Selects", "c.jpg", "b.jpg", "a.jpg"]);
        assert_eq!(tile_size, 224.);
        assert_eq!(tree_width, Some(px(320.)));
    }

    #[gpui_kit::test]
    fn remembers_how_the_folder_is_shown(cx: &mut TestAppContext) {
        let dir = folder();
        let (window, browser) = open(dir.path(), cx);

        act(window, cx, |window, cx| window.press("ctrl-2", cx));
        act(window, cx, |window, cx| {
            let table = browser.read(cx).table.clone();
            table.update(cx, |table, cx| {
                table
                    .delegate_mut()
                    .perform_sort(3, ColumnSort::Descending, window, cx);
            });
        });
        // As the slider does when it's let go, and the line between the panes after a drag.
        act(window, cx, |window, cx| {
            let browser = browser.read(cx);
            let (slider, panes) = (browser.size_slider.clone(), browser.panes.clone());
            slider.update(cx, |_, cx| cx.emit(SliderEvent::Release(232.0.into())));
            panes.update(cx, |panes, cx| panes.resize_panel(0, px(300.), window, cx));
        });

        let settings = cx.read(|cx| AppSettings::get(cx).clone());
        assert_eq!(settings.view, ViewMode::Details);
        assert_eq!(
            settings.sort,
            SavedSort {
                by: SortBy::Modified,
                descending: true,
            }
        );
        assert_eq!(settings.thumbnail_size, 232);
        assert_eq!(settings.tree_width, 300);
    }

    #[gpui_kit::test]
    fn fills_in_the_dimensions_and_the_date_taken(cx: &mut TestAppContext) {
        let dir = photos();
        let (_, browser) = open_in_details(dir.path(), cx);

        let details = |name: &str, cx: &TestAppContext| {
            cx.read(|cx| {
                let table = browser.read(cx).table.read(cx);
                table.delegate().details_of(&dir.path().join(name))
            })
        };

        assert_eq!(
            details("a.png", cx),
            Some(Some(ImageInfo {
                width: 30,
                height: 20,
                taken: None,
            }))
        );
        let hif = details("c.hif", cx).flatten().expect("the HIF's details");
        assert_eq!((hif.width, hif.height), (6192, 4128));
        // Read, but nothing to show.
        assert_eq!(details("broken.jpg", cx), Some(None));
        // Folders aren't read.
        assert_eq!(details("Selects", cx), None);
    }

    #[gpui_kit::test]
    fn lists_the_folder_again_when_its_drive_changes(cx: &mut TestAppContext) {
        let dir = folder();
        let (window, browser) = open(dir.path(), cx);
        assert_eq!(label("status-summary", window, cx), "1 folder, 3 images");
        fs::write(dir.path().join("d.jpg"), "d").unwrap();
        let drives_changed = |drives: Vec<PathBuf>, cx: &mut TestAppContext| {
            act(window, cx, |_, cx| {
                let tree = browser.read(cx).tree.clone();
                tree.update(cx, |_, cx| cx.emit(FolderTreeEvent::DrivesChanged(drives)));
            });
        };

        // A card put into another drive changes nothing here.
        drives_changed(vec![PathBuf::from(r"Q:\")], cx);
        assert_eq!(label("status-summary", window, cx), "1 folder, 3 images");

        // The temp folder stands in for the drive.
        drives_changed(vec![dir.path().to_path_buf()], cx);
        assert_eq!(label("status-summary", window, cx), "1 folder, 4 images");
    }

    #[gpui_kit::test]
    fn a_folder_that_could_not_be_read_can_be_tried_again(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let later = dir.path().join("Later");
        let (window, _) = open(&later, cx);
        assert_eq!(
            label("status-summary", window, cx),
            "Can't read this folder"
        );

        fs::create_dir(&later).unwrap();
        fs::write(later.join("a.jpg"), "a").unwrap();
        act(window, cx, |window, cx| window.click("retry", cx));

        assert_eq!(label("status-summary", window, cx), "0 folders, 1 image");
    }

    #[gpui_kit::test]
    fn steps_through_the_photos_of_the_folder(cx: &mut TestAppContext) {
        let dir = photos();
        // Entries: Selects, a.png, b.png, broken.jpg, c.hif.
        let (window, browser) = open(dir.path(), cx);

        act(window, cx, |window, cx| {
            window.double_click(("tile", 2_usize), cx)
        });
        assert!(viewing(&browser, cx));
        assert_eq!(label("viewer-name", window, cx), "b.png");
        assert_eq!(label("viewer-place", window, cx), "2 / 4");
        assert_eq!(label("viewer-dimensions", window, cx), "20 × 30");
        // Fitting never enlarges a photo past its own size.
        assert_eq!(label("viewer-zoom", window, cx), "100%");

        // A file that can't be shown says why, and stepping goes on past it.
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-place", window, cx), "3 / 4");
        assert_eq!(
            label("notice", window, cx),
            "Can't show this photo: not a JPEG, PNG, HEIF or ARW image"
        );
        act(window, cx, |window, cx| window.press("pagedown", cx));
        assert_eq!(label("viewer-name", window, cx), "c.hif");
        assert_eq!(label("viewer-dimensions", window, cx), "6192 × 4128");
        assert!(!shows("notice", window, cx));

        // It stops at either end.
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-place", window, cx), "4 / 4");
        act(window, cx, |window, cx| window.press("home", cx));
        assert_eq!(label("viewer-name", window, cx), "a.png");
        act(window, cx, |window, cx| window.press("left", cx));
        assert_eq!(label("viewer-place", window, cx), "1 / 4");
        act(window, cx, |window, cx| window.press("end", cx));
        assert_eq!(label("viewer-place", window, cx), "4 / 4");
        act(window, cx, |window, cx| window.press("pageup", cx));
        assert_eq!(label("viewer-name", window, cx), "broken.jpg");

        // Esc goes back to the folder, with the last photo seen selected.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!viewing(&browser, cx));
        assert_eq!(focus(&browser, cx), Some(3));
        assert_eq!(
            label("status-selection", window, cx),
            "1 selected (11 bytes)"
        );
    }

    #[gpui_kit::test]
    fn enter_opens_the_focused_photo_and_esc_goes_back_to_details(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open_in_details(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("row", 1_usize), cx));

        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(label("viewer-name", window, cx), "a.png");
        act(window, cx, |window, cx| window.press("right", cx));
        act(window, cx, |window, cx| window.press("escape", cx));

        let view = cx.read(|cx| browser.read(cx).state.read(cx).view());
        assert_eq!(view, ViewMode::Details);
        assert_eq!(focus(&browser, cx), Some(2));
        // The table has the keyboard back: Down goes on from b.png.
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(focus(&browser, cx), Some(3));
    }

    #[gpui_kit::test]
    fn the_browsers_keys_do_nothing_while_a_photo_is_open(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });

        for key in ["backspace", "alt-left", "ctrl-2", "ctrl-a", "enter", "f5"] {
            act(window, cx, |window, cx| window.press(key, cx));
        }

        assert!(viewing(&browser, cx));
        assert_eq!(label("viewer-name", window, cx), "a.png");
        let (location, view) = cx.read(|cx| {
            let state = browser.read(cx).state.read(cx);
            (state.location().map(Path::to_path_buf), state.view())
        });
        assert_eq!(location.as_deref(), Some(dir.path()));
        assert_eq!(view, ViewMode::Thumbnails);
    }

    #[gpui_kit::test]
    fn the_menus_offer_the_viewers_commands_while_a_photo_is_open(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, _) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });

        // On the first photo. Photos move by format from the folder, not from the viewer.
        assert_eq!(
            menu("File", cx),
            [
                "(Open)",
                "Close Photo",
                "(Move Selected Photos by Format…)",
                "(Move All Photos by Format…)",
                "Delete…",
                "Settings…",
                "Exit"
            ]
        );
        assert_eq!(
            menu("View", cx)[..3],
            ["(Thumbnails)", "(Details)", "(Refresh)"]
        );
        assert_eq!(
            menu("Go", cx),
            [
                "(Back)",
                "(Forward)",
                "(Up)",
                "(Previous Photo)",
                "Next Photo",
                "(First Photo)",
                "Last Photo"
            ]
        );

        act(window, cx, |window, cx| window.press("end", cx));
        assert_eq!(
            menu("Go", cx)[3..],
            [
                "Previous Photo",
                "(Next Photo)",
                "First Photo",
                "(Last Photo)"
            ]
        );

        // Back in the folder, with the last photo seen selected.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(
            menu("File", cx)[..5],
            [
                "Open",
                "(Close Photo)",
                "Move Selected Photos by Format…",
                "Move All Photos by Format…",
                "(Delete…)"
            ]
        );
    }

    #[gpui_kit::test]
    fn frees_the_viewers_pictures_on_the_gpu(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        let a_png = viewer_picture(&browser, cx);
        assert_eq!(a_png.size(0).width.0, 30);
        assert!(on_gpu(&a_png, window, cx));

        // The next photo's picture takes its place.
        act(window, cx, |window, cx| window.press("right", cx));
        let b_png = viewer_picture(&browser, cx);
        assert!(on_gpu(&b_png, window, cx));
        assert!(!on_gpu(&a_png, window, cx));

        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!on_gpu(&b_png, window, cx));
    }

    #[gpui_kit::test]
    fn the_last_photo_seen_is_in_view_after_esc(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        for number in 0..40 {
            png(&dir.path().join(format!("{number:02}.png")), 8, 8);
        }
        let (window, browser) = open(dir.path(), cx);
        assert!(!shows(("tile", 39_usize), window, cx));

        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("end", cx));
        act(window, cx, |window, cx| window.press("escape", cx));

        assert_eq!(focus(&browser, cx), Some(39));
        assert!(shows(("tile", 39_usize), window, cx));
    }

    #[gpui_kit::test]
    fn says_when_the_photo_open_is_no_longer_in_the_folder(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 2_usize), cx)
        });
        assert_eq!(label("viewer-name", window, cx), "b.png");

        // The folder is listed again without it, as when its card comes back without it.
        fs::remove_file(dir.path().join("b.png")).unwrap();
        act(window, cx, |_, cx| {
            let tree = browser.read(cx).tree.clone();
            let drive = vec![dir.path().to_path_buf()];
            tree.update(cx, |_, cx| cx.emit(FolderTreeEvent::DrivesChanged(drive)));
        });

        assert_eq!(
            label("notice", window, cx),
            "This photo is no longer in the folder."
        );
        assert_eq!(label("viewer-place", window, cx), "");
        // Stepping goes on from its place.
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "broken.jpg");
        assert_eq!(label("viewer-place", window, cx), "2 / 3");
    }

    #[gpui_kit::test]
    fn shows_the_next_photo_at_once_from_a_picture_made_ahead(cx: &mut TestAppContext) {
        let dir = photos();
        // Entries: Selects, a.png, b.png, broken.jpg, c.hif.
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });

        // Once a.png shows, b.png's size and the picture Fit draws of it are made ahead. That
        // picture has no copy on the GPU until it's drawn.
        assert_eq!(
            loads(&browser, cx),
            [
                "a.png First",
                "a.png Fitted(30)",
                "b.png First",
                "b.png Fitted(30)"
            ]
        );
        assert_eq!(neighbor_names(&browser, cx), ["b.png"]);
        let b_png = neighbors(&browser, cx)[0]
            .1
            .clone()
            .expect("b.png's picture");
        assert!(!on_gpu(&b_png, window, cx));

        // A step shows it at once, before anything else can be made. Nothing is made for it:
        // the next photo is made ahead instead, and a.png is kept for a step back.
        press_now("right", window, cx);
        assert_eq!(viewer_picture(&browser, cx).id, b_png.id);
        assert!(on_gpu(&b_png, window, cx));
        settle(window, cx);
        assert_eq!(loads(&browser, cx)[4..], ["broken.jpg First"]);
        assert_eq!(neighbor_names(&browser, cx), ["broken.jpg", "a.png"]);

        // A moment later, a step on shows at once why broken.jpg can't be shown.
        cx.executor().advance_clock(Duration::from_millis(500));
        press_now("right", window, cx);
        assert_eq!(
            label("notice", window, cx),
            "Can't show this photo: not a JPEG, PNG, HEIF or ARW image"
        );

        // Two steps on, a.png is let go, and c.hif is made ahead. A step back shows b.png at once.
        settle(window, cx);
        assert_eq!(neighbor_names(&browser, cx), ["c.hif", "b.png"]);
        press_now("left", window, cx);
        assert_eq!(viewer_picture(&browser, cx).id, b_png.id);
    }

    #[gpui_kit::test]
    fn a_held_key_decodes_only_the_photo_it_stops_on(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        for number in 0..8 {
            png(&dir.path().join(format!("{number}.png")), 30, 20);
        }
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        assert_eq!(neighbor_names(&browser, cx), ["1.png"]);

        // A held key steps every 30 ms or so, about as fast as a preview decodes: here no time
        // passes between the steps, and what each starts finishes before the next.
        for _ in 0..5 {
            press_now("right", window, cx);
            cx.run_until_parked();
        }

        // 1.png showed at once, made ahead, and 2.png was made ahead while it showed. The steps
        // after came too close together for anything more to be made.
        assert_eq!(label("viewer-name", window, cx), "5.png");
        assert_eq!(
            loads(&browser, cx),
            [
                "0.png First",
                "0.png Fitted(30)",
                "1.png First",
                "1.png Fitted(30)",
                "2.png First",
                "2.png Fitted(30)"
            ]
        );

        // Once the stepping has stopped for 100 ms, the photo it stopped on is made, and then
        // the ones next to it, the next first.
        cx.executor().advance_clock(Duration::from_millis(100));
        settle(window, cx);
        assert_eq!(
            loads(&browser, cx)[6..],
            [
                "5.png First",
                "5.png Fitted(30)",
                "6.png First",
                "6.png Fitted(30)",
                "4.png First",
                "4.png Fitted(30)"
            ]
        );
        assert_eq!(viewer_picture(&browser, cx).size(0).width.0, 30);
    }

    #[gpui_kit::test]
    fn the_mouse_back_and_forward_buttons_step(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, _) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        let at = in_pane((40., 40.), window, cx);

        let steps = [
            (NavigationDirection::Forward, "b.png"),
            (NavigationDirection::Forward, "broken.jpg"),
            (NavigationDirection::Back, "b.png"),
        ];
        for (direction, name) in steps {
            act(window, cx, |window, cx| {
                let button = MouseButton::Navigate(direction);
                let moved = MouseMoveEvent {
                    position: at,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                };
                window.dispatch_event(moved.to_platform_input(), cx);
                window.render_frame(cx);
                let pressed = MouseDownEvent {
                    button,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                };
                window.dispatch_event(pressed.to_platform_input(), cx);
                let released = MouseUpEvent {
                    button,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                };
                window.dispatch_event(released.to_platform_input(), cx);
            });
            assert_eq!(label("viewer-name", window, cx), name);
        }
    }

    #[gpui_kit::test]
    fn f11_shows_the_photo_alone_and_esc_leaves_full_screen_with_it(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        assert!(shows("menu-bar", window, cx));

        // The photo alone: no menu bar, toolbar or status bar.
        act(window, cx, |window, cx| window.press("f11", cx));
        assert!(full_screen(window, cx));
        assert!(!shows("menu-bar", window, cx));
        assert!(!shows("viewer-close", window, cx));
        assert!(!shows("viewer-name", window, cx));
        // The keys work as before.
        act(window, cx, |window, cx| window.press("right", cx));
        let photo = cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).state().path().to_path_buf()
        });
        assert_eq!(photo, dir.path().join("b.png"));

        // F11 again puts it back in the window, and so does the toolbar's button.
        act(window, cx, |window, cx| window.press("f11", cx));
        assert!(!full_screen(window, cx));
        assert!(shows("viewer-close", window, cx));
        assert!(shows("menu-bar", window, cx));
        act(window, cx, |window, cx| {
            window.click("viewer-full-screen", cx)
        });
        assert!(full_screen(window, cx));

        // Esc leaves full screen along with the photo.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!viewing(&browser, cx));
        assert!(!full_screen(window, cx));
        assert!(shows("menu-bar", window, cx));
        assert_eq!(focus(&browser, cx), Some(2));
    }

    #[gpui_kit::test]
    fn zooms_with_the_keys_the_toolbar_and_the_menus(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_large_photo(cx);
        let fit = zoom(&browser, cx);
        let zoom_items = |cx: &TestAppContext| menu("View", cx)[3..7].to_vec();
        assert_eq!(
            zoom_items(cx),
            ["Zoom In", "(Zoom Out)", "✓ Fit to Window", "100%"]
        );

        // Zoom In goes to the next level past Fit, and Zoom Out back to Fit.
        act(window, cx, |window, cx| window.press("ctrl-=", cx));
        assert_eq!(zoom(&browser, cx), 0.5);
        assert_eq!(label("viewer-zoom", window, cx), "50%");
        assert_eq!(
            zoom_items(cx),
            ["Zoom In", "Zoom Out", "Fit to Window", "100%"]
        );
        act(window, cx, |window, cx| window.press("-", cx));
        assert_eq!(zoom(&browser, cx), fit);

        act(window, cx, |window, cx| window.press("ctrl-alt-0", cx));
        assert_eq!(zoom(&browser, cx), 1.0);
        assert_eq!(
            zoom_items(cx),
            ["Zoom In", "Zoom Out", "Fit to Window", "✓ 100%"]
        );
        act(window, cx, |window, cx| window.press("+", cx));
        assert_eq!(zoom(&browser, cx), 1.5);
        act(window, cx, |window, cx| window.press("ctrl-0", cx));
        assert_eq!(zoom(&browser, cx), fit);

        // The toolbar's buttons do the same, and leave the keyboard with the viewer.
        act(window, cx, |window, cx| window.click("viewer-zoom-in", cx));
        assert_eq!(zoom(&browser, cx), 0.5);
        act(window, cx, |window, cx| {
            window.click("viewer-actual-size", cx)
        });
        assert_eq!(zoom(&browser, cx), 1.0);
        act(window, cx, |window, cx| window.click("viewer-fit", cx));
        assert_eq!(zoom(&browser, cx), fit);
        act(window, cx, |window, cx| window.press("ctrl-=", cx));
        assert_eq!(zoom(&browser, cx), 0.5);
    }

    #[gpui_kit::test]
    fn zooms_around_the_pointer_and_pans_within_the_photo(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_large_photo(cx);
        let fit = zoom(&browser, cx);
        let spot = (120., 90.);
        let at = in_pane(spot, window, cx);

        // A notch of the wheel zooms in by a quarter, the photo pixel under the pointer staying
        // under it. Across, the photo is still narrower than the pane, so it stays in the middle.
        let under = pixel_under(&browser, spot, cx);
        scroll_at(at, ScrollDelta::Lines(point(0., 3.)), window, cx);
        assert!((zoom(&browser, cx) - fit * 1.25).abs() < 1e-6);
        let (left, _, width, _) = photo_bounds(&browser, cx);
        assert!(width < 500.);
        assert!((left * 2. + width - 500.).abs() < 1e-3);
        assert!((pixel_under(&browser, spot, cx).1 - under.1).abs() < 1e-3);

        // At 100%, the 1800 by 1200 photo is 900 by 600 logical pixels, and the pane 500 wide.
        // Dragging moves it with the pointer...
        act(window, cx, |window, cx| window.press("ctrl-0", cx));
        act(window, cx, |window, cx| window.press("ctrl-alt-0", cx));
        let (left, top, width, height) = photo_bounds(&browser, cx);
        assert_eq!((width, height), (900., 600.));
        act(window, cx, |window, cx| {
            window.drag(at, at - point(px(40.), px(30.)), cx);
        });
        let moved = photo_bounds(&browser, cx);
        assert!(close_to((moved.0, moved.1), (left - 40., top - 30.)));
        // ...as far as its edges: its top left corner stops at the pane's.
        act(window, cx, |window, cx| {
            window.drag(at, at + point(px(2000.), px(2000.)), cx);
        });
        let stopped = photo_bounds(&browser, cx);
        assert!(close_to((stopped.0, stopped.1), (0., 0.)));

        // Two fingers on a touchpad pan too.
        scroll_at(
            at,
            ScrollDelta::Pixels(point(px(-25.), px(-15.))),
            window,
            cx,
        );
        let panned = photo_bounds(&browser, cx);
        assert!(close_to((panned.0, panned.1), (-25., -15.)));

        // A pinch zooms around the pointer.
        let under = pixel_under(&browser, spot, cx);
        pinch_at(at, 0.5, window, cx);
        assert!((zoom(&browser, cx) - 1.5).abs() < 1e-6);
        assert!(close_to(pixel_under(&browser, spot, cx), under));

        // A double-click switches to Fit, and another back to 100% at its point.
        let double_click = ClickOptions::new()
            .with_count(2)
            .with_offset(point(px(spot.0), px(spot.1)));
        act(window, cx, |window, cx| {
            window.click_with_options("viewer-picture", double_click, cx);
        });
        assert_eq!(zoom(&browser, cx), fit);
        let under = pixel_under(&browser, spot, cx);
        act(window, cx, |window, cx| {
            window.click_with_options("viewer-picture", double_click, cx);
        });
        assert_eq!(zoom(&browser, cx), 1.0);
        assert!(close_to(pixel_under(&browser, spot, cx), under));
    }

    #[gpui_kit::test]
    fn makes_the_full_picture_only_once_zoomed_in(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_large_photo(cx);
        let pictures = |cx: &TestAppContext| {
            cx.read(|cx| {
                let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
                viewer.read(cx).pictures()
            })
        };
        let drawn_side = |cx: &TestAppContext| {
            let size = viewer_picture(&browser, cx).size(0);
            size.width.0.max(size.height.0)
        };
        // Fitted, a PNG has only the picture made to fit.
        let fitted = pictures(cx).fitted.expect("the fitted picture");
        assert!(fitted < 900, "{fitted}");
        assert_eq!(pictures(cx).full, None);

        // At 50% the full picture is drawn as it is, and has a copy on the GPU.
        act(window, cx, |window, cx| window.press("ctrl-=", cx));
        assert_eq!(pictures(cx).full, Some(1800));
        assert_eq!(drawn_side(cx), 1800);
        let full = viewer_picture(&browser, cx);
        assert!(on_gpu(&full, window, cx));

        // Back at Fit, it goes.
        act(window, cx, |window, cx| window.press("ctrl-0", cx));
        assert_eq!(pictures(cx).full, None);
        assert!(!on_gpu(&full, window, cx));

        // Zoomed in less, the full picture is made, but would shimmer at that size: the fitted
        // one stands in, soft...
        let at = in_pane((100., 80.), window, cx);
        scroll_at(at, ScrollDelta::Lines(point(0., 1.)), window, cx);
        let zoomed = zoom(&browser, cx);
        assert!(zoomed < 0.5, "{zoomed}");
        assert_eq!(pictures(cx).full, Some(1800));
        assert_eq!(pictures(cx).scaled, None);
        assert_eq!(drawn_side(cx), i32::try_from(fitted).unwrap());

        // ...until the zoom keeps still, and a copy of the full picture is made at its size.
        cx.executor().advance_clock(Duration::from_millis(200));
        settle(window, cx);
        let scaled = pictures(cx).scaled.expect("a copy at the zoom");
        assert_eq!(f64::from(scaled), (1800. * zoomed).round());
        assert_eq!(drawn_side(cx), i32::try_from(scaled).unwrap());
    }

    /// Saves a small JPEG of one color.
    fn jpeg(path: &Path, width: u32, height: u32) {
        RgbImage::from_pixel(width, height, Rgb([30, 60, 200]))
            .save(path)
            .unwrap();
    }

    /// A folder with a subfolder, an a6700 shot as a RAW+HEIF pair, the cut-down fixtures, and a
    /// PNG of another name.
    fn pair() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Selects")).unwrap();
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/fixtures");
        fs::copy(
            format!("{fixtures}/a6700.arw"),
            dir.path().join("DSC00001.ARW"),
        )
        .unwrap();
        fs::copy(
            format!("{fixtures}/a6700.hif"),
            dir.path().join("DSC00001.HIF"),
        )
        .unwrap();
        png(&dir.path().join("DSC00002.png"), 30, 20);
        dir
    }

    /// Opens the viewer with Formats Side by Side on, as it was left, on the photo at `tile` of a
    /// browser on `start`, `window_size` logical pixels in size.
    fn open_side_by_side(
        start: &Path,
        tile: usize,
        window_size: Size<Pixels>,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.side_by_side = true));
        let (window, browser) = open_window_sized(start, None, window_size, cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", tile), cx)
        });
        (window, browser)
    }

    /// The photos the viewer shows, in the order of their cells: each one's file name, the longer
    /// side of its full picture if it has one, and the picture it draws.
    fn shown(
        browser: &Entity<Browser>,
        cx: &TestAppContext,
    ) -> Vec<(String, Option<u32>, Option<Arc<RenderImage>>)> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer
                .read(cx)
                .shown()
                .into_iter()
                .map(|(name, have, picture)| (name, have.full, picture))
                .collect()
        })
    }

    /// The names in the corners of the viewer's cells: none for a photo shown alone.
    fn cell_names(window: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            (0_usize..)
                .map_while(|at| window.try_find(("viewer-cell", at)))
                .map(|cell| cell.label().unwrap_or_default().to_owned())
                .collect()
        })
        .expect("read the cells")
    }

    /// What a cell of the viewer says in place of its photo, if anything.
    fn cell_notice(at: usize, window: AnyWindowHandle, cx: &mut TestAppContext) -> Option<String> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window
                .within(("viewer-cell", at))
                .try_find("notice")
                .and_then(|notice| notice.label().map(str::to_owned))
        })
        .expect("read a cell")
    }

    /// The viewer's cells in its pane, each as its left, top, width and height.
    fn cells(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<(f64, f64, f64, f64)> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            let cells = viewer.read(cx).state().cells();
            cells
                .into_iter()
                .map(|cell| (cell.left, cell.top, cell.width, cell.height))
                .collect()
        })
    }

    /// Where a photo shown is drawn in its cell: its left, top, width and height.
    fn bounds_in_cell(
        browser: &Entity<Browser>,
        path: &Path,
        cx: &TestAppContext,
    ) -> (f64, f64, f64, f64) {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            let bounds = viewer
                .read(cx)
                .state()
                .bounds_of(path)
                .expect("the photo placed");
            (bounds.left, bounds.top, bounds.width, bounds.height)
        })
    }

    #[gpui_kit::test]
    fn shows_the_formats_of_a_photo_side_by_side_and_steps_by_name(cx: &mut TestAppContext) {
        let dir = pair();
        // Entries: Selects, DSC00001.ARW, DSC00001.HIF, DSC00002.png.
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 2_usize), cx)
        });
        assert_eq!(label("viewer-name", window, cx), "DSC00001.HIF");
        assert_eq!(label("viewer-place", window, cx), "2 / 3");
        assert!(cell_names(window, cx).is_empty());

        // S shows the HIF with the ARW of the same name, in the folder's order, and the place
        // counts names.
        act(window, cx, |window, cx| window.press("s", cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);
        assert_eq!(
            label("viewer-name", window, cx),
            "DSC00001.ARW, DSC00001.HIF"
        );
        assert_eq!(label("viewer-place", window, cx), "1 / 2");
        // The zoom follows the HIF, the photo open.
        assert_eq!(label("viewer-dimensions", window, cx), "6192 × 4128");
        let view = menu("View", cx);
        assert!(
            view.contains(&"✓ Formats Side by Side".to_owned()),
            "{view:?}"
        );
        assert!(cx.read(|cx| AppSettings::get(cx).side_by_side));

        // Each is drawn in a half of the pane, with a copy on the GPU.
        let halves = cells(&browser, cx);
        assert_eq!(halves.len(), 2);
        assert!(halves[0].0 + halves[0].2 < halves[1].0);
        assert_eq!((halves[0].1, halves[0].2), (halves[1].1, halves[1].2));
        let pair: Vec<Arc<RenderImage>> = shown(&browser, cx)
            .into_iter()
            .map(|(name, _, picture)| picture.unwrap_or_else(|| panic!("{name}'s picture")))
            .collect();
        for picture in &pair {
            assert!(on_gpu(picture, window, cx));
        }

        // Right goes to the next name, a photo alone, and the pair's pictures leave the GPU.
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");
        assert_eq!(label("viewer-place", window, cx), "2 / 2");
        assert!(cell_names(window, cx).is_empty());
        for picture in &pair {
            assert!(!on_gpu(picture, window, cx));
        }

        // Left comes back to the pair, at once from what was kept of it, opening its first photo:
        // the zoom follows the ARW, whose largest picture is the fixture's preview.
        press_now("left", window, cx);
        let back: Vec<_> = shown(&browser, cx)
            .into_iter()
            .map(|(_, _, picture)| picture.map(|picture| picture.id))
            .collect();
        assert_eq!(
            back,
            pair.iter()
                .map(|picture| Some(picture.id))
                .collect::<Vec<_>>()
        );
        settle(window, cx);
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);
        assert_eq!(label("viewer-dimensions", window, cx), "1616 × 1080");

        // Esc goes back to the folder with the ARW selected, and the next photo opened shows
        // side by side too.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(focus(&browser, cx), Some(1));
        for picture in &pair {
            assert!(!on_gpu(picture, window, cx));
        }
        act(window, cx, |window, cx| {
            window.double_click(("tile", 2_usize), cx)
        });
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);

        // S again shows the photo open alone, and the place counts photos again.
        act(window, cx, |window, cx| {
            window.click("viewer-side-by-side", cx)
        });
        assert!(cell_names(window, cx).is_empty());
        assert_eq!(label("viewer-name", window, cx), "DSC00001.HIF");
        assert_eq!(label("viewer-place", window, cx), "2 / 3");
        assert!(!cx.read(|cx| AppSettings::get(cx).side_by_side));
        // The keyboard stays with the viewer.
        act(window, cx, |window, cx| window.press("s", cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);
    }

    #[gpui_kit::test]
    fn zooms_and_pans_the_formats_of_a_photo_together(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        png(&dir.path().join("large.png"), 1800, 1200);
        jpeg(&dir.path().join("large.jpg"), 900, 600);
        // Entries: large.jpg, large.png. The PNG is opened, in two cells about 500 by 250.
        let (window, browser) = open_side_by_side(dir.path(), 1, size(px(1000.), px(350.)), cx);
        assert_eq!(cell_names(window, cx), ["large.jpg", "large.png"]);
        assert_eq!(label("viewer-dimensions", window, cx), "1800 × 1200");
        let (jpg, png) = (dir.path().join("large.jpg"), dir.path().join("large.png"));
        // The JPEG, half the PNG's size, takes the same place in its cell.
        let same_place = |cx: &TestAppContext| {
            let (a, b) = (
                bounds_in_cell(&browser, &jpg, cx),
                bounds_in_cell(&browser, &png, cx),
            );
            close_to((a.0, a.1), (b.0, b.1)) && close_to((a.2, a.3), (b.2, b.3))
        };
        assert!(same_place(cx));

        // At 50% of the PNG, the JPEG is at 100%: each is drawn from its full picture.
        act(window, cx, |window, cx| window.press("ctrl-=", cx));
        assert_eq!(zoom(&browser, cx), 0.5);
        let full: Vec<Option<u32>> = shown(&browser, cx)
            .into_iter()
            .map(|(_, full, _)| full)
            .collect();
        assert_eq!(full, [Some(900), Some(1800)]);
        assert!(same_place(cx));

        // Dragging in either cell moves both photos.
        let cell = cells(&browser, cx)[1];
        let spot = (cell.0 as f32 + 200., cell.1 as f32 + 100.);
        let at = in_pane(spot, window, cx);
        let before = photo_bounds(&browser, cx);
        act(window, cx, |window, cx| {
            window.drag(at, at - point(px(0.), px(10.)), cx);
        });
        let dragged = photo_bounds(&browser, cx);
        assert!(close_to((dragged.0, dragged.1), (before.0, before.1 - 10.)));
        assert!(same_place(cx));

        // The wheel over the second cell zooms around the same point of each.
        let local = (spot.0 - cell.0 as f32, spot.1 - cell.1 as f32);
        let under = pixel_under(&browser, local, cx);
        scroll_at(at, ScrollDelta::Lines(point(0., 3.)), window, cx);
        assert!((zoom(&browser, cx) - 0.625).abs() < 1e-6);
        assert!(close_to(pixel_under(&browser, local, cx), under));
        assert!(same_place(cx));

        // Back at Fit, the full pictures go.
        act(window, cx, |window, cx| window.press("ctrl-0", cx));
        let full: Vec<Option<u32>> = shown(&browser, cx)
            .into_iter()
            .map(|(_, full, _)| full)
            .collect();
        assert_eq!(full, [None, None]);
    }

    #[gpui_kit::test]
    fn a_cell_says_why_its_photo_cannot_be_shown(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.jpg"), "not a photo").unwrap();
        png(&dir.path().join("a.png"), 30, 20);
        // Entries: a.jpg, a.png. The JPEG that isn't one is opened.
        let (window, browser) = open_side_by_side(dir.path(), 0, size(px(1000.), px(700.)), cx);

        assert_eq!(cell_names(window, cx), ["a.jpg", "a.png"]);
        assert_eq!(
            cell_notice(0, window, cx).as_deref(),
            Some("Can't show this photo: not a JPEG, PNG, HEIF or ARW image")
        );
        assert_eq!(cell_notice(1, window, cx), None);
        // The PNG has a size, so the zoom follows it.
        assert_eq!(label("viewer-dimensions", window, cx), "30 × 20");
        assert_eq!(label("viewer-zoom", window, cx), "100%");
        let photos = shown(&browser, cx);
        assert!(photos[0].2.is_none());
        assert!(photos[1].2.is_some());

        // Alone, the JPEG says why over the whole pane.
        act(window, cx, |window, cx| window.press("s", cx));
        assert_eq!(
            label("notice", window, cx),
            "Can't show this photo: not a JPEG, PNG, HEIF or ARW image"
        );
        assert_eq!(label("viewer-dimensions", window, cx), "");
    }

    /// Opens the viewer on the photo at `tile` of a browser on `start`, side by side if
    /// `side_by_side`, putting deleted photos in `bin`.
    fn open_deleting(
        start: &Path,
        bin: &Arc<TestBin>,
        side_by_side: bool,
        tile: usize,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.side_by_side = side_by_side));
        let window_size = size(px(1000.), px(700.));
        let (window, browser) = open_window_with(start, None, bin.clone(), window_size, cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", tile), cx)
        });
        (window, browser)
    }

    fn dialog_open(window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
            .expect("read the window")
    }

    /// Whether the Delete dialog has the photo it lists at `at` ticked.
    fn ticked(at: usize, window: AnyWindowHandle, cx: &mut TestAppContext) -> Option<bool> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(("delete-file", at)).checked()
        })
        .expect("read the dialog")
    }

    /// Presses Delete, then `key` in the dialog that opens.
    fn delete_and_press(key: &str, window: AnyWindowHandle, cx: &mut TestAppContext) {
        act(window, cx, |window, cx| window.press("delete", cx));
        assert!(dialog_open(window, cx), "Delete asks first");
        act(window, cx, |window, cx| window.press(key, cx));
    }

    #[gpui_kit::test]
    fn deleting_a_photo_shows_the_next_and_closes_after_the_last(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Selects")).unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            png(&dir.path().join(name), 30, 20);
        }
        let bin = TestBin::new();
        // Entries: Selects, a.png, b.png, c.png. The middle photo is opened.
        let (window, browser) = open_deleting(dir.path(), &bin, false, 2, cx);

        act(window, cx, |window, cx| window.press("delete", cx));
        assert_eq!(
            label("delete-question", window, cx),
            "Move b.png to the Recycle Bin?"
        );
        assert_eq!(
            label("delete-note", window, cx),
            "You can restore it from the Recycle Bin."
        );
        act(window, cx, |window, cx| window.press("enter", cx));

        // It's in the Recycle Bin, and the photo that took its place shows, selected.
        assert!(!dialog_open(window, cx));
        assert_eq!(bin.recycled(), ["b.png"]);
        assert_eq!(names(&browser, cx), ["Selects", "a.png", "c.png"]);
        assert_eq!(label("viewer-name", window, cx), "c.png");
        assert_eq!(label("viewer-place", window, cx), "2 / 2");
        assert_eq!(focus(&browser, cx), Some(2));

        // Past the last photo, the one before it shows.
        delete_and_press("enter", window, cx);
        assert_eq!(label("viewer-name", window, cx), "a.png");
        assert_eq!(label("viewer-place", window, cx), "1 / 1");

        // With no photo left, the folder shows again.
        delete_and_press("enter", window, cx);
        assert!(!viewing(&browser, cx));
        assert_eq!(names(&browser, cx), ["Selects"]);
        assert_eq!(bin.recycled(), ["a.png", "b.png", "c.png"]);
        assert_eq!(label("status-summary", window, cx), "1 folder, 0 images");
    }

    #[gpui_kit::test]
    fn esc_keeps_the_photo_and_the_keyboard_with_the_viewer(cx: &mut TestAppContext) {
        let dir = photos();
        let bin = TestBin::new();
        // Entries: Selects, a.png, b.png, broken.jpg, c.hif.
        let (window, browser) = open_deleting(dir.path(), &bin, false, 1, cx);

        delete_and_press("escape", window, cx);

        // Esc closed the dialog, not the photo.
        assert!(!dialog_open(window, cx));
        assert!(viewing(&browser, cx));
        assert!(dir.path().join("a.png").exists());
        assert!(bin.recycled().is_empty());
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "b.png");
    }

    #[gpui_kit::test]
    fn side_by_side_deletes_the_formats_ticked(cx: &mut TestAppContext) {
        let dir = pair();
        let bin = TestBin::new();
        // Entries: Selects, DSC00001.ARW, DSC00001.HIF, DSC00002.png. The HIF is opened.
        let (window, browser) = open_deleting(dir.path(), &bin, true, 2, cx);
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);

        // Both formats are offered, ticked.
        act(window, cx, |window, cx| window.press("delete", cx));
        assert_eq!(
            label("delete-question", window, cx),
            "Move these photos to the Recycle Bin?"
        );
        assert_eq!(ticked(0, window, cx), Some(true));
        assert_eq!(ticked(1, window, cx), Some(true));

        // With nothing ticked, there's nothing to delete, and Enter does nothing.
        for at in [0_usize, 1] {
            act(window, cx, |window, cx| {
                window.click(("delete-file", at), cx)
            });
        }
        assert_eq!(ticked(1, window, cx), Some(false));
        let confirm = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.find("delete-confirm").disabled()
            })
            .expect("read the dialog");
        assert_eq!(confirm, Some(true));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(dialog_open(window, cx));

        // The ARW ticked again goes; the HIF is kept, and shows alone.
        act(window, cx, |window, cx| {
            window.click(("delete-file", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(bin.recycled(), ["DSC00001.ARW"]);
        assert!(cell_names(window, cx).is_empty());
        assert_eq!(label("viewer-name", window, cx), "DSC00001.HIF");
        assert_eq!(label("viewer-place", window, cx), "1 / 2");

        // The last format of the name goes too, and the next name shows.
        act(window, cx, |window, cx| window.press("delete", cx));
        assert_eq!(
            label("delete-question", window, cx),
            "Move DSC00001.HIF to the Recycle Bin?"
        );
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");
        assert_eq!(names(&browser, cx), ["Selects", "DSC00002.png"]);
    }

    #[gpui_kit::test]
    fn a_cells_button_deletes_the_format_in_it(cx: &mut TestAppContext) {
        let dir = pair();
        let bin = TestBin::new();
        // Entries: Selects, DSC00001.ARW, DSC00001.HIF, DSC00002.png. The HIF is opened.
        let (window, browser) = open_deleting(dir.path(), &bin, true, 2, cx);
        let fitted = zoom(&browser, cx);

        // Pressed twice, the button asks once, and the presses stay with it: on the pane, a
        // double-click would zoom to 100%.
        act(window, cx, |window, cx| {
            window.double_click(("viewer-cell-delete", 1_usize), cx)
        });
        assert_eq!(
            label("delete-question", window, cx),
            "Move DSC00001.HIF to the Recycle Bin?"
        );
        assert_eq!(zoom(&browser, cx), fitted);

        act(window, cx, |window, cx| window.click("delete-confirm", cx));
        // The ARW, the other of its name, takes the place of the HIF, and is selected.
        assert_eq!(bin.recycled(), ["DSC00001.HIF"]);
        assert!(cell_names(window, cx).is_empty());
        assert_eq!(label("viewer-name", window, cx), "DSC00001.ARW");
        assert_eq!(focus(&browser, cx), Some(1));
    }

    #[gpui_kit::test]
    fn without_a_recycle_bin_a_photo_is_deleted_for_good_once_confirmed(cx: &mut TestAppContext) {
        let dir = photos();
        let bin = TestBin::new();
        bin.without_recycle_bin();
        // Entries: Selects, a.png, b.png, broken.jpg, c.hif.
        let (window, _) = open_deleting(dir.path(), &bin, false, 1, cx);

        act(window, cx, |window, cx| window.press("delete", cx));
        assert_eq!(
            label("delete-question", window, cx),
            "Delete a.png permanently?"
        );
        assert_eq!(
            label("delete-note", window, cx),
            "This drive has no Recycle Bin, so it can't be restored."
        );
        assert_eq!(label("delete-confirm", window, cx), "Delete Permanently");
        act(window, cx, |window, cx| window.press("enter", cx));

        assert!(!dir.path().join("a.png").exists());
        assert!(bin.recycled().is_empty());
        assert_eq!(label("viewer-name", window, cx), "b.png");
    }

    #[gpui_kit::test]
    fn a_photo_windows_wont_recycle_is_offered_for_deleting_for_good(cx: &mut TestAppContext) {
        let dir = photos();
        let bin = TestBin::new();
        bin.refuse(&dir.path().join("a.png"));
        // Entries: Selects, a.png, b.png, broken.jpg, c.hif.
        let (window, _) = open_deleting(dir.path(), &bin, false, 1, cx);

        // Windows wouldn't take it: it stays, and the dialog asks again.
        delete_and_press("enter", window, cx);
        assert!(dialog_open(window, cx));
        assert_eq!(
            label("delete-question", window, cx),
            "Delete a.png permanently?"
        );
        assert_eq!(
            label("delete-note", window, cx),
            "Windows can't put it in the Recycle Bin, so it can't be restored."
        );
        assert_eq!(label("viewer-name", window, cx), "a.png");

        // Esc keeps it.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));
        assert!(dir.path().join("a.png").exists());
        assert_eq!(label("viewer-name", window, cx), "a.png");

        // Asked again, it goes for good.
        delete_and_press("enter", window, cx);
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(!dir.path().join("a.png").exists());
        assert!(bin.recycled().is_empty());
        assert_eq!(label("viewer-name", window, cx), "b.png");
    }

    #[gpui_kit::test]
    fn a_photo_that_cannot_be_deleted_stays_and_a_notification_says_why(cx: &mut TestAppContext) {
        let dir = photos();
        let bin = TestBin::new();
        bin.fail(&dir.path().join("a.png"), "another program is using it");
        // Entries: Selects, a.png, b.png, broken.jpg, c.hif.
        let (window, browser) = open_deleting(dir.path(), &bin, false, 1, cx);

        delete_and_press("enter", window, cx);

        assert_eq!(
            label("delete-failure", window, cx),
            "Another program is using it"
        );
        assert_eq!(label("viewer-name", window, cx), "a.png");
        assert_eq!(names(&browser, cx)[1], "a.png");
    }

    #[gpui_kit::test]
    fn delete_asks_in_full_screen_too(cx: &mut TestAppContext) {
        let dir = photos();
        let bin = TestBin::new();
        let (window, browser) = open_deleting(dir.path(), &bin, false, 1, cx);
        act(window, cx, |window, cx| window.press("f11", cx));
        assert!(full_screen(window, cx));

        // Esc closes the dialog, not the photo, which stays full screen.
        delete_and_press("escape", window, cx);
        assert!(!dialog_open(window, cx));
        assert!(viewing(&browser, cx));
        assert!(full_screen(window, cx));
    }

    /// A card's folder of photos to move by format: a RAW+HEIF pair, a RAW alone, two JPEGs and a
    /// subfolder. Each photo holds its own name, as moving doesn't read it.
    fn shoot() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Selects")).unwrap();
        for name in [
            "DSC00001.ARW",
            "DSC00001.HIF",
            "DSC00002.ARW",
            "IMG_0001.JPG",
            "IMG_0002.JPG",
        ] {
            fs::write(dir.path().join(name), name).unwrap();
        }
        dir
    }

    /// A folder of `shoot` with a folder `ARW` in it, holding a file called `name`, `older`.
    fn shoot_with_arw(name: &str) -> TempDir {
        let dir = shoot();
        let arw = dir.path().join("ARW");
        fs::create_dir(&arw).unwrap();
        fs::write(arw.join(name), "older").unwrap();
        dir
    }

    /// The names of the files in `folder` on disk, in alphabetical order.
    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// What an element says, read the way assistive technology reads it, as [`label`] does for
    /// an id of any kind.
    fn says(id: impl Into<ElementId>, window: AnyWindowHandle, cx: &mut TestAppContext) -> String {
        let id = id.into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).label().unwrap_or_default().to_owned()
        })
        .expect("read the window")
    }

    fn disabled(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).disabled() == Some(true)
        })
        .expect("read the window")
    }

    /// Opens Move by Format on all the photos of `start`, putting the files they replace in
    /// `bin`.
    fn open_moving(
        start: &Path,
        bin: &Arc<TestBin>,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        init(cx);
        let window_size = size(px(1000.), px(700.));
        let (window, browser) = open_window_with(start, None, bin.clone(), window_size, cx);
        act(window, cx, |window, cx| window.press("ctrl-shift-m", cx));
        assert!(dialog_open(window, cx), "Ctrl+Shift+M opens Move by Format");
        (window, browser)
    }

    #[gpui_kit::test]
    fn moves_the_folders_photos_into_a_folder_for_each_format(cx: &mut TestAppContext) {
        let dir = shoot();
        let folder = |name: &str| dir.path().join(name);
        let (window, browser) = open_moving(dir.path(), &TestBin::new(), cx);

        assert_eq!(says("move-title", window, cx), "Move All Photos by Format");
        // A row for each format, each going to a folder in this one named after its extension.
        for (row, name) in ["ARW", "HIF", "JPG"].into_iter().enumerate() {
            assert_eq!(
                says(("move-hint", row), window, cx),
                format!("{} (a new folder)", folder(name).display())
            );
        }
        // The JPEGs stay.
        act(window, cx, |window, cx| {
            window.click(("move-include", 2_usize), cx)
        });
        assert_eq!(
            says(("move-hint", 2_usize), window, cx),
            "Stay where they are"
        );
        assert_eq!(says("move-start", window, cx), "Move 3 photos");

        act(window, cx, |window, cx| window.click("move-start", cx));

        assert_eq!(says("move-summary", window, cx), "Moved all 3 photos.");
        assert_eq!(
            says(("move-report", 0_usize), window, cx),
            format!("{}: 2 moved", folder("ARW").display())
        );
        assert_eq!(names_in(&folder("ARW")), ["DSC00001.ARW", "DSC00002.ARW"]);
        assert_eq!(names_in(&folder("HIF")), ["DSC00001.HIF"]);
        // Listed again: the folders made are there, with the photos that stayed.
        assert_eq!(
            names(&browser, cx),
            ["ARW", "HIF", "Selects", "IMG_0001.JPG", "IMG_0002.JPG"]
        );
        act(window, cx, |window, cx| window.click("move-close", cx));
        assert!(!dialog_open(window, cx));
        // Where each format went is kept for next time.
        let kept = cx.read(|cx| AppSettings::get(cx).move_by_format.destinations.clone());
        assert_eq!(kept.get("arw").map(String::as_str), Some("ARW"));
        assert_eq!(kept.get("jpeg"), None);
    }

    #[gpui_kit::test]
    fn moves_the_photos_selected_and_those_that_stay_stay_selected(cx: &mut TestAppContext) {
        let dir = shoot_with_arw("DSC00002.ARW");
        let arw = dir.path().join("ARW");
        // Entries: ARW, Selects, DSC00001.ARW, DSC00001.HIF, DSC00002.ARW, IMG_0001.JPG,
        // IMG_0002.JPG. The folder Selects and the two RAWs are selected.
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        for tile in [2_usize, 4] {
            act(window, cx, |window, cx| {
                let control = Modifiers::secondary_key(cx);
                window.click_with_modifiers(("tile", tile), control, cx);
            });
        }

        act(window, cx, |window, cx| window.press("ctrl-m", cx));

        assert_eq!(
            says("move-title", window, cx),
            "Move Selected Photos by Format"
        );
        let description = says("move-description", window, cx);
        assert!(
            description.starts_with("Moves the 2 photos selected in"),
            "{description}"
        );
        assert!(
            description.contains("The folder selected stays where it is."),
            "{description}"
        );
        // Only the RAWs are offered, going to the folder that's there.
        assert_eq!(
            says(("move-hint", 0_usize), window, cx),
            arw.display().to_string()
        );
        assert!(!shows(("move-hint", 1_usize), window, cx));
        act(window, cx, |window, cx| window.click("move-start", cx));

        assert_eq!(says("move-summary", window, cx), "Moved 1 of 2 photos.");
        assert_eq!(
            says(("move-trouble", 0_usize), window, cx),
            "1 skipped, as a file of the same name is there\nDSC00002.ARW"
        );
        assert_eq!(
            fs::read_to_string(arw.join("DSC00002.ARW")).unwrap(),
            "older"
        );
        assert_eq!(names_in(&arw), ["DSC00001.ARW", "DSC00002.ARW"]);
        act(window, cx, |window, cx| window.click("move-close", cx));
        assert_eq!(
            names(&browser, cx),
            [
                "ARW",
                "Selects",
                "DSC00001.HIF",
                "DSC00002.ARW",
                "IMG_0001.JPG",
                "IMG_0002.JPG"
            ]
        );
        // The photo that stayed is selected still, with the folder.
        assert_eq!(
            label("status-selection", window, cx),
            "2 selected (12 bytes)"
        );
    }

    #[gpui_kit::test]
    fn replaces_a_file_of_the_same_name_through_the_recycle_bin(cx: &mut TestAppContext) {
        let dir = shoot_with_arw("DSC00001.ARW");
        let arw = dir.path().join("ARW");
        let bin = TestBin::new();
        let (window, _) = open_moving(dir.path(), &bin, cx);
        for row in [1_usize, 2] {
            act(window, cx, |window, cx| {
                window.click(("move-include", row), cx)
            });
        }

        act(window, cx, |window, cx| {
            window.within("move-conflict").click(2_usize, cx)
        });
        act(window, cx, |window, cx| window.click("move-start", cx));

        assert_eq!(says("move-summary", window, cx), "Moved both photos.");
        assert_eq!(
            says(("move-report", 0_usize), window, cx),
            format!("{}: 2 moved, 1 in place of a file there", arw.display())
        );
        assert_eq!(bin.recycled(), ["DSC00001.ARW"]);
        assert_eq!(
            fs::read_to_string(arw.join("DSC00001.ARW")).unwrap(),
            "DSC00001.ARW"
        );
        let on_conflict = cx.read(|cx| AppSettings::get(cx).move_by_format.on_conflict);
        assert_eq!(on_conflict, SavedConflict::Replace);
    }

    #[gpui_kit::test]
    fn replaces_nothing_where_there_is_no_recycle_bin(cx: &mut TestAppContext) {
        let dir = shoot_with_arw("DSC00001.ARW");
        let arw = dir.path().join("ARW");
        let bin = TestBin::new();
        bin.without_recycle_bin();
        let (window, _) = open_moving(dir.path(), &bin, cx);
        for row in [1_usize, 2] {
            act(window, cx, |window, cx| {
                window.click(("move-include", row), cx)
            });
        }

        act(window, cx, |window, cx| {
            window.within("move-conflict").click(2_usize, cx)
        });
        // Said before the move starts.
        assert_eq!(
            says(("move-hint", 0_usize), window, cx),
            format!(
                "{}. No Recycle Bin there, so nothing is replaced",
                arw.display()
            )
        );
        act(window, cx, |window, cx| window.click("move-start", cx));

        assert_eq!(says("move-summary", window, cx), "Moved 1 of 2 photos.");
        assert_eq!(
            says(("move-trouble", 0_usize), window, cx),
            "1 not moved, as the file of the same name there can't go to a Recycle Bin\n\
             DSC00001.ARW"
        );
        assert_eq!(
            fs::read_to_string(arw.join("DSC00001.ARW")).unwrap(),
            "older"
        );
        assert!(dir.path().join("DSC00001.ARW").exists());
        assert!(bin.recycled().is_empty());
    }

    #[gpui_kit::test]
    fn a_destination_is_typed_or_picked(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, _) = open_moving(dir.path(), &TestBin::new(), cx);

        // Typed: a path from this folder.
        act(window, cx, |window, cx| {
            window.click(("move-destination", 0_usize), cx)
        });
        act(window, cx, |window, cx| {
            window.press("ctrl-a", cx);
            window.input(r"Sorted\RAW", cx);
        });
        let sorted = dir.path().join("Sorted").join("RAW");
        assert_eq!(
            says(("move-hint", 0_usize), window, cx),
            format!("{} (a new folder)", sorted.display())
        );
        // One that can't be stops the move.
        act(window, cx, |window, cx| {
            window.press("ctrl-a", cx);
            window.input("RAW?", cx);
        });
        assert!(says(("move-hint", 0_usize), window, cx).starts_with("A folder's name can't"));
        assert!(disabled("move-start", window, cx));
        act(window, cx, |window, cx| {
            window.press("ctrl-a", cx);
            window.input("RAW", cx);
        });
        assert!(!disabled("move-start", window, cx));

        // Picked: a folder elsewhere goes as its whole path, and one in this folder as its name.
        let elsewhere = tempfile::tempdir().unwrap();
        act(window, cx, |window, cx| {
            window.click(("move-browse", 1_usize), cx)
        });
        assert!(cx.did_prompt_for_paths());
        let picked = elsewhere.path().to_path_buf();
        cx.simulate_path_prompt_response(move |options| {
            assert!(options.directories && !options.files);
            Some(vec![picked])
        });
        settle(window, cx);
        assert_eq!(
            says(("move-hint", 1_usize), window, cx),
            elsewhere.path().display().to_string()
        );
        act(window, cx, |window, cx| {
            window.click(("move-browse", 2_usize), cx)
        });
        let selects = dir.path().join("Selects");
        cx.simulate_path_prompt_response(move |_| Some(vec![selects]));
        settle(window, cx);

        act(window, cx, |window, cx| window.click("move-start", cx));
        assert_eq!(says("move-summary", window, cx), "Moved all 5 photos.");
        assert_eq!(names_in(elsewhere.path()), ["DSC00001.HIF"]);
        assert_eq!(
            names_in(&dir.path().join("Selects")),
            ["IMG_0001.JPG", "IMG_0002.JPG"]
        );
        let kept = cx.read(|cx| AppSettings::get(cx).move_by_format.destinations.clone());
        assert_eq!(kept.get("arw").map(String::as_str), Some("RAW"));
        assert_eq!(
            kept.get("heif").map(String::as_str),
            Some(elsewhere.path().display().to_string().as_str())
        );
        assert_eq!(kept.get("jpeg").map(String::as_str), Some("Selects"));
    }

    #[gpui_kit::test]
    fn the_dialog_stays_while_photos_move_and_cancel_stops_them(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser) = open_moving(dir.path(), &TestBin::new(), cx);

        // Started, then Esc and Cancel, all before the move gets to run.
        cx.update_window(window, |_, window, cx| {
            window.click("move-start", cx);
            window.render_frame(cx);
            window.press("escape", cx);
            window.click("move-stop", cx);
        })
        .expect("press in the dialog");
        assert!(dialog_open(window, cx), "Esc doesn't close it while moving");
        assert_eq!(says("move-stop", window, cx), "Cancelling…");
        settle(window, cx);

        assert_eq!(
            says("move-summary", window, cx),
            "Cancelled: 0 of 5 photos moved."
        );
        assert!(!dir.path().join("ARW").exists());
        assert_eq!(names(&browser, cx).len(), 6);
        // Done: Esc closes it.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));
    }

    #[gpui_kit::test]
    fn moving_the_selection_needs_a_photo_in_it(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, _) = open(dir.path(), cx);
        assert_eq!(
            menu("File", cx)[2..4],
            [
                "(Move Selected Photos by Format…)",
                "Move All Photos by Format…"
            ]
        );

        // A folder alone has no photos to move.
        act(window, cx, |window, cx| window.click(("tile", 0_usize), cx));
        assert_eq!(menu("File", cx)[2], "(Move Selected Photos by Format…)");
        act(window, cx, |window, cx| window.press("ctrl-m", cx));
        assert!(!dialog_open(window, cx));

        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        assert_eq!(menu("File", cx)[2], "Move Selected Photos by Format…");
    }

    #[gpui_kit::test]
    fn enter_starts_the_move_and_closes_the_report(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, _) = open_moving(dir.path(), &TestBin::new(), cx);

        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(says("move-summary", window, cx), "Moved all 5 photos.");

        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(!dialog_open(window, cx));
    }

    #[gpui_kit::test]
    fn the_folder_tree_shows_the_folders_made(cx: &mut TestAppContext) {
        let dir = shoot();
        init(cx);
        // The temp folder is in AppData, which Windows hides, and is named with a dot.
        cx.update(|cx| AppSettings::update(cx, |settings| settings.show_hidden = true));
        let window_size = size(px(1000.), px(700.));
        let (window, browser) = open_window_with(dir.path(), None, TestBin::new(), window_size, cx);
        act(window, cx, |window, cx| window.press("ctrl-shift-m", cx));
        // The folder is expanded in the tree, showing the folder in it.
        let tree = cx.read(|cx| browser.read(cx).tree.clone());
        cx.update(|cx| tree.update(cx, |tree, cx| tree.expand_selected(cx)));
        settle(window, cx);
        let name = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let under_folder = |cx: &mut TestAppContext| {
            let rows = cx.read(|cx| tree.read(cx).row_names());
            let at = rows
                .iter()
                .position(|row| *row == name)
                .expect("the folder");
            rows[at + 1..].to_vec()
        };
        assert_eq!(under_folder(cx)[0], "Selects");

        act(window, cx, |window, cx| window.click("move-start", cx));

        assert_eq!(under_folder(cx)[..4], ["ARW", "HIF", "JPG", "Selects"]);
    }

    #[gpui_kit::test]
    fn the_report_opens_a_folder_photos_went_to(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser) = open_moving(dir.path(), &TestBin::new(), cx);
        act(window, cx, |window, cx| window.click("move-start", cx));

        act(window, cx, |window, cx| {
            window.click(("move-open", 1_usize), cx)
        });

        assert!(!dialog_open(window, cx));
        let location = cx.read(|cx| {
            let state = browser.read(cx).state.read(cx);
            state.location().map(Path::to_path_buf)
        });
        assert_eq!(location, Some(dir.path().join("HIF")));
        assert_eq!(names(&browser, cx), ["DSC00001.HIF"]);
    }
}
