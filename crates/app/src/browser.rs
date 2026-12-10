//! The explorer: the menu bar, a toolbar with the path, the folder tree, the open folder's
//! contents as thumbnails or in Details mode, and a status bar. It runs the file commands, from
//! the keys, the menus and the right-click menus, on the photos selected or those the viewer
//! asks for: deleting them once the user has said yes, Move by Format and the others in
//! [`file_commands`].

mod details_table;
mod drag_drop;
mod file_commands;
mod folder_tree;
mod job;
mod path_bar;
mod selection;
mod state;
mod status_bar;
mod taskbar;
mod thumbnail_grid;
mod toolbar;
mod undo;
mod undo_stack;

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{AppMenuBar, PopupMenu};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{
    ActiveTheme as _, FocusableExt as _, GlobalState, Icon, IconName, ResizablePanelEvent,
    ResizableState, Sizable as _, WindowExt as _, h_resizable, resizable_panel, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, Focusable as _, MouseButton, MouseDownEvent,
    Pixels, ScrollStrategy, SharedString, Subscription, Task, TestSupportExt as _, Window, canvas,
    div, px,
};
use imangoe_core::browse::{
    Entry, EntryKind, ListOptions, SortDirection, SortKey, list_folder, sort_entries,
};
use imangoe_core::delete::Outcome;
use imangoe_core::fileops::{self, Found};
use imangoe_core::taskbar::Pinning;
use imangoe_core::thumbnail::ThumbnailCache;
use imangoe_core::title_bar;
use imangoe_core::undo::Change;

use crate::commands::{
    self, APP_CONTEXT, Availability, BROWSER_CONTEXT, ContextMenu, CopyAsJpeg, CopyFiles, CopyPath,
    CopyTo, CutFiles, DeleteAllPhotos, DeletePhoto, Exit, ExtendDown, ExtendFirst, ExtendLast,
    ExtendNext, ExtendPageDown, ExtendPageUp, ExtendPrevious, ExtendUp, FileAction, GoBack,
    GoForward, GoUp, MoveAllByFormat, MoveSelectedByFormat, MoveTo, NewFolder, OpenSelected,
    OpenSettings, PasteFiles, PinToTaskbar, Redo, Refresh, Rename, SelectAll, SelectDown,
    SelectFirst, SelectLast, SelectNext, SelectPageDown, SelectPageUp, SelectPrevious, SelectUp,
    ShowDetails, ShowInExplorer, ShowPhotoDetails, ShowProperties, ShowShortcuts, ShowThumbnails,
    SortAscending, SortByModified, SortByName, SortBySize, SortByType, SortDescending,
    SquareThumbnails, ThreeByTwoThumbnails, Undo,
};
use crate::delete::{self, Offered, Way};
use crate::destination;
use crate::dialogs;
use crate::launch::{Launch, Start, Unopened, Why};
use crate::move_by_format::{self, MoveByFormat, MoveEvent, Scope};
use crate::settings::{self, AppSettings, Settings, TREE_WIDTHS};
use crate::system::System;
use crate::themes;
use crate::transfer::{Transfer, TransferEvent};
use crate::viewer::{AvailabilityOf, KeptFormat, Step, Viewer, ViewerEvent, ViewerState};
use details_table::{DetailsTable, NO_ROW};
/// Move by Format counts its photos' sizes as the Details table does, and Photo Details gives
/// sizes and times as it does too.
pub(crate) use details_table::{format_modified, format_size, format_taken};
/// The window takes files dropped on it as the browser says.
pub use drag_drop::take_drops;
use folder_tree::{FolderTree, FolderTreeEvent};
/// The viewer shows the job under way in its status bar, as the browser does.
pub(crate) use job::Job;
use job::JobKind;
use path_bar::{PathBar, PathBarEvent};
use selection::{InView, Layout, Movement};
pub use state::ViewMode;
use state::{BrowserState, Contents, LoadRequest};
pub(crate) use status_bar::job_status;
pub use thumbnail_grid::ThumbnailShape;
use thumbnail_grid::{
    MAX_TILE_SIZE, MIN_TILE_SIZE, TILE_SIZE_STEP, ThumbnailGrid, ThumbnailGridEvent,
};
use undo_stack::{ActionKind, Direction, UndoStack};

/// Opens the entry at an index in the open folder, for a double-click in either view.
type OpenEntry = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Drags the entries selected out of the window, for a press on the entry at an index that moved,
/// in either view: that one alone if it isn't selected.
type StartDrag = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Builds a right-click menu of the folder, for either view: for the selection, or for the
/// folder itself.
type BuildMenu = Rc<dyn Fn(ContextMenu, PopupMenu, &mut Window, &mut App) -> PopupMenu>;

/// How long after the wheel last changed the thumbnail size it's kept, so a turn of several
/// notches writes the settings once, as a drag of the slider does.
const TILE_SIZE_SAVE_DELAY: Duration = Duration::from_millis(500);

/// How long the browser stays in a folder before it's kept as the one to open with, so going
/// through several writes the settings once. The app keeps it as it quits too.
const LAST_FOLDER_SAVE_DELAY: Duration = Duration::from_secs(1);

/// How long a folder may take to list before "Loading…" shows, so a quick one doesn't flash it.
const LOADING_NOTICE_DELAY: Duration = Duration::from_millis(300);

/// How many photos a delete takes out of the folder at a time, as they go. One at a time, the
/// viewer would show each format of a shot alone as the others went; a shot's few go together.
const FORGET_EVERY: usize = 8;

/// The narrowest the folder gets beside the folder tree, in logical pixels: a drag of the line
/// between them stops there, and a narrow window narrows the tree for it.
const MIN_FOLDER_WIDTH: f32 = 100.;

/// A job under way, with the task that runs it, which stops when dropped.
struct Running {
    job: Job,
    _task: Task<()>,
}

/// What became of the photos a delete has got to.
#[derive(Default)]
struct Deleted {
    /// How many it has tried.
    tried: usize,
    /// Those gone that the folder still shows.
    gone: Vec<PathBuf>,
    /// How many of those gone have left the folder.
    forgotten: usize,
    /// Those Windows wouldn't take into the Recycle Bin.
    refused: Vec<PathBuf>,
    /// Those that couldn't be deleted, and why.
    failed: Vec<(PathBuf, String)>,
    /// Those in the Recycle Bin, and where, for Undo.
    recycled: Vec<Change>,
}

impl Deleted {
    /// Those gone that the folder still shows, for them to leave it.
    fn take_gone(&mut self) -> Vec<PathBuf> {
        self.forgotten += self.gone.len();
        std::mem::take(&mut self.gone)
    }
}

pub struct Browser {
    state: Entity<BrowserState>,
    tree: Entity<FolderTree>,
    path_bar: Entity<PathBar>,
    table: Entity<TableState<DetailsTable>>,
    grid: Entity<ThumbnailGrid>,
    size_slider: Entity<SliderState>,
    /// Waits to keep the thumbnail size the wheel came to; replacing it starts the wait over.
    saving_tile_size: Option<Task<()>>,
    /// Waits to write the settings with the folder open, as the one to open with; replacing it
    /// starts the wait over.
    saving_last_folder: Option<Task<()>>,
    /// What the status bar says the folder holds, and of what's selected: worked out as they
    /// change rather than at every frame, as both go through the whole folder.
    folder_summary: SharedString,
    selection_summary: SharedString,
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
    /// The photo an undo has the viewer open again once it's listed, with the format the viewer
    /// kept, which it goes on keeping: a step to a shot opens the format it did before.
    reopen_format: Option<(PathBuf, KeptFormat)>,
    /// Where deleted photos go, the clipboard and Explorer.
    system: System,
    /// Finds out whether photos to delete would go to the Recycle Bin, before the dialog asks, or
    /// deletes them. One at a time.
    deleting: Option<Task<()>>,
    /// Renames a photo, with the others of its shot, or a folder. One rename at a time.
    renaming: Option<Task<()>>,
    /// Puts files on the clipboard; a newer copy takes its place.
    copying: Option<Task<()>>,
    /// Copy as JPEG, or a delete, under way in the background, which the status bar shows. One
    /// at a time: the commands that change files or the clipboard wait until it's done.
    job: Option<Running>,
    /// Asks Windows for a window, or reads a photo's details or makes a folder.
    asking: Option<Task<()>>,
    /// Asks Windows which app opens a file double-clicked in the folder tree, or has it open it.
    opening: Option<Task<()>>,
    /// The entry selected in the folder that the folder tree was last told to highlight.
    followed: Option<PathBuf>,
    /// Which menu the Details table's last right press opens.
    table_menu: Rc<Cell<ContextMenu>>,
    /// What the browser cut to the clipboard, while it may still be there.
    cut_on_clipboard: Option<file_commands::CutOnClipboard>,
    /// The paste under way.
    pasting: Option<file_commands::Pasting>,
    /// Hears the last Move by Format dialog, or a paste's or drop's, say photos were moved, or a
    /// folder is to be opened.
    move_events: Option<Subscription>,
    /// Where files dragged over the window can be dropped, as the views drew them, and the folder
    /// a drag is over.
    drop_zones: drag_drop::SharedZones,
    /// Waits for a drag out of the window to end.
    dragging: Option<Task<()>>,
    /// What the browser keeps of a drag over the window: a list scrolling, a folder expanding.
    drag_over: drag_drop::DragOver,
    /// What the file commands changed, for Undo, and what was undone, for Redo.
    history: UndoStack,
    /// Looks at the drives an action to undo or redo is on, and whether copies an undo removes
    /// would go to the Recycle Bin, before it starts.
    undoing: Option<Task<()>>,
    /// The handle Windows knows the window by, to color its title bar; none in tests.
    window_handle: Option<isize>,
    /// Colors the title bar as the theme is, once the event that changed the theme is over.
    coloring_title_bar: Option<Task<()>>,
    /// Whether the app can ask to be pinned to the taskbar, or is, as the taskbar last said.
    pinning: Pinning,
    /// Asks the taskbar that; a newer look takes its place.
    looking_at_taskbar: Option<Task<()>>,
    /// Waits for the user to answer Windows' question about pinning the app.
    pinning_request: Option<Task<()>>,
    /// The installer's note asked for the app to be pinned to the taskbar, which it will ask
    /// Windows once it may: how many more looks at the taskbar it waits for Windows to take the
    /// request.
    asked_to_pin: Option<u32>,
    /// Waits to look at the taskbar again for that.
    looking_again_to_pin: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Browser {
    /// Opens the browser on what `launch` says, a folder, or a photo's folder with the photo in
    /// the viewer once that's listed, keeping thumbnails on disk in `thumbnail_cache`, and asking
    /// `system` for the Recycle Bin, the clipboard and Explorer. What the command line named that
    /// can't be opened, a notification says. The settings and key bindings have to be set up
    /// first: [`AppSettings::init`] and [`commands::init`].
    pub fn new(
        launch: Launch,
        thumbnail_cache: Option<Arc<ThumbnailCache>>,
        system: System,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        settings::apply_theme(Some(window), cx);
        let settings = AppSettings::get(cx).clone();
        // The screen, Save and Copy fill Removes with the system's.
        crate::viewer::set_engines(system.engines.clone(), cx);

        // The folder shows the way it did when the app was last closed.
        let state = cx.new(|_| {
            let mut state = BrowserState::default();
            state.set_view(settings.view);
            state.set_sort(settings.sort.order());
            state
        });
        let drop_zones = drag_drop::SharedZones::default();
        let tree = cx.new(|cx| FolderTree::new(list_options(&settings), drop_zones.clone(), cx));
        let path_bar = cx.new(|cx| PathBar::new(window, cx));
        let browser = cx.weak_entity();
        let open_entry: OpenEntry = Rc::new(move |index, window, cx| {
            let _ = browser.update(cx, |browser, cx| browser.open_entry(index, window, cx));
        });
        let browser = cx.weak_entity();
        let start_drag: StartDrag = Rc::new(move |index, window, cx| {
            let _ = browser.update(cx, |browser, cx| browser.start_drag(index, window, cx));
        });
        let browser = cx.weak_entity();
        let build_menu: BuildMenu = Rc::new(move |which, menu, _, cx| match browser.upgrade() {
            Some(browser) => {
                browser.update(cx, |browser, cx| browser.context_menu(which, menu, cx))
            }
            None => menu,
        });
        let table_menu = Rc::new(Cell::new(ContextMenu::Folder));
        let table = cx.new(|cx| {
            let delegate = DetailsTable::new(
                state.clone(),
                open_entry.clone(),
                start_drag.clone(),
                build_menu.clone(),
                table_menu.clone(),
                drop_zones.clone(),
            );
            TableState::new(delegate, window, cx)
                .row_selectable(false)
                .col_selectable(false)
        });
        let (tile_size, shape) = (settings.thumbnail_size as f32, settings.thumbnail_shape);
        let grid = cx.new(|cx| {
            let mut grid = ThumbnailGrid::new(
                state.clone(),
                open_entry,
                start_drag,
                build_menu,
                drop_zones.clone(),
                thumbnail_cache,
                cx,
            );
            grid.set_tile_size(tile_size, cx);
            grid.set_shape(shape, cx);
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
            // The Windows light or dark setting matters while the theme follows it. Either way,
            // GPUI then gives the title bar Windows' mode, which the theme's takes over again.
            cx.observe_window_appearance(window, |browser, window, cx| {
                settings::apply_theme(Some(window), cx);
                browser.color_title_bar(cx);
            }),
            // Another program may have put something on the clipboard meanwhile, and the user may
            // have pinned or unpinned the app on the taskbar.
            cx.observe_window_activation(window, |browser, window, cx| {
                if window.is_window_active() {
                    browser.clipboard_may_have_changed(cx);
                    browser.taskbar_may_have_changed(window, cx);
                }
            }),
            cx.observe_global::<AppSettings>(Self::on_settings_changed),
            // With the window, to open a photo the tree asked for once its folder is listed.
            cx.observe_in(&state, window, Self::on_state_changed),
            // The status bar shows how many thumbnails are left to make.
            cx.observe(&grid, |_, _, cx| cx.notify()),
            cx.subscribe_in(&grid, window, Self::on_grid_event),
            cx.subscribe_in(&tree, window, Self::on_tree_event),
            cx.subscribe_in(&path_bar, window, Self::on_path_bar_event),
            cx.subscribe_in(&size_slider, window, Self::on_size_slider_event),
            // The window closes: a size the wheel came to is kept without waiting.
            cx.on_release(|browser, cx| browser.save_tile_size(cx)),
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
            saving_tile_size: None,
            saving_last_folder: None,
            folder_summary: SharedString::default(),
            selection_summary: SharedString::default(),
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
            reopen_format: None,
            system,
            deleting: None,
            renaming: None,
            copying: None,
            job: None,
            asking: None,
            opening: None,
            followed: None,
            table_menu,
            cut_on_clipboard: None,
            pasting: None,
            move_events: None,
            drop_zones,
            dragging: None,
            drag_over: drag_drop::DragOver::default(),
            history: UndoStack::default(),
            undoing: None,
            window_handle: drag_drop::window_handle(window),
            coloring_title_bar: None,
            pinning: Pinning::default(),
            looking_at_taskbar: None,
            pinning_request: None,
            asked_to_pin: launch.pin_to_taskbar.then_some(taskbar::PIN_LOOKS),
            looking_again_to_pin: None,
            _subscriptions: subscriptions,
        };
        browser.color_title_bar(cx);
        browser.update_menus(cx);
        browser.taskbar_may_have_changed(window, cx);
        browser.focus_contents(window, cx);
        match launch.start {
            Some(Start::Folder(folder)) => browser.navigate(folder, cx),
            Some(Start::Photo(photo)) => browser.navigate_to_photo(photo, cx),
            None => {}
        }
        // Once the window is open: notifications are drawn on its root, which is made after the
        // browser.
        if let Some(unopened) = launch.unopened {
            cx.defer_in(window, move |_, window, cx| {
                tell_unopened(&unopened, window, cx)
            });
        }
        browser
    }

    /// Says why the photo at `photo`, which the browser was to open, isn't open: its folder
    /// doesn't list it. Whether it's there, looked at in the background, tells one that's hidden
    /// from one gone since.
    fn tell_unlisted(&mut self, photo: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let show_hidden = AppSettings::get(cx).show_hidden;
        let look = cx.background_spawn({
            let photo = photo.clone();
            async move { fileops::what_is_at(&photo) }
        });
        cx.spawn_in(window, async move |_, cx| {
            let why = match look.await {
                Found::File if show_hidden => Why::System,
                Found::File => Why::Hidden,
                Found::NoDrive => Why::NoDrive,
                _ => Why::NotThere,
            };
            let unopened = Unopened { path: photo, why };
            let _ = cx.update(|window, cx| tell_unopened(&unopened, window, cx));
        })
        .detach();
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

    /// Opens the folder at `path`, a step in the history. A relative path, as one typed in the path
    /// bar or kept from one, is from the folder the app was started in, made full here: the
    /// folder's entries then have full paths, as those the file commands and Undo name do.
    fn navigate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let path = destination::full(&path);
        let request = self.state.update(cx, |state, cx| {
            cx.notify();
            state.navigate(path)
        });
        self.load(request, cx);
    }

    /// Opens the folder of the photo at `photo`, a step in the history, and the photo in the
    /// viewer once that's listed.
    fn navigate_to_photo(&mut self, photo: PathBuf, cx: &mut Context<Self>) {
        let request = self.state.update(cx, |state, cx| {
            cx.notify();
            state.navigate_to_photo(photo)
        });
        if let Some(request) = request {
            self.load(request, cx);
        }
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

    /// Lists a folder off the UI thread and shows the result, unless the user has moved on. The
    /// folder tree lists it again too, if it has listed it, so both show it as it is now.
    fn load(&mut self, request: LoadRequest, cx: &mut Context<Self>) {
        self.tree
            .update(cx, |tree, cx| tree.relist(&request.path, cx));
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
        // Sorted off the UI thread, in the order the browser has now; the state then only checks
        // the order, unless it has changed meanwhile.
        let order = self.state.read(cx).sort();
        let listing = cx.background_spawn(async move {
            let mut listing = list_folder(&path, options).map_err(|error| format!("{error:#}"))?;
            sort_entries(&mut listing.entries, order);
            Ok(listing)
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
        let Some((path, kind)) = self
            .state
            .read(cx)
            .entries()
            .get(index)
            .map(|entry| (entry.path.clone(), entry.kind))
        else {
            return;
        };
        match kind {
            EntryKind::Folder => self.navigate(path, cx),
            EntryKind::Image(_) => self.open_photo(&path, window, cx),
            // The folder lists no other files.
            EntryKind::File => {}
        }
    }

    fn open_selected(&mut self, _: &OpenSelected, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.state.read(cx).focus_index() {
            self.open_entry(index, window, cx);
        }
    }

    /// Opens the photo at `path` in the viewer, in place of the folder, with the keyboard. It's
    /// shown with the others of its name, and steps from name to name, if that's how the viewer
    /// was left.
    fn open_photo(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let settings = AppSettings::get(cx);
        let Some(mut photo) = ViewerState::open(state.entries(), path, settings.side_by_side)
        else {
            return;
        };
        photo.set_by_shot(settings.step_by_shot);
        // Opened again by an undo, it steps to the format the viewer kept then.
        let reopened = self.reopen_format.take();
        if let Some((_, format)) = reopened.filter(|(reopened, _)| reopened == path) {
            photo.keep_format(format);
        }
        self.viewer_contents = state.contents_version();
        // Quick pictures larger than the window aren't worth having.
        let window_size = window.viewport_size();
        let longer = window_size.width.as_f32().max(window_size.height.as_f32());
        let preview_cap = (longer * window.scale_factor()).ceil() as u32;
        if let Some(open) = self.viewer.take() {
            open.update(cx, |open, cx| open.release(window, cx));
        }
        let browser = cx.weak_entity();
        let availability: AvailabilityOf = Rc::new(move |cx| {
            browser
                .upgrade()
                .map(|browser| browser.read(cx).availability(cx))
                .unwrap_or_default()
        });
        let job = self.job.as_ref().map(|running| running.job.clone());
        let viewer = cx.new(|cx| {
            Viewer::new(photo, preview_cap, cx)
                .with_availability(availability)
                .with_job(job)
        });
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
        viewer.update(cx, |viewer, cx| viewer.release(window, cx));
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
            ViewerEvent::Delete(paths) => self.ask_to_delete(paths.clone(), 0, window, cx),
            ViewerEvent::Act(action, paths) => {
                self.viewer_command(*action, paths.clone(), window, cx);
            }
            ViewerEvent::SaveEdit(save) => self.save_edit(save.as_ref().clone(), window, cx),
            ViewerEvent::CopyEdit { photo, edit } => {
                self.copy_edit(photo.clone(), edit.as_ref().clone(), window, cx);
            }
            ViewerEvent::CancelJob => self.cancel_job(cx),
            ViewerEvent::FilledWithBuiltIn(why) => file_commands::tell(
                NotificationType::Warning,
                "Removed with the built-in fill".to_owned(),
                Some(why.clone()),
                window,
                cx,
            ),
            ViewerEvent::Undo => self.undo(window, cx),
            ViewerEvent::Redo => self.redo(window, cx),
            ViewerEvent::Close => self.close_viewer(window, cx),
        }
    }

    /// Whether something that changes files is under way, or about to be: the commands that
    /// change files or the clipboard, Undo and Redo, and drops wait until it's done.
    fn busy(&self) -> bool {
        self.deleting.is_some()
            || self.renaming.is_some()
            || self.job.is_some()
            || self.undoing.is_some()
    }

    /// Asks before deleting the photos at `paths`, once it's known whether they'd go to the
    /// Recycle Bin. The dialog says that the `folders` selected with them stay. One delete at a
    /// time: asked while one is under way, or another job, it does nothing.
    fn ask_to_delete(
        &mut self,
        paths: Vec<PathBuf>,
        folders: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = paths.first().and_then(|path| path.parent()) else {
            return;
        };
        if self.busy() {
            return;
        }
        let (bin, folder) = (self.system.bin.clone(), folder.to_path_buf());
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
                browser.offer_to_delete(paths, way, folders, window, cx);
                browser.update_menus(cx);
            });
        }));
        self.update_menus(cx);
    }

    /// Opens the dialog that asks before deleting those of the photos at `paths` still in the
    /// folder, saying they'd go the `way` given, and that the `folders` selected with them stay.
    fn offer_to_delete(
        &mut self,
        paths: Vec<PathBuf>,
        way: Way,
        folders: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Looked up rather than searched for, as Delete All Photos… offers thousands. The first
        // entry of a path, should two have it.
        let mut entries: HashMap<&Path, &Entry> = HashMap::new();
        for entry in self.state.read(cx).entries() {
            entries.entry(entry.path.as_path()).or_insert(entry);
        }
        let photos: Vec<Offered> = paths
            .into_iter()
            .filter_map(|path| {
                let entry = *entries.get(path.as_path())?;
                Some(Offered {
                    name: entry.name.clone(),
                    size: entry.size.map(format_size),
                    bytes: entry.size,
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
            folders,
            move |paths, way, window, cx| {
                let _ = browser.update(cx, |browser, cx| {
                    browser.delete_photos(paths, way.is_permanent(), window, cx);
                });
            },
            window,
            cx,
        );
    }

    /// Deletes the photos at `paths` in the background, to the Recycle Bin, or with
    /// `permanently`, for good: a job, one photo at a time, which the status bar shows and Cancel
    /// stops between photos. Those gone leave the folder a few at a time.
    fn delete_photos(
        &mut self,
        paths: Vec<PathBuf>,
        permanently: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The dialog is modal, and the other jobs grey out Delete. Were one under way, its result
        // would be lost with its task.
        let Some(first) = paths.first() else {
            return;
        };
        if self.job.is_some() {
            return;
        }
        let kind = if permanently {
            JobKind::DeletingPermanently
        } else {
            JobKind::Recycling
        };
        let mut job = Job::new(kind, paths.len());
        job.start_on(file_commands::name_of(first));
        let bin = self.system.bin.clone();
        let task = cx.spawn_in(window, async move |browser, cx| {
            let mut deleted = Deleted::default();
            for path in &paths {
                let goes_on = browser.update(cx, |browser, cx| browser.job_goes_on(path, cx));
                if !matches!(goes_on, Ok(true)) {
                    break;
                }
                let (bin, one) = (bin.clone(), [path.clone()]);
                let outcome = cx
                    .background_spawn(async move {
                        let outcomes = if permanently {
                            bin.delete_permanently(&one)
                        } else {
                            bin.recycle(&one)
                        };
                        outcomes.into_iter().next()
                    })
                    .await
                    .unwrap_or_else(|| Outcome::Failed("Windows didn't answer".to_owned()));
                deleted.tried += 1;
                match outcome {
                    Outcome::Recycled { bin } => {
                        deleted.recycled.push(Change::Recycled {
                            from: path.clone(),
                            bin,
                            restored: None,
                        });
                        deleted.gone.push(path.clone());
                    }
                    Outcome::Deleted | Outcome::Missing => deleted.gone.push(path.clone()),
                    Outcome::NoRecycleBin => deleted.refused.push(path.clone()),
                    Outcome::Failed(reason) => deleted.failed.push((path.clone(), reason)),
                }
                let gone = (deleted.gone.len() >= FORGET_EVERY).then(|| deleted.take_gone());
                let noted = browser.update(cx, |browser, cx| {
                    browser.job_did_one(cx);
                    if let Some(gone) = gone {
                        browser.forget_deleted(&gone, cx);
                    }
                });
                if noted.is_err() {
                    return;
                }
            }
            let _ = browser.update_in(cx, |browser, window, cx| {
                browser.end_job(cx);
                browser.finish_delete(deleted, paths.len(), permanently, window, cx);
            });
        });
        self.start_job(job, task, cx);
    }

    /// Takes what became of the photos a delete of `total` got to, for good with `permanently`.
    /// Those gone leave the folder, and the viewer moves on from them, and a notification says
    /// why any others couldn't be deleted. Those in the Recycle Bin can be put back with Undo.
    /// Unless the delete was cancelled, those Windows wouldn't take into the Recycle Bin are
    /// offered for deleting for good; cancelled, a notification says how many went.
    fn finish_delete(
        &mut self,
        mut deleted: Deleted,
        total: usize,
        permanently: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let recycled = std::mem::take(&mut deleted.recycled);
        if !recycled.is_empty() {
            self.record(ActionKind::Delete, recycled, cx);
        } else if permanently && deleted.forgotten + deleted.gone.len() > 0 {
            self.forget_redo(cx);
        }
        let gone = deleted.take_gone();
        if !gone.is_empty() {
            self.forget_deleted(&gone, cx);
        }
        if !deleted.failed.is_empty() {
            delete::report_failures(&deleted.failed, window, cx);
        }
        if deleted.tried < total {
            let photos = if total == 1 { "photo" } else { "photos" };
            file_commands::tell(
                NotificationType::Info,
                format!(
                    "Cancelled: {} of {total} {photos} deleted",
                    deleted.forgotten
                ),
                None,
                window,
                cx,
            );
        } else if !deleted.refused.is_empty() {
            self.offer_to_delete(deleted.refused, Way::Refused, 0, window, cx);
        }
        self.update_menus(cx);
    }

    /// Takes deleted photos out of the folder as shown, without listing it again, and gives the
    /// viewer what's left. They leave the folder tree too, wherever it shows them, as photos cut
    /// in another folder and pasted here do.
    fn forget_deleted(&mut self, gone: &[PathBuf], cx: &mut Context<Self>) {
        self.tree.update(cx, |tree, cx| tree.remove(gone, cx));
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

    /// Starts `job`, which `task` runs, telling the browser as it goes. The commands that change
    /// files or the clipboard wait until it's done.
    fn start_job(&mut self, job: Job, task: Task<()>, cx: &mut Context<Self>) {
        self.job = Some(Running { job, _task: task });
        self.job_changed(cx);
        self.update_menus(cx);
    }

    /// The job is at the photo at `path` now, unless Cancel was pressed: it's to stop then, and
    /// this says so with false.
    fn job_goes_on(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let Some(running) = &mut self.job else {
            return false;
        };
        if running.job.is_cancelling() {
            return false;
        }
        running.job.start_on(file_commands::name_of(path));
        self.job_changed(cx);
        true
    }

    /// The job is done with the photo it was at.
    fn job_did_one(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = &mut self.job {
            running.job.finish_one();
            self.job_changed(cx);
        }
    }

    /// Cancel was pressed: the job stops once it's done with the photo it's at.
    fn cancel_job(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = self
            .job
            .as_mut()
            .filter(|running| !running.job.is_cancelling())
        {
            running.job.cancel();
            self.job_changed(cx);
        }
    }

    /// The job has stopped, and the commands it held back can run again. Its task calls this
    /// last, as it drops the task.
    fn end_job(&mut self, cx: &mut Context<Self>) {
        self.job = None;
        self.job_changed(cx);
        self.update_menus(cx);
    }

    /// The status bars, the viewer's too, follow the job. The menus change only as it starts and
    /// ends: working out what they offer goes through the whole folder, twice a photo otherwise.
    fn job_changed(&mut self, cx: &mut Context<Self>) {
        let job = self.job.as_ref().map(|running| running.job.clone());
        if let Some(viewer) = &self.viewer {
            viewer.update(cx, |viewer, cx| viewer.set_job(job, cx));
        }
        cx.notify();
    }

    /// Opens Move by Format on the photos selected, with `selected`, or else on all the folder's.
    /// Folders selected with photos stay where they are. Its keys do nothing while its menu item
    /// is greyed out, as while a job runs.
    fn move_by_format(&mut self, selected: bool, window: &mut Window, cx: &mut Context<Self>) {
        let available = if selected {
            self.available::<MoveSelectedByFormat>(cx)
        } else {
            self.available::<MoveAllByFormat>(cx)
        };
        if !available {
            return;
        }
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
            let photos = chosen.into_iter().filter(|entry| entry.is_image());
            (photos.cloned().collect(), Scope::Selection { folders })
        } else {
            let photos = state.entries().iter().filter(|entry| entry.is_image());
            (photos.cloned().collect(), Scope::Folder)
        };
        if photos.is_empty() {
            return;
        }
        let dialog = move_by_format::open_dialog(
            folder,
            &photos,
            scope,
            self.system.bin.clone(),
            window,
            cx,
        );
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
            // tree too. Nothing else lists it again: the browser doesn't watch the folder. The
            // viewer moves on from photos moved away, as from those deleted.
            MoveEvent::Finished {
                folders,
                gone,
                kind,
                changes,
            } => {
                let action = match kind {
                    move_by_format::Kind::ByFormat => ActionKind::MoveByFormat,
                    move_by_format::Kind::MoveTo => ActionKind::Move,
                    move_by_format::Kind::CopyTo => ActionKind::Copy,
                };
                self.record(action, changes.clone(), cx);
                self.forget_deleted(gone, cx);
                self.refresh(cx);
                self.tree.update(cx, |tree, cx| tree.show_made(folders, cx));
            }
            MoveEvent::Open(folder) => {
                self.close_viewer(window, cx);
                self.navigate(folder.clone(), cx);
                self.focus_contents(window, cx);
            }
        }
    }

    fn on_transfer_event(
        &mut self,
        _: &Entity<Transfer>,
        event: &TransferEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // What moved away leaves the folder, and what came joins it, in the tree too. A paste
            // or a drop that went well closes, and says so.
            TransferEvent::Finished {
                folders,
                gone,
                moved,
                cancelled,
                troubles,
                notice,
                copies,
                changes,
            } => {
                let action = if *copies {
                    ActionKind::Copy
                } else {
                    ActionKind::Move
                };
                self.record(action, changes.clone(), cx);
                self.forget_deleted(gone, cx);
                if !self.follow_moved(moved, cx) {
                    self.refresh(cx);
                }
                self.tree.update(cx, |tree, cx| tree.show_made(folders, cx));
                self.finish_paste(*cancelled, cx);
                if !cancelled && !troubles {
                    window.close_dialog(cx);
                    let (title, detail) = notice.clone();
                    file_commands::tell(NotificationType::Success, title, detail, window, cx);
                }
                self.update_menus(cx);
            }
            TransferEvent::Open(folder) => {
                self.close_viewer(window, cx);
                self.navigate(folder.clone(), cx);
                self.focus_contents(window, cx);
            }
        }
    }

    /// Goes with the open folder to where it is now, if it's one of the folders `moved`, from
    /// where to where, or in one. Says whether it did.
    fn follow_moved(&mut self, moved: &[(PathBuf, PathBuf)], cx: &mut Context<Self>) -> bool {
        let Some(location) = self.shown_location.clone() else {
            return false;
        };
        let Some((from, to)) = moved
            .iter()
            .find(|(from, _)| fileops::is_within(&location, from))
        else {
            return false;
        };
        let inside: PathBuf = location
            .components()
            .skip(from.components().count())
            .collect();
        self.navigate(to.join(inside), cx);
        true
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

    /// Gives the thumbnails' tiles another shape, with the same entries in view, and keeps it for
    /// next time.
    fn set_thumbnail_shape(&mut self, shape: ThumbnailShape, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| grid.set_shape(shape, cx));
        AppSettings::update(cx, |settings| settings.thumbnail_shape = shape);
        // The View menu checks the new shape.
        self.update_menus(cx);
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
        let square_thumbnails = self.grid.read(cx).shape() == ThumbnailShape::Square;
        let busy = self.busy();
        let undo = self.history.label(Direction::Undo);
        let redo = self.history.label(Direction::Redo);
        if let Some(viewer) = &self.viewer {
            let viewer = viewer.read(cx);
            // While editing, Undo and Redo are the edit's.
            let edit = viewer.edit_availability(cx);
            let (undo, redo) = match edit {
                Some(edit) => (edit.undo, edit.redo),
                None => (undo, redo),
            };
            return Availability {
                thumbnails,
                square_thumbnails,
                sort: state.sort(),
                busy,
                viewing: true,
                viewer_photo: viewer.can_delete(),
                previous_photo: viewer.can_step(Step::Previous),
                next_photo: viewer.can_step(Step::Next),
                first_photo: viewer.can_step(Step::First),
                last_photo: viewer.can_step(Step::Last),
                zoom_in: viewer.can_zoom_in(),
                zoom_out: viewer.can_zoom_out(),
                fitted: viewer.is_fitted(),
                actual_size: viewer.is_actual_size(),
                side_by_side: viewer.is_side_by_side(),
                by_shot: viewer.is_by_shot(),
                delete: viewer.can_delete() && !busy && edit.is_none(),
                undo,
                redo,
                editable: viewer.can_edit(),
                formats: viewer.has_formats(),
                editing: edit.is_some(),
                whole_shot: edit.is_some_and(|edit| edit.whole_shot),
                original: edit.is_some_and(|edit| edit.original),
                looks: edit.is_some_and(|edit| edit.looks),
                edit_changes: edit.is_some_and(|edit| edit.changes),
                edit_resettable: edit.is_some_and(|edit| edit.resettable),
                edit_colors: edit.is_some_and(|edit| edit.colors),
                cropping: edit.is_some_and(|edit| edit.cropping),
                cropped: edit.is_some_and(|edit| edit.cropped),
                crop_cuts: edit.is_some_and(|edit| edit.crop_cuts),
                lasso: edit.is_some_and(|edit| edit.lasso),
                brush: edit.is_some_and(|edit| edit.brush),
                wand: edit.is_some_and(|edit| edit.wand),
                heal: edit.is_some_and(|edit| edit.heal),
                selection: edit.is_some_and(|edit| edit.selection),
                can_pin: self.can_pin(),
                ..Availability::default()
            };
        }
        let photo = |entry: &Entry| entry.is_image();
        let selected: Vec<&Entry> = state
            .selection()
            .selected_entries(state.entries())
            .collect();
        let selected_photos = selected.iter().any(|entry| photo(entry));
        Availability {
            open: state.focus_index().is_some(),
            back: state.can_go_back(),
            forward: state.can_go_forward(),
            up: state.can_go_up(),
            folder: state.location().is_some(),
            entries: !state.entries().is_empty(),
            photos: state.entries().iter().any(photo),
            selected_photos,
            one_photo: matches!(selected.as_slice(), [entry] if photo(entry)),
            one_entry: selected.len() == 1,
            selected: !selected.is_empty(),
            clipboard_files: self.system.clipboard.has_files(),
            busy,
            thumbnails,
            square_thumbnails,
            sort: state.sort(),
            delete: selected_photos && !busy,
            undo,
            redo,
            can_pin: self.can_pin(),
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

    fn on_state_changed(
        &mut self,
        state: Entity<BrowserState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                // Each write of the settings waits for the disk, on the UI thread.
                AppSettings::update_unsaved(cx, |settings| settings.last_folder = Some(folder));
                self.saving_last_folder = Some(cx.spawn(async move |browser, cx| {
                    cx.background_executor().timer(LAST_FOLDER_SAVE_DELAY).await;
                    let _ = browser.update(cx, |_, cx| AppSettings::save(cx));
                }));
            }
        }
        if let Some(index) = state.update(cx, |state, _| state.take_reveal()) {
            self.reveal(index, cx);
        }
        // The tree highlights the entry selected, where it shows it, the focused one of several.
        let followed = {
            let state = state.read(cx);
            let selection = state.selection();
            let focused = state
                .focus_index()
                .and_then(|index| state.entries().get(index));
            focused
                .filter(|entry| selection.is_selected(&entry.path))
                .map(|entry| entry.path.clone())
        };
        if followed != self.followed {
            self.followed.clone_from(&followed);
            self.tree.update(cx, |tree, cx| tree.follow(followed, cx));
        }
        {
            let state = state.read(cx);
            self.folder_summary = status_bar::summary(state.contents()).into();
            self.selection_summary = status_bar::selection_summary(state).into();
        }
        self.update_viewer_entries(cx);
        self.update_menus(cx);
        self.table.update(cx, |_, cx| cx.notify());
        self.grid.update(cx, |_, cx| cx.notify());
        // A photo double-clicked in the tree before its folder was listed opens now it is. One the
        // folder doesn't list, as a hidden photo opened from Explorer, says why it doesn't.
        if let Some(photo) = state.update(cx, |state, _| state.take_open()) {
            self.open_photo(&photo, window, cx);
        }
        if let Some(photo) = state.update(cx, |state, _| state.take_unlisted()) {
            self.tell_unlisted(photo, window, cx);
        }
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

    /// The wheel, turned with Ctrl held, changed the thumbnail size: the slider follows, and the
    /// size is kept once the wheel has stopped for a moment.
    fn on_grid_event(
        &mut self,
        _: &Entity<ThumbnailGrid>,
        event: &ThumbnailGridEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ThumbnailGridEvent::TileSizeChanged(size) = *event;
        self.size_slider
            .update(cx, |slider, cx| slider.set_value(size, window, cx));
        // Each write of the settings waits for the disk, on the UI thread.
        self.saving_tile_size = Some(cx.spawn(async move |browser, cx| {
            cx.background_executor().timer(TILE_SIZE_SAVE_DELAY).await;
            let _ = browser.update(cx, |browser, cx| browser.save_tile_size(cx));
        }));
    }

    /// Keeps the thumbnail size the wheel came to, if it's still waiting to be kept. Kept from
    /// the grid, so a size the slider has kept since stays.
    fn save_tile_size(&mut self, cx: &mut App) {
        if self.saving_tile_size.take().is_some() {
            let size = self.grid.read(cx).tile_size().round() as u32;
            AppSettings::update(cx, |settings| settings.thumbnail_size = size);
        }
    }

    fn on_settings_changed(&mut self, cx: &mut Context<Self>) {
        let settings = AppSettings::get(cx).clone();
        let theme_changed = (settings.theme, settings.dark_theme)
            != (self.settings.theme, self.settings.dark_theme);
        // An accent dragged in the color picker changes with each move; the title bar has none.
        if theme_changed || settings.accent != self.settings.accent {
            settings::apply_theme(None, cx);
        }
        if theme_changed {
            self.color_title_bar(cx);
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

    /// Colors the window's title bar as the theme is, once the event that changed the theme is
    /// over: as Windows switches between light and dark, GPUI gives the title bar Windows' mode
    /// after the app has heard of the switch. Windows is asked outside any update of GPUI's.
    fn color_title_bar(&mut self, cx: &mut Context<Self>) {
        let Some(window) = self.window_handle else {
            return;
        };
        self.coloring_title_bar = Some(cx.spawn(async move |browser, cx| {
            let Ok(title_bar) = browser.update(cx, |_, cx| themes::title_bar(cx.theme())) else {
                return;
            };
            if let Err(error) = title_bar::color(window, title_bar) {
                eprintln!("warning: unable to color the title bar: {error:#}");
            }
        }));
    }

    fn on_tree_event(
        &mut self,
        _: &Entity<FolderTree>,
        event: &FolderTreeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // A click on a row: its entry is selected in the folder too, if the folder shows it,
            // and the keyboard goes to the folder, as after a click on a folder there.
            FolderTreeEvent::Select(path) => {
                self.select_from_tree(path, cx);
                self.focus_contents(window, cx);
            }
            FolderTreeEvent::Open(path) => {
                self.navigate(path.clone(), cx);
                self.focus_contents(window, cx);
            }
            FolderTreeEvent::OpenFile { path, photo: true } => {
                self.open_from_tree(path, window, cx);
            }
            FolderTreeEvent::OpenFile { path, photo: false } => {
                self.ask_to_open(path.clone(), window, cx);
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

    /// Selects the entry at `path`, clicked in the tree, as a click on it in the folder does, if
    /// the folder shows it.
    fn select_from_tree(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let listed = state
                .entries()
                .iter()
                .find(|entry| folder_tree::same_path(&entry.path, path))
                .map(|entry| entry.path.clone());
            if let Some(entry) = listed
                && state.select_path(&entry)
            {
                cx.notify();
            }
        });
    }

    /// Opens the photo at `path`, double-clicked in the tree, in the viewer: at once if it's in
    /// the open folder, or else once its folder is open and listed, a step in the history.
    fn open_from_tree(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let folder = state
            .location()
            .filter(|location| {
                path.parent()
                    .is_some_and(|parent| folder_tree::same_path(parent, location))
            })
            .map(Path::to_path_buf);
        let Some(folder) = folder else {
            self.navigate_to_photo(path.to_path_buf(), cx);
            return;
        };
        let listed = state
            .entries()
            .iter()
            .find(|entry| entry.is_image() && folder_tree::same_path(&entry.path, path))
            .map(|entry| entry.path.clone());
        let listing = matches!(state.contents(), Contents::Loading);
        match (listed, path.file_name()) {
            (Some(photo), _) => {
                self.state.update(cx, |state, cx| {
                    if state.select_path(&photo) {
                        cx.notify();
                    }
                });
                self.open_photo(&photo, window, cx);
            }
            // The folder is still being listed: the photo opens once it is.
            (None, Some(name)) if listing => {
                let photo = folder.join(name);
                self.state
                    .update(cx, |state, _| state.open_when_listed(photo));
            }
            // It's gone since the tree listed it.
            (None, _) => {}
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
            ViewMode::Details => {
                let (table, menu) = (self.table.clone(), self.table_menu.clone());
                div()
                    .id("details")
                    .size_full()
                    // Before the rows see it: the folder's menu, unless the press is on a row,
                    // and a row past the last marked, so the table asks for a menu wherever the
                    // press is. The table takes the keyboard, which it gets back after the menu.
                    .capture_any_mouse_down(move |event: &MouseDownEvent, window, cx| {
                        if event.button == MouseButton::Right {
                            menu.set(ContextMenu::Folder);
                            let focus = table.read(cx).focus_handle(cx);
                            window.focus(&focus, cx);
                            table.update(cx, |table, cx| {
                                table.set_right_clicked_row(Some(NO_ROW), cx);
                            });
                        }
                    })
                    .child(
                        DataTable::new(&self.table)
                            .stripe(false)
                            .bordered(false)
                            .focus_ring(false),
                    )
                    .into_any_element()
            }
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
        // Files dropped anywhere in the pane but on a folder go into the open folder.
        let zone = drag_drop::mark(
            &self.drop_zones,
            Some(drag_drop::Zone::Open),
            Some(drag_drop::Scroller::Contents),
        );
        div()
            .relative()
            .size_full()
            .child(measure)
            .child(zone)
            .child(view)
            .children(
                notice.map(|notice| div().absolute().top_0().left_0().size_full().child(notice)),
            )
    }
}

/// Says what the browser was asked to open and can't, and why, as `Couldn't open notes.txt`.
fn tell_unopened(unopened: &Unopened, window: &mut Window, cx: &mut App) {
    file_commands::tell(
        NotificationType::Error,
        unopened.title(),
        Some(unopened.detail()),
        window,
        cx,
    );
}

/// How the settings say folders are listed: the folder tree lists every file besides.
fn list_options(settings: &Settings) -> ListOptions {
    ListOptions {
        show_hidden: settings.show_hidden,
        all_files: false,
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

/// The widths the folder tree may be drawn at beside the folder, in panes `width` wide: what
/// [`TREE_WIDTHS`] allows, as far as it leaves the folder [`MIN_FOLDER_WIDTH`]. The tree keeps its
/// width as the window is resized, so in a narrow window it gives way, rather than pushing the
/// folder past the window's edge, and it's as wide as before once there's room again.
fn tree_widths(width: Pixels) -> Range<Pixels> {
    let (narrowest, widest) = (*TREE_WIDTHS.start() as f32, *TREE_WIDTHS.end() as f32);
    let widest = widest.min(width.as_f32() - MIN_FOLDER_WIDTH).max(narrowest);
    px(narrowest)..px(widest)
}

impl Browser {
    /// The folder: the toolbar, the tree and the contents, and the status bar, where the
    /// browser's keys work. The viewer takes their place while a photo is open.
    fn render_browsing(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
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
            .on_action(cx.listener(|this, _: &ThreeByTwoThumbnails, _, cx| {
                this.set_thumbnail_shape(ThumbnailShape::ThreeByTwo, cx);
            }))
            .on_action(cx.listener(|this, _: &SquareThumbnails, _, cx| {
                this.set_thumbnail_shape(ThumbnailShape::Square, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyFiles, window, cx| {
                this.file_command(FileAction::Copy, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CutFiles, window, cx| this.cut(window, cx)))
            .on_action(cx.listener(|this, _: &PasteFiles, window, cx| this.paste(window, cx)))
            .on_action(cx.listener(|this, _: &CopyAsJpeg, window, cx| {
                this.file_command(FileAction::CopyAsJpeg, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyPath, window, cx| {
                this.file_command(FileAction::CopyPath, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Rename, window, cx| {
                this.file_command(FileAction::Rename, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveTo, window, cx| {
                this.file_command(FileAction::MoveTo, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyTo, window, cx| {
                this.file_command(FileAction::CopyTo, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeletePhoto, window, cx| {
                this.file_command(FileAction::Delete, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteAllPhotos, window, cx| {
                this.delete_all_photos(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowInExplorer, window, cx| {
                this.file_command(FileAction::ShowInExplorer, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowProperties, window, cx| {
                this.file_command(FileAction::ShowProperties, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowPhotoDetails, window, cx| {
                this.file_command(FileAction::ShowPhotoDetails, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewFolder, window, cx| this.new_folder(window, cx)))
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.undo(window, cx)))
            .on_action(cx.listener(|this, _: &Redo, window, cx| this.redo(window, cx)))
            .on_action(cx.listener(|this, _: &SortByName, _, cx| this.sort_by(SortKey::Name, cx)))
            .on_action(cx.listener(|this, _: &SortByModified, _, cx| {
                this.sort_by(SortKey::Modified, cx);
            }))
            .on_action(cx.listener(|this, _: &SortBySize, _, cx| this.sort_by(SortKey::Size, cx)))
            .on_action(cx.listener(|this, _: &SortByType, _, cx| this.sort_by(SortKey::Type, cx)))
            .on_action(cx.listener(|this, _: &SortAscending, _, cx| {
                this.sort_direction(SortDirection::Ascending, cx);
            }))
            .on_action(cx.listener(|this, _: &SortDescending, _, cx| {
                this.sort_direction(SortDirection::Descending, cx);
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
                                // The panes are as wide as the window.
                                .size_range(tree_widths(window.viewport_size().width))
                                // As in Explorer, resizing the window resizes the folder alone:
                                // without this, the tree would keep its share of the window.
                                .fixed()
                                .child(self.tree.clone()),
                        )
                        .child(
                            resizable_panel()
                                .size_range(px(MIN_FOLDER_WIDTH)..Pixels::MAX)
                                .child(self.render_contents(cx)),
                        ),
                ),
            )
            .child(self.render_status_bar(cx))
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The views mark where files can be dropped as they're drawn, after this.
        self.drop_zones.borrow_mut().new_frame();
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
            .on_action(cx.listener(|browser, _: &PinToTaskbar, window, cx| {
                browser.pin_to_taskbar(window, cx);
            }))
            .on_action(cx.listener(|_, _: &Exit, window, _| window.remove_window()))
            .size_full()
            .bg(background)
            .text_color(foreground)
            .when(menu_bar, |root| root.child(self.render_menu_bar(cx)))
            .map(|root| match &self.viewer {
                Some(viewer) => root.child(div().flex_1().min_h_0().child(viewer.clone())),
                None => root.child(self.render_browsing(window, cx)),
            })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::slice;
    use std::sync::Arc;
    use std::time::Duration;

    use gpui_kit::component::table::{ColumnSort, TableDelegate as _};
    use gpui_kit::component::{ActiveTheme as _, GlobalState, WindowExt as _};
    use gpui_kit::test::ClickOptions;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Bounds, ElementId, Entity, InputEvent as _, Modifiers,
        MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection,
        OwnedMenuItem, PinchEvent, Pixels, Point, RenderImage, ScrollDelta, ScrollEvent, Size,
        TestAppContext, TouchPhase, VisualTestContext, WindowBounds, WindowOptions, point, px,
        size,
    };
    use image::{Rgb, RgbImage, Rgba, RgbaImage};
    use tempfile::TempDir;

    use gpui_kit::component::slider::SliderEvent;
    use imangoe_core::browse::{Root, RootKind};
    use imangoe_core::clipboard::{MadeOf, Shared};
    use imangoe_core::grade::{GROUPS, looks};
    use imangoe_core::info::ImageInfo;
    use imangoe_core::shell::Opener;
    use imangoe_core::taskbar::Pinning;
    use imangoe_core::thumbnail::ThumbnailCache;
    use imangoe_core::title_bar::{self, TitleBar};

    use imangoe_core::dragdrop::{self, Answer, Drag, DragEnd, Keys};

    use super::drag_drop;
    use super::folder_tree::FolderTreeEvent;
    use super::state::ViewMode;
    use super::taskbar;
    use super::undo_stack::Direction;
    use super::{Browser, ThumbnailShape};
    use crate::commands::{
        self, CopyTo, FlipVertical, FullPhoto, OpenSettings, PinToTaskbar, Redo, ShowDetails,
        ShowShortcuts, SortBySize, SortDescending, SquareThumbnails, ThreeByTwoThumbnails, Undo,
    };
    use crate::delete::tests::TestBin;
    use crate::dialogs;
    use crate::launch::{self, Launch, Start};
    use crate::settings::{
        Accent, AppSettings, DarkTheme, SavedConflict, SavedSort, SortBy, ThemeChoice,
    };
    use crate::system::System;
    use crate::system::tests::{
        Dragged, Shown, TestClipboard, TestDrag, TestLama, TestShell, TestTaskbar,
    };
    use crate::themes;
    use crate::thumbnails::DISK_CACHE_LIMIT;
    use crate::thumbnails::tests::damage;
    use crate::viewer::{
        self, Adjustments, Aspect, Control, EditState, MAX_CURVE_SIDE, Making, MixSetting,
        PanelSection, Picked, ROWS_FROM, RetouchControl, TintSetting, ToneRange, open_sections,
    };
    use imangoe_core::geometry::Geometry;
    use imangoe_core::grade::Band;
    use imangoe_core::retouch;

    /// Sets up what the app sets up before its window opens. The settings are kept in memory, so
    /// the test never touches the real settings file.
    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            themes::init(cx);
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
        let system = System {
            bin,
            clipboard: TestClipboard::new(),
            shell: TestShell::new(),
            drag: TestDrag::new(),
            taskbar: TestTaskbar::new(),
            engines: TestLama::new().engines(),
        };
        open_window_on(start, cache, system, window_size, cx)
    }

    /// Opens another window, as [`open_window_sized`] does, asking `system` for the Recycle Bin,
    /// the clipboard and Explorer.
    fn open_window_on(
        start: &Path,
        cache: Option<Arc<ThumbnailCache>>,
        system: System,
        window_size: Size<Pixels>,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        let launch = Launch {
            start: Some(Start::Folder(start.to_path_buf())),
            unopened: None,
            pin_to_taskbar: false,
        };
        open_launched(launch, cache, system, window_size, cx)
    }

    /// Opens another window, as [`open_window_on`] does, on what `launch` says, as the app opens
    /// on what its command line names.
    fn open_launched(
        launch: Launch,
        cache: Option<Arc<ThumbnailCache>>,
        system: System,
        window_size: Size<Pixels>,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        let (window, browser) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    window_size,
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Browser::new(launch, cache, system, window, cx))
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
        scroll_holding(Modifiers::default(), position, delta, window, cx);
    }

    /// Scrolls as [`scroll_at`] does, holding `modifiers` down, such as Ctrl.
    fn scroll_holding(
        modifiers: Modifiers,
        position: Point<Pixels>,
        delta: ScrollDelta,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) {
        act(window, cx, |window, cx| {
            let moved = MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers,
            };
            window.dispatch_event(moved.to_platform_input(), cx);
            window.render_frame(cx);
            let scrolled = ScrollEvent {
                position,
                delta,
                modifiers,
                ..Default::default()
            };
            window.dispatch_event(scrolled.to_platform_input(), cx);
        });
    }

    /// The middle of a thumbnail tile, in the window.
    fn over_tile(index: usize, window: AnyWindowHandle, cx: &mut TestAppContext) -> Point<Pixels> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(("tile", index)).bounds().center()
        })
        .expect("find a tile")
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

    /// The items of a menu, with `(x)` around the greyed-out ones and `✓ ` before a checked one;
    /// not its lines or submenus.
    fn menu(name: &str, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let menus = GlobalState::global(cx).app_menus();
            let menu = menus
                .iter()
                .find(|menu| menu.name.as_ref() == name)
                .unwrap();
            menu_items(&menu.items)
        })
    }

    /// The items of the submenu `title` of a menu, as [`menu`] gives a menu's.
    fn submenu(name: &str, title: &str, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let menus = GlobalState::global(cx).app_menus();
            let menu = menus
                .iter()
                .find(|menu| menu.name.as_ref() == name)
                .unwrap();
            menu.items
                .iter()
                .find_map(|item| match item {
                    OwnedMenuItem::Submenu(submenu) if submenu.name.as_ref() == title => {
                        Some(menu_items(&submenu.items))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no {title} in the {name} menu"))
        })
    }

    /// The items among `items`, as [`menu`] gives them.
    fn menu_items(items: &[OwnedMenuItem]) -> Vec<String> {
        items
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

    /// A folder of 60 small PNGs, `01.png` to `60.png`: more rows than a window shows, whatever
    /// the thumbnail size.
    fn many_photos() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        for number in 1..=60 {
            png(&dir.path().join(format!("{number:02}.png")), 8, 8);
        }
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
        // No photo is open to step through, nor a shot to switch the format of.
        assert_eq!(
            menu("Go", cx)[3..],
            [
                "(Previous Photo)",
                "(Next Photo)",
                "(First Photo)",
                "(Last Photo)",
                "(Previous Format)",
                "(Next Format)"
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

    /// Picks the theme and the dark theme as the Settings dialog does, and says what the app
    /// shows: the theme's name, its background and the title bar it gives the window.
    fn pick_theme(
        theme: ThemeChoice,
        dark_theme: DarkTheme,
        cx: &mut TestAppContext,
    ) -> (String, title_bar::Rgb, TitleBar) {
        cx.update(|cx| {
            AppSettings::update(cx, |settings| {
                settings.theme = theme;
                settings.dark_theme = dark_theme;
            });
        });
        cx.run_until_parked();
        cx.read(|cx| {
            let theme = cx.theme();
            (
                theme.theme_name().to_string(),
                themes::rgb(theme.background),
                themes::title_bar(theme),
            )
        })
    }

    /// A color as `0xRRGGBB` says.
    fn level(hex: u32) -> title_bar::Rgb {
        let [_, red, green, blue] = hex.to_be_bytes();
        title_bar::Rgb { red, green, blue }
    }

    #[gpui_kit::test]
    fn the_theme_and_the_title_bar_follow_the_settings(cx: &mut TestAppContext) {
        let dir = folder();
        let _ = open(dir.path(), cx);

        let (name, background, bar) = pick_theme(ThemeChoice::Dark, DarkTheme::OneDarkPro, cx);
        assert_eq!(
            (name.as_str(), background),
            ("One Dark Pro", level(0x282c34))
        );
        assert_eq!(
            bar,
            TitleBar {
                dark: true,
                background: level(0x282c34),
                text: level(0xabb2bf),
                border: level(0x181a1f),
            }
        );

        // Dark already: the other dark theme takes its place.
        let (name, background, bar) = pick_theme(ThemeChoice::Dark, DarkTheme::Black, cx);
        assert_eq!(
            (name.as_str(), background),
            ("Default Dark", level(0x0a0a0a))
        );
        assert_eq!((bar.dark, bar.background), (true, level(0x171717)));

        for dark_theme in [DarkTheme::OneDarkPro, DarkTheme::Black] {
            let (name, background, bar) = pick_theme(ThemeChoice::Light, dark_theme, cx);
            assert_eq!(
                (name.as_str(), background),
                ("Default Light", level(0xffffff))
            );
            assert_eq!((bar.dark, bar.background), (false, level(0xf8f8f8)));
        }
        // The dark theme picked while light is the one dark takes.
        let (name, ..) = pick_theme(ThemeChoice::Dark, DarkTheme::Black, cx);
        assert_eq!(name, "Default Dark");
    }

    /// The accent of the name Settings offers.
    fn preset(name: &str) -> Accent {
        themes::ACCENTS
            .iter()
            .find(|preset| preset.name == name)
            .expect("an accent offered")
            .accent
    }

    /// The swatch of the accent named, in the Settings dialog's Accent row.
    fn swatch(name: &str) -> (&'static str, usize) {
        let at = themes::ACCENTS
            .iter()
            .position(|preset| preset.name == name);
        ("accent", at.expect("an accent offered"))
    }

    /// The primary color the theme draws, as an accent.
    fn primary(cx: &TestAppContext) -> Accent {
        cx.read(|cx| themes::accent_of(cx.theme().primary))
    }

    #[gpui_kit::test]
    fn the_accent_colors_one_dark_pro_alone(cx: &mut TestAppContext) {
        let dir = folder();
        let _ = open(dir.path(), cx);
        pick_theme(ThemeChoice::Dark, DarkTheme::OneDarkPro, cx);

        let purple = preset("Purple");
        cx.update(|cx| AppSettings::update(cx, |settings| settings.accent = purple));
        cx.run_until_parked();

        let (name, selected) = cx.read(|cx| {
            let theme = cx.theme();
            (theme.theme_name().to_string(), theme.list_active)
        });
        assert_eq!((name.as_str(), primary(cx)), ("One Dark Pro", purple));
        assert_eq!(themes::rgb(selected), level(0xc678dd));
        assert!((selected.a - 0.2).abs() < 0.01, "{}", selected.a);
        // Black has its own; One Dark Pro keeps the accent meanwhile.
        pick_theme(ThemeChoice::Dark, DarkTheme::Black, cx);
        assert_eq!(primary(cx), Accent([0xfa, 0xfa, 0xfa]));
        pick_theme(ThemeChoice::Dark, DarkTheme::OneDarkPro, cx);
        assert_eq!(primary(cx), purple);
    }

    #[gpui_kit::test]
    fn the_settings_pick_an_accent_and_keep_one_dragged_once_the_picker_closes(
        cx: &mut TestAppContext,
    ) {
        let dir = folder();
        let (window, _) = open(dir.path(), cx);
        pick_theme(ThemeChoice::Dark, DarkTheme::OneDarkPro, cx);
        let picker = cx
            .update_window(window, |_, window, cx| dialogs::open_settings(window, cx))
            .expect("open the settings");
        settle(window, cx);
        // The accent, and whether it's waiting to be saved.
        let accent = |cx: &TestAppContext| {
            cx.read(|cx| (AppSettings::get(cx).accent, AppSettings::is_unsaved(cx)))
        };
        let drag = |accent: Accent, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            picker.update(cx, |picker, cx| {
                picker.set_open(true, cx);
                picker.update_color(themes::hsla_of(accent), window, cx);
            });
        };

        // A swatch is picked at once and saved, and the picker opens on it.
        let purple = preset("Purple");
        act(window, cx, |window, cx| window.click(swatch("Purple"), cx));
        assert_eq!((accent(cx), primary(cx)), ((purple, false), purple));
        let opens_on = cx.read(|cx| picker.read(cx).value().map(themes::accent_of));
        assert_eq!(opens_on, Some(purple));

        // A color dragged in the picker shows at once, and is saved once the picker closes.
        let yellow = preset("Yellow");
        act(window, cx, |window, cx| drag(yellow, window, cx));
        assert_eq!((accent(cx), primary(cx)), ((yellow, true), yellow));
        act(window, cx, |_, cx| {
            picker.update(cx, |picker, cx| picker.set_open(false, cx));
        });
        assert_eq!(accent(cx), (yellow, false));

        // One picked from the picker's swatches closes it, and is saved at once.
        let rose = preset("Rose");
        act(window, cx, |window, cx| {
            picker.update(cx, |picker, cx| {
                picker.select_color(themes::hsla_of(rose), window, cx);
            });
        });
        assert_eq!(accent(cx), (rose, false));

        // While Black is the dark theme, the swatches take no clicks.
        cx.update(|cx| AppSettings::update(cx, |settings| settings.dark_theme = DarkTheme::Black));
        settle(window, cx);
        act(window, cx, |window, cx| window.click(swatch("Cyan"), cx));
        assert_eq!(accent(cx).0, rose);

        // A color dragged as the dialog closes is saved as the picker goes with it.
        cx.update(|cx| {
            AppSettings::update(cx, |settings| settings.dark_theme = DarkTheme::OneDarkPro);
        });
        let green = preset("Green");
        act(window, cx, |window, cx| drag(green, window, cx));
        assert_eq!(accent(cx), (green, true));
        drop(picker);
        act(window, cx, |window, cx| window.close_dialog(cx));
        let_motion_rest(window, cx);
        assert_eq!(accent(cx), (green, false));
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
                    .map(|path| grid.picture_of(path))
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
            grid.picture_of(&dir.path().join("a.png"))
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

        let thumbnail = cx.read(|cx| browser.read(cx).grid.read(cx).picture_of(&b));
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
                settings.thumbnail_shape = ThumbnailShape::Square;
                settings.tree_width = 320;
            });
        });

        let (_, browser) = open_window(dir.path(), None, cx);

        let (view, tile_size, shape, tree_width) = cx.read(|cx| {
            let browser = browser.read(cx);
            let grid = browser.grid.read(cx);
            (
                browser.state.read(cx).view(),
                grid.tile_size(),
                grid.shape(),
                browser.panes.read(cx).sizes().first().copied(),
            )
        });
        assert_eq!(view, ViewMode::Details);
        // Smallest first: c.jpg is 1 byte, a.jpg 4.
        assert_eq!(names(&browser, cx), ["Selects", "c.jpg", "b.jpg", "a.jpg"]);
        assert_eq!(tile_size, 224.);
        assert_eq!(shape, ThumbnailShape::Square);
        assert_eq!(tree_width, Some(px(320.)));
    }

    #[gpui_kit::test]
    fn the_view_menu_makes_the_tiles_three_by_two_or_square(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        let tile_height = |cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.find(("tile", 1_usize)).bounds().size.height
            })
            .expect("find a tile")
        };
        let shape_items = |cx: &TestAppContext| menu("View", cx)[2..4].to_vec();
        assert_eq!(shape_items(cx), ["✓ 3:2 Thumbnails", "Square Thumbnails"]);
        let three_by_two = tile_height(cx);

        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(SquareThumbnails), cx);
        });

        // Higher by what a square space has over a 3:2 one: 160 less 107 pixels.
        assert_eq!(tile_height(cx) - three_by_two, px(53.));
        assert_eq!(shape_items(cx), ["3:2 Thumbnails", "✓ Square Thumbnails"]);
        let shape = cx.read(|cx| AppSettings::get(cx).thumbnail_shape);
        assert_eq!(shape, ThumbnailShape::Square);

        // Details has no tiles to shape.
        act(window, cx, |window, cx| window.press("ctrl-2", cx));
        assert_eq!(shape_items(cx), ["(3:2 Thumbnails)", "(Square Thumbnails)"]);

        act(window, cx, |window, cx| window.press("ctrl-1", cx));
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(ThreeByTwoThumbnails), cx);
        });
        assert_eq!(tile_height(cx), three_by_two);
        let shape = cx.read(|cx| browser.read(cx).grid.read(cx).shape());
        assert_eq!(shape, ThumbnailShape::ThreeByTwo);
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

    /// Draws a frame, then gives the folder tree's width and where the folder's pane ends.
    fn panes(window: AnyWindowHandle, cx: &mut TestAppContext) -> (Pixels, Pixels) {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let tree = window.find("folder-tree").bounds();
            let folder = window.find("thumbnail-grid").bounds();
            (tree.size.width, folder.right())
        })
        .expect("measure the panes")
    }

    #[gpui_kit::test]
    fn the_folder_tree_keeps_its_width_as_the_window_is_resized(cx: &mut TestAppContext) {
        let dir = folder();
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.tree_width = 300));
        let (window, _) = open_window(dir.path(), None, cx);
        assert_eq!(panes(window, cx), (px(300.), px(1000.)));

        // As when the window is maximized, then restored: the folder takes what changed.
        for width in [1600., 1000.] {
            cx.simulate_window_resize(window, size(px(width), px(700.)));
            settle(window, cx);
            assert_eq!(panes(window, cx), (px(300.), px(width)), "at {width}");
        }
        assert_eq!(cx.read(|cx| AppSettings::get(cx).tree_width), 300);
    }

    #[gpui_kit::test]
    fn a_window_too_narrow_for_the_folder_tree_narrows_it(cx: &mut TestAppContext) {
        let dir = folder();
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.tree_width = 600));
        let (window, _) = open_window(dir.path(), None, cx);
        assert_eq!(panes(window, cx), (px(600.), px(1000.)));

        // The narrowest the window goes: the folder keeps 100 pixels, inside the window.
        cx.simulate_window_resize(window, size(px(640.), px(700.)));
        settle(window, cx);
        assert_eq!(panes(window, cx), (px(540.), px(640.)));

        // With room again, the tree is as wide as it was.
        cx.simulate_window_resize(window, size(px(1000.), px(700.)));
        settle(window, cx);
        assert_eq!(panes(window, cx), (px(600.), px(1000.)));
        assert_eq!(cx.read(|cx| AppSettings::get(cx).tree_width), 600);
    }

    #[gpui_kit::test]
    fn ctrl_and_the_wheel_make_the_thumbnails_larger_or_smaller(cx: &mut TestAppContext) {
        let dir = many_photos();
        let (window, browser) = open(dir.path(), cx);
        let over_the_grid = over_tile(0, window, cx);
        let control = cx.update(|cx| Modifiers::secondary_key(cx));
        // The tile size, the slider's, and how far down the grid is scrolled.
        let shown = |cx: &TestAppContext| {
            cx.read(|cx| {
                let browser = browser.read(cx);
                let grid = browser.grid.read(cx);
                let slider = browser.size_slider.read(cx).value().end();
                (grid.tile_size(), slider, grid.scrolled())
            })
        };
        let saved = |cx: &TestAppContext| cx.read(|cx| AppSettings::get(cx).thumbnail_size);
        let notches = |notches: f32| ScrollDelta::Lines(point(0., 3. * notches));

        // A notch up makes the tiles two steps of the slider larger, and the slider follows. The
        // grid doesn't scroll.
        scroll_holding(control, over_the_grid, notches(1.), window, cx);
        assert_eq!(shown(cx), (176., 176., px(0.)));
        // The size is kept once the wheel has stopped for a moment.
        assert_eq!(saved(cx), 160);
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        assert_eq!(saved(cx), 176);

        scroll_holding(control, over_the_grid, notches(-2.), window, cx);
        assert_eq!(shown(cx), (144., 144., px(0.)));

        // Turned past either end, the size stops there.
        scroll_holding(control, over_the_grid, notches(20.), window, cx);
        assert_eq!(shown(cx), (320., 320., px(0.)));
        scroll_holding(control, over_the_grid, notches(-20.), window, cx);
        assert_eq!(shown(cx), (96., 96., px(0.)));
        // Down at the smallest size, nothing changes, and the grid still doesn't scroll. (While
        // the size changes, the grid scrolls back to the entries in view anyway.)
        scroll_holding(control, over_the_grid, notches(-1.), window, cx);
        assert_eq!(shown(cx), (96., 96., px(0.)));

        // Two fingers on a touchpad: a little isn't a notch yet, and a long way goes to the end.
        let fingers = |y: f32| ScrollDelta::Pixels(point(px(0.), px(y)));
        scroll_holding(control, over_the_grid, fingers(-1.), window, cx);
        assert_eq!(shown(cx), (96., 96., px(0.)));
        scroll_holding(control, over_the_grid, fingers(2000.), window, cx);
        assert_eq!(shown(cx), (320., 320., px(0.)));

        // Right after a key, the pointer, which hasn't moved, still turns the size: the tiles
        // under it don't count as hovered until it moves, but the grid takes the wheel anyway.
        act(window, cx, |window, cx| window.press("right", cx));
        act(window, cx, |window, cx| {
            let turned = ScrollEvent {
                position: over_the_grid,
                delta: notches(-1.),
                modifiers: control,
                ..Default::default()
            };
            window.dispatch_event(turned.to_platform_input(), cx);
        });
        assert_eq!(shown(cx), (304., 304., px(0.)));

        // Without Ctrl, the wheel scrolls.
        scroll_at(over_the_grid, notches(-1.), window, cx);
        let (size, _, scrolled) = shown(cx);
        assert_eq!(size, 304.);
        assert!(scrolled > px(0.), "scrolled {scrolled:?}");

        // Details has no tiles to size.
        act(window, cx, |window, cx| window.press("ctrl-2", cx));
        scroll_holding(control, over_the_grid, notches(-1.), window, cx);
        assert_eq!(shown(cx).0, 304.);
    }

    #[gpui_kit::test]
    fn keeps_the_size_the_wheel_came_to_as_the_window_closes(cx: &mut TestAppContext) {
        let dir = many_photos();
        let (window, browser) = open(dir.path(), cx);
        let over_the_grid = over_tile(0, window, cx);
        let control = cx.update(|cx| Modifiers::secondary_key(cx));
        let saved = |cx: &TestAppContext| cx.read(|cx| AppSettings::get(cx).thumbnail_size);
        scroll_holding(
            control,
            over_the_grid,
            ScrollDelta::Lines(point(0., 3.)),
            window,
            cx,
        );
        assert_eq!(saved(cx), 160);

        // Before the wheel's moment is over.
        cx.update_window(window, |_, window, _| window.remove_window())
            .expect("close the window");
        drop(browser);
        cx.update(|_| {});

        assert_eq!(saved(cx), 176);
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

        // On the first photo. Photos move by format from the folder, not from the viewer, but the
        // other file commands work on the photo shown. Only an edit is saved as a JPEG.
        assert_eq!(
            menu("File", cx),
            [
                "(Open)",
                "Close Photo",
                "(Save as JPEG…)",
                "(Save as Look…)",
                "(New Folder…)",
                "Rename…",
                "Move to…",
                "Copy to…",
                "Delete…",
                "(Delete All Photos…)",
                "Show in Explorer",
                "Properties",
                "Photo Details…",
                "Settings…",
                "Exit"
            ]
        );
        assert_eq!(
            submenu("File", "Move by Format", cx),
            ["(Selected Photos…)", "(All Photos…)"]
        );
        assert_eq!(
            menu("View", cx)[..5],
            [
                "(Thumbnails)",
                "(Details)",
                "(3:2 Thumbnails)",
                "(Square Thumbnails)",
                "(Refresh)"
            ]
        );
        // Photo by photo, there's no format to switch to.
        assert_eq!(
            menu("Go", cx),
            [
                "(Back)",
                "(Forward)",
                "(Up)",
                "(Previous Photo)",
                "Next Photo",
                "(First Photo)",
                "Last Photo",
                "(Previous Format)",
                "(Next Format)"
            ]
        );

        act(window, cx, |window, cx| window.press("end", cx));
        assert_eq!(
            menu("Go", cx)[3..7],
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
            menu("File", cx)[..9],
            [
                "Open",
                "(Close Photo)",
                "(Save as JPEG…)",
                "(Save as Look…)",
                "New Folder…",
                "Rename…",
                "Move to…",
                "Copy to…",
                "Delete…"
            ]
        );
        assert_eq!(
            submenu("File", "Move by Format", cx),
            ["Selected Photos…", "All Photos…"]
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
        let zoom_items = |cx: &TestAppContext| menu("View", cx)[5..9].to_vec();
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
        assert_eq!(label("viewer-place", window, cx), "1 / 2 shots");
        assert!(pressed("viewer-side-by-side", window, cx));
        assert!(!pressed("viewer-step-by-photo", window, cx));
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
        assert_eq!(label("viewer-place", window, cx), "2 / 2 shots");
        assert!(cell_names(window, cx).is_empty());
        for picture in &pair {
            assert!(!on_gpu(picture, window, cx));
        }

        // Left comes back to the pair, at once from what was kept of it, opening the HIF again, the
        // format stepped away from, though the PNG's name had none: the zoom follows the HIF.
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
        assert_eq!(label("viewer-dimensions", window, cx), "6192 × 4128");

        // Esc goes back to the folder with the HIF selected, and the next photo opened shows
        // side by side too.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(focus(&browser, cx), Some(2));
        for picture in &pair {
            assert!(!on_gpu(picture, window, cx));
        }
        act(window, cx, |window, cx| {
            window.double_click(("tile", 2_usize), cx)
        });
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);

        // Side by side again in the toolbar changes nothing; Photo shows the photo open alone,
        // and the place counts photos again.
        act(window, cx, |window, cx| {
            window.click("viewer-side-by-side", cx)
        });
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);
        act(window, cx, |window, cx| {
            window.click("viewer-step-by-photo", cx)
        });
        assert!(cell_names(window, cx).is_empty());
        assert_eq!(label("viewer-name", window, cx), "DSC00001.HIF");
        assert_eq!(label("viewer-place", window, cx), "2 / 3");
        assert!(!cx.read(|cx| AppSettings::get(cx).side_by_side));
        // The keyboard stays with the viewer.
        act(window, cx, |window, cx| window.press("s", cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);
    }

    /// Whether a button that's on or off, as the viewer's ways of stepping, is on.
    fn pressed(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).checked() == Some(true)
        })
        .expect("read the window")
    }

    /// Presses Tab until the element `id` has the keyboard.
    fn tab_to(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) {
        for _ in 0..30 {
            act(window, cx, |window, cx| window.press("tab", cx));
            let there = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.find(id).focused() == Some(true)
                })
                .expect("read the window");
            if there {
                return;
            }
        }
        panic!("Tab never reached {id}");
    }

    /// The pictures the viewer's frames drew since this was last asked.
    fn take_drawn(browser: &Entity<Browser>, cx: &mut TestAppContext) -> Vec<gpui_kit::ImageId> {
        cx.update(|cx| {
            let viewer = browser.read(cx).viewer.clone().expect("an open photo");
            viewer.update(cx, |viewer, _| viewer.take_drawn())
        })
    }

    #[gpui_kit::test]
    fn the_ways_of_stepping_switch_from_the_keyboard_too(cx: &mut TestAppContext) {
        let dir = three_shots();
        // Entries: DSC00001.jpg, DSC00001.png, DSC00002.png, DSC00003.jpg, DSC00003.png.
        let (window, _) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });

        // Enter on Shot steps by shot, and the keyboard goes back to the photo.
        tab_to("viewer-step-by-shot", window, cx);
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(pressed("viewer-step-by-shot", window, cx));
        assert!(cx.read(|cx| AppSettings::get(cx).step_by_shot));
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");

        // Space on Side by side shows the shots side by side.
        tab_to("viewer-side-by-side", window, cx);
        act(window, cx, |window, cx| window.press("space", cx));
        assert!(pressed("viewer-side-by-side", window, cx));
        act(window, cx, |window, cx| window.press("left", cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.jpg", "DSC00001.png"]);
    }

    /// A folder of three shots of small JPEGs and PNGs: two of both formats, and between them one
    /// of a PNG alone.
    fn three_shots() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        for name in ["DSC00001.jpg", "DSC00003.jpg"] {
            jpeg(&dir.path().join(name), 30, 20);
        }
        for name in ["DSC00001.png", "DSC00002.png", "DSC00003.png"] {
            png(&dir.path().join(name), 30, 20);
        }
        dir
    }

    #[gpui_kit::test]
    fn steps_by_shot_with_the_format_open_shown_alone(cx: &mut TestAppContext) {
        let dir = three_shots();
        // Entries: DSC00001.jpg, DSC00001.png, DSC00002.png, DSC00003.jpg, DSC00003.png.
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        assert_eq!(label("viewer-place", window, cx), "1 / 5");
        assert!(menu("View", cx).contains(&"✓ Step by Photo".to_owned()));
        assert!(pressed("viewer-step-by-photo", window, cx));
        // Photo by photo, there's no format to pick, and the photo's name is in the status bar.
        assert!(!shows("viewer-format", window, cx));
        assert!(!shows("viewer-shot-name", window, cx));

        // Shift+S steps from name to name, with the JPEG alone: the toolbar says so, the photo
        // has its name in its corner, and the place counts shots.
        act(window, cx, |window, cx| window.press("shift-s", cx));
        assert!(cx.read(|cx| AppSettings::get(cx).step_by_shot));
        assert!(menu("View", cx).contains(&"✓ Step by Shot".to_owned()));
        assert!(pressed("viewer-step-by-shot", window, cx));
        assert!(!pressed("viewer-step-by-photo", window, cx));
        assert!(cell_names(window, cx).is_empty());
        assert_eq!(label("viewer-name", window, cx), "DSC00001.jpg");
        assert_eq!(says("viewer-shot-name", window, cx), "DSC00001.jpg");
        assert_eq!(says("viewer-format", window, cx), "JPG");
        assert_eq!(label("viewer-place", window, cx), "1 / 3 shots");

        // A name without a JPEG shows its PNG, saying it has none, and the next name its JPEG
        // again.
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");
        assert_eq!(says("viewer-shot-name", window, cx), "DSC00002.png");
        assert_eq!(says("viewer-format", window, cx), "PNG, no JPG");
        assert_eq!(label("viewer-place", window, cx), "2 / 3 shots");
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00003.jpg");
        assert_eq!(label("viewer-place", window, cx), "3 / 3 shots");
        assert!(menu("Go", cx).contains(&"(Next Shot)".to_owned()));

        // Esc goes back to the folder with the photo shown selected, and the next photo opened
        // steps by shot too, in its own format.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(focus(&browser, cx), Some(3));
        act(window, cx, |window, cx| {
            window.double_click(("tile", 4_usize), cx)
        });
        assert_eq!(label("viewer-name", window, cx), "DSC00003.png");
        assert_eq!(label("viewer-place", window, cx), "3 / 3 shots");
        act(window, cx, |window, cx| window.press("home", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.png");

        // Side by side keeps Step by Shot for once it's off; Shift+S goes from it to stepping by
        // shot alone, at once.
        act(window, cx, |window, cx| window.press("s", cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.jpg", "DSC00001.png"]);
        assert!(menu("View", cx).contains(&"Step by Shot".to_owned()));
        assert!(!disabled("viewer-step-by-shot", window, cx));
        assert!(!pressed("viewer-step-by-shot", window, cx));
        assert!(!shows("viewer-format", window, cx));
        act(window, cx, |window, cx| window.press("shift-s", cx));
        assert!(cell_names(window, cx).is_empty());
        assert!(!cx.read(|cx| AppSettings::get(cx).side_by_side));
        assert!(cx.read(|cx| AppSettings::get(cx).step_by_shot));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.png");
        assert_eq!(label("viewer-place", window, cx), "1 / 3 shots");

        // The toolbar goes from each way to any other, leaving the keyboard with the viewer; a
        // click on the one on changes nothing.
        act(window, cx, |window, cx| {
            window.click("viewer-step-by-shot", cx)
        });
        assert!(pressed("viewer-step-by-shot", window, cx));
        assert_eq!(label("viewer-place", window, cx), "1 / 3 shots");
        act(window, cx, |window, cx| {
            window.click("viewer-side-by-side", cx)
        });
        assert_eq!(cell_names(window, cx), ["DSC00001.jpg", "DSC00001.png"]);
        assert!(cx.read(|cx| AppSettings::get(cx).side_by_side));
        act(window, cx, |window, cx| {
            window.click("viewer-step-by-photo", cx)
        });
        assert!(cell_names(window, cx).is_empty());
        let (side_by_side, by_shot) = cx.read(|cx| {
            let settings = AppSettings::get(cx);
            (settings.side_by_side, settings.step_by_shot)
        });
        assert!(!side_by_side && !by_shot);
        assert!(menu("View", cx).contains(&"✓ Step by Photo".to_owned()));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.png");
        assert_eq!(label("viewer-place", window, cx), "2 / 5");
        act(window, cx, |window, cx| window.press("shift-s", cx));
        assert_eq!(label("viewer-place", window, cx), "1 / 3 shots");
    }

    #[gpui_kit::test]
    fn stepping_by_shot_the_format_shown_is_picked_or_switched_with_up_and_down(
        cx: &mut TestAppContext,
    ) {
        let dir = three_shots();
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.step_by_shot = true));
        let (window, browser) = open_window(dir.path(), None, cx);
        // Entries: DSC00001.jpg, DSC00001.png, DSC00002.png, DSC00003.jpg, DSC00003.png. The JPEG
        // is opened, alone.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        assert_eq!(says("viewer-format", window, cx), "JPG");

        // The menu has the shot's photos. The PNG picked shows in the JPEG's place, selected in
        // the folder, and steps open PNGs from now on.
        act(window, cx, |window, cx| {
            window.click("viewer-format-menu", cx)
        });
        assert_eq!(popup(window, cx), ["DSC00001.jpg", "DSC00001.png"]);
        choose("DSC00001.png", window, cx);
        assert_eq!(label("viewer-name", window, cx), "DSC00001.png");
        assert_eq!(says("viewer-shot-name", window, cx), "DSC00001.png");
        assert_eq!(says("viewer-format", window, cx), "PNG");
        assert_eq!(label("viewer-place", window, cx), "1 / 3 shots");
        assert_eq!(focus(&browser, cx), Some(1));
        // Up and Down go on from there at once.
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.jpg");
        act(window, cx, |window, cx| window.press("up", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.png");
        // The keyboard is the viewer's: a shot of one photo has no other format to pick.
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");
        assert!(disabled("viewer-format-menu", window, cx));
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00003.png");
        assert!(menu("Go", cx).contains(&"Next Format".to_owned()));

        // Down and Up go round the shot's formats, and steps open the one shown.
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00003.jpg");
        assert_eq!(focus(&browser, cx), Some(3));
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00003.png");
        act(window, cx, |window, cx| window.press("up", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00003.jpg");
        act(window, cx, |window, cx| window.press("left", cx));
        assert_eq!(says("viewer-format", window, cx), "PNG, no JPG");
        // A shot of one photo has none to go round.
        assert!(menu("Go", cx).contains(&"(Next Format)".to_owned()));
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");
        act(window, cx, |window, cx| window.press("left", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.jpg");
        // Stepping stops a while: steps that close together passed the photos by, as a held
        // key does, and the one it stops on is made now.
        cx.executor().advance_clock(Duration::from_millis(200));
        settle(window, cx);

        // Photo by photo, and side by side, there's no format to switch: the menu goes, and Up
        // and Down do nothing.
        act(window, cx, |window, cx| {
            window.click("viewer-step-by-photo", cx)
        });
        assert!(!shows("viewer-format", window, cx));
        assert!(!shows("viewer-shot-name", window, cx));
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.jpg");
        assert_eq!(label("viewer-place", window, cx), "1 / 5");
        act(window, cx, |window, cx| window.press("s", cx));
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.jpg", "DSC00001.png"]);
        assert_eq!(focus(&browser, cx), Some(0));
    }

    #[gpui_kit::test]
    fn stepping_by_shot_the_photo_is_named_on_it_full_screen_too_but_not_while_editing(
        cx: &mut TestAppContext,
    ) {
        let dir = three_shots();
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.step_by_shot = true));
        let (window, _) = open_window(dir.path(), None, cx);
        // Entries: DSC00001.jpg, DSC00001.png, DSC00002.png, DSC00003.jpg, DSC00003.png.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        assert_eq!(says("viewer-shot-name", window, cx), "DSC00001.jpg");

        // Full screen has no toolbar or status bar: the name on the photo says which shows.
        act(window, cx, |window, cx| window.press("f11", cx));
        assert!(full_screen(window, cx));
        assert!(!shows("viewer-format", window, cx));
        assert_eq!(says("viewer-shot-name", window, cx), "DSC00001.jpg");
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(says("viewer-shot-name", window, cx), "DSC00001.png");
        act(window, cx, |window, cx| window.press("f11", cx));

        // While editing, the panel's header names the photo, and nothing steps or switches: the
        // ways of stepping and the format menu wait, and Down goes on to the edit.
        act(window, cx, |window, cx| window.press("e", cx));
        assert!(!shows("viewer-shot-name", window, cx));
        assert!(disabled("viewer-step-by-photo", window, cx));
        assert!(disabled("viewer-format-menu", window, cx));
        assert!(menu("Go", cx).contains(&"(Next Format)".to_owned()));
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.png");
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(says("viewer-shot-name", window, cx), "DSC00001.png");
        assert!(!disabled("viewer-format-menu", window, cx));
    }

    #[gpui_kit::test]
    fn the_name_on_the_photo_is_the_one_of_the_picture_on_screen(cx: &mut TestAppContext) {
        let dir = three_shots();
        let (window, browser) = open(dir.path(), cx);
        // Entries: DSC00001.jpg, DSC00001.png, ... Photo by photo, from the JPEG.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });

        // A step to the PNG, not made ahead, leaves the JPEG on screen meanwhile: stepping by
        // shot from then, the name on it is the JPEG's, until the PNG's picture shows.
        cx.update(|cx| {
            let viewer = browser.read(cx).viewer.clone().expect("an open photo");
            viewer.update(cx, |viewer, _| viewer.forget_made_ahead());
        });
        press_now("right", window, cx);
        press_now("shift-s", window, cx);
        assert_eq!(label("viewer-name", window, cx), "DSC00001.png");
        assert_eq!(says("viewer-shot-name", window, cx), "DSC00001.jpg");
        settle(window, cx);
        assert_eq!(says("viewer-shot-name", window, cx), "DSC00001.png");
    }

    #[gpui_kit::test]
    fn below_half_a_format_switched_to_waits_for_its_copy_at_the_zoom(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        jpeg(&dir.path().join("wide.jpg"), 3000, 1950);
        png(&dir.path().join("wide.png"), 3000, 1950);
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.step_by_shot = true));
        let (window, browser) = open_window_sized(dir.path(), None, size(px(500.), px(350.)), cx);
        // Entries: wide.jpg, wide.png. The JPEG is opened, alone, and zoomed in to a third, under
        // half its size, where it's drawn from its full picture shrunk to the zoom once the zoom
        // keeps still.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("ctrl-=", cx));
        assert_eq!(label("viewer-zoom", window, cx), "33%");
        cx.executor().advance_clock(Duration::from_millis(200));
        settle(window, cx);
        let made_ahead = neighbors(&browser, cx)
            .into_iter()
            .find(|(name, _)| name == "wide.png")
            .and_then(|(_, picture)| picture)
            .expect("the PNG made ahead to fit");
        take_drawn(&browser, cx);

        // Switched to, the PNG is drawn there once its full picture is shrunk to the zoom: the
        // JPEG stays on screen until then, never the PNG's picture made ahead, drawn larger.
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(label("viewer-name", window, cx), "wide.png");
        assert_eq!(label("viewer-zoom", window, cx), "33%");
        let drawn = take_drawn(&browser, cx);
        assert!(!drawn.contains(&made_ahead.id));
        assert_eq!(drawn.last(), Some(&viewer_picture(&browser, cx).id));
    }

    #[gpui_kit::test]
    fn a_format_switched_to_shows_at_once_and_zoomed_in_where_the_last_one_was(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        png(&dir.path().join("large.png"), 1800, 1200);
        jpeg(&dir.path().join("large.jpg"), 900, 600);
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.step_by_shot = true));
        // A window small enough that 100% is past Fit for both.
        let (window, browser) = open_window_sized(dir.path(), None, size(px(500.), px(350.)), cx);
        // Entries: large.jpg, large.png. The JPEG is opened, alone.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        let jpg = viewer_picture(&browser, cx);

        // At Fit, the PNG was made ahead: it shows at once, in the JPEG's place.
        press_now("down", window, cx);
        assert_eq!(label("viewer-name", window, cx), "large.png");
        let png_fitted = viewer_picture(&browser, cx);
        assert!(on_gpu(&png_fitted, window, cx));
        assert!(!on_gpu(&jpg, window, cx));
        settle(window, cx);

        // Zoomed in to 100%, the JPEG, half the PNG's size, is drawn where the PNG was, at 200%;
        // the PNG stays on screen until the JPEG's full picture is made. The switch comes a
        // while after the last, so it doesn't pass the JPEG by, as a held key would.
        act(window, cx, |window, cx| window.press("ctrl-alt-0", cx));
        assert_eq!(label("viewer-zoom", window, cx), "100%");
        let path = |name: &str| dir.path().join(name);
        let before = bounds_in_cell(&browser, &path("large.png"), cx);
        let png_full = viewer_picture(&browser, cx);
        cx.executor().advance_clock(Duration::from_millis(200));
        press_now("down", window, cx);
        assert_eq!(label("viewer-name", window, cx), "large.jpg");
        assert!(on_gpu(&png_full, window, cx));
        settle(window, cx);
        assert!(!on_gpu(&png_full, window, cx));
        assert_eq!(label("viewer-zoom", window, cx), "200%");
        let after = bounds_in_cell(&browser, &path("large.jpg"), cx);
        assert!(close_to((before.0, before.1), (after.0, after.1)));
        assert!(close_to((before.2, before.3), (after.2, after.3)));
        assert_eq!(shown(&browser, cx)[0].1, Some(900));

        // Back to the PNG, it's at 100% again.
        cx.executor().advance_clock(Duration::from_millis(200));
        act(window, cx, |window, cx| window.press("up", cx));
        assert_eq!(label("viewer-zoom", window, cx), "100%");
        assert_eq!(shown(&browser, cx)[0].1, Some(1800));

        // Switched to the JPEG, not made ahead this time, and back before its size is read, the
        // PNG comes back at 100% where it was, not fitted.
        let before = bounds_in_cell(&browser, &path("large.png"), cx);
        cx.update(|cx| {
            let viewer = browser.read(cx).viewer.clone().expect("an open photo");
            viewer.update(cx, |viewer, _| viewer.forget_made_ahead());
        });
        cx.executor().advance_clock(Duration::from_millis(200));
        press_now("down", window, cx);
        press_now("up", window, cx);
        cx.executor().advance_clock(Duration::from_millis(200));
        settle(window, cx);
        assert_eq!(label("viewer-name", window, cx), "large.png");
        assert_eq!(label("viewer-zoom", window, cx), "100%");
        let after = bounds_in_cell(&browser, &path("large.png"), cx);
        assert!(close_to((before.0, before.1), (after.0, after.1)));
        assert_eq!(shown(&browser, cx)[0].1, Some(1800));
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
        assert_eq!(label("viewer-place", window, cx), "1 / 2 shots");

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
    fn stepping_by_shot_offers_every_format_of_the_name_to_delete(cx: &mut TestAppContext) {
        let dir = pair();
        let bin = TestBin::new();
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.step_by_shot = true));
        let window_size = size(px(1000.), px(700.));
        let (window, browser) = open_window_with(dir.path(), None, bin.clone(), window_size, cx);
        // Entries: Selects, DSC00001.ARW, DSC00001.HIF, DSC00002.png. The HIF is opened, alone.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 2_usize), cx)
        });
        assert!(cell_names(window, cx).is_empty());
        assert_eq!(label("viewer-place", window, cx), "1 / 2 shots");

        // Copy Path takes every format of the name, as side by side.
        act(window, cx, |window, cx| window.press("alt-shift-c", cx));
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        let quoted = |name: &str| format!("\"{}\"", dir.path().join(name).display());
        assert_eq!(
            text,
            Some(format!(
                "{}\n{}",
                quoted("DSC00001.ARW"),
                quoted("DSC00001.HIF")
            ))
        );

        // Both formats are offered to delete, ticked.
        act(window, cx, |window, cx| window.press("delete", cx));
        assert_eq!(
            label("delete-question", window, cx),
            "Move these photos to the Recycle Bin?"
        );
        assert_eq!(ticked(0, window, cx), Some(true));
        assert_eq!(ticked(1, window, cx), Some(true));

        // The ARW unticked stays, and shows in the HIF's place, selected.
        act(window, cx, |window, cx| {
            window.click(("delete-file", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(bin.recycled(), ["DSC00001.HIF"]);
        assert!(cell_names(window, cx).is_empty());
        assert_eq!(label("viewer-name", window, cx), "DSC00001.ARW");
        assert_eq!(label("viewer-dimensions", window, cx), "1616 × 1080");
        assert_eq!(label("viewer-place", window, cx), "1 / 2 shots");
        assert_eq!(focus(&browser, cx), Some(1));

        // The last format of the name goes too, and the next name shows.
        act(window, cx, |window, cx| window.press("delete", cx));
        assert_eq!(
            label("delete-question", window, cx),
            "Move DSC00001.ARW to the Recycle Bin?"
        );
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");
        assert_eq!(names(&browser, cx), ["Selects", "DSC00002.png"]);
    }

    #[gpui_kit::test]
    fn stepping_by_shot_the_last_picture_stays_until_the_photo_in_its_place_shows(
        cx: &mut TestAppContext,
    ) {
        let dir = pair();
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.step_by_shot = true));
        let (window, browser) = open_window(dir.path(), None, cx);
        // Entries: Selects, DSC00001.ARW, DSC00001.HIF, DSC00002.png. The HIF is opened, alone.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 2_usize), cx)
        });
        let hif = viewer_picture(&browser, cx);
        assert!(on_gpu(&hif, window, cx));

        // The HIF goes, as another program could take it, before the ARW was made ahead, and the
        // folder is listed again: the ARW takes its place, and until the ARW has a picture, the
        // HIF's stays on screen.
        fs::remove_file(dir.path().join("DSC00001.HIF")).unwrap();
        cx.update_window(window, |_, window, cx| {
            let (entries, viewer) = {
                let browser = browser.read(cx);
                let entries: Vec<_> = browser
                    .state
                    .read(cx)
                    .entries()
                    .iter()
                    .filter(|entry| entry.name != "DSC00001.HIF")
                    .cloned()
                    .collect();
                (entries, browser.viewer.clone().expect("an open photo"))
            };
            viewer.update(cx, |viewer, cx| {
                viewer.forget_made_ahead();
                viewer.update_entries(&entries, cx);
            });
            window.render_frame(cx);
        })
        .expect("list the folder again");
        assert_eq!(label("viewer-name", window, cx), "DSC00001.ARW");
        assert!(on_gpu(&hif, window, cx));

        // Once the ARW's picture is made, it's drawn in the HIF's place.
        settle(window, cx);
        assert!(!on_gpu(&hif, window, cx));
        assert!(on_gpu(&viewer_picture(&browser, cx), window, cx));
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
            submenu("File", "Move by Format", cx),
            ["(Selected Photos…)", "All Photos…"]
        );

        // A folder alone has no photos to move.
        act(window, cx, |window, cx| window.click(("tile", 0_usize), cx));
        assert_eq!(
            submenu("File", "Move by Format", cx)[0],
            "(Selected Photos…)"
        );
        act(window, cx, |window, cx| window.press("ctrl-m", cx));
        assert!(!dialog_open(window, cx));

        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        assert_eq!(submenu("File", "Move by Format", cx)[0], "Selected Photos…");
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

    /// A folder with a folder holding a photo, two photos, and two files that aren't photos.
    fn files() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Selects")).unwrap();
        png(&dir.path().join("Selects").join("pick.png"), 30, 20);
        png(&dir.path().join("a.png"), 30, 20);
        png(&dir.path().join("b.png"), 20, 30);
        fs::write(dir.path().join("edit.psd"), "layers").unwrap();
        fs::write(dir.path().join("notes.txt"), "a note").unwrap();
        dir
    }

    /// Opens a browser on `start` as [`open_doubled`] does, with the folder tree showing `start`
    /// alone, as a card in a reader, in place of the drives.
    fn open_with_card(
        start: &Path,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>, Doubles) {
        let (window, browser, doubles) = open_doubled(start, cx);
        let card = Root {
            path: start.to_path_buf(),
            name: "Card".to_owned(),
            kind: RootKind::Removable,
            ready: true,
        };
        act(window, cx, |_, cx| {
            let tree = browser.read(cx).tree.clone();
            tree.update(cx, |tree, cx| tree.set_drives(vec![card], cx));
        });
        (window, browser, doubles)
    }

    /// The names the folder tree shows, top to bottom.
    fn tree_rows(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| browser.read(cx).tree.read(cx).row_names())
    }

    /// The name of the row the folder tree highlights.
    fn tree_highlight(browser: &Entity<Browser>, cx: &TestAppContext) -> Option<String> {
        cx.read(|cx| browser.read(cx).tree.read(cx).highlighted_name())
    }

    /// Clicks the folder tree's first row called `name`, or with `twice`, double-clicks it.
    fn click_row(
        name: &str,
        twice: bool,
        window: AnyWindowHandle,
        browser: &Entity<Browser>,
        cx: &mut TestAppContext,
    ) {
        let id = cx.read(|cx| browser.read(cx).tree.read(cx).row_named(name));
        act(window, cx, |window, cx| {
            if twice {
                window.double_click(("folder-tree-row", id), cx);
            } else {
                window.click(("folder-tree-row", id), cx);
            }
        });
    }

    /// Clicks the arrow of the folder tree's first row called `name`, which expands or collapses
    /// it.
    fn click_arrow(
        name: &str,
        window: AnyWindowHandle,
        browser: &Entity<Browser>,
        cx: &mut TestAppContext,
    ) {
        let id = cx.read(|cx| browser.read(cx).tree.read(cx).row_named(name));
        act(window, cx, |window, cx| {
            window.click(("folder-tree-chevron", id), cx);
        });
    }

    fn location(browser: &Entity<Browser>, cx: &TestAppContext) -> Option<PathBuf> {
        cx.read(|cx| {
            let state = browser.read(cx).state.read(cx);
            state.location().map(Path::to_path_buf)
        })
    }

    #[gpui_kit::test]
    fn the_folder_tree_shows_every_file_and_a_click_selects_what_the_folder_shows(
        cx: &mut TestAppContext,
    ) {
        let dir = files();
        let (window, browser, _) = open_with_card(dir.path(), cx);
        assert_eq!(tree_rows(&browser, cx), ["Card"]);
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("Card"));

        click_arrow("Card", window, &browser, cx);
        assert_eq!(
            tree_rows(&browser, cx),
            ["Card", "Selects", "a.png", "b.png", "edit.psd", "notes.txt"]
        );

        // A click on a photo selects it in the folder too, and opens nothing.
        click_row("a.png", false, window, &browser, cx);
        assert_eq!(selected(&browser, cx), ["a.png"]);
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("a.png"));
        assert!(!viewing(&browser, cx));
        // One on a file the folder doesn't show highlights it alone.
        click_row("notes.txt", false, window, &browser, cx);
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("notes.txt"));
        assert_eq!(selected(&browser, cx), ["a.png"]);
        // The keyboard is in the folder, and the highlight follows its selection.
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(selected(&browser, cx), ["b.png"]);
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("b.png"));
        // A click on a folder selects it, and neither opens nor expands it.
        click_row("Selects", false, window, &browser, cx);
        assert_eq!(selected(&browser, cx), ["Selects"]);
        assert_eq!(location(&browser, cx).as_deref(), Some(dir.path()));
        assert!(!tree_rows(&browser, cx).contains(&"pick.png".to_owned()));
    }

    #[gpui_kit::test]
    fn a_double_click_in_the_folder_tree_opens_a_folder_or_a_photo(cx: &mut TestAppContext) {
        let dir = files();
        let (window, browser, _) = open_with_card(dir.path(), cx);
        click_arrow("Card", window, &browser, cx);

        // A photo of the open folder opens in the viewer.
        click_row("b.png", true, window, &browser, cx);
        assert!(viewing(&browser, cx));
        assert_eq!(label("viewer-name", window, cx), "b.png");
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(selected(&browser, cx), ["b.png"]);

        // A folder opens, and expands to show what's in it.
        click_row("Selects", true, window, &browser, cx);
        assert_eq!(location(&browser, cx), Some(dir.path().join("Selects")));
        assert_eq!(
            tree_rows(&browser, cx),
            [
                "Card",
                "Selects",
                "pick.png",
                "a.png",
                "b.png",
                "edit.psd",
                "notes.txt"
            ]
        );
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("Selects"));

        // A photo of another folder opens that folder, then the photo.
        click_row("a.png", true, window, &browser, cx);
        assert_eq!(location(&browser, cx).as_deref(), Some(dir.path()));
        assert!(viewing(&browser, cx));
        assert_eq!(label("viewer-name", window, cx), "a.png");
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(selected(&browser, cx), ["a.png"]);
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("a.png"));
        // Opening it was a step in the history.
        act(window, cx, |window, cx| window.press("alt-left", cx));
        assert_eq!(location(&browser, cx), Some(dir.path().join("Selects")));
    }

    /// Opens a browser as the app does with `argument` on its command line, and `usual` the
    /// folder the settings say.
    fn open_named(
        argument: &Path,
        usual: Option<&Path>,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>) {
        init(cx);
        let usual = usual.map(Path::to_path_buf);
        let launch = launch::launch(Some(argument.as_os_str().to_owned()), || usual);
        let system = System {
            bin: TestBin::new(),
            clipboard: TestClipboard::new(),
            shell: TestShell::new(),
            drag: TestDrag::new(),
            taskbar: TestTaskbar::new(),
            engines: TestLama::new().engines(),
        };
        open_launched(launch, None, system, size(px(1000.), px(700.)), cx)
    }

    #[gpui_kit::test]
    fn a_photo_named_on_the_command_line_opens_in_the_viewer(cx: &mut TestAppContext) {
        let dir = files();

        // In another case than its folder has it, as typed after `imangoe` in a terminal.
        let (window, browser) = open_named(&dir.path().join("B.PNG"), None, cx);

        assert!(viewing(&browser, cx));
        assert_eq!(label("viewer-name", window, cx), "b.png");
        // Its folder is behind it, with the photo selected.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(location(&browser, cx).as_deref(), Some(dir.path()));
        assert_eq!(selected(&browser, cx), ["b.png"]);
    }

    #[gpui_kit::test]
    fn a_folder_named_on_the_command_line_opens_in_the_browser(cx: &mut TestAppContext) {
        let dir = files();

        let (_, browser) = open_named(&dir.path().join("Selects"), None, cx);

        assert!(!viewing(&browser, cx));
        assert_eq!(location(&browser, cx), Some(dir.path().join("Selects")));
        assert_eq!(names(&browser, cx), ["pick.png"]);
    }

    #[gpui_kit::test]
    fn what_the_command_line_names_that_cannot_be_opened_is_said(cx: &mut TestAppContext) {
        let dir = files();
        let usual = dir.path().join("Selects");

        let (window, browser) = open_named(&dir.path().join("notes.txt"), Some(&usual), cx);

        // The app opens where it would have with nothing named.
        assert_eq!(location(&browser, cx), Some(usual));
        assert!(!viewing(&browser, cx));
        assert_eq!(
            says("file-notice", window, cx),
            "Couldn't open notes.txt: It isn't an ARW, HEIF, JPEG or PNG photo"
        );
    }

    #[gpui_kit::test]
    fn a_photo_its_folder_doesnt_list_opens_the_folder_and_says_why(cx: &mut TestAppContext) {
        let dir = files();
        // A dot at the start of its name hides it, as on the `._` files a Mac leaves on a card.
        let hidden = dir.path().join(".hidden.png");
        fs::copy(dir.path().join("b.png"), &hidden).unwrap();

        let (window, browser) = open_named(&hidden, None, cx);

        assert!(!viewing(&browser, cx));
        assert_eq!(location(&browser, cx).as_deref(), Some(dir.path()));
        assert_eq!(
            says("file-notice", window, cx),
            "Couldn't open .hidden.png: It's hidden: Show hidden files and folders, in Settings, \
             shows it"
        );

        // One gone by the time its folder is listed.
        let gone = dir.path().join("gone.png");
        let launch = Launch {
            start: Some(Start::Photo(gone.clone())),
            unopened: None,
            pin_to_taskbar: false,
        };
        let (window, browser) =
            open_launched(launch, None, doubled().1, size(px(1000.), px(700.)), cx);
        assert!(!viewing(&browser, cx));
        assert_eq!(
            says("file-notice", window, cx),
            format!("Couldn't open gone.png: {} isn't there", gone.display())
        );
    }

    #[gpui_kit::test]
    fn a_double_click_on_another_file_asks_before_opening_it_in_its_app(cx: &mut TestAppContext) {
        let dir = files();
        fs::write(dir.path().join("setup.exe"), "a program").unwrap();
        let (window, browser, doubles) = open_with_card(dir.path(), cx);
        doubles
            .shell
            .opens_with("psd", Opener::App("Adobe Photoshop".to_owned()));
        doubles.shell.opens_with("exe", Opener::Program);
        click_arrow("Card", window, &browser, cx);

        click_row("edit.psd", true, window, &browser, cx);
        assert!(dialog_open(window, cx), "a double-click asks first");
        assert_eq!(
            says("open-question", window, cx),
            "Open edit.psd in Adobe Photoshop?"
        );
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));
        assert!(doubles.shell.shown().is_empty());

        click_row("edit.psd", true, window, &browser, cx);
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(!dialog_open(window, cx));
        let psd = Shown::Opened(dir.path().join("edit.psd"));
        assert_eq!(doubles.shell.shown(), slice::from_ref(&psd));

        // A program says that it runs.
        click_row("setup.exe", true, window, &browser, cx);
        assert_eq!(
            says("open-note", window, cx),
            "setup.exe is a program. Opening it runs it."
        );
        act(window, cx, |window, cx| window.click("open-cancel", cx));
        assert!(!dialog_open(window, cx));
        // A file of a kind with no app says that Windows will ask for one.
        click_row("notes.txt", true, window, &browser, cx);
        assert_eq!(
            says("open-note", window, cx),
            "Windows will ask which app to open notes.txt with."
        );
        act(window, cx, |window, cx| window.click("open-confirm", cx));
        let notes = Shown::Opened(dir.path().join("notes.txt"));
        assert_eq!(doubles.shell.shown(), [psd, notes]);
        assert!(!viewing(&browser, cx));
    }

    #[gpui_kit::test]
    fn the_folder_tree_highlights_the_entry_selected_where_it_shows_it(cx: &mut TestAppContext) {
        let dir = files();
        let (window, browser, _) = open_with_card(dir.path(), cx);

        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        assert_eq!(selected(&browser, cx), ["a.png"]);
        // Collapsed, the folder doesn't show it, so it's the folder that's highlighted.
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("Card"));

        click_arrow("Card", window, &browser, cx);
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("a.png"));
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("b.png"));
        click_arrow("Card", window, &browser, cx);
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("Card"));
    }

    #[gpui_kit::test]
    fn the_folder_tree_shows_files_added_renamed_and_deleted(cx: &mut TestAppContext) {
        let dir = files();
        let (window, browser, doubles) = open_with_card(dir.path(), cx);
        click_arrow("Card", window, &browser, cx);

        // Added outside the app, files show once the folder is listed again.
        png(&dir.path().join("c.png"), 30, 20);
        fs::write(dir.path().join("readme.md"), "news").unwrap();
        act(window, cx, |window, cx| window.press("f5", cx));
        assert_eq!(
            tree_rows(&browser, cx),
            [
                "Card",
                "Selects",
                "a.png",
                "b.png",
                "c.png",
                "edit.psd",
                "notes.txt",
                "readme.md"
            ]
        );

        act(window, cx, |window, cx| window.click(("tile", 3_usize), cx));
        act(window, cx, |window, cx| window.press("f2", cx));
        act(window, cx, |window, cx| window.input("last", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(tree_highlight(&browser, cx).as_deref(), Some("last.png"));

        act(window, cx, |window, cx| window.click(("tile", 2_usize), cx));
        delete_and_press("enter", window, cx);
        assert_eq!(doubles.bin.recycled(), ["b.png"]);
        assert_eq!(
            tree_rows(&browser, cx),
            [
                "Card",
                "Selects",
                "a.png",
                "edit.psd",
                "last.png",
                "notes.txt",
                "readme.md"
            ]
        );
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

    /// The Recycle Bin, clipboard, Explorer, drags and taskbar a test's browser asks, for the test
    /// to look at.
    struct Doubles {
        bin: Arc<TestBin>,
        clipboard: Arc<TestClipboard>,
        shell: Arc<TestShell>,
        drag: Arc<TestDrag>,
        taskbar: Arc<TestTaskbar>,
        lama: Arc<TestLama>,
    }

    /// Opens a browser on `start` as [`open`] does, with a Recycle Bin, clipboard, Explorer and
    /// taskbar of the test's.
    fn open_doubled(
        start: &Path,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<Browser>, Doubles) {
        init(cx);
        let (doubles, system) = doubled();
        let window_size = size(px(1000.), px(700.));
        let (window, browser) = open_window_on(start, None, system, window_size, cx);
        (window, browser, doubles)
    }

    /// A Recycle Bin, clipboard, Explorer, drags and taskbar of the test's, and the system of
    /// them a browser asks.
    fn doubled() -> (Doubles, System) {
        let doubles = Doubles {
            bin: TestBin::new(),
            clipboard: TestClipboard::new(),
            shell: TestShell::new(),
            drag: TestDrag::new(),
            taskbar: TestTaskbar::new(),
            lama: TestLama::new(),
        };
        let system = System {
            bin: doubles.bin.clone(),
            clipboard: doubles.clipboard.clone(),
            shell: doubles.shell.clone(),
            drag: doubles.drag.clone(),
            taskbar: doubles.taskbar.clone(),
            engines: doubles.lama.engines(),
        };
        (doubles, system)
    }

    /// The names of the entries selected, in the order shown.
    fn selected(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let state = browser.read(cx).state.read(cx);
            state
                .selection()
                .selected_entries(state.entries())
                .map(|entry| entry.name.clone())
                .collect()
        })
    }

    /// Where an element is in the window.
    fn bounds_of(
        id: impl Into<ElementId>,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) -> Bounds<Pixels> {
        let id = id.into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).bounds()
        })
        .expect("find an element")
    }

    /// Presses the right button at `position` and lets it go, as on a spot no element's id names,
    /// then lets the menu open.
    fn right_click_at(position: Point<Pixels>, window: AnyWindowHandle, cx: &mut TestAppContext) {
        act(window, cx, |window, cx| {
            window.render_frame(cx);
            let modifiers = Modifiers::default();
            let moved = MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers,
            };
            window.dispatch_event(moved.to_platform_input(), cx);
            let down = MouseDownEvent {
                button: MouseButton::Right,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            window.dispatch_event(down.to_platform_input(), cx);
            let up = MouseUpEvent {
                button: MouseButton::Right,
                position,
                modifiers,
                click_count: 1,
            };
            window.dispatch_event(up.to_platform_input(), cx);
        });
    }

    /// The items of the right-click menu open, by label, with `---` for a line; empty when no
    /// menu is open.
    fn popup(window: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            if window.try_find("popup-menu").is_none() {
                return Vec::new();
            }
            let menu = window.within("popup-menu");
            (0_usize..)
                .map_while(|at| {
                    menu.try_find(at)
                        .map(|item| item.label().unwrap_or("---").to_owned())
                })
                .collect()
        })
        .expect("read the menu")
    }

    /// Chooses the item labelled `label` in the right-click menu open.
    fn choose(label: &str, window: AnyWindowHandle, cx: &mut TestAppContext) {
        let items = popup(window, cx);
        let at = items
            .iter()
            .position(|item| item == label)
            .unwrap_or_else(|| panic!("no {label} in the menu: {items:?}"));
        act(window, cx, |window, cx| {
            window.within("popup-menu").click(at, cx)
        });
    }

    /// A spot of the thumbnail grid below its tiles, the last of which is at `last`.
    fn below_the_tiles(
        last: usize,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) -> Point<Pixels> {
        let tile = bounds_of(("tile", last), window, cx);
        point(tile.center().x, tile.bottom() + px(40.))
    }

    fn control() -> Modifiers {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    }

    #[gpui_kit::test]
    fn a_right_click_on_a_tile_selects_it_and_offers_the_commands_for_it(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);

        act(window, cx, |window, cx| {
            window.right_click(("tile", 1_usize), cx)
        });

        assert_eq!(selected(&browser, cx), ["a.png"]);
        assert_eq!(
            popup(window, cx),
            [
                "Open",
                "---",
                "Cut",
                "Copy",
                "Copy as JPEG",
                "Copy Path",
                "---",
                "Rename…",
                "Move to…",
                "Copy to…",
                "Move by Format…",
                "---",
                "Delete…",
                "---",
                "Show in Explorer",
                "Properties",
                "Photo Details…"
            ]
        );
        // Esc closes it, and the keys move through the grid again.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(popup(window, cx).is_empty());
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(selected(&browser, cx), ["b.png"]);
    }

    #[gpui_kit::test]
    fn a_right_click_on_a_selected_tile_keeps_the_selection(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        act(window, cx, |window, cx| {
            window.click_with_modifiers(("tile", 2_usize), control(), cx);
        });

        act(window, cx, |window, cx| {
            window.right_click(("tile", 1_usize), cx)
        });

        assert_eq!(selected(&browser, cx), ["a.png", "b.png"]);
        assert_eq!(
            cx.read(|cx| browser.read(cx).state.read(cx).focus_index()),
            Some(1)
        );
        assert_eq!(popup(window, cx)[0], "Open");
    }

    #[gpui_kit::test]
    fn a_click_between_the_tiles_selects_nothing_and_a_right_click_offers_the_folder(
        cx: &mut TestAppContext,
    ) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        let empty = below_the_tiles(4, window, cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));

        right_click_at(empty, window, cx);

        assert!(selected(&browser, cx).is_empty());
        assert_eq!(
            popup(window, cx),
            [
                "Thumbnails",
                "Details",
                "---",
                "Select All",
                "Refresh",
                "---",
                "Paste",
                "---",
                "Undo",
                "Redo",
                "---",
                "New Folder…",
                "Move All Photos by Format…",
                "---",
                "Delete All Photos…",
                "---",
                "Show in Explorer",
                "Properties",
                "Copy Path"
            ]
        );
        choose("Select All", window, cx);
        assert_eq!(selected(&browser, cx).len(), 5);

        // A plain click there selects nothing too.
        act(window, cx, |window, cx| {
            window.render_frame(cx);
            let modifiers = Modifiers::default();
            let down = MouseDownEvent {
                button: MouseButton::Left,
                position: empty,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            window.dispatch_event(down.to_platform_input(), cx);
            let up = MouseUpEvent {
                button: MouseButton::Left,
                position: empty,
                modifiers,
                click_count: 1,
            };
            window.dispatch_event(up.to_platform_input(), cx);
        });
        assert!(selected(&browser, cx).is_empty());
    }

    #[gpui_kit::test]
    fn the_details_rows_and_the_space_below_them_have_their_menus(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open_in_details(dir.path(), cx);

        act(window, cx, |window, cx| {
            window.right_click(("row", 2_usize), cx)
        });

        assert_eq!(selected(&browser, cx), ["b.png"]);
        assert_eq!(popup(window, cx)[..4], ["Open", "---", "Cut", "Copy"]);
        // The table's own mark on the row doesn't stay.
        let marked = cx.read(|cx| browser.read(cx).table.read(cx).right_clicked_row());
        assert_eq!(marked, None);
        act(window, cx, |window, cx| window.press("escape", cx));
        act(window, cx, |window, cx| window.press("down", cx));
        assert_eq!(selected(&browser, cx), ["broken.jpg"]);

        // Below the last row: the folder's.
        let last = bounds_of(("row", 4_usize), window, cx);
        right_click_at(point(last.center().x, last.bottom() + px(60.)), window, cx);
        assert!(selected(&browser, cx).is_empty());
        assert_eq!(popup(window, cx)[..2], ["Thumbnails", "Details"]);
    }

    #[gpui_kit::test]
    fn copies_one_photo_with_its_picture_and_paths_as_text(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        let a = dir.path().join("a.png");
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));

        act(window, cx, |window, cx| window.press("ctrl-c", cx));

        // Its file, and a picture of it promised, for Paint.
        let held = doubles.clipboard.held().unwrap();
        assert_eq!(held.paths, std::slice::from_ref(&a));
        assert!(!held.cut);
        assert_eq!(doubles.clipboard.picture(), Some(a.clone()));
        assert_eq!(
            says("file-notice", window, cx),
            "Copied a.png: ready to paste"
        );

        act(window, cx, |window, cx| {
            window.click_with_modifiers(("tile", 2_usize), control(), cx);
        });
        // Two selected: their files, and no picture for both.
        act(window, cx, |window, cx| window.press("ctrl-c", cx));
        assert_eq!(doubles.clipboard.held().unwrap().paths.len(), 2);
        assert_eq!(doubles.clipboard.picture(), None);
        // Nor for a folder alone.
        act(window, cx, |window, cx| window.click(("tile", 0_usize), cx));
        act(window, cx, |window, cx| window.press("ctrl-c", cx));
        assert_eq!(doubles.clipboard.picture(), None);

        select_tiles(&[1, 2], window, cx);
        act(window, cx, |window, cx| window.press("alt-shift-c", cx));
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        let quoted = |name: &str| format!("\"{}\"", dir.path().join(name).display());
        assert_eq!(
            text,
            Some(format!("{}\n{}", quoted("a.png"), quoted("b.png")))
        );
        assert_eq!(says("file-notice", window, cx), "Copied 2 paths");

        // Nothing selected: the folder's path.
        let empty = below_the_tiles(4, window, cx);
        right_click_at(empty, window, cx);
        choose("Copy Path", window, cx);
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(text, Some(format!("\"{}\"", dir.path().display())));
        assert!(selected(&browser, cx).is_empty());
    }

    #[gpui_kit::test]
    fn copies_photos_as_jpegs_to_share_and_says_which_could_not_be(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, _, doubles) = open_doubled(dir.path(), cx);
        let (a, broken, hif) = (
            dir.path().join("a.png"),
            dir.path().join("broken.jpg"),
            dir.path().join("c.hif"),
        );
        // The folder too, which has no JPEG to make.
        select_tiles(&[0, 1, 4], window, cx);

        act(window, cx, |window, cx| window.press("ctrl-shift-c", cx));

        assert_eq!(doubles.clipboard.as_jpeg(), [a.clone(), hif.clone()]);
        assert_eq!(
            says("file-notice", window, cx),
            "Copied 2 photos to share: ready to paste"
        );
        assert_eq!(doubles.clipboard.held().unwrap().paths, [a.clone(), hif]);
        assert_eq!(doubles.clipboard.picture(), None, "files alone, for chats");

        // One that can't be made is named; the others go.
        doubles.clipboard.fail(&broken, "the photo is damaged");
        select_tiles(&[1, 3], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-shift-c", cx));
        assert_eq!(
            says("file-notice", window, cx),
            "Copied 1 of 2 photos to share: broken.jpg: The photo is damaged"
        );
        assert_eq!(doubles.clipboard.held().unwrap().paths, [a]);
        select_tiles(&[3], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-shift-c", cx));
        assert_eq!(
            says("file-notice", window, cx),
            "Couldn't make a JPEG of broken.jpg: The photo is damaged"
        );
    }

    #[gpui_kit::test]
    fn copies_an_arw_as_the_jpeg_of_its_hif_and_each_shot_once(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, _, doubles) = open_doubled(dir.path(), cx);
        let file = |name: &str| dir.path().join(name);
        let shared = |name: &str| dir.path().join("shared").join(name);
        // As core makes them: the shot's JPEG of its HIF for both formats.
        let of_hif = Shared {
            jpeg: shared("DSC00001.JPG"),
            made_of: MadeOf::Heif(file("DSC00001.HIF")),
        };
        doubles
            .clipboard
            .share_as(&file("DSC00001.ARW"), of_hif.clone());
        doubles.clipboard.share_as(&file("DSC00001.HIF"), of_hif);

        // The ARW alone: the notification says what its JPEG is made of.
        select_tiles(&[1], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-shift-c", cx));
        assert_eq!(
            doubles.clipboard.held().unwrap().paths,
            [shared("DSC00001.JPG")]
        );
        assert_eq!(
            says("file-notice", window, cx),
            "Copied DSC00001.JPG: made from its HIF, ready to paste"
        );

        // Both formats and another photo: the shot's JPEG goes once, and the HIF was copied, so
        // there's nothing to say about it.
        select_tiles(&[1, 2, 4], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-shift-c", cx));
        assert_eq!(
            doubles.clipboard.held().unwrap().paths,
            [shared("DSC00001.JPG"), file("IMG_0001.JPG")]
        );
        assert_eq!(
            says("file-notice", window, cx),
            "Copied 2 photos to share: ready to paste"
        );

        // An ARW whose HIF can't be read gives the camera's JPEG, which the notification warns of.
        doubles.clipboard.share_as(
            &file("DSC00002.ARW"),
            Shared {
                jpeg: shared("DSC00002.JPG"),
                made_of: MadeOf::CameraJpegInstead {
                    heif: file("DSC00002.HIF"),
                    reason: "item 1 runs past the end of the file".to_owned(),
                },
            },
        );
        select_tiles(&[3], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-shift-c", cx));
        assert_eq!(
            says("file-notice", window, cx),
            "Copied DSC00002.JPG: the camera's JPEG of DSC00002.ARW, as DSC00002.HIF couldn't be \
             read (Item 1 runs past the end of the file); ready to paste"
        );
    }

    #[gpui_kit::test]
    fn copy_as_jpeg_shows_in_the_status_bar_and_cancel_keeps_the_clipboard(
        cx: &mut TestAppContext,
    ) {
        let dir = photos();
        let (window, _, doubles) = open_doubled(dir.path(), cx);
        let before = vec![dir.path().join("b.png")];
        doubles.clipboard.put_from_elsewhere(&before, false);
        select_tiles(&[1, 3, 4], window, cx);

        // Started, before any JPEG is made.
        cx.update_window(window, |_, window, cx| window.press("ctrl-shift-c", cx))
            .expect("press in the window");

        // In place of the folder's counts. Meanwhile the commands that change the files or the
        // clipboard wait, their keys too.
        assert_eq!(
            says("status-job", window, cx),
            "Making JPEGs: 1 of 3 · a.png"
        );
        assert_eq!(
            menu("Edit", cx)[..7],
            [
                "(Undo)",
                "(Redo)",
                "(Cut)",
                "(Copy)",
                "(Copy as JPEG)",
                "(Paste)",
                "(Copy Path)"
            ]
        );
        assert!(menu("File", cx).contains(&"(New Folder…)".to_owned()));
        cx.update_window(window, |_, window, cx| {
            window.press("ctrl-c", cx);
            window.click("job-cancel", cx);
        })
        .expect("press in the window");
        assert_eq!(says("job-cancel", window, cx), "Cancelling…");
        settle(window, cx);

        assert!(
            doubles.clipboard.as_jpeg().is_empty(),
            "it stopped before the first"
        );
        let held = doubles.clipboard.held().map(|files| files.paths);
        assert_eq!(held, Some(before), "the clipboard keeps what it had");
        assert_eq!(
            says("file-notice", window, cx),
            "Copy as JPEG cancelled: nothing was copied"
        );
        assert_eq!(says("status-summary", window, cx), "1 folder, 4 images");
        assert_eq!(menu("Edit", cx)[3], "Copy");

        // Left to run, it makes them all.
        act(window, cx, |window, cx| window.press("ctrl-shift-c", cx));
        assert_eq!(doubles.clipboard.as_jpeg().len(), 3);
        assert_eq!(
            says("file-notice", window, cx),
            "Copied 3 photos to share: ready to paste"
        );
    }

    #[gpui_kit::test]
    fn the_viewer_shows_the_job_too_and_cancels_it(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, _, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 4_usize), cx)
        });

        cx.update_window(window, |_, window, cx| window.press("ctrl-shift-c", cx))
            .expect("press in the viewer");

        // In place of the photo's name.
        assert_eq!(says("status-job", window, cx), "Making a JPEG of c.hif");
        cx.update_window(window, |_, window, cx| window.click("job-cancel", cx))
            .expect("click in the viewer");
        settle(window, cx);
        assert!(doubles.clipboard.as_jpeg().is_empty());
        assert_eq!(
            says("file-notice", window, cx),
            "Copy as JPEG cancelled: nothing was copied"
        );
        assert_eq!(says("viewer-name", window, cx), "c.hif");
    }

    #[gpui_kit::test]
    fn a_delete_shows_in_the_status_bar_and_cancel_stops_it(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        select_tiles(&[1, 2, 4], window, cx);
        act(window, cx, |window, cx| window.press("delete", cx));

        // Said yes to, before any photo goes.
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .expect("press in the dialog");

        assert_eq!(says("status-job", window, cx), "Deleting: 1 of 3 · a.png");
        assert!(menu("File", cx).contains(&"(Delete…)".to_owned()));
        cx.update_window(window, |_, window, cx| window.click("job-cancel", cx))
            .expect("click in the status bar");
        settle(window, cx);
        assert!(doubles.bin.recycled().is_empty());
        assert_eq!(names(&browser, cx).len(), 5);
        assert_eq!(
            says("file-notice", window, cx),
            "Cancelled: 0 of 3 photos deleted"
        );

        // Left to run, they all go.
        act(window, cx, |window, cx| window.press("delete", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(doubles.bin.recycled(), ["a.png", "b.png", "c.hif"]);
        assert_eq!(says("status-summary", window, cx), "1 folder, 1 image");
    }

    #[gpui_kit::test]
    fn renames_a_photo_with_the_other_format_of_its_shot(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));

        act(window, cx, |window, cx| window.press("f2", cx));

        assert!(dialog_open(window, cx), "F2 asks for a name");
        assert_eq!(says("name-title", window, cx), "Rename");
        let ticked = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.find(("name-other", 0_usize)).checked()
            })
            .unwrap();
        assert_eq!(ticked, Some(true));
        // The name is selected, so typing replaces it.
        act(window, cx, |window, cx| window.input("Harbour", cx));
        act(window, cx, |window, cx| window.press("enter", cx));

        assert!(!dialog_open(window, cx));
        assert_eq!(
            names_in(dir.path()),
            [
                "DSC00002.ARW",
                "Harbour.ARW",
                "Harbour.HIF",
                "IMG_0001.JPG",
                "IMG_0002.JPG",
                "Selects"
            ]
        );
        assert_eq!(selected(&browser, cx), ["Harbour.ARW"]);
        assert_eq!(
            names(&browser, cx),
            [
                "Selects",
                "DSC00002.ARW",
                "Harbour.ARW",
                "Harbour.HIF",
                "IMG_0001.JPG",
                "IMG_0002.JPG"
            ]
        );
    }

    #[gpui_kit::test]
    fn a_name_that_is_taken_renames_nothing(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, _) = open(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 3_usize), cx));
        act(window, cx, |window, cx| window.press("f2", cx));

        act(window, cx, |window, cx| window.input("DSC00001", cx));

        assert_eq!(
            says("name-problem", window, cx),
            "DSC00001.ARW is already in this folder"
        );
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(
            dialog_open(window, cx),
            "Enter does nothing with a name taken"
        );
        act(window, cx, |window, cx| window.input("?", cx));
        assert!(says("name-problem", window, cx).starts_with("A name can't have"));
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));
        assert!(dir.path().join("DSC00002.ARW").exists());
    }

    #[gpui_kit::test]
    fn renames_one_format_alone_and_a_folder(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        act(window, cx, |window, cx| window.press("f2", cx));

        act(window, cx, |window, cx| {
            window.click(("name-other", 0_usize), cx)
        });
        act(window, cx, |window, cx| {
            window.click("name-input", cx);
            window.press("ctrl-a", cx);
            window.input("Solo", cx);
        });
        act(window, cx, |window, cx| window.click("name-confirm", cx));

        assert!(dir.path().join("Solo.ARW").exists());
        assert!(dir.path().join("DSC00001.HIF").exists());

        // A folder keeps no extension.
        act(window, cx, |window, cx| window.click(("tile", 0_usize), cx));
        act(window, cx, |window, cx| window.press("f2", cx));
        act(window, cx, |window, cx| window.input("Keepers", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(dir.path().join("Keepers").is_dir());
        assert_eq!(selected(&browser, cx), ["Keepers"]);
    }

    #[gpui_kit::test]
    fn makes_a_new_folder_and_selects_it(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser) = open(dir.path(), cx);

        act(window, cx, |window, cx| window.press("ctrl-shift-n", cx));

        assert_eq!(says("name-title", window, cx), "New Folder");
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(dir.path().join("New folder").is_dir());
        assert_eq!(selected(&browser, cx), ["New folder"]);

        // The next one takes a number, and the keyboard is back at the folder at once.
        act(window, cx, |window, cx| window.press("ctrl-shift-n", cx));
        assert!(dialog_open(window, cx), "the keys reach the folder again");
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(!dialog_open(window, cx), "Enter makes it");
        assert!(
            dir.path().join("New folder (2)").is_dir(),
            "{:?}",
            names_in(dir.path())
        );
    }

    #[gpui_kit::test]
    fn deletes_the_photos_selected_and_selects_the_next(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));

        delete_and_press("enter", window, cx);

        assert_eq!(doubles.bin.recycled(), ["a.png"]);
        assert_eq!(selected(&browser, cx), ["b.png"]);
        // Again at once: the next goes.
        delete_and_press("enter", window, cx);
        assert_eq!(doubles.bin.recycled(), ["a.png", "b.png"]);
        assert_eq!(selected(&browser, cx), ["broken.jpg"]);
    }

    #[gpui_kit::test]
    fn many_photos_to_delete_are_summed_up_and_their_folders_stay(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Selects")).unwrap();
        for at in 0..10 {
            fs::write(dir.path().join(format!("DSC{at:05}.ARW")), "1234").unwrap();
        }
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| window.press("ctrl-a", cx));

        act(window, cx, |window, cx| window.press("delete", cx));

        assert_eq!(
            says("delete-question", window, cx),
            "Move these 10 photos to the Recycle Bin?"
        );
        assert_eq!(says("delete-amount", window, cx), "10 photos, 40 bytes");
        assert_eq!(
            says("delete-note", window, cx),
            "The folder selected stays where it is. You can restore them from the Recycle Bin."
        );
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(doubles.bin.recycled().len(), 10);
        assert_eq!(names(&browser, cx), ["Selects"]);
    }

    #[gpui_kit::test]
    fn shows_the_selection_in_explorer_and_its_properties(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, _, doubles) = open_doubled(dir.path(), cx);
        let a = dir.path().join("a.png");

        act(window, cx, |window, cx| {
            window.right_click(("tile", 1_usize), cx)
        });
        choose("Show in Explorer", window, cx);
        act(window, cx, |window, cx| window.press("alt-enter", cx));

        // The folder's, from its menu.
        let empty = below_the_tiles(4, window, cx);
        right_click_at(empty, window, cx);
        choose("Properties", window, cx);
        right_click_at(empty, window, cx);
        choose("Show in Explorer", window, cx);

        let folder = dir.path().to_path_buf();
        assert_eq!(
            doubles.shell.shown(),
            [
                Shown::Explorer(folder.clone(), vec![a.clone()]),
                Shown::Properties(vec![a]),
                Shown::Properties(vec![folder.clone()]),
                Shown::Explorer(folder, Vec::new()),
            ]
        );
    }

    #[gpui_kit::test]
    fn sorts_from_the_view_menu(cx: &mut TestAppContext) {
        let dir = folder();
        let (window, browser) = open(dir.path(), cx);

        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(SortBySize), cx);
        });
        assert_eq!(names(&browser, cx), ["Selects", "c.jpg", "b.jpg", "a.jpg"]);

        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(SortDescending), cx);
        });
        assert_eq!(names(&browser, cx), ["Selects", "a.jpg", "b.jpg", "c.jpg"]);
        let saved = cx.read(|cx| AppSettings::get(cx).sort);
        let shown = cx.read(|cx| browser.read(cx).state.read(cx).sort());
        assert_eq!(saved, SavedSort::of(shown));
        assert_eq!(saved.by, SortBy::Size);
        assert!(saved.descending);
    }

    #[gpui_kit::test]
    fn moves_and_copies_the_selection_to_a_folder(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        act(window, cx, |window, cx| {
            window.click_with_modifiers(("tile", 2_usize), control(), cx);
        });

        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(CopyTo), cx);
        });
        assert_eq!(says("move-title", window, cx), "Copy Photos to a Folder");
        act(window, cx, |window, cx| {
            window.click(("move-destination", 0_usize), cx);
            window.input("Backup", cx);
        });
        act(window, cx, |window, cx| window.click("move-start", cx));
        assert_eq!(says("move-summary", window, cx), "Copied both photos.");
        act(window, cx, |window, cx| window.click("move-close", cx));
        assert_eq!(
            names_in(&dir.path().join("Backup")),
            ["DSC00001.ARW", "DSC00001.HIF"]
        );
        assert!(dir.path().join("DSC00001.ARW").exists());

        act(window, cx, |window, cx| {
            window.right_click(("tile", 2_usize), cx)
        });
        choose("Move to…", window, cx);
        assert_eq!(says("move-title", window, cx), "Move Photos to a Folder");
        act(window, cx, |window, cx| {
            window.click(("move-destination", 0_usize), cx);
            window.input("Keepers", cx);
        });
        act(window, cx, |window, cx| window.click("move-start", cx));
        assert_eq!(says("move-summary", window, cx), "Moved both photos.");
        act(window, cx, |window, cx| window.click("move-close", cx));
        assert_eq!(
            names_in(&dir.path().join("Keepers")),
            ["DSC00001.ARW", "DSC00001.HIF"]
        );
        assert!(!names(&browser, cx).contains(&"DSC00001.ARW".to_owned()));
        // The folder each went to is kept for next time.
        let kept = cx.read(|cx| AppSettings::get(cx).move_by_format.destinations.clone());
        assert_eq!(kept.get("copy-to").map(String::as_str), Some("Backup"));
        assert_eq!(kept.get("move-to").map(String::as_str), Some("Keepers"));
    }

    #[gpui_kit::test]
    fn shows_the_details_of_the_photo_selected(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, _) = open(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));

        act(window, cx, |window, cx| window.press("ctrl-i", cx));

        let details = says("photo-details", window, cx);
        assert!(details.contains("Name: a.png"), "{details}");
        assert!(details.contains("Type: PNG"), "{details}");
        assert!(details.contains("Dimensions: 30 × 20"), "{details}");
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));
    }

    #[gpui_kit::test]
    fn the_viewers_menu_acts_on_the_photo_under_the_pointer(cx: &mut TestAppContext) {
        let dir = pair();
        init(cx);
        let clipboard = TestClipboard::new();
        let system = System {
            bin: TestBin::new(),
            clipboard: clipboard.clone(),
            shell: TestShell::new(),
            drag: TestDrag::new(),
            taskbar: TestTaskbar::new(),
            engines: TestLama::new().engines(),
        };
        cx.update(|cx| AppSettings::update(cx, |settings| settings.side_by_side = true));
        let (window, _) = open_window_on(dir.path(), None, system, size(px(1000.), px(700.)), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });

        // The cell of the HIF, beside the ARW's.
        let hif = bounds_of(("viewer-cell", 1_usize), window, cx);
        right_click_at(hif.center(), window, cx);

        let items = popup(window, cx);
        assert_eq!(items[..3], ["Copy", "Copy as JPEG", "Copy Path"]);
        assert_eq!(items.last().map(String::as_str), Some("Close Photo"));
        choose("Copy", window, cx);
        // That cell's file, with its picture.
        let (arw, hif_path) = (
            dir.path().join("DSC00001.ARW"),
            dir.path().join("DSC00001.HIF"),
        );
        let held = clipboard.held().unwrap();
        assert_eq!(held.paths, std::slice::from_ref(&hif_path));
        assert!(!held.cut);
        assert_eq!(clipboard.picture(), Some(hif_path.clone()));
        // From the keys, the photo open.
        act(window, cx, |window, cx| window.press("ctrl-c", cx));
        assert_eq!(clipboard.held().unwrap().paths, std::slice::from_ref(&arw));
        assert_eq!(clipboard.picture(), Some(arw));

        // Copy as JPEG, from the menu, that cell's photo too.
        right_click_at(hif.center(), window, cx);
        choose("Copy as JPEG", window, cx);
        assert_eq!(clipboard.as_jpeg(), [hif_path]);
    }

    #[gpui_kit::test]
    fn a_photo_renamed_in_the_viewer_stays_on_screen(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        let shown = viewer_picture(&browser, cx);

        act(window, cx, |window, cx| window.press("f2", cx));
        act(window, cx, |window, cx| window.input("Harbour", cx));
        act(window, cx, |window, cx| window.press("enter", cx));

        assert!(dir.path().join("Harbour.png").exists());
        assert_eq!(label("viewer-name", window, cx), "Harbour.png");
        assert!(viewing(&browser, cx));
        // The same picture, not one made again.
        assert!(Arc::ptr_eq(&viewer_picture(&browser, cx), &shown));
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(selected(&browser, cx), ["Harbour.png"]);
    }

    /// Whether the entry at `path` shows as cut.
    fn is_cut(browser: &Entity<Browser>, path: &Path, cx: &TestAppContext) -> bool {
        cx.read(|cx| browser.read(cx).state.read(cx).is_cut(path))
    }

    /// Selects the entries at `tiles`, the first alone and the others with Ctrl.
    fn select_tiles(tiles: &[usize], window: AnyWindowHandle, cx: &mut TestAppContext) {
        for (at, &tile) in tiles.iter().enumerate() {
            act(window, cx, |window, cx| {
                if at == 0 {
                    window.click(("tile", tile), cx);
                } else {
                    window.click_with_modifiers(("tile", tile), control(), cx);
                }
            });
        }
    }

    #[gpui_kit::test]
    fn ctrl_c_copies_the_files_selected_and_ctrl_x_cuts_them(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        let (arw, hif) = (
            dir.path().join("DSC00001.ARW"),
            dir.path().join("DSC00001.HIF"),
        );
        // The folder too: Explorer pastes folders.
        select_tiles(&[0, 1, 2], window, cx);

        act(window, cx, |window, cx| window.press("ctrl-c", cx));

        let held = doubles.clipboard.held().unwrap();
        assert_eq!(
            held.paths,
            [dir.path().join("Selects"), arw.clone(), hif.clone()]
        );
        assert!(!held.cut);
        // A chat takes an ARW as its raw file, which it can't show.
        assert_eq!(
            says("file-notice", window, cx),
            "Copied 3 items: ready to paste. To share them in a chat, Copy as JPEG (Ctrl+Shift+C) \
             copies JPEGs instead"
        );
        assert_eq!(doubles.clipboard.picture(), None, "no picture of three");
        select_tiles(&[1], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-c", cx));
        assert_eq!(
            says("file-notice", window, cx),
            "Copied DSC00001.ARW: ready to paste. To share it in a chat, Copy as JPEG \
             (Ctrl+Shift+C) copies its JPEG instead"
        );

        select_tiles(&[1, 2], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-x", cx));
        assert!(doubles.clipboard.held().unwrap().cut);
        assert!(is_cut(&browser, &arw, cx) && is_cut(&browser, &hif, cx));
        assert_eq!(
            says("file-notice", window, cx),
            "Cut 2 items: paste to move"
        );

        // Copied instead, they show as they were.
        act(window, cx, |window, cx| window.press("ctrl-c", cx));
        assert!(!is_cut(&browser, &arw, cx));
        assert!(!doubles.clipboard.held().unwrap().cut);
    }

    #[gpui_kit::test]
    fn something_else_on_the_clipboard_ends_the_cut(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        let arw = dir.path().join("DSC00001.ARW");
        select_tiles(&[1], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-x", cx));
        assert!(is_cut(&browser, &arw, cx));

        // Another program puts something there while the window doesn't have the keyboard.
        doubles
            .clipboard
            .put_from_elsewhere(&[dir.path().join("IMG_0001.JPG")], false);
        cx.update(|cx| browser.update(cx, |browser, cx| browser.clipboard_may_have_changed(cx)));
        assert!(!is_cut(&browser, &arw, cx));

        // As does the app's own Copy Path.
        act(window, cx, |window, cx| window.press("ctrl-x", cx));
        assert!(is_cut(&browser, &arw, cx));
        act(window, cx, |window, cx| window.press("alt-shift-c", cx));
        assert!(!is_cut(&browser, &arw, cx));
    }

    /// The window goes to the back and comes to the front again, as after the user went to
    /// another program, which the browser hears of as from Windows.
    fn come_back_to_front(window: AnyWindowHandle, cx: &mut TestAppContext) {
        VisualTestContext::from_window(window, cx).deactivate_window();
        cx.update_window(window, |_, window, _| window.activate_window())
            .expect("bring the window to the front");
        settle(window, cx);
    }

    fn pin(window: AnyWindowHandle, cx: &mut TestAppContext) {
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(PinToTaskbar), cx);
        });
    }

    #[gpui_kit::test]
    fn pin_to_taskbar_asks_windows_where_it_takes_the_request(cx: &mut TestAppContext) {
        let dir = files();
        let (window, _, doubles) = open_doubled(dir.path(), cx);

        // Run from where no installer put it, the app can't ask.
        assert_eq!(menu("Help", cx), ["Keyboard Shortcuts", "(Pin to Taskbar)"]);
        pin(window, cx);
        assert_eq!(doubles.taskbar.requests(), 0);

        // Installed, it can, as the taskbar says once the window comes back to the front.
        doubles.taskbar.set_pinning(Pinning::Unpinned);
        come_back_to_front(window, cx);
        assert_eq!(menu("Help", cx), ["Keyboard Shortcuts", "Pin to Taskbar"]);

        // The user says no to Windows' question.
        doubles.taskbar.answer(Ok(false));
        pin(window, cx);
        assert_eq!(doubles.taskbar.requests(), 1);
        assert_eq!(
            says("file-notice", window, cx),
            "imangoe wasn't pinned to the taskbar"
        );
        assert_eq!(menu("Help", cx), ["Keyboard Shortcuts", "Pin to Taskbar"]);

        // Then yes. Windows takes one request at a time, so until it's answered, the command
        // waits; once the app is pinned, it's greyed out.
        doubles.taskbar.answer(Ok(true));
        cx.update_window(window, |_, window, cx| {
            window.dispatch_action(Box::new(PinToTaskbar), cx);
        })
        .expect("ask to be pinned");
        assert_eq!(menu("Help", cx), ["Keyboard Shortcuts", "(Pin to Taskbar)"]);
        settle(window, cx);
        assert_eq!(
            says("file-notice", window, cx),
            "Pinned imangoe to the taskbar"
        );
        assert_eq!(menu("Help", cx), ["Keyboard Shortcuts", "(Pin to Taskbar)"]);

        // Unpinned on the taskbar, it's offered again as the window comes back to the front.
        doubles.taskbar.set_pinning(Pinning::Unpinned);
        come_back_to_front(window, cx);
        assert_eq!(menu("Help", cx), ["Keyboard Shortcuts", "Pin to Taskbar"]);

        // Windows couldn't ask.
        doubles
            .taskbar
            .answer(Err("the taskbar isn't there".to_owned()));
        pin(window, cx);
        assert_eq!(
            says("file-notice", window, cx),
            "Couldn't pin imangoe to the taskbar: The taskbar isn't there"
        );
        assert_eq!(doubles.taskbar.requests(), 3);
    }

    /// Opens a browser on `start` as the installed app opens once the user ticked the installer's
    /// Pin to the taskbar, with doubles of the test's, the taskbar saying `pinning`. A test's
    /// window isn't in front at first.
    fn open_asked_to_pin(
        start: &Path,
        pinning: Pinning,
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Doubles) {
        init(cx);
        let (doubles, system) = doubled();
        doubles.taskbar.set_pinning(pinning);
        let launch = Launch {
            start: Some(Start::Folder(start.to_path_buf())),
            unopened: None,
            pin_to_taskbar: true,
        };
        let (window, _) = open_launched(launch, None, system, size(px(1000.), px(700.)), cx);
        (window, doubles)
    }

    #[gpui_kit::test]
    fn asks_to_be_pinned_as_the_installer_said_once_in_front(cx: &mut TestAppContext) {
        let dir = files();
        let (window, doubles) = open_asked_to_pin(dir.path(), Pinning::Unpinned, cx);
        // Windows takes the request only from the window in front.
        assert_eq!(doubles.taskbar.requests(), 0);

        come_back_to_front(window, cx);
        assert_eq!(doubles.taskbar.requests(), 1);
        assert_eq!(
            says("file-notice", window, cx),
            "Pinned imangoe to the taskbar"
        );

        // Unpinned on the taskbar, it's offered again, but the app doesn't ask by itself.
        doubles.taskbar.set_pinning(Pinning::Unpinned);
        come_back_to_front(window, cx);
        assert_eq!(menu("Help", cx), ["Keyboard Shortcuts", "Pin to Taskbar"]);
        assert_eq!(doubles.taskbar.requests(), 1);
    }

    #[gpui_kit::test]
    fn pin_to_taskbar_answers_the_installers_note(cx: &mut TestAppContext) {
        let dir = files();
        let (window, doubles) = open_asked_to_pin(dir.path(), Pinning::Unpinned, cx);

        // The user asks through the Help menu before the window is in front, and says no.
        doubles.taskbar.answer(Ok(false));
        pin(window, cx);
        assert_eq!(doubles.taskbar.requests(), 1);

        // So the app doesn't ask again.
        come_back_to_front(window, cx);
        assert_eq!(doubles.taskbar.requests(), 1);
        assert_eq!(
            says("file-notice", window, cx),
            "imangoe wasn't pinned to the taskbar"
        );
    }

    #[gpui_kit::test]
    fn waits_for_windows_to_take_the_request_the_installer_left(cx: &mut TestAppContext) {
        let dir = files();
        // Windows doesn't know yet of the Start menu entry the installer has just made.
        let (window, doubles) = open_asked_to_pin(dir.path(), Pinning::Unavailable, cx);
        come_back_to_front(window, cx);
        cx.executor().advance_clock(taskbar::PIN_LOOK_EVERY);
        settle(window, cx);
        assert_eq!(doubles.taskbar.requests(), 0);

        doubles.taskbar.set_pinning(Pinning::Unpinned);
        cx.executor().advance_clock(taskbar::PIN_LOOK_EVERY);
        settle(window, cx);
        assert_eq!(doubles.taskbar.requests(), 1);
        assert_eq!(
            says("file-notice", window, cx),
            "Pinned imangoe to the taskbar"
        );
    }

    #[gpui_kit::test]
    fn the_request_the_installer_left_waits_for_the_window_in_front(cx: &mut TestAppContext) {
        let dir = files();
        // The user is away from the window as it opens, before Windows knows of the Start menu
        // entry: the looks don't run out meanwhile.
        let (window, doubles) = open_asked_to_pin(dir.path(), Pinning::Unavailable, cx);
        for _ in 0..=taskbar::PIN_LOOKS {
            cx.executor().advance_clock(taskbar::PIN_LOOK_EVERY);
            settle(window, cx);
        }

        // Back at the window, with Windows taking the request now, the app asks.
        doubles.taskbar.set_pinning(Pinning::Unpinned);
        come_back_to_front(window, cx);
        assert_eq!(doubles.taskbar.requests(), 1);
    }

    #[gpui_kit::test]
    fn says_so_when_windows_never_takes_the_request_the_installer_left(cx: &mut TestAppContext) {
        let dir = files();
        let (window, doubles) = open_asked_to_pin(dir.path(), Pinning::Unavailable, cx);
        come_back_to_front(window, cx);
        for _ in 0..taskbar::PIN_LOOKS {
            cx.executor().advance_clock(taskbar::PIN_LOOK_EVERY);
            settle(window, cx);
        }
        assert_eq!(
            says("file-notice", window, cx),
            "Couldn't pin imangoe to the taskbar: Windows didn't let it ask; right-click its icon \
             on the taskbar and choose Pin to taskbar"
        );

        // Once Windows takes it, Pin to Taskbar is the user's to choose.
        doubles.taskbar.set_pinning(Pinning::Unpinned);
        come_back_to_front(window, cx);
        assert_eq!(doubles.taskbar.requests(), 0);
    }

    #[gpui_kit::test]
    fn pastes_everything_copied_elsewhere_folders_too_and_merges_a_second_time(
        cx: &mut TestAppContext,
    ) {
        let dir = photos();
        let elsewhere = shoot();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        let copied = [
            elsewhere.path().join("DSC00002.ARW"),
            elsewhere.path().join("Selects"),
            elsewhere.path().join("notes.txt"),
        ];
        fs::write(&copied[2], "not a photo").unwrap();
        fs::write(copied[1].join("pick.JPG"), "a pick").unwrap();
        assert_eq!(menu("Edit", cx)[5], "(Paste)", "nothing to paste yet");
        doubles.clipboard.put_from_elsewhere(&copied, false);
        cx.update(|cx| browser.update(cx, |browser, cx| browser.clipboard_may_have_changed(cx)));
        assert_eq!(menu("Edit", cx)[5], "Paste");

        act(window, cx, |window, cx| window.press("ctrl-v", cx));

        // All went well: no report. `Selects` was there already, and took the pick.
        assert!(!dialog_open(window, cx));
        assert_eq!(
            says("file-notice", window, cx),
            "Pasted 1 photo, 1 other file and 1 folder here"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Selects").join("pick.JPG")).unwrap(),
            "a pick"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
            "not a photo"
        );
        assert!(copied[0].exists(), "a copy leaves the original");
        assert!(names(&browser, cx).contains(&"DSC00002.ARW".to_owned()));
        assert!(
            doubles.clipboard.held().is_some(),
            "a copy stays on the clipboard"
        );

        // Again: the same files are there, so nothing new is.
        act(window, cx, |window, cx| window.press("ctrl-v", cx));
        assert_eq!(
            says("file-notice", window, cx),
            "Nothing was pasted: 3 files were there already, the same."
        );
        assert!(!dir.path().join("DSC00002 (2).ARW").exists());
    }

    #[gpui_kit::test]
    fn a_paste_into_the_photos_own_folder_numbers_the_copy(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser, _) = open_doubled(dir.path(), cx);
        select_tiles(&[1], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-c", cx));

        act(window, cx, |window, cx| window.press("ctrl-v", cx));

        // All went well: no report.
        assert!(!dialog_open(window, cx));
        assert_eq!(says("file-notice", window, cx), "Pasted 1 photo here");
        assert_eq!(
            fs::read_to_string(dir.path().join("DSC00001 (2).ARW")).unwrap(),
            "DSC00001.ARW"
        );
        assert!(names(&browser, cx).contains(&"DSC00001 (2).ARW".to_owned()));
    }

    #[gpui_kit::test]
    fn cut_and_paste_moves_the_photos_and_empties_the_clipboard(cx: &mut TestAppContext) {
        let dir = shoot();
        let destination = tempfile::tempdir().unwrap();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        let arw = dir.path().join("DSC00002.ARW");
        select_tiles(&[3], window, cx);
        act(window, cx, |window, cx| window.press("ctrl-x", cx));

        // Pasted back where it is: nothing happens.
        act(window, cx, |window, cx| window.press("ctrl-v", cx));
        assert!(!dialog_open(window, cx));
        assert!(arw.exists() && is_cut(&browser, &arw, cx));

        let there = destination.path().to_path_buf();
        cx.update(|cx| browser.update(cx, |browser, cx| browser.navigate(there, cx)));
        settle(window, cx);
        act(window, cx, |window, cx| window.press("ctrl-v", cx));

        assert!(!dialog_open(window, cx));
        assert_eq!(says("file-notice", window, cx), "Moved 1 photo here");
        assert!(!arw.exists());
        assert_eq!(names_in(destination.path()), ["DSC00002.ARW"]);
        assert_eq!(names(&browser, cx), ["DSC00002.ARW"]);
        assert_eq!(doubles.clipboard.held(), None, "Explorer empties it too");
        assert!(!is_cut(&browser, &arw, cx));
        assert_eq!(menu("Edit", cx)[5], "(Paste)");
    }

    /// Presses the left button on `from` and moves it a little, as a drag starts. Windows takes
    /// the mouse then, so GPUI never hears the button go up.
    fn press_and_move(from: Point<Pixels>, window: AnyWindowHandle, cx: &mut TestAppContext) {
        act(window, cx, |window, cx| {
            let modifiers = Modifiers::default();
            let to = from + point(px(12.), px(4.));
            let events = [
                MouseMoveEvent {
                    position: from,
                    pressed_button: None,
                    modifiers,
                }
                .to_platform_input(),
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: from,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                MouseMoveEvent {
                    position: to,
                    pressed_button: Some(MouseButton::Left),
                    modifiers,
                }
                .to_platform_input(),
            ];
            for event in events {
                window.dispatch_event(event, cx);
            }
        });
    }

    /// Drags the files at `paths` over the window to `position`, holding `keys`, as Windows'
    /// drop target hears of them, and with `drop`, drops them there. Returns what the browser
    /// answered last.
    fn drag_to(
        position: Point<Pixels>,
        paths: &[PathBuf],
        keys: Keys,
        drop: bool,
        window: AnyWindowHandle,
        browser: &Entity<Browser>,
        cx: &mut TestAppContext,
    ) -> Answer {
        let answer = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let scale = window.scale_factor();
                let drag = Drag {
                    paths,
                    keys,
                    allowed: dragdrop::COPY | dragdrop::MOVE | dragdrop::LINK,
                    x: (position.x.as_f32() * scale) as i32,
                    y: (position.y.as_f32() * scale) as i32,
                    entered: true,
                };
                let answer = drag_drop::over_window(browser, &drag, window, cx);
                if !drop {
                    return answer;
                }
                let drag = Drag {
                    entered: false,
                    ..drag
                };
                drag_drop::dropped_on_window(browser, &drag, window, cx)
            })
            .expect("drag over the window");
        settle(window, cx);
        answer
    }

    /// The folder files dragged over the window would go into, which it highlights.
    fn drop_target(browser: &Entity<Browser>, cx: &TestAppContext) -> Option<PathBuf> {
        cx.read(|cx| browser.read(cx).drop_zones.borrow().target())
    }

    fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..Modifiers::default()
        }
    }

    fn ctrl_key() -> Keys {
        Keys {
            control: true,
            ..Keys::default()
        }
    }

    #[gpui_kit::test]
    fn a_press_that_moves_drags_the_selection_out_with_a_picture(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        act(window, cx, |window, cx| {
            window.click_with_modifiers(("tile", 2_usize), shift(), cx)
        });

        press_and_move(over_tile(2, window, cx), window, cx);

        let (a, b) = (dir.path().join("a.png"), dir.path().join("b.png"));
        let dragged = doubles.drag.started();
        assert_eq!(dragged.len(), 1);
        assert_eq!(dragged[0].paths, [a.clone(), b.clone()]);
        // b.png's thumbnail, 20 by 30, with a badge saying 2 half over its corner.
        assert_eq!(dragged[0].picture, Some((20 + 11, 30 + 11)));
        // The press clicked nothing: the selection is as it was, and stays so through a
        // right-click, which GPUI would take for the click of that press.
        assert_eq!(selected(&browser, cx), ["a.png", "b.png"]);
        act(window, cx, |window, cx| {
            window.right_click(("tile", 1_usize), cx)
        });
        assert_eq!(selected(&browser, cx), ["a.png", "b.png"]);
        act(window, cx, |window, cx| window.press("escape", cx));

        // A drag of an entry not selected takes it alone, folders too, once the last is over.
        doubles.drag.end(Ok(DragEnd::default()));
        settle(window, cx);
        press_and_move(over_tile(0, window, cx), window, cx);
        assert_eq!(selected(&browser, cx), ["Selects"]);
        let dragged = doubles.drag.started();
        assert_eq!(
            dragged[1],
            Dragged {
                paths: vec![dir.path().join("Selects")],
                picture: None,
            }
        );

        // The program they were dropped on copied them, asking for the originals to go.
        doubles.drag.end(Ok(DragEnd {
            originals_kept: true,
        }));
        settle(window, cx);
        assert!(
            says("file-notice", window, cx).starts_with("The originals stay"),
            "{}",
            says("file-notice", window, cx)
        );
    }

    #[gpui_kit::test]
    fn a_row_of_details_drags_too(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| window.press("ctrl-2", cx));

        let row = bounds_of(("row", 2_usize), window, cx).center();
        press_and_move(row, window, cx);

        assert_eq!(selected(&browser, cx), ["b.png"]);
        let dragged = doubles.drag.started();
        assert_eq!(dragged[0].paths, [dir.path().join("b.png")]);
    }

    #[gpui_kit::test]
    fn files_dropped_on_a_folder_move_into_it_and_with_ctrl_are_copied(cx: &mut TestAppContext) {
        let dir = shoot();
        let card = shoot();
        let (window, browser, _) = open_doubled(dir.path(), cx);
        let from_card = [
            card.path().join("DSC00002.ARW"),
            card.path().join("IMG_0001.JPG"),
        ];
        let selects = dir.path().join("Selects");

        // Over the folder's tile: it's highlighted, and a drop moves them there, as they're on
        // the same drive.
        let answer = drag_to(
            over_tile(0, window, cx),
            &from_card,
            Keys::default(),
            false,
            window,
            &browser,
            cx,
        );
        assert_eq!(answer.effect, Some(dragdrop::Effect::Move));
        assert_eq!(answer.description.message, "Move to %1");
        assert_eq!(answer.description.insert, "Selects");
        assert_eq!(drop_target(&browser, cx), Some(selects.clone()));
        drag_to(
            over_tile(0, window, cx),
            &from_card,
            Keys::default(),
            true,
            window,
            &browser,
            cx,
        );

        assert!(!dialog_open(window, cx), "it went well: no report");
        assert_eq!(drop_target(&browser, cx), None);
        assert_eq!(says("file-notice", window, cx), "Moved 2 photos to Selects");
        assert_eq!(names_in(&selects), ["DSC00002.ARW", "IMG_0001.JPG"]);
        assert!(!from_card[0].exists());

        // Elsewhere in the folder, with Ctrl: copied into the open folder.
        let more = [card.path().join("IMG_0002.JPG")];
        fs::write(&more[0], "another IMG_0002").unwrap();
        let below = below_the_tiles(5, window, cx);
        let answer = drag_to(below, &more, ctrl_key(), true, window, &browser, cx);
        assert_eq!(answer.effect, Some(dragdrop::Effect::Copy));
        assert!(more[0].exists());
        // The name is taken by another file there: the copy takes a number beside it.
        assert_eq!(
            fs::read_to_string(dir.path().join("IMG_0002 (2).JPG")).unwrap(),
            "another IMG_0002"
        );
        assert!(names(&browser, cx).contains(&"IMG_0002 (2).JPG".to_owned()));
    }

    #[gpui_kit::test]
    fn a_drop_that_would_do_nothing_is_refused(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser, _) = open_doubled(dir.path(), cx);
        let selects = dir.path().join("Selects");
        let here = [dir.path().join("DSC00001.ARW")];

        // A folder onto itself.
        let answer = drag_to(
            over_tile(0, window, cx),
            slice::from_ref(&selects),
            Keys::default(),
            true,
            window,
            &browser,
            cx,
        );
        assert_eq!(answer.effect, None);
        assert_eq!(answer.description.message, "A folder can't go into itself");
        assert!(selects.is_dir());
        // Photos moved onto their own folder: nothing happens.
        let below = below_the_tiles(5, window, cx);
        let answer = drag_to(below, &here, Keys::default(), true, window, &browser, cx);
        assert_eq!(answer.effect, None);
        assert!(!dialog_open(window, cx));
        // Over the viewer: nothing is taken.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        assert!(viewing(&browser, cx));
        let card = shoot();
        let elsewhere = [card.path().join("DSC00002.ARW")];
        let answer = drag_to(
            point(px(500.), px(400.)),
            &elsewhere,
            Keys::default(),
            true,
            window,
            &browser,
            cx,
        );
        assert_eq!(answer, Answer::none());
        assert!(elsewhere[0].exists());
    }

    #[gpui_kit::test]
    fn a_folder_dropped_on_the_tree_moves_with_all_in_it_and_the_tree_shows_it(
        cx: &mut TestAppContext,
    ) {
        let dir = files();
        let card = shoot();
        fs::write(card.path().join("Selects").join("pick.JPG"), "a pick").unwrap();
        let (window, browser, _) = open_with_card(dir.path(), cx);
        click_arrow("Card", window, &browser, cx);
        let row = |name: &str, cx: &mut TestAppContext| {
            let id = cx.read(|cx| browser.read(cx).tree.read(cx).row_named(name));
            bounds_of(("folder-tree-row", id), window, cx).center()
        };
        let trip = [card.path().join("Selects")];

        // Over a file in the tree: nothing is taken.
        let over_file = row("notes.txt", cx);
        let answer = drag_to(
            over_file,
            &trip,
            Keys::default(),
            false,
            window,
            &browser,
            cx,
        );
        assert_eq!(answer.effect, None);
        // Over the tree's Selects, which a drag that stays expands.
        let over_selects = row("Selects", cx);
        let answer = drag_to(
            over_selects,
            &trip,
            Keys::default(),
            false,
            window,
            &browser,
            cx,
        );
        assert_eq!(answer.effect, Some(dragdrop::Effect::Move));
        assert_eq!(drop_target(&browser, cx), Some(dir.path().join("Selects")));
        cx.executor().advance_clock(drag_drop::EXPAND_DELAY);
        settle(window, cx);
        assert!(tree_rows(&browser, cx).contains(&"pick.png".to_owned()));

        let answer = drag_to(
            over_selects,
            &trip,
            Keys::default(),
            true,
            window,
            &browser,
            cx,
        );

        assert_eq!(answer.effect, Some(dragdrop::Effect::Move));
        assert_eq!(says("file-notice", window, cx), "Moved 1 folder to Selects");
        let moved = dir.path().join("Selects").join("Selects");
        assert_eq!(
            fs::read_to_string(moved.join("pick.JPG")).unwrap(),
            "a pick"
        );
        assert!(!trip[0].exists());
        // The tree lists Selects again, with the folder in it.
        let rows = tree_rows(&browser, cx);
        let at = rows.iter().position(|row| row == "Selects").unwrap();
        assert_eq!(rows[at + 1], "Selects", "{rows:?}");
    }

    #[gpui_kit::test]
    fn a_drag_near_the_bottom_of_the_grid_scrolls_it(cx: &mut TestAppContext) {
        let dir = many_photos();
        let (window, browser, _) = open_doubled(dir.path(), cx);
        let card = shoot();
        let dragged = [card.path().join("DSC00002.ARW")];
        let grid = cx.read(|cx| browser.read(cx).grid.clone());
        let pane = bounds_of("thumbnail-grid", window, cx);
        assert_eq!(cx.read(|cx| grid.read(cx).scrolled()), px(0.));

        let near_bottom = point(pane.center().x, pane.bottom() - px(4.));
        drag_to(
            near_bottom,
            &dragged,
            Keys::default(),
            false,
            window,
            &browser,
            cx,
        );
        let wait = |cx: &mut TestAppContext| {
            // A tick at a time: each step's timer is set once the last has fired.
            for _ in 0..10 {
                cx.executor().advance_clock(Duration::from_millis(30));
                cx.run_until_parked();
            }
        };
        wait(cx);

        let scrolled = cx.read(|cx| grid.read(cx).scrolled());
        assert!(scrolled > px(50.), "{scrolled:?}");
        // Away from the edge it stops; once the drag leaves, nothing's highlighted.
        drag_to(
            pane.center(),
            &dragged,
            Keys::default(),
            false,
            window,
            &browser,
            cx,
        );
        let stopped = cx.read(|cx| grid.read(cx).scrolled());
        wait(cx);
        assert_eq!(cx.read(|cx| grid.read(cx).scrolled()), stopped);
        act(window, cx, |window, cx| {
            drag_drop::left_window(&browser, window, cx);
        });
        assert_eq!(drop_target(&browser, cx), None);
        assert!(card.path().join("DSC00002.ARW").exists());
    }

    #[gpui_kit::test]
    fn the_browser_goes_with_its_folder_when_a_drop_moves_it(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let (trip, sorted) = (dir.path().join("Trip"), dir.path().join("Sorted"));
        fs::create_dir(&trip).unwrap();
        fs::create_dir(&sorted).unwrap();
        png(&trip.join("a.png"), 30, 20);
        let (window, browser, _) = open_with_card(dir.path(), cx);
        click_arrow("Card", window, &browser, cx);
        click_row("Trip", true, window, &browser, cx);
        assert_eq!(location(&browser, cx), Some(trip.clone()));
        let id = cx.read(|cx| browser.read(cx).tree.read(cx).row_named("Sorted"));
        let over_sorted = bounds_of(("folder-tree-row", id), window, cx).center();

        // Dropped from Explorer, say, onto Sorted in the tree.
        let dragged = [trip.clone()];
        drag_to(
            over_sorted,
            &dragged,
            Keys::default(),
            true,
            window,
            &browser,
            cx,
        );

        assert!(!trip.exists());
        assert_eq!(location(&browser, cx), Some(sorted.join("Trip")));
        assert_eq!(names(&browser, cx), ["a.png"]);
    }

    /// Undoes the last action as Ctrl+Z does, or with `redo`, redoes it as Ctrl+Y does, wherever
    /// the keyboard is, as after a dialog has gone.
    fn take_back(
        redo: bool,
        window: AnyWindowHandle,
        browser: &Entity<Browser>,
        cx: &mut TestAppContext,
    ) {
        act(window, cx, |window, cx| {
            browser.update(cx, |browser, cx| {
                if redo {
                    browser.redo(window, cx);
                } else {
                    browser.undo(window, cx);
                }
            });
        });
    }

    #[gpui_kit::test]
    fn ctrl_z_renames_a_shot_back_and_ctrl_y_renames_it_again(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| window.click(("tile", 1_usize), cx));
        act(window, cx, |window, cx| window.press("f2", cx));
        act(window, cx, |window, cx| window.input("Harbour", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(dir.path().join("Harbour.HIF").exists());
        assert_eq!(menu("Edit", cx)[..2], ["Undo Rename", "(Redo)"]);

        act(window, cx, |window, cx| window.click(("tile", 2_usize), cx));
        act(window, cx, |window, cx| window.press("ctrl-z", cx));

        assert_eq!(
            names_in(dir.path()),
            [
                "DSC00001.ARW",
                "DSC00001.HIF",
                "DSC00002.ARW",
                "IMG_0001.JPG",
                "IMG_0002.JPG",
                "Selects"
            ]
        );
        // It stays selected under its old name.
        assert_eq!(selected(&browser, cx), ["DSC00001.ARW"]);
        assert_eq!(
            says("file-notice", window, cx),
            format!("Renamed 2 files back: in {}", dir.path().display())
        );
        assert_eq!(menu("Edit", cx)[..2], ["(Undo)", "Redo Rename"]);

        act(window, cx, |window, cx| window.press("ctrl-y", cx));
        assert!(dir.path().join("Harbour.HIF").exists());
        assert_eq!(
            says("file-notice", window, cx),
            format!("Renamed 2 files again: in {}", dir.path().display())
        );
        // Ctrl+Shift+Z redoes too.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        act(window, cx, |window, cx| window.press("ctrl-shift-z", cx));
        assert!(dir.path().join("Harbour.ARW").exists());
        assert!(names(&browser, cx).contains(&"Harbour.ARW".to_owned()));
    }

    #[gpui_kit::test]
    fn undo_puts_the_photos_deleted_back_from_the_recycle_bin_selected(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        select_tiles(&[1, 2], window, cx);
        act(window, cx, |window, cx| window.press("delete", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(doubles.bin.recycled(), ["DSC00001.ARW", "DSC00001.HIF"]);
        assert_eq!(menu("Edit", cx)[0], "Undo Delete");

        act(window, cx, |window, cx| window.press("ctrl-z", cx));

        assert!(doubles.bin.recycled().is_empty());
        assert_eq!(selected(&browser, cx), ["DSC00001.ARW", "DSC00001.HIF"]);
        assert_eq!(
            says("file-notice", window, cx),
            format!("Restored 2 photos: to {}", dir.path().display())
        );

        act(window, cx, |window, cx| window.press("ctrl-y", cx));
        assert_eq!(doubles.bin.recycled(), ["DSC00001.ARW", "DSC00001.HIF"]);
        assert_eq!(
            names(&browser, cx),
            ["Selects", "DSC00002.ARW", "IMG_0001.JPG", "IMG_0002.JPG"]
        );
    }

    #[gpui_kit::test]
    fn delete_then_ctrl_z_in_the_viewer_shows_the_photo_again(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            png(&dir.path().join(name), 30, 20);
        }
        let bin = TestBin::new();
        // The middle photo is opened, and deleted: the next one shows.
        let (window, browser) = open_deleting(dir.path(), &bin, false, 1, cx);
        delete_and_press("enter", window, cx);
        assert_eq!(label("viewer-name", window, cx), "c.png");

        act(window, cx, |window, cx| window.press("ctrl-z", cx));

        assert!(viewing(&browser, cx));
        assert_eq!(label("viewer-name", window, cx), "b.png");
        assert_eq!(label("viewer-place", window, cx), "2 / 3");
        assert!(bin.recycled().is_empty());
    }

    #[gpui_kit::test]
    fn a_format_back_with_the_one_steps_open_still_in_its_shot_isnt_said_missing(
        cx: &mut TestAppContext,
    ) {
        let dir = three_shots();
        let bin = TestBin::new();
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.step_by_shot = true));
        let window_size = size(px(1000.), px(700.));
        let (window, _) = open_window_with(dir.path(), None, bin.clone(), window_size, cx);
        // Entries: DSC00001.jpg, DSC00001.png, ... The first PNG is opened, and the JPEG of its
        // shot deleted alone, the PNG unticked.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        act(window, cx, |window, cx| window.press("delete", cx));
        act(window, cx, |window, cx| {
            window.click(("delete-file", 1_usize), cx)
        });
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(bin.recycled(), ["DSC00001.jpg"]);
        assert_eq!(says("viewer-format", window, cx), "PNG");

        // Undone, the JPEG back shows, steps still opening PNGs: the shot has one, so the
        // toolbar doesn't say it hasn't.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.jpg");
        assert_eq!(says("viewer-format", window, cx), "JPG");
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");
    }

    #[gpui_kit::test]
    fn undoing_a_delete_in_the_viewer_keeps_the_format_steps_open(cx: &mut TestAppContext) {
        let dir = three_shots();
        let bin = TestBin::new();
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.step_by_shot = true));
        let window_size = size(px(1000.), px(700.));
        let (window, _) = open_window_with(dir.path(), None, bin.clone(), window_size, cx);
        // Entries: DSC00001.jpg, DSC00001.png, DSC00002.png, DSC00003.jpg, DSC00003.png. The last
        // PNG is opened, and its shot deleted, the JPEG listed first: the name before shows.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 4_usize), cx)
        });
        delete_and_press("enter", window, cx);
        assert_eq!(bin.recycled(), ["DSC00003.jpg", "DSC00003.png"]);
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");

        // Both come back, and the PNG shows again, not the JPEG listed before it: steps go on
        // opening PNGs.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00003.png");
        act(window, cx, |window, cx| window.press("home", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.png");

        // Stepping JPEGs, the name without one shows its PNG. Deleted and back, that shows again,
        // and steps still open JPEGs.
        act(window, cx, |window, cx| window.press("escape", cx));
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");
        delete_and_press("enter", window, cx);
        assert_eq!(label("viewer-name", window, cx), "DSC00003.jpg");
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00002.png");
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "DSC00003.jpg");
    }

    #[gpui_kit::test]
    fn undoing_move_by_format_moves_the_photos_back_and_removes_the_folders_it_made(
        cx: &mut TestAppContext,
    ) {
        let dir = shoot();
        let before = names_in(dir.path());
        let (window, browser) = open_moving(dir.path(), &TestBin::new(), cx);
        act(window, cx, |window, cx| window.click("move-start", cx));
        act(window, cx, |window, cx| window.click("move-close", cx));
        assert_eq!(names_in(dir.path()), ["ARW", "HIF", "JPG", "Selects"]);
        assert_eq!(menu("Edit", cx)[0], "Undo Move by Format");

        take_back(false, window, &browser, cx);

        assert_eq!(names_in(dir.path()), before);
        assert_eq!(
            says("file-notice", window, cx),
            format!("Moved 5 photos back: to {}", dir.path().display())
        );
        assert_eq!(
            selected(&browser, cx),
            [
                "DSC00001.ARW",
                "DSC00001.HIF",
                "DSC00002.ARW",
                "IMG_0001.JPG",
                "IMG_0002.JPG"
            ]
        );

        take_back(true, window, &browser, cx);
        assert_eq!(names_in(dir.path()), ["ARW", "HIF", "JPG", "Selects"]);
        assert_eq!(
            names_in(&dir.path().join("ARW")),
            ["DSC00001.ARW", "DSC00002.ARW"]
        );
    }

    #[gpui_kit::test]
    fn a_photo_that_cannot_go_back_is_named_and_dropped_and_the_rest_go_back(
        cx: &mut TestAppContext,
    ) {
        let dir = shoot();
        let (window, browser) = open_moving(dir.path(), &TestBin::new(), cx);
        act(window, cx, |window, cx| window.click("move-start", cx));
        act(window, cx, |window, cx| window.click("move-close", cx));
        // Another file of a photo's name where it was, meanwhile.
        fs::write(dir.path().join("DSC00001.HIF"), "another").unwrap();

        take_back(false, window, &browser, cx);

        assert_eq!(
            says("file-notice", window, cx),
            format!(
                "Moved 4 photos back: to {}. 2 couldn't be undone: HIF: something is in it now, \
                 so it stays; DSC00001.HIF: a file of that name is there now",
                dir.path().display()
            )
        );
        assert_eq!(names_in(&dir.path().join("HIF")), ["DSC00001.HIF"]);
        assert!(!dir.path().join("ARW").exists());
        // What couldn't be undone is dropped, and what went can be redone.
        assert_eq!(menu("Edit", cx)[..2], ["(Undo)", "Redo Move by Format"]);
    }

    #[gpui_kit::test]
    fn an_undo_shows_in_the_status_bar_and_cancel_keeps_it_to_undo(cx: &mut TestAppContext) {
        let dir = shoot();
        let (window, browser) = open_moving(dir.path(), &TestBin::new(), cx);
        act(window, cx, |window, cx| window.click("move-start", cx));
        act(window, cx, |window, cx| window.click("move-close", cx));

        // Started, before any photo goes back: the last one moved goes first.
        cx.update_window(window, |_, window, cx| {
            browser.update(cx, |browser, cx| {
                browser.run_history(Direction::Undo, false, window, cx);
            });
        })
        .expect("undo in the window");

        assert_eq!(
            says("status-job", window, cx),
            "Undoing Move by Format: 1 of 8 · IMG_0002.JPG"
        );
        assert_eq!(menu("Edit", cx)[..2], ["(Undo)", "(Redo)"]);
        cx.update_window(window, |_, window, cx| window.click("job-cancel", cx))
            .expect("click in the status bar");
        settle(window, cx);
        assert_eq!(
            says("file-notice", window, cx),
            "Undo Move by Format cancelled: 0 of 8 done, the rest still to undo"
        );
        assert_eq!(menu("Edit", cx)[0], "Undo Move by Format");
        assert_eq!(names_in(dir.path()), ["ARW", "HIF", "JPG", "Selects"]);
    }

    /// A browser on a folder of `photos`, with `shoot`'s two RAWs copied there by a paste from
    /// another folder, which it returns.
    fn pasted_copies(
        cx: &mut TestAppContext,
    ) -> (TempDir, TempDir, AnyWindowHandle, Entity<Browser>, Doubles) {
        let dir = photos();
        let elsewhere = shoot();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        let copied = [
            elsewhere.path().join("DSC00001.ARW"),
            elsewhere.path().join("DSC00002.ARW"),
        ];
        doubles.clipboard.put_from_elsewhere(&copied, false);
        cx.update(|cx| browser.update(cx, |browser, cx| browser.clipboard_may_have_changed(cx)));
        act(window, cx, |window, cx| window.press("ctrl-v", cx));
        assert_eq!(says("file-notice", window, cx), "Pasted 2 photos here");
        assert_eq!(menu("Edit", cx)[0], "Undo Copy");
        (dir, elsewhere, window, browser, doubles)
    }

    #[gpui_kit::test]
    fn undoing_a_paste_of_copies_sends_them_to_the_recycle_bin(cx: &mut TestAppContext) {
        let (dir, elsewhere, window, browser, doubles) = pasted_copies(cx);

        act(window, cx, |window, cx| window.press("ctrl-z", cx));

        assert_eq!(doubles.bin.recycled(), ["DSC00001.ARW", "DSC00002.ARW"]);
        assert!(!dir.path().join("DSC00001.ARW").exists());
        assert!(
            elsewhere.path().join("DSC00001.ARW").exists(),
            "the originals stay"
        );
        assert_eq!(
            says("file-notice", window, cx),
            format!("Removed 2 copies: from {}", dir.path().display())
        );
        assert!(!names(&browser, cx).contains(&"DSC00001.ARW".to_owned()));

        act(window, cx, |window, cx| window.press("ctrl-y", cx));
        assert_eq!(
            fs::read_to_string(dir.path().join("DSC00002.ARW")).unwrap(),
            "DSC00002.ARW"
        );
        assert!(names(&browser, cx).contains(&"DSC00002.ARW".to_owned()));
        // A copy changed since stays: undone, it would be lost.
        fs::write(
            dir.path().join("DSC00002.ARW"),
            "edited since it was copied",
        )
        .unwrap();
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(
            says("file-notice", window, cx),
            format!(
                "Removed the copy DSC00001.ARW: from {}. DSC00002.ARW couldn't be undone: it has \
                 changed since it was copied, so it stays",
                dir.path().display()
            )
        );
        assert!(dir.path().join("DSC00002.ARW").exists());
    }

    #[gpui_kit::test]
    fn undoing_a_copy_where_there_is_no_recycle_bin_asks_before_deleting_the_copies(
        cx: &mut TestAppContext,
    ) {
        let (dir, elsewhere, window, _browser, doubles) = pasted_copies(cx);
        doubles.bin.without_recycle_bin();

        act(window, cx, |window, cx| window.press("ctrl-z", cx));

        assert!(dialog_open(window, cx), "Ctrl+Z asks first");
        assert_eq!(
            label("delete-question", window, cx),
            "Delete these 2 copies permanently?"
        );
        assert_eq!(
            label("delete-note", window, cx),
            format!(
                "This drive has no Recycle Bin, so they can't be restored. The originals stay in \
                 {}.",
                elsewhere.path().display()
            )
        );
        // Esc keeps them, to undo later.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(dir.path().join("DSC00001.ARW").exists());
        assert_eq!(menu("Edit", cx)[0], "Undo Copy");

        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(!dir.path().join("DSC00001.ARW").exists());
        assert!(!dir.path().join("DSC00002.ARW").exists());
        assert!(doubles.bin.recycled().is_empty(), "deleted for good");
        assert_eq!(menu("Edit", cx)[..2], ["(Undo)", "Redo Copy"]);
    }

    #[gpui_kit::test]
    fn copies_stay_if_another_card_goes_in_while_the_dialog_asks(cx: &mut TestAppContext) {
        let (dir, _elsewhere, window, browser, doubles) = pasted_copies(cx);
        doubles.bin.without_recycle_bin();
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert!(dialog_open(window, cx), "Ctrl+Z asks first");

        // While it asks, another card takes the drive's letter: its serial number isn't the one
        // the copies were made on.
        let volumes = cx.read(|cx| {
            let action = browser.read(cx).history.next(Direction::Undo).unwrap();
            action.volumes.clone()
        });
        let [volume] = volumes.as_slice() else {
            panic!("the drive of the paste: {volumes:?}");
        };
        let note = |volumes: &[imangoe_core::undo::Volume], cx: &mut TestAppContext| {
            cx.update(|cx| {
                browser.update(cx, |browser, _| {
                    let id = browser.history.next(Direction::Undo).unwrap().id;
                    browser.history.note_volumes(id, volumes);
                });
            });
        };
        let another = imangoe_core::undo::Volume {
            root: volume.root.clone(),
            serial: volume.serial ^ 1,
        };
        note(slice::from_ref(&another), cx);
        act(window, cx, |window, cx| window.press("enter", cx));

        assert!(dir.path().join("DSC00001.ARW").exists(), "nothing deleted");
        assert!(dir.path().join("DSC00002.ARW").exists());
        assert_eq!(
            says("file-notice", window, cx),
            format!(
                "Undo Copy needs the card or drive that was {}: Another one has its letter now. \
                 Put back the one the files were on, then try again",
                volume.root.display()
            )
        );
        assert_eq!(menu("Edit", cx)[0], "Undo Copy", "kept for when it's back");

        // With the card back, the undo deletes them.
        note(&volumes, cx);
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(!dir.path().join("DSC00001.ARW").exists());
        assert!(!dir.path().join("DSC00002.ARW").exists());
    }

    #[gpui_kit::test]
    fn undoing_a_new_folder_removes_it_while_nothing_is_in_it(cx: &mut TestAppContext) {
        let dir = shoot();
        let folder = dir.path().join("New folder");
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| window.press("ctrl-shift-n", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(folder.is_dir());
        assert_eq!(menu("Edit", cx)[0], "Undo New Folder");

        act(window, cx, |window, cx| window.press("ctrl-z", cx));

        assert!(!folder.exists());
        assert!(!names(&browser, cx).contains(&"New folder".to_owned()));
        assert_eq!(
            says("file-notice", window, cx),
            format!(
                "Removed the new folder New folder: in {}",
                dir.path().display()
            )
        );
        act(window, cx, |window, cx| window.press("ctrl-y", cx));
        assert!(folder.is_dir());
        fs::write(folder.join("notes.txt"), "a note").unwrap();
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(
            says("file-notice", window, cx),
            "Couldn't undo New Folder: New folder: something is in it now, so it stays"
        );
        assert!(folder.join("notes.txt").exists());
        assert_eq!(menu("Edit", cx)[..2], ["(Undo)", "(Redo)"]);
    }

    #[gpui_kit::test]
    fn undoing_a_drop_of_a_folder_moves_it_back_and_the_browser_goes_with_it(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let (trip, sorted) = (dir.path().join("Trip"), dir.path().join("Sorted"));
        fs::create_dir(&trip).unwrap();
        fs::create_dir(&sorted).unwrap();
        png(&trip.join("a.png"), 30, 20);
        let (window, browser, _) = open_with_card(dir.path(), cx);
        click_arrow("Card", window, &browser, cx);
        click_row("Trip", true, window, &browser, cx);
        let id = cx.read(|cx| browser.read(cx).tree.read(cx).row_named("Sorted"));
        let over_sorted = bounds_of(("folder-tree-row", id), window, cx).center();
        let dragged = [trip.clone()];
        drag_to(
            over_sorted,
            &dragged,
            Keys::default(),
            true,
            window,
            &browser,
            cx,
        );
        assert_eq!(location(&browser, cx), Some(sorted.join("Trip")));
        assert_eq!(menu("Edit", cx)[0], "Undo Move");

        take_back(false, window, &browser, cx);

        assert!(trip.join("a.png").exists());
        assert!(!sorted.join("Trip").exists());
        assert_eq!(location(&browser, cx), Some(trip.clone()));
        assert_eq!(names(&browser, cx), ["a.png"]);
        assert_eq!(
            says("file-notice", window, cx),
            format!("Moved 1 folder back: to {}", dir.path().display())
        );
    }

    /// The place of the built-in look called `name` among the looks, as its tile is numbered.
    fn look_at(name: &str) -> usize {
        looks()
            .iter()
            .position(|look| look.name == name)
            .unwrap_or_else(|| panic!("no look called {name}"))
    }

    /// Picks the built-in look called `name` in the edit panel, showing its group first.
    fn pick_look(name: &str, window: AnyWindowHandle, cx: &mut TestAppContext) {
        let look = look_at(name);
        let group = GROUPS
            .iter()
            .position(|group| *group == looks()[look].group)
            .unwrap();
        act(window, cx, |window, cx| {
            window.click(("edit-look-group", group), cx)
        });
        act(window, cx, |window, cx| {
            window.click(("edit-look", look), cx)
        });
    }

    /// Whether the viewer's edit panel is open.
    fn editing(browser: &Entity<Browser>, cx: &TestAppContext) -> bool {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref();
            viewer.is_some_and(|viewer| viewer.read(cx).is_editing())
        })
    }

    /// The edit as the panel has it.
    fn adjustments(browser: &Entity<Browser>, cx: &TestAppContext) -> Adjustments {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer
                .read(cx)
                .adjustments(cx)
                .expect("the edit panel open")
        })
    }

    /// The picture the viewer draws of the photo open: graded as the edit says while editing.
    fn drawn(browser: &Entity<Browser>, cx: &TestAppContext) -> Arc<RenderImage> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer
                .read(cx)
                .drawn_picture()
                .expect("the photo's picture")
        })
    }

    /// The red, green and blue of the pixel in the middle of a picture the viewer draws, whose
    /// pixels are BGRA.
    fn middle(image: &RenderImage) -> [u8; 3] {
        let size = image.size(0);
        let (width, height) = (size.width.0 as usize, size.height.0 as usize);
        let bytes = image.as_bytes(0).expect("the picture's pixels");
        let at = ((height / 2) * width + width / 2) * 4;
        [bytes[at + 2], bytes[at + 1], bytes[at]]
    }

    /// Presses the left button at `position`, as the `click_count`-th click in a row, and lets
    /// it go there.
    fn click_at(
        position: Point<Pixels>,
        click_count: usize,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) {
        act(window, cx, |window, cx| {
            window.render_frame(cx);
            let modifiers = Modifiers::default();
            let moved = MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers,
            };
            window.dispatch_event(moved.to_platform_input(), cx);
            let down = MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count,
                first_mouse: false,
            };
            window.dispatch_event(down.to_platform_input(), cx);
            let up = MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count,
            };
            window.dispatch_event(up.to_platform_input(), cx);
        });
    }

    /// A folder of two PNGs of one color, large enough to edit.
    fn to_edit() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        png(&dir.path().join("a.png"), 300, 200);
        png(&dir.path().join("b.png"), 300, 200);
        dir
    }

    /// The size of the window edit mode's tests open in: tall enough for the panel's sections to
    /// show without scrolling, and wide enough for the looks strip, beside the rail of tools and
    /// a panel 340 wide, to show a group's first four looks whole and every group's button but
    /// the last's right edge.
    const EDITING_WINDOW: Size<Pixels> = Size {
        width: px(1040.),
        height: px(1500.),
    };

    /// Opens the first photo of `to_edit` in the edit panel, in a window of [`EDITING_WINDOW`].
    fn open_to_edit(cx: &mut TestAppContext) -> (TempDir, AnyWindowHandle, Entity<Browser>) {
        let dir = to_edit();
        init(cx);
        let (window, browser) = open_window_sized(dir.path(), None, EDITING_WINDOW, cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        (dir, window, browser)
    }

    /// A point near the end of the edit panel's slider of `control`, toward its highest with
    /// `high`, or else its lowest.
    fn on_slider(
        control: Control,
        high: bool,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) -> Point<Pixels> {
        let bar = bounds_of(("edit-slider-bar", control.index()), window, cx);
        let x = if high {
            bar.right() - px(4.)
        } else {
            bar.left() + px(4.)
        };
        // The track runs along the slider's middle, beside its name or under it.
        point(x, bar.center().y)
    }

    #[gpui_kit::test]
    fn edit_mode_grades_the_photo_and_esc_asks_about_an_unsaved_edit(cx: &mut TestAppContext) {
        let dir = to_edit();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        let original = viewer_picture(&browser, cx);

        act(window, cx, |window, cx| window.press("e", cx));

        assert!(editing(&browser, cx));
        assert!(shows("edit-panel", window, cx));
        // Nothing is changed yet: the photo shows as it is, and there's nothing to save.
        assert_eq!(drawn(&browser, cx).id, original.id);
        assert_eq!(
            menu("File", cx)[..3],
            ["(Open)", "Close Photo", "(Save as JPEG…)"]
        );
        assert!(menu("Edit", cx).contains(&"✓ Edit Photo".to_owned()));
        // The photo stays as it is where it is: no stepping, renaming or deleting meanwhile.
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "a.png");
        assert!(menu("File", cx).contains(&"(Rename…)".to_owned()));
        assert!(menu("File", cx).contains(&"(Delete…)".to_owned()));

        pick_look("Mono", window, cx);

        let graded = drawn(&browser, cx);
        assert_ne!(graded.id, original.id);
        let grey = middle(&graded);
        let [r, g, b] = grey;
        assert!(r.abs_diff(g) <= 2 && g.abs_diff(b) <= 2, "grey: {grey:?}");
        assert_eq!(
            says(("edit-look", look_at("Mono")), window, cx),
            "Mono (picked)"
        );
        assert_eq!(says(("edit-slider", 0_usize), window, cx), "Amount 100%");
        assert_eq!(menu("Edit", cx)[..2], ["Undo Look", "(Redo)"]);
        assert_eq!(menu("File", cx)[2], "Save as JPEG…");

        // Backslash shows the original, then the edit again.
        act(window, cx, |window, cx| window.press("\\", cx));
        assert_eq!(drawn(&browser, cx).id, original.id);
        assert!(menu("Edit", cx).contains(&"✓ Show Original".to_owned()));
        act(window, cx, |window, cx| window.press("\\", cx));
        assert_eq!(middle(&drawn(&browser, cx)), grey);

        // Ctrl+Z takes the look back, and Ctrl+Y puts it back.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(drawn(&browser, cx).id, original.id);
        assert_eq!(menu("Edit", cx)[..2], ["(Undo)", "Redo Look"]);
        act(window, cx, |window, cx| window.press("ctrl-y", cx));
        assert_eq!(middle(&drawn(&browser, cx)), grey);

        // Esc asks before an edit is lost, and Esc there keeps editing.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(dialog_open(window, cx));
        assert_eq!(
            says("unsaved-question", window, cx),
            "Save your edit of a.png?"
        );
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));
        assert!(editing(&browser, cx));

        // Discard leaves edit mode, with the photo as it is.
        act(window, cx, |window, cx| window.press("escape", cx));
        act(window, cx, |window, cx| window.click("unsaved-discard", cx));
        assert!(!editing(&browser, cx));
        assert!(viewing(&browser, cx));
        assert!(!shows("edit-panel", window, cx));
        assert_eq!(drawn(&browser, cx).id, original.id);
        assert!(
            !on_gpu(&graded, window, cx),
            "the graded picture left the GPU"
        );
        // Stepping is back, and Esc closes the photo.
        act(window, cx, |window, cx| window.press("right", cx));
        assert_eq!(label("viewer-name", window, cx), "b.png");
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!viewing(&browser, cx));
    }

    #[gpui_kit::test]
    fn the_looks_show_as_thumbnails_and_previous_applies_the_last_edit(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_to_edit(cx);
        let made = cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().unwrap();
            viewer.read(cx).has_look_thumbnails(cx)
        });
        assert!(made, "a thumbnail of the photo for each look");
        // Nothing was edited before: Previous has nothing to give.
        act(window, cx, |window, cx| {
            window.click("edit-look-previous", cx)
        });
        assert_eq!(adjustments(&browser, cx), Adjustments::default());
        pick_look("Warm", window, cx);
        click_at(
            on_slider(Control::Exposure, false, window, cx),
            1,
            window,
            cx,
        );
        let warm = adjustments(&browser, cx);
        assert_eq!(warm.look, Some(Picked::BuiltIn(look_at("Warm"))));
        assert!(warm.grade.exposure < -2.5, "{}", warm.grade.exposure);

        // Left without saving, on to the next photo, where Previous gives it whole.
        act(window, cx, |window, cx| window.press("escape", cx));
        act(window, cx, |window, cx| window.click("unsaved-discard", cx));
        act(window, cx, |window, cx| window.press("right", cx));
        act(window, cx, |window, cx| window.press("e", cx));
        assert_eq!(adjustments(&browser, cx), Adjustments::default());
        act(window, cx, |window, cx| {
            window.click("edit-look-previous", cx)
        });
        assert_eq!(adjustments(&browser, cx), warm);
        assert_eq!(menu("Edit", cx)[0], "Undo Look");
        // Reset clears it all.
        act(window, cx, |window, cx| window.click("edit-reset", cx));
        assert_eq!(adjustments(&browser, cx), Adjustments::default());
        assert_eq!(menu("Edit", cx)[0], "Undo Reset");
        assert!(menu("Edit", cx).contains(&"(Reset Edit)".to_owned()));
    }

    #[gpui_kit::test]
    fn a_slider_moves_the_edit_and_a_double_click_puts_it_back(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_to_edit(cx);
        let original = viewer_picture(&browser, cx);
        let contrast = ("edit-slider", Control::Contrast.index());
        // Amount has no look to scale: its slider doesn't move.
        click_at(on_slider(Control::Amount, false, window, cx), 1, window, cx);
        assert_eq!(adjustments(&browser, cx), Adjustments::default());

        click_at(
            on_slider(Control::Contrast, true, window, cx),
            1,
            window,
            cx,
        );

        let value = adjustments(&browser, cx).grade.contrast;
        assert!(value > 80.0, "contrast {value}");
        assert_eq!(says(contrast, window, cx), format!("Contrast +{value}"));
        assert_ne!(drawn(&browser, cx).id, original.id);
        assert_eq!(menu("Edit", cx)[0], "Undo Contrast");

        // A double-click on its name puts it back, as a step of its own.
        let row = bounds_of(contrast, window, cx);
        let name = point(row.left() + px(8.), row.top() + px(6.));
        click_at(name, 1, window, cx);
        click_at(name, 2, window, cx);
        assert_eq!(adjustments(&browser, cx).grade.contrast, 0.0);
        assert_eq!(says(contrast, window, cx), "Contrast 0");
        assert_eq!(drawn(&browser, cx).id, original.id);
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(adjustments(&browser, cx).grade.contrast, value);

        // A double-click on the slider itself puts it back too, though its press moved it.
        click_at(
            on_slider(Control::Contrast, false, window, cx),
            1,
            window,
            cx,
        );
        click_at(
            on_slider(Control::Contrast, false, window, cx),
            2,
            window,
            cx,
        );
        assert_eq!(adjustments(&browser, cx).grade.contrast, 0.0);
        assert_eq!(says(contrast, window, cx), "Contrast 0");
    }

    #[gpui_kit::test]
    fn saves_the_edit_beside_the_photo_and_undo_removes_it(cx: &mut TestAppContext) {
        let dir = to_edit();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);

        act(window, cx, |window, cx| window.press("ctrl-s", cx));

        assert_eq!(says("save-title", window, cx), "Save as JPEG");
        act(window, cx, |window, cx| window.press("enter", cx));
        let saved = dir.path().join("a edit.jpg");
        assert!(saved.exists());
        let jpeg = image::open(&saved).unwrap().to_rgb8();
        assert_eq!(jpeg.dimensions(), (300, 200));
        let [r, g, b] = jpeg.get_pixel(150, 100).0;
        assert!(
            r.abs_diff(g) <= 3 && g.abs_diff(b) <= 3,
            "grey: {r} {g} {b}"
        );
        assert_eq!(
            says("file-notice", window, cx),
            format!("Saved a edit.jpg: in {}", dir.path().display())
        );
        // It joins the folder, and the photo stays open, still being edited.
        assert!(names(&browser, cx).contains(&"a edit.jpg".to_owned()));
        assert!(editing(&browser, cx));
        assert_eq!(label("viewer-name", window, cx), "a.png");

        // Saved, it's left at once; the next name is free.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));
        assert!(!editing(&browser, cx));
        assert_eq!(menu("Edit", cx)[0], "Undo Save as JPEG");

        // Ctrl+Z sends the JPEG to the Recycle Bin.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert!(!saved.exists());
        assert_eq!(doubles.bin.recycled(), ["a edit.jpg"]);
        assert_eq!(
            says("file-notice", window, cx),
            format!("Removed a edit.jpg: from {}", dir.path().display())
        );
        assert_eq!(label("viewer-name", window, cx), "a.png");
    }

    #[gpui_kit::test]
    fn leaving_an_unsaved_edit_can_save_it_first(cx: &mut TestAppContext) {
        let dir = to_edit();
        fs::write(dir.path().join("a edit.jpg"), "taken").unwrap();
        let (window, browser) = open(dir.path(), cx);
        // Entries: a edit.jpg, a.png, b.png.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Sepia", window, cx);

        // Close Photo asks too; Enter there saves, under a name nothing has.
        act(window, cx, |window, cx| window.click("viewer-close", cx));
        assert_eq!(
            says("unsaved-question", window, cx),
            "Save your edit of a.png?"
        );
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(says("save-title", window, cx), "Save as JPEG");
        act(window, cx, |window, cx| window.press("enter", cx));

        assert!(dir.path().join("a edit (2).jpg").exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("a edit.jpg")).unwrap(),
            "taken"
        );
        assert!(!viewing(&browser, cx), "then the photo closed");
    }

    #[gpui_kit::test]
    fn a_folder_typed_in_the_path_bar_opens_by_its_full_path_so_undo_takes_a_jpeg_out(
        cx: &mut TestAppContext,
    ) {
        let dir = to_edit();
        fs::create_dir(dir.path().join("Edits")).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let (window, browser, doubles) = open_doubled(elsewhere.path(), cx);

        // Typed the long way round, as a relative path is from the folder the app started in.
        let typed = dir.path().join("Edits").join("..");
        act(window, cx, |window, cx| {
            window.click("path-bar-edit", cx);
            window.input(&typed.display().to_string(), cx);
            window.press("enter", cx);
        });
        assert_eq!(location(&browser, cx), Some(dir.path().to_path_buf()));

        // Entries: Edits, a.png, b.png. A JPEG saved beside a.png joins the folder...
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(names(&browser, cx).contains(&"a edit.jpg".to_owned()));

        // ...and leaves it with Undo, by the same path.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(doubles.bin.recycled(), ["a edit.jpg"]);
        assert!(!names(&browser, cx).contains(&"a edit.jpg".to_owned()));
    }

    /// Types `text` over what the field of the save dialog `id` holds.
    fn retype(id: &'static str, text: &str, window: AnyWindowHandle, cx: &mut TestAppContext) {
        act(window, cx, |window, cx| {
            window.click(id, cx);
            window.press("ctrl-a", cx);
            window.input(text, cx);
        });
    }

    #[gpui_kit::test]
    fn saves_the_edit_into_a_new_folder_and_starts_there_next_time(cx: &mut TestAppContext) {
        let dir = to_edit();
        // Taken beside the photo, but not in the folder the JPEG goes to.
        fs::write(dir.path().join("a edit.jpg"), "taken").unwrap();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        // Entries: a edit.jpg, a.png, b.png.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);

        // The first time, beside the photo, under a name that's free there.
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        assert_eq!(
            says("save-where", window, cx),
            dir.path().join("a edit (2).jpg").display().to_string()
        );

        // A folder in the photo's that isn't there yet, where the name is free again.
        retype("save-folder", "Edits", window, cx);
        let edits = dir.path().join("Edits");
        let saved = edits.join("a edit.jpg");
        assert_eq!(
            says("save-where", window, cx),
            format!(
                "{}\nEdits is a new folder: saving makes it",
                saved.display()
            )
        );
        act(window, cx, |window, cx| window.press("enter", cx));

        assert!(saved.exists());
        assert_eq!(
            says("file-notice", window, cx),
            format!("Saved a edit.jpg: in {}", edits.display())
        );
        // The folder made joins the folder open; the JPEG is in it.
        assert_eq!(
            names(&browser, cx),
            ["Edits", "a edit.jpg", "a.png", "b.png"]
        );
        let kept = cx.read(|cx| AppSettings::get(cx).save_jpeg_folder.clone());
        assert_eq!(
            kept, "Edits",
            "kept by its name, for the next photos' folder"
        );

        // One Ctrl+Z takes the JPEG back, then the folder made for it.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!editing(&browser, cx));
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(doubles.bin.recycled(), ["a edit.jpg"]);
        assert!(!edits.exists());
        assert_eq!(
            says("file-notice", window, cx),
            format!("Removed a edit.jpg: from {}", edits.display())
        );
        assert_eq!(names(&browser, cx), ["a edit.jpg", "a.png", "b.png"]);

        // The next save starts in the folder of that name, made again as it saves.
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Sepia", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        assert_eq!(
            says("save-where", window, cx),
            format!(
                "{}\nEdits is a new folder: saving makes it",
                saved.display()
            )
        );
    }

    #[gpui_kit::test]
    fn a_folder_picked_elsewhere_is_where_saves_start_while_it_is_there(cx: &mut TestAppContext) {
        let dir = to_edit();
        let elsewhere = tempfile::tempdir().unwrap();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));

        act(window, cx, |window, cx| window.click("save-browse", cx));
        assert!(cx.did_prompt_for_paths());
        let picked = elsewhere.path().to_path_buf();
        cx.simulate_path_prompt_response(move |options| {
            assert!(options.directories && !options.files);
            Some(vec![picked])
        });
        settle(window, cx);
        let saved = elsewhere.path().join("a edit.jpg");
        assert_eq!(says("save-where", window, cx), saved.display().to_string());
        act(window, cx, |window, cx| window.click("save-confirm", cx));

        assert!(saved.exists());
        assert!(
            !names(&browser, cx).contains(&"a edit.jpg".to_owned()),
            "not beside the photo"
        );
        let kept = cx.read(|cx| AppSettings::get(cx).save_jpeg_folder.clone());
        assert_eq!(kept, elsewhere.path().display().to_string());

        // The next save starts there, under a name that's free there.
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        assert_eq!(
            says("save-where", window, cx),
            elsewhere
                .path()
                .join("a edit (2).jpg")
                .display()
                .to_string()
        );
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));

        // Gone, as a card taken out: beside the photo instead.
        drop(elsewhere);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        assert_eq!(
            says("save-where", window, cx),
            dir.path().join("a edit.jpg").display().to_string()
        );
    }

    #[gpui_kit::test]
    fn the_save_dialog_says_why_the_jpeg_cant_go_where_typed(cx: &mut TestAppContext) {
        let dir = to_edit();
        fs::write(dir.path().join("notes"), "not a folder").unwrap();
        fs::write(dir.path().join("taken.jpg"), "taken").unwrap();
        let (window, _) = open(dir.path(), cx);
        // Entries: a.png, b.png, taken.jpg.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));

        // A name the folder has.
        retype("save-name", "taken", window, cx);
        assert_eq!(
            says("save-where", window, cx),
            format!(
                "{}\ntaken.jpg is already in this folder",
                dir.path().join("taken.jpg").display()
            )
        );
        assert!(disabled("save-confirm", window, cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(dialog_open(window, cx), "Enter saves nothing");

        // A file where the folder would be.
        retype("save-folder", "notes", window, cx);
        assert_eq!(
            says("save-where", window, cx),
            format!(
                "{}: a file has that name",
                dir.path().join("notes").display()
            )
        );
        assert!(disabled("save-confirm", window, cx));
        // Or where a folder on the way would be.
        retype("save-folder", r"notes\Edits", window, cx);
        assert_eq!(
            says("save-where", window, cx),
            format!(
                "{}: a file is in the way",
                dir.path().join("notes").join("Edits").display()
            )
        );
        assert!(disabled("save-confirm", window, cx));

        // The name typed stays as the folder changes, and is free in this one.
        retype("save-folder", "Edits", window, cx);
        assert_eq!(
            says("save-where", window, cx),
            format!(
                "{}\nEdits is a new folder: saving makes it",
                dir.path().join("Edits").join("taken.jpg").display()
            )
        );
        assert!(!disabled("save-confirm", window, cx));
    }

    #[gpui_kit::test]
    fn the_whole_shot_is_saved_in_the_folder_chosen(cx: &mut TestAppContext) {
        let dir = two_formats();
        let (window, _) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("shift-e", cx));
        pick_look("Mono", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));

        retype("save-folder", r"Edits\Mono", window, cx);
        let folder = dir.path().join("Edits").join("Mono");
        assert_eq!(
            says("save-where", window, cx),
            format!(
                "{}\n{}\nMono is a new folder: saving makes it",
                folder.join("DSC00001 edit JPG.jpg").display(),
                folder.join("DSC00001 edit PNG.jpg").display()
            )
        );
        act(window, cx, |window, cx| window.click("save-confirm", cx));

        assert_eq!(
            names_in(&folder),
            ["DSC00001 edit JPG.jpg", "DSC00001 edit PNG.jpg"]
        );
        assert_eq!(
            says("file-notice", window, cx),
            format!("Saved 2 JPEGs: in {}", folder.display())
        );
        let kept = cx.read(|cx| AppSettings::get(cx).save_jpeg_folder.clone());
        assert_eq!(kept, r"Edits\Mono");
    }

    #[gpui_kit::test]
    fn a_folder_made_for_a_save_that_fails_goes_again(cx: &mut TestAppContext) {
        let dir = to_edit();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        retype("save-folder", "Edits", window, cx);

        // Another program takes the photo away before it's read.
        fs::remove_file(dir.path().join("a.png")).unwrap();
        act(window, cx, |window, cx| window.click("save-confirm", cx));

        let notice = says("file-notice", window, cx);
        assert!(notice.starts_with("Couldn't save a edit.jpg"), "{notice}");
        assert!(
            !dir.path().join("Edits").exists(),
            "nothing was saved in it"
        );
        assert!(editing(&browser, cx), "the edit stays, still to save");
        let kept = cx.read(|cx| AppSettings::get(cx).save_jpeg_folder.clone());
        assert_eq!(kept, "", "only a folder saved to is kept");
    }

    #[gpui_kit::test]
    fn the_save_dialog_opens_at_once_and_saves_once_the_folder_is_looked_at(
        cx: &mut TestAppContext,
    ) {
        let dir = to_edit();
        fs::write(dir.path().join("a edit.jpg"), "taken").unwrap();
        let (window, _) = open(dir.path(), cx);
        // Entries: a edit.jpg, a.png, b.png.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);

        // Ctrl+S opens the dialog at once, and looks at the folder it starts in meanwhile, which
        // takes a while on a slow drive: Save waits for that.
        cx.update_window(window, |_, window, cx| window.press("ctrl-s", cx))
            .unwrap();
        assert_eq!(says("save-title", window, cx), "Save as JPEG");
        assert_eq!(
            says("save-where", window, cx),
            dir.path().join("a edit.jpg").display().to_string()
        );
        assert!(disabled("save-confirm", window, cx));

        // Looked at, it offers a name that's free there, selected, so typing takes its place.
        settle(window, cx);
        assert_eq!(
            says("save-where", window, cx),
            dir.path().join("a edit (2).jpg").display().to_string()
        );
        assert!(!disabled("save-confirm", window, cx));
        act(window, cx, |window, cx| window.input("Harbour", cx));
        assert_eq!(
            says("save-where", window, cx),
            dir.path().join("Harbour.jpg").display().to_string()
        );
    }

    #[gpui_kit::test]
    fn undoing_a_save_into_a_new_folder_where_there_is_no_recycle_bin_leaves_nothing_to_redo(
        cx: &mut TestAppContext,
    ) {
        let dir = to_edit();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        retype("save-folder", "Edits", window, cx);
        act(window, cx, |window, cx| window.press("enter", cx));
        let edits = dir.path().join("Edits");
        assert!(edits.join("a edit.jpg").exists());
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!editing(&browser, cx));
        doubles.bin.without_recycle_bin();

        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(
            label("delete-question", window, cx),
            "Delete a edit.jpg permanently?"
        );
        act(window, cx, |window, cx| window.press("enter", cx));

        assert!(!edits.exists(), "the JPEG went, and the folder made for it");
        assert_eq!(
            says("file-notice", window, cx),
            format!("Removed a edit.jpg: from {}", edits.display())
        );
        // The JPEG can't come back, so neither does the folder, which would come back empty.
        assert_eq!(menu("Edit", cx)[..2], ["(Undo)", "(Redo)"]);
    }

    #[gpui_kit::test]
    fn ctrl_c_while_editing_copies_the_edit_as_a_jpeg(cx: &mut TestAppContext) {
        let dir = to_edit();
        let (window, _, doubles) = open_doubled(dir.path(), cx);
        let photo = dir.path().join("a.png");
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));

        // Nothing changed: Ctrl+C copies the photo, as outside edit mode.
        act(window, cx, |window, cx| window.press("ctrl-c", cx));
        assert_eq!(doubles.clipboard.picture(), Some(photo.clone()));
        assert!(doubles.clipboard.edited().is_empty());

        pick_look("Cool", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-c", cx));

        let edited = doubles.clipboard.edited();
        assert_eq!(edited.len(), 1);
        assert_eq!(edited[0].0, photo);
        assert_eq!(edited[0].1.look, [looks()[look_at("Cool")].grade.clone()]);
        let jpeg = dir.path().join("a edit.jpg");
        assert_eq!(
            doubles.clipboard.held().unwrap().paths,
            slice::from_ref(&jpeg)
        );
        assert_eq!(doubles.clipboard.picture(), Some(jpeg));
        assert_eq!(
            says("file-notice", window, cx),
            "Copied a edit.jpg: ready to paste"
        );
        // Copy as JPEG, and the panel's Copy, do the same.
        act(window, cx, |window, cx| window.press("ctrl-shift-c", cx));
        act(window, cx, |window, cx| window.click("edit-copy", cx));
        assert_eq!(doubles.clipboard.edited().len(), 3);
    }

    /// Opens the first photo of `to_edit` in the edit panel, as [`open_to_edit`] does, with only
    /// `sections` of the panel open.
    fn open_editing(
        sections: &[&str],
        cx: &mut TestAppContext,
    ) -> (TempDir, AnyWindowHandle, Entity<Browser>) {
        let dir = to_edit();
        init(cx);
        cx.update(|cx| open_sections(sections, cx));
        let (window, browser) = open_window_sized(dir.path(), None, EDITING_WINDOW, cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        (dir, window, browser)
    }

    /// How far apart the strongest and weakest channels of a color are: 0 for a grey.
    fn spread([r, g, b]: [u8; 3]) -> u8 {
        r.max(g).max(b) - r.min(g).min(b)
    }

    /// The point of the curve editor, in the window, at the levels `[x, y]`.
    fn on_curve(
        [x, y]: [f32; 2],
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) -> Point<Pixels> {
        let editor = bounds_of("edit-curves", window, cx);
        let side = editor.size.width;
        point(
            editor.left() + side * (x / 255.),
            editor.top() + side * (1. - y / 255.),
        )
    }

    /// Presses the left button at `from`, moves to `to` with it held, and lets it go there.
    fn drag_between(
        from: Point<Pixels>,
        to: Point<Pixels>,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) {
        act(window, cx, |window, cx| {
            window.render_frame(cx);
            let modifiers = Modifiers::default();
            let moved = |position, pressed_button| MouseMoveEvent {
                position,
                pressed_button,
                modifiers,
            };
            window.dispatch_event(moved(from, None).to_platform_input(), cx);
            let down = MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            window.dispatch_event(down.to_platform_input(), cx);
            window.render_frame(cx);
            let dragged = moved(to, Some(MouseButton::Left));
            window.dispatch_event(dragged.to_platform_input(), cx);
            window.render_frame(cx);
            let up = MouseUpEvent {
                button: MouseButton::Left,
                position: to,
                modifiers,
                click_count: 1,
            };
            window.dispatch_event(up.to_platform_input(), cx);
        });
    }

    #[gpui_kit::test]
    fn the_color_mixer_moves_the_band_picked(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_editing(&["Color mixer"], cx);
        let original = drawn(&browser, cx);
        assert_eq!(says(("edit-band", 0_usize), window, cx), "Red (picked)");

        act(window, cx, |window, cx| {
            window.click(("edit-band", 3_usize), cx)
        });
        assert_eq!(says(("edit-band", 3_usize), window, cx), "Green (picked)");
        act(window, cx, |window, cx| {
            window.click(("edit-band", 0_usize), cx)
        });
        let red = |setting| Control::Mix(Band::Red, setting);
        // The photo is a red-orange, which the red band turns grey.
        click_at(
            on_slider(red(MixSetting::Saturation), false, window, cx),
            1,
            window,
            cx,
        );

        let mix = adjustments(&browser, cx).grade.mixer[Band::Red as usize];
        assert!(mix.saturation < -90.0, "{}", mix.saturation);
        let graded = drawn(&browser, cx);
        assert_ne!(graded.id, original.id);
        assert!(spread(middle(&graded)) < spread(middle(&original)));
        assert_eq!(menu("Edit", cx)[0], "Undo Color Mixer");
        // Another band picked, the red one shows it was moved.
        act(window, cx, |window, cx| {
            window.click(("edit-band", 5_usize), cx)
        });
        assert_eq!(says(("edit-band", 0_usize), window, cx), "Red (changed)");
        assert!(
            !shows(("edit-slider", red(MixSetting::Hue).index()), window, cx),
            "only the band picked has its sliders"
        );
    }

    #[gpui_kit::test]
    fn a_palette_pulls_the_photo_toward_the_colors_added_to_it(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_editing(&["Palette"], cx);
        let original = drawn(&browser, cx);

        act(window, cx, |window, cx| {
            window.click("edit-palette-add", cx)
        });

        let palette = adjustments(&browser, cx).grade.palette;
        assert_eq!((palette.hues, palette.pull), (vec![30.0], 50.0));
        assert_ne!(middle(&drawn(&browser, cx)), middle(&original));
        assert_eq!(
            says(("edit-slider", Control::PaletteHue(0).index()), window, cx),
            "Color 1 30°"
        );
        assert_eq!(menu("Edit", cx)[0], "Undo Palette");
        act(window, cx, |window, cx| {
            window.click("edit-palette-add", cx)
        });
        act(window, cx, |window, cx| {
            window.click("edit-palette-add", cx)
        });
        assert!(disabled("edit-palette-add", window, cx), "three at most");

        act(window, cx, |window, cx| {
            window.click(("edit-palette-remove", 0_usize), cx)
        });
        assert_eq!(adjustments(&browser, cx).grade.palette.hues, [210.0, 120.0]);
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(
            adjustments(&browser, cx).grade.palette.hues,
            [30.0, 210.0, 120.0]
        );
    }

    #[gpui_kit::test]
    fn color_grading_tints_a_range_and_a_hue_stays_on_a_double_click(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_editing(&["Color grading"], cx);
        let original = drawn(&browser, cx);
        let shadows = |setting| Control::Grading(ToneRange::Shadows, setting);

        click_at(
            on_slider(shadows(TintSetting::Hue), true, window, cx),
            1,
            window,
            cx,
        );
        // A hue alone tints nothing.
        assert_eq!(drawn(&browser, cx).id, original.id);
        click_at(
            on_slider(shadows(TintSetting::Strength), true, window, cx),
            1,
            window,
            cx,
        );

        let tint = adjustments(&browser, cx).tint(ToneRange::Shadows);
        assert!(tint.hue > 340.0 && tint.strength > 90.0, "{tint:?}");
        assert_ne!(middle(&drawn(&browser, cx)), middle(&original));
        assert_eq!(menu("Edit", cx)[0], "Undo Color Grading");

        // A hue has no place where it changes nothing: a double-click on its name leaves it.
        let row = bounds_of(
            ("edit-slider", shadows(TintSetting::Hue).index()),
            window,
            cx,
        );
        let name = point(row.left() + px(8.), row.top() + px(6.));
        click_at(name, 1, window, cx);
        click_at(name, 2, window, cx);
        assert_eq!(
            adjustments(&browser, cx).tint(ToneRange::Shadows).hue,
            tint.hue
        );
    }

    #[gpui_kit::test]
    fn a_gradient_map_maps_the_photo_to_the_colors_picked(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_editing(&["Gradient map"], cx);
        let original = drawn(&browser, cx);
        let picker = cx
            .read(|cx| {
                let viewer = browser.read(cx).viewer.as_ref().unwrap();
                viewer.read(cx).gradient_picker(0, cx)
            })
            .unwrap();

        // Picking a color starts the gradient map, at full amount, from its first two colors.
        act(window, cx, |window, cx| {
            picker.update(cx, |picker, cx| {
                picker.select_color(gpui_kit::rgb(0xff0000).into(), window, cx);
            });
        });

        let gradient = adjustments(&browser, cx).grade.gradient;
        assert_eq!(gradient.amount, 100.0);
        assert_eq!(gradient.stops.len(), 2);
        assert_eq!(gradient.stops[0].color, [255, 0, 0]);
        assert_ne!(middle(&drawn(&browser, cx)), middle(&original));
        assert_eq!(menu("Edit", cx)[0], "Undo Gradient Map");

        act(window, cx, |window, cx| {
            window.click("edit-gradient-add", cx)
        });
        assert_eq!(adjustments(&browser, cx).grade.gradient.stops.len(), 3);
        act(window, cx, |window, cx| {
            window.click(("edit-gradient-remove", 1_usize), cx)
        });
        assert_eq!(adjustments(&browser, cx).grade.gradient.stops.len(), 2);

        act(window, cx, |window, cx| window.click("edit-keep-light", cx));
        assert!(adjustments(&browser, cx).grade.gradient.keep_light);
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert!(!adjustments(&browser, cx).grade.gradient.keep_light);
    }

    #[gpui_kit::test]
    fn curves_take_points_added_dragged_and_taken_away_with_the_mouse(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_editing(&["Curves"], cx);
        let original = drawn(&browser, cx);
        let has_histogram = cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().unwrap();
            viewer.read(cx).has_histogram(cx)
        });
        assert!(has_histogram, "the photo's histogram behind the curve");
        let curve = |cx: &TestAppContext| adjustments(&browser, cx).grade.curves.rgb;

        // A press on the straight line adds a point there, which follows the drag.
        let from = on_curve([64.0, 64.0], window, cx);
        let to = on_curve([64.0, 32.0], window, cx);
        drag_between(from, to, window, cx);

        let points = curve(cx);
        assert_eq!(points.len(), 3);
        assert!((points[1][0] - 64.0).abs() < 1.0 && (points[1][1] - 32.0).abs() < 1.0);
        assert!(says("edit-curves", window, cx).starts_with("RGB curve: 0→0, 64→32"));
        let darker = middle(&drawn(&browser, cx));
        assert!(darker[0] < middle(&original)[0], "{darker:?}");
        assert_eq!(menu("Edit", cx)[0], "Undo Curves");

        // Dragged off the editor, it goes; Undo brings it back.
        let below = point(
            to.x,
            bounds_of("edit-curves", window, cx).bottom() + px(60.),
        );
        drag_between(to, below, window, cx);
        assert!(curve(cx).is_empty(), "straight again");
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(curve(cx).len(), 3);

        // A double-click on it takes it away too.
        click_at(to, 1, window, cx);
        click_at(to, 2, window, cx);
        assert!(curve(cx).is_empty());

        // Each channel has a curve of its own; an end goes only up and down.
        act(window, cx, |window, cx| {
            window.click(("edit-curve-channel", 3_usize), cx)
        });
        let top = on_curve([255.0, 255.0], window, cx);
        drag_between(top, on_curve([200.0, 200.0], window, cx), window, cx);
        let blue = adjustments(&browser, cx).grade.curves.blue;
        assert_eq!(blue.len(), 2);
        assert_eq!(blue[1][0], 255.0);
        assert!((blue[1][1] - 200.0).abs() < 1.0, "{blue:?}");
        assert!(curve(cx).is_empty(), "RGB stays straight");
        act(window, cx, |window, cx| {
            window.click("edit-curve-reset", cx)
        });
        assert!(adjustments(&browser, cx).grade.curves.blue.is_empty());
    }

    /// The red, green and blue of the pixel at `x`, `y` of a picture the viewer draws.
    fn pixel_at(image: &RenderImage, x: usize, y: usize) -> [u8; 3] {
        let width = image.size(0).width.0 as usize;
        let bytes = image.as_bytes(0).expect("the picture's pixels");
        let at = (y * width + x) * 4;
        [bytes[at + 2], bytes[at + 1], bytes[at]]
    }

    #[gpui_kit::test]
    fn the_vignette_darkens_the_corners_and_grain_roughens_a_flat_photo(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_editing(&["Effects"], cx);
        let slider = |control: Control| ("edit-slider", control.index());
        assert_eq!(says(slider(Control::VignetteSize), window, cx), "Size 50");
        assert_eq!(
            says(slider(Control::VignetteFeather), window, cx),
            "Feather 50"
        );
        assert_eq!(says(slider(Control::GrainSize), window, cx), "Size 0");

        click_at(
            on_slider(Control::VignetteAmount, false, window, cx),
            1,
            window,
            cx,
        );

        let vignette = adjustments(&browser, cx).grade.vignette;
        assert!(vignette.amount < -90.0, "{vignette:?}");
        let shaded = drawn(&browser, cx);
        let (corner, inside) = (pixel_at(&shaded, 0, 0)[0], middle(&shaded)[0]);
        assert!(corner + 20 < inside, "{corner} against {inside}");
        assert_eq!(menu("Edit", cx)[0], "Undo Vignette");
        // A smaller vignette leaves more of the corners.
        click_at(
            on_slider(Control::VignetteSize, false, window, cx),
            1,
            window,
            cx,
        );
        let smaller = pixel_at(&drawn(&browser, cx), 0, 0)[0];
        assert!(smaller > corner, "{smaller} against {corner}");

        // The flat photo has grain all over once it's raised.
        act(window, cx, |window, cx| window.click("edit-reset", cx));
        click_at(
            on_slider(Control::GrainAmount, true, window, cx),
            1,
            window,
            cx,
        );
        let grainy = drawn(&browser, cx);
        let size = grainy.size(0);
        let row = size.height.0 as usize / 2;
        let levels: std::collections::HashSet<u8> = (0..size.width.0 as usize)
            .map(|x| pixel_at(&grainy, x, row)[0])
            .collect();
        assert!(levels.len() > 10, "{levels:?}");
        assert_eq!(menu("Edit", cx)[0], "Undo Grain");
        click_at(
            on_slider(Control::GrainSize, true, window, cx),
            1,
            window,
            cx,
        );
        assert!(adjustments(&browser, cx).grade.grain.size > 90.0);
        assert_ne!(drawn(&browser, cx).id, grainy.id, "larger grain");
    }

    #[gpui_kit::test]
    fn an_edit_saved_as_a_look_is_picked_renamed_and_deleted_in_my_looks(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_editing(&[], cx);
        let my_looks = GROUPS.len();
        act(window, cx, |window, cx| {
            window.click(("edit-look-group", my_looks), cx)
        });
        assert!(shows("edit-my-looks-none", window, cx));
        assert!(
            disabled("edit-save-look", window, cx),
            "nothing to save yet"
        );

        pick_look("Mono", window, cx);
        let mono = middle(&drawn(&browser, cx));
        assert!(menu("File", cx).contains(&"Save as Look…".to_owned()));
        act(window, cx, |window, cx| {
            window.click(("edit-look-group", my_looks), cx)
        });
        act(window, cx, |window, cx| window.click("edit-save-look", cx));

        assert_eq!(says("name-title", window, cx), "Save as Look");
        // A built-in look's name is taken, whatever its case.
        act(window, cx, |window, cx| {
            window.click("name-input", cx);
            window.press("ctrl-a", cx);
            window.input("mono", cx);
        });
        assert_eq!(
            says("name-problem", window, cx),
            "There's a look called mono already"
        );
        act(window, cx, |window, cx| {
            window.press("ctrl-a", cx);
            window.input("Night", cx);
        });
        act(window, cx, |window, cx| window.press("enter", cx));

        let mine = cx.read(|cx| AppSettings::get(cx).my_looks.clone());
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].name, "Night");
        assert_eq!(mine[0].grades, [looks()[look_at("Mono")].grade.clone()]);
        let tile = ("edit-my-look", mine[0].id as usize);
        assert_eq!(says(tile, window, cx), "Night");
        let has_thumbnail = cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().unwrap();
            viewer.read(cx).has_thumbnail_of_my_look(mine[0].id, cx)
        });
        assert!(has_thumbnail);
        assert_eq!(
            adjustments(&browser, cx).look,
            Some(Picked::BuiltIn(look_at("Mono"))),
            "the edit stays as it was"
        );

        // Picked on an edit of nothing, it does what the edit it was saved from did.
        act(window, cx, |window, cx| window.click("edit-reset", cx));
        act(window, cx, |window, cx| window.click(tile, cx));
        assert_eq!(says(tile, window, cx), "Night (picked)");
        assert_eq!(middle(&drawn(&browser, cx)), mono);
        assert_eq!(menu("Edit", cx)[0], "Undo Look");

        act(window, cx, |window, cx| window.right_click(tile, cx));
        assert_eq!(popup(window, cx), ["Rename…", "Delete…"]);
        choose("Rename…", window, cx);
        assert_eq!(says("name-title", window, cx), "Rename Look");
        act(window, cx, |window, cx| {
            window.click("name-input", cx);
            window.press("ctrl-a", cx);
            window.input("Midnight", cx);
        });
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(says(tile, window, cx), "Midnight (picked)");

        // Deleted once asked, the look goes, and the edit made with it stays.
        act(window, cx, |window, cx| window.right_click(tile, cx));
        choose("Delete…", window, cx);
        assert_eq!(
            says("delete-look-question", window, cx),
            "Delete the look Midnight?"
        );
        act(window, cx, |window, cx| {
            window.click("delete-look-confirm", cx)
        });
        assert!(cx.read(|cx| AppSettings::get(cx).my_looks.is_empty()));
        assert!(shows("edit-my-looks-none", window, cx));
        assert!(matches!(
            adjustments(&browser, cx).look,
            Some(Picked::Mine { .. })
        ));
        assert_eq!(middle(&drawn(&browser, cx)), mono);
    }

    /// A folder with a shot of two formats, a JPEG and a PNG of one name, large enough to edit,
    /// and a photo of another name.
    fn two_formats() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        jpeg(&dir.path().join("DSC00001.jpg"), 300, 200);
        png(&dir.path().join("DSC00001.png"), 300, 200);
        png(&dir.path().join("DSC00002.png"), 300, 200);
        dir
    }

    /// The picture the viewer draws of each photo shown, graded while editing, by file name.
    fn drawn_shown(
        browser: &Entity<Browser>,
        cx: &TestAppContext,
    ) -> Vec<(String, Arc<RenderImage>)> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer
                .read(cx)
                .drawn_pictures()
                .into_iter()
                .map(|(name, picture)| (name, picture.expect("a picture of each")))
                .collect()
        })
    }

    /// The photo the viewer has open.
    fn open_photo(browser: &Entity<Browser>, cx: &TestAppContext) -> PathBuf {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).state().path().to_path_buf()
        })
    }

    fn is_grey([r, g, b]: [u8; 3]) -> bool {
        r.abs_diff(g) <= 3 && g.abs_diff(b) <= 3
    }

    #[gpui_kit::test]
    fn edit_photo_on_a_cell_edits_the_format_in_it_alone(cx: &mut TestAppContext) {
        let dir = two_formats();
        // Entries: DSC00001.jpg, DSC00001.png, DSC00002.png.
        let (window, browser) = open_side_by_side(dir.path(), 0, size(px(1000.), px(700.)), cx);
        assert_eq!(cell_names(window, cx), ["DSC00001.jpg", "DSC00001.png"]);

        let over_png = bounds_of(("viewer-cell", 1_usize), window, cx).center();
        right_click_at(over_png, window, cx);
        assert!(popup(window, cx).contains(&"Edit Whole Shot".to_owned()));
        choose("Edit Photo", window, cx);

        assert!(editing(&browser, cx));
        assert!(cell_names(window, cx).is_empty(), "alone");
        assert_eq!(open_photo(&browser, cx), dir.path().join("DSC00001.png"));
        assert_eq!(label("viewer-name", window, cx), "DSC00001.png");
        assert_eq!(says("edit-subject", window, cx), "DSC00001.png");
        assert_eq!(selected(&browser, cx), ["DSC00001.png"]);

        // Done, side by side is back, with the PNG open.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!editing(&browser, cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.jpg", "DSC00001.png"]);
        assert_eq!(open_photo(&browser, cx), dir.path().join("DSC00001.png"));
    }

    #[gpui_kit::test]
    fn the_whole_shot_is_graded_alike_and_saved_as_a_jpeg_of_each_format(cx: &mut TestAppContext) {
        let dir = two_formats();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        assert!(cell_names(window, cx).is_empty(), "side by side is off");

        act(window, cx, |window, cx| window.press("shift-e", cx));

        assert!(editing(&browser, cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.jpg", "DSC00001.png"]);
        assert_eq!(says("edit-subject", window, cx), "DSC00001 · JPG, PNG");
        assert!(menu("Edit", cx).contains(&"✓ Edit Whole Shot".to_owned()));
        let originals = drawn_shown(&browser, cx);
        pick_look("Mono", window, cx);
        let graded = drawn_shown(&browser, cx);
        assert_eq!(graded.len(), 2);
        for ((name, picture), (_, original)) in graded.iter().zip(&originals) {
            assert_ne!(picture.id, original.id, "{name} is graded");
            assert!(is_grey(middle(picture)), "{name}: {:?}", middle(picture));
        }

        // E edits the photo open alone, keeping the edit; Shift+E the whole shot again.
        act(window, cx, |window, cx| window.press("e", cx));
        assert!(cell_names(window, cx).is_empty());
        assert_eq!(says("edit-subject", window, cx), "DSC00001.jpg");
        assert_eq!(
            adjustments(&browser, cx).look,
            Some(Picked::BuiltIn(look_at("Mono")))
        );
        act(window, cx, |window, cx| window.click("edit-whole-shot", cx));
        assert_eq!(cell_names(window, cx).len(), 2);
        assert_eq!(menu("Edit", cx)[0], "Undo Look", "the history stays");

        // One name for both, each format after it, both ticked.
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        assert_eq!(says("save-title", window, cx), "Save as JPEG");
        let ticked = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.find(("save-other", 0_usize)).checked()
            })
            .unwrap();
        assert_eq!(ticked, Some(true));
        act(window, cx, |window, cx| window.press("enter", cx));

        for name in ["DSC00001 edit JPG.jpg", "DSC00001 edit PNG.jpg"] {
            let saved = image::open(dir.path().join(name)).unwrap().to_rgb8();
            assert!(is_grey(saved.get_pixel(150, 100).0), "{name}");
        }
        assert_eq!(
            says("file-notice", window, cx),
            format!("Saved 2 JPEGs: in {}", dir.path().display())
        );

        // Saved, it's left at once, and side by side is off again, as it was.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));
        assert!(!editing(&browser, cx));
        assert!(cell_names(window, cx).is_empty());

        // One Ctrl+Z takes both back.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(
            doubles.bin.recycled(),
            ["DSC00001 edit JPG.jpg", "DSC00001 edit PNG.jpg"]
        );
        assert_eq!(
            says("file-notice", window, cx),
            format!("Removed 2 JPEGs: from {}", dir.path().display())
        );
    }

    #[gpui_kit::test]
    fn a_format_can_be_left_out_of_the_shots_jpegs(cx: &mut TestAppContext) {
        let dir = two_formats();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 1_usize), cx)
        });
        act(window, cx, |window, cx| window.press("shift-e", cx));
        pick_look("Sepia", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));

        // The PNG open comes first; the JPEG's tick goes.
        act(window, cx, |window, cx| {
            window.click(("save-other", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("enter", cx));

        assert!(dir.path().join("DSC00001 edit PNG.jpg").exists());
        assert!(!dir.path().join("DSC00001 edit JPG.jpg").exists());
        assert_eq!(
            says("file-notice", window, cx),
            format!("Saved DSC00001 edit PNG.jpg: in {}", dir.path().display())
        );
        // Left out as the user chose, the JPEG's leaves nothing unsaved.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!dialog_open(window, cx));
        assert!(!editing(&browser, cx));
    }

    #[gpui_kit::test]
    fn an_edit_saved_of_one_format_is_still_to_save_for_the_whole_shot(cx: &mut TestAppContext) {
        let dir = two_formats();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Sepia", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(dir.path().join("DSC00001 edit.jpg").exists());

        // The same edit of the whole shot: the PNG has no JPEG of it, so leaving asks.
        act(window, cx, |window, cx| window.press("shift-e", cx));
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(
            says("unsaved-question", window, cx),
            "Save your edit of DSC00001.jpg?"
        );
        // Saved of both, it's left.
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(says("save-title", window, cx), "Save as JPEG");
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(dir.path().join("DSC00001 edit PNG.jpg").exists());
        assert!(!editing(&browser, cx));
    }

    #[gpui_kit::test]
    fn copy_on_a_cell_copies_the_edit_of_the_format_in_it(cx: &mut TestAppContext) {
        let dir = two_formats();
        let (window, _, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("shift-e", cx));
        pick_look("Mono", window, cx);

        // The PNG's cell, while the JPEG is open: the PNG's edit.
        let over_png = bounds_of(("viewer-cell", 1_usize), window, cx).center();
        right_click_at(over_png, window, cx);
        choose("Copy", window, cx);
        let edited = doubles.clipboard.edited();
        assert_eq!(edited.len(), 1);
        assert_eq!(edited[0].0, dir.path().join("DSC00001.png"));

        // The keys copy the photo open's.
        act(window, cx, |window, cx| window.press("ctrl-c", cx));
        let edited = doubles.clipboard.edited();
        assert_eq!(edited.len(), 2);
        assert_eq!(edited[1].0, dir.path().join("DSC00001.jpg"));
    }

    #[gpui_kit::test]
    fn a_photo_is_edited_alone_and_side_by_side_comes_back(cx: &mut TestAppContext) {
        let dir = pair();
        let (window, browser) = open_side_by_side(dir.path(), 1, size(px(1000.), px(700.)), cx);
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);

        act(window, cx, |window, cx| window.press("e", cx));

        assert!(cell_names(window, cx).is_empty(), "alone");
        assert!(menu("View", cx).contains(&"(Formats Side by Side)".to_owned()));
        act(window, cx, |window, cx| window.press("s", cx));
        assert!(cell_names(window, cx).is_empty());
        let side_by_side = cx.read(|cx| AppSettings::get(cx).side_by_side);
        assert!(side_by_side, "the way the viewer was left stays");

        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!editing(&browser, cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.ARW", "DSC00001.HIF"]);
    }

    #[gpui_kit::test]
    fn a_photo_edited_alone_stays_the_one_edited_when_it_goes(cx: &mut TestAppContext) {
        let dir = pair();
        init(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.step_by_shot = true));
        let (window, browser) = open_window(dir.path(), None, cx);
        // Entries: Selects, DSC00001.ARW, DSC00001.HIF, DSC00002.png. The HIF is edited alone.
        act(window, cx, |window, cx| {
            window.double_click(("tile", 2_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        assert!(editing(&browser, cx));

        // The HIF goes, as through another window, and the folder is listed again: the edit stays
        // of the HIF, which the viewer says is gone, rather than moving to the ARW stepping by
        // shot would show in its place.
        fs::remove_file(dir.path().join("DSC00001.HIF")).unwrap();
        act(window, cx, |_, cx| {
            let tree = browser.read(cx).tree.clone();
            let drive = vec![dir.path().to_path_buf()];
            tree.update(cx, |_, cx| cx.emit(FolderTreeEvent::DrivesChanged(drive)));
        });
        assert!(editing(&browser, cx));
        assert_eq!(open_photo(&browser, cx), dir.path().join("DSC00001.HIF"));
        assert_eq!(
            label("notice", window, cx),
            "This photo is no longer in the folder."
        );
    }

    #[gpui_kit::test]
    fn a_save_that_fails_leaves_the_edit_open_and_unsaved(cx: &mut TestAppContext) {
        let dir = to_edit();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Sepia", window, cx);

        // Close Photo asks; Enter there saves, but another program takes the name first.
        act(window, cx, |window, cx| window.click("viewer-close", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(says("save-title", window, cx), "Save as JPEG");
        let taken = dir.path().join("a edit.jpg");
        fs::write(&taken, "made meanwhile").unwrap();
        act(window, cx, |window, cx| window.press("enter", cx));

        let notice = says("file-notice", window, cx);
        assert!(notice.starts_with("Couldn't save a edit.jpg"), "{notice}");
        assert_eq!(fs::read_to_string(&taken).unwrap(), "made meanwhile");
        // The edit stays open, still unsaved: leaving asks again.
        assert!(viewing(&browser, cx) && editing(&browser, cx));
        act(window, cx, |window, cx| window.press("escape", cx));
        assert_eq!(
            says("unsaved-question", window, cx),
            "Save your edit of a.png?"
        );
    }

    #[gpui_kit::test]
    fn the_looks_thumbnails_follow_the_format_edited(cx: &mut TestAppContext) {
        let dir = two_formats();
        let (window, browser) = open_side_by_side(dir.path(), 0, size(px(1000.), px(700.)), cx);
        act(window, cx, |window, cx| window.press("shift-e", cx));
        let thumbnails_of = |cx: &TestAppContext| {
            cx.read(|cx| {
                let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
                viewer.read(cx).look_thumbnails_of(cx)
            })
        };
        assert_eq!(thumbnails_of(cx), Some(dir.path().join("DSC00001.jpg")));

        // The PNG edited alone, from its cell's menu: the looks show the PNG.
        let over_png = bounds_of(("viewer-cell", 1_usize), window, cx).center();
        right_click_at(over_png, window, cx);
        choose("Edit Photo", window, cx);

        assert_eq!(open_photo(&browser, cx), dir.path().join("DSC00001.png"));
        assert_eq!(thumbnails_of(cx), Some(dir.path().join("DSC00001.png")));
    }

    /// How wide the edit panel was last drawn.
    fn panel_width(browser: &Entity<Browser>, cx: &TestAppContext) -> f32 {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer
                .read(cx)
                .panel_width(cx)
                .expect("the edit panel open")
        })
    }

    /// Lets what moves on screen come to rest, as a section of the edit panel opening, drawing a
    /// frame at a time.
    fn let_motion_rest(window: AnyWindowHandle, cx: &mut TestAppContext) {
        for _ in 0..100 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.update_window(window, |_, window, cx| window.render_frame(cx))
                .expect("draw the window");
        }
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn the_panels_edge_drags_it_wider_and_a_double_click_gives_its_width_back(
        cx: &mut TestAppContext,
    ) {
        let (_dir, window, browser) = open_editing(&["Light", "Curves"], cx);
        let exposure = Control::Exposure.index();
        let pane = bounds_of("viewer-picture", window, cx);
        let grip = bounds_of("edit-panel-grip", window, cx).center();
        assert_eq!(panel_width(&browser, cx), 340.);
        // A slider is on one line with its name and value.
        let row = bounds_of(("edit-slider", exposure), window, cx);
        let bar = bounds_of(("edit-slider-bar", exposure), window, cx);
        assert!(bar.left() > row.left() + px(80.), "{bar:?} in {row:?}");

        // Dragged left, the panel is wider and the photo narrower; let go, the width is kept.
        act(window, cx, |window, cx| {
            window.drag(grip, point(grip.x - px(200.), grip.y), cx);
        });
        assert_eq!(panel_width(&browser, cx), 540.);
        assert_eq!(cx.read(|cx| AppSettings::get(cx).edit_panel_width), 540);
        assert_eq!(
            bounds_of("viewer-picture", window, cx).size.width,
            pane.size.width - px(200.)
        );
        // The curve editor is as large as it gets.
        assert_eq!(
            bounds_of("edit-curves", window, cx).size.width,
            px(MAX_CURVE_SIDE)
        );

        // It goes no wider than 640, nor narrower than 300, where a slider's name is above it.
        let grip = bounds_of("edit-panel-grip", window, cx).center();
        act(window, cx, |window, cx| {
            window.drag(grip, point(px(10.), grip.y), cx);
        });
        assert_eq!(panel_width(&browser, cx), 640.);
        let grip = bounds_of("edit-panel-grip", window, cx).center();
        act(window, cx, |window, cx| {
            window.drag(grip, point(px(990.), grip.y), cx);
        });
        assert_eq!(panel_width(&browser, cx), 300.);
        assert!(panel_width(&browser, cx) < ROWS_FROM);
        let row = bounds_of(("edit-slider", exposure), window, cx);
        let bar = bounds_of(("edit-slider-bar", exposure), window, cx);
        assert!(bar.top() > row.top() + px(12.), "{bar:?} in {row:?}");
        assert_eq!(cx.read(|cx| AppSettings::get(cx).edit_panel_width), 300);

        // A double-click gives it its default width.
        act(window, cx, |window, cx| {
            window.double_click("edit-panel-grip", cx);
        });
        assert_eq!(panel_width(&browser, cx), 340.);
        assert_eq!(cx.read(|cx| AppSettings::get(cx).edit_panel_width), 340);
    }

    #[gpui_kit::test]
    fn a_sections_header_sums_up_what_it_changes_and_resets_it_alone(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_editing(&["Light", "Color"], cx);
        let light = ("edit-section", PanelSection::Light.index());
        let summary = ("edit-section-summary", PanelSection::Light.index());
        let reset = ("edit-section-reset", PanelSection::Light.index());
        let exposure = ("edit-slider", Control::Exposure.index());
        assert_eq!(says(light, window, cx), "Light");
        assert!(!shows(reset, window, cx), "nothing to reset");

        click_at(
            on_slider(Control::Exposure, true, window, cx),
            1,
            window,
            cx,
        );
        click_at(
            on_slider(Control::Contrast, false, window, cx),
            1,
            window,
            cx,
        );
        let grade = adjustments(&browser, cx).grade;
        assert_eq!(says(light, window, cx), "Light (changed)");
        assert!(!shows(summary, window, cx), "open, its sliders say it");

        // Closed, it says what it changes.
        act(window, cx, |window, cx| window.click(light, cx));
        assert!(!shows(exposure, window, cx));
        assert_eq!(
            says(summary, window, cx),
            format!(
                "Exposure {} · Contrast {}",
                Control::Exposure.format(grade.exposure),
                Control::Contrast.format(grade.contrast)
            )
        );

        // Its reset puts it back, as a step of its own, and the section stays closed.
        act(window, cx, |window, cx| window.click(reset, cx));
        assert_eq!(adjustments(&browser, cx), Adjustments::default());
        assert_eq!(says(light, window, cx), "Light");
        assert!(!shows(summary, window, cx));
        assert!(!shows(exposure, window, cx));
        assert_eq!(menu("Edit", cx)[0], "Undo Reset Light");
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert_eq!(adjustments(&browser, cx).grade, grade);

        // Its right-click menu opens it alone.
        act(window, cx, |window, cx| window.right_click(light, cx));
        assert_eq!(
            popup(window, cx),
            [
                "Open Only This",
                "Collapse All",
                "Expand All",
                "---",
                "Reset Light"
            ]
        );
        choose("Open Only This", window, cx);
        let_motion_rest(window, cx);
        assert!(shows(exposure, window, cx));
        let tint = ("edit-slider", Control::Tint.index());
        assert!(!shows(tint, window, cx), "Color closed");

        // So does a click with Alt held.
        let color = ("edit-section", PanelSection::Color.index());
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        act(window, cx, |window, cx| {
            window.click_with_modifiers(color, alt, cx);
        });
        let_motion_rest(window, cx);
        assert!(shows(tint, window, cx));
        assert!(!shows(exposure, window, cx), "Light closed");
    }

    #[gpui_kit::test]
    fn the_photo_shows_the_look_the_pointer_is_on_and_the_looks_fold_away(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_to_edit(cx);
        let original = drawn(&browser, cx);
        let mono = ("edit-look", look_at("Mono"));
        let black_and_white = GROUPS
            .iter()
            .position(|group| *group == "Black & white")
            .unwrap();
        act(window, cx, |window, cx| {
            window.click(("edit-look-group", black_and_white), cx);
        });

        // On a tile, the photo shows its look, the edit staying as it is.
        act(window, cx, |window, cx| window.hover(mono, cx));
        assert!(is_grey(middle(&drawn(&browser, cx))));
        assert_eq!(
            says("viewer-previewing", window, cx),
            "Previewing Mono · click to apply"
        );
        assert_eq!(adjustments(&browser, cx), Adjustments::default());
        assert_eq!(menu("Edit", cx)[0], "(Undo)");
        // Off the tiles, the photo is as it is again.
        act(window, cx, |window, cx| window.hover("edit-subject", cx));
        assert_eq!(drawn(&browser, cx).id, original.id);
        assert!(!shows("viewer-previewing", window, cx));

        // A click picks it, as the look at the panel's top says.
        act(window, cx, |window, cx| window.click(mono, cx));
        assert_eq!(
            adjustments(&browser, cx).look,
            Some(Picked::BuiltIn(look_at("Mono")))
        );
        assert_eq!(says("edit-look-name", window, cx), "Mono");
        assert!(!shows("viewer-previewing", window, cx));
        assert!(is_grey(middle(&drawn(&browser, cx))));

        // L folds the looks to their bar, which names the look, giving the photo the room.
        act(window, cx, |window, cx| {
            window.click(("edit-look-group", 0_usize), cx);
        });
        let pane = bounds_of("viewer-picture", window, cx);
        assert!(menu("Edit", cx).contains(&"✓ Show Looks".to_owned()));
        act(window, cx, |window, cx| window.press("l", cx));
        assert_eq!(says("looks-strip", window, cx), "Looks, folded");
        assert_eq!(says("looks-picked", window, cx), "Mono");
        assert!(bounds_of("viewer-picture", window, cx).size.height > pane.size.height);
        assert!(!cx.read(|cx| AppSettings::get(cx).looks_strip));
        assert!(menu("Edit", cx).contains(&"Show Looks".to_owned()));

        // Browse shows them again, at the look picked.
        act(window, cx, |window, cx| {
            window.click("edit-browse-looks", cx)
        });
        assert_eq!(says("looks-strip", window, cx), "Looks");
        assert!(cx.read(|cx| AppSettings::get(cx).looks_strip));
        assert_eq!(says(mono, window, cx), "Mono (picked)");
        assert!(!shows("edit-browse-looks", window, cx));
    }

    #[gpui_kit::test]
    fn undoing_a_save_where_there_is_no_recycle_bin_deletes_the_jpeg_and_says_so(
        cx: &mut TestAppContext,
    ) {
        let dir = to_edit();
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        let saved = dir.path().join("a edit.jpg");
        assert!(saved.exists());
        act(window, cx, |window, cx| window.press("escape", cx));
        doubles.bin.without_recycle_bin();

        act(window, cx, |window, cx| window.press("ctrl-z", cx));

        assert_eq!(
            label("delete-question", window, cx),
            "Delete a edit.jpg permanently?"
        );
        assert_eq!(
            label("delete-note", window, cx),
            "This drive has no Recycle Bin, so it can't be restored. The photo it was made from \
             stays as it is."
        );
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(!saved.exists());
        assert_eq!(
            says("file-notice", window, cx),
            format!("Removed a edit.jpg: from {}", dir.path().display())
        );
        assert!(!names(&browser, cx).contains(&"a edit.jpg".to_owned()));
        assert_eq!(menu("Edit", cx)[..2], ["(Undo)", "(Redo)"]);
    }

    #[gpui_kit::test]
    fn undoing_a_copy_never_deletes_one_whose_original_is_gone(cx: &mut TestAppContext) {
        let (dir, elsewhere, window, _browser, doubles) = pasted_copies(cx);
        doubles.bin.without_recycle_bin();
        // Deleted since: the copy of it is the only one left.
        fs::remove_file(elsewhere.path().join("DSC00001.ARW")).unwrap();

        act(window, cx, |window, cx| window.press("ctrl-z", cx));

        assert_eq!(
            label("delete-question", window, cx),
            "Delete the copy DSC00002.ARW permanently?"
        );
        assert_eq!(
            label("delete-note", window, cx),
            format!(
                "This drive has no Recycle Bin, so it can't be restored. The original stays in {}. \
                 1 other copy stays, as its original has gone or changed.",
                elsewhere.path().display()
            )
        );
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(
            dir.path().join("DSC00001.ARW").exists(),
            "the last one stays"
        );
        assert!(!dir.path().join("DSC00002.ARW").exists());
        let notice = says("file-notice", window, cx);
        assert!(
            notice.contains("DSC00001.ARW couldn't be undone: its original is no longer in"),
            "{notice}"
        );
    }

    #[gpui_kit::test]
    fn undoing_a_folder_copied_from_inside_it_goes_up_past_every_folder_it_made(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let trip = elsewhere.path().join("Trip");
        fs::create_dir_all(trip.join("Day 2")).unwrap();
        png(&trip.join("a.png"), 30, 20);
        png(&trip.join("Day 2").join("b.png"), 30, 20);
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        doubles
            .clipboard
            .put_from_elsewhere(std::slice::from_ref(&trip), false);
        cx.update(|cx| browser.update(cx, |browser, cx| browser.clipboard_may_have_changed(cx)));
        act(window, cx, |window, cx| window.press("ctrl-v", cx));
        let day_2 = dir.path().join("Trip").join("Day 2");
        assert!(day_2.join("b.png").exists());
        cx.update(|cx| browser.update(cx, |browser, cx| browser.navigate(day_2.clone(), cx)));
        settle(window, cx);
        assert_eq!(location(&browser, cx), Some(day_2));

        act(window, cx, |window, cx| window.press("ctrl-z", cx));

        assert!(!dir.path().join("Trip").exists());
        assert_eq!(location(&browser, cx), Some(dir.path().to_path_buf()));
    }

    #[gpui_kit::test]
    fn nothing_moves_the_files_while_a_job_runs(cx: &mut TestAppContext) {
        let dir = photos();
        let (window, _browser, doubles) = open_doubled(dir.path(), cx);
        select_tiles(&[1, 2], window, cx);
        // Started, before any JPEG is made.
        cx.update_window(window, |_, window, cx| window.press("ctrl-shift-c", cx))
            .expect("press in the window");

        // Move by Format's keys wait, as its menu items do.
        cx.update_window(window, |_, window, cx| {
            window.press("ctrl-m", cx);
            window.press("ctrl-shift-m", cx);
        })
        .expect("press in the window");
        assert!(!dialog_open(window, cx));
        // Nor do the files drag out, to a program that could move them meanwhile.
        press_and_move(over_tile(1, window, cx), window, cx);
        assert!(doubles.drag.started().is_empty());

        // Once it's done, they do.
        settle(window, cx);
        press_and_move(over_tile(1, window, cx), window, cx);
        assert_eq!(doubles.drag.started().len(), 1);
    }

    /// Saves a PNG `width` by `height`, its left half red and its right half blue.
    fn halves(path: &Path, width: u32, height: u32) {
        RgbaImage::from_fn(width, height, |x, _| {
            if x < width / 2 {
                Rgba([220, 30, 30, 255])
            } else {
                Rgba([30, 30, 220, 255])
            }
        })
        .save(path)
        .unwrap();
    }

    fn is_red([r, g, b]: [u8; 3]) -> bool {
        r > 150 && g < 90 && b < 90
    }

    fn is_blue([r, g, b]: [u8; 3]) -> bool {
        b > 150 && r < 90 && g < 90
    }

    /// The size of a picture the viewer draws.
    fn size_of(image: &RenderImage) -> (u32, u32) {
        let size = image.size(0);
        (size.width.0 as u32, size.height.0 as u32)
    }

    /// How the edit turns, mirrors and crops the photo.
    fn geometry(browser: &Entity<Browser>, cx: &TestAppContext) -> Geometry {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).geometry(cx).expect("the edit panel open")
        })
    }

    /// Where the crop is over each photo shown, in the window, while it's chosen.
    fn crops_on_screen(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<Bounds<Pixels>> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).crops_on_screen(cx)
        })
    }

    #[gpui_kit::test]
    fn c_opens_the_crop_tool_and_a_corner_dragged_then_enter_crops_the_photo(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        png(&dir.path().join("a.png"), 1200, 800);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        let original = viewer_picture(&browser, cx);

        // From the viewer, C opens the edit panel with the crop tool.
        act(window, cx, |window, cx| window.press("c", cx));

        assert!(editing(&browser, cx));
        assert!(shows("edit-crop", window, cx));
        assert!(shows("edit-panel-waits", window, cx), "the rest waits");
        assert_eq!(menu("Tools", cx)[0], "✓ Crop");
        assert!(menu("View", cx).contains(&"(Zoom In)".to_owned()));
        assert!(menu("Edit", cx).contains(&"(Show Original)".to_owned()));
        assert_eq!(says("crop-size", window, cx), "1200 × 800 px");
        let whole = crops_on_screen(&browser, cx)[0];

        // The bottom right corner dragged to the middle keeps the top left quarter.
        let corner = point(whole.right() - px(1.), whole.bottom() - px(1.));
        drag_between(corner, whole.center(), window, cx);

        let (width, height) = geometry(&browser, cx).frame((1200, 800));
        assert!(
            width.abs_diff(600) <= 6 && height.abs_diff(400) <= 6,
            "{width} × {height}"
        );
        assert_eq!(
            says("crop-size", window, cx),
            format!("{width} × {height} px")
        );
        // Not a step yet: what the tool does is one once it's applied.
        assert_eq!(menu("Edit", cx)[0], "Undo Crop");

        act(window, cx, |window, cx| window.press("enter", cx));

        assert!(!shows("edit-crop", window, cx));
        assert!(!shows("edit-panel-waits", window, cx));
        assert!(editing(&browser, cx), "Enter applies the crop alone");
        assert_eq!(size_of(&drawn(&browser, cx)), (width, height));
        assert_eq!(
            label("viewer-dimensions", window, cx),
            format!("{width} × {height} of 1200 × 800")
        );
        assert_eq!(menu("Edit", cx)[0], "Undo Crop");
        // A crop is saved, but kept as no look.
        assert_eq!(menu("File", cx)[2..4], ["Save as JPEG…", "(Save as Look…)"]);

        // Ctrl+Z takes it back: the photo shows whole, as it is.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert!(geometry(&browser, cx).is_identity());
        assert_eq!(drawn(&browser, cx).id, original.id);
        assert_eq!(label("viewer-dimensions", window, cx), "1200 × 800");
        assert_eq!(menu("Edit", cx)[1], "Redo Crop");
    }

    #[gpui_kit::test]
    fn full_photo_uncrops_keeping_the_turn_and_a_ratio_the_photo_isnt_gives_way(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        png(&dir.path().join("a.png"), 1200, 800);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        // Kept at 16:9, which the 3:2 photo isn't: it starts cropped to it, then turns.
        cx.update(|cx| {
            AppSettings::update(cx, |settings| settings.crop_aspect = Aspect::SixteenByNine);
        });
        act(window, cx, |window, cx| window.press("c", cx));
        act(window, cx, |window, cx| window.press("ctrl-]", cx));
        let turn = geometry(&browser, cx).turn;
        assert!(!geometry(&browser, cx).crop.is_whole());

        act(window, cx, |window, cx| window.click("crop-full", cx));

        let uncropped = geometry(&browser, cx);
        assert!(uncropped.crop.is_whole());
        assert_eq!(uncropped.turn, turn, "turned still");
        assert_eq!(says("crop-size", window, cx), "800 × 1200 px");
        assert_eq!(
            cx.read(|cx| AppSettings::get(cx).crop_aspect),
            Aspect::Original,
            "so a drag keeps the whole photo's shape"
        );
        // Cancel takes it back, with the turn.
        act(window, cx, |window, cx| window.click("crop-cancel", cx));
        assert!(geometry(&browser, cx).is_identity());

        // Outside the tool, Tools > Full Photo is a step of its own.
        assert!(menu("Tools", cx).contains(&"(Full Photo)".to_owned()));
        act(window, cx, |window, cx| window.press("c", cx));
        let whole = crops_on_screen(&browser, cx)[0];
        let corner = point(whole.right() - px(1.), whole.bottom() - px(1.));
        drag_between(corner, whole.center(), window, cx);
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(!geometry(&browser, cx).crop.is_whole());
        assert!(menu("Tools", cx).contains(&"Full Photo".to_owned()));
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(FullPhoto), cx)
        });
        assert!(geometry(&browser, cx).crop.is_whole());
        assert_eq!(menu("Edit", cx)[0], "Undo Full Photo");
        assert!(menu("Tools", cx).contains(&"(Full Photo)".to_owned()));
    }

    #[gpui_kit::test]
    fn esc_cancels_the_crop_and_leaving_asks_about_a_crop_applied(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_to_edit(cx);
        act(window, cx, |window, cx| window.click("edit-tool-crop", cx));
        assert!(shows("edit-crop", window, cx));
        let whole = crops_on_screen(&browser, cx)[0];
        let corner = point(whole.left() + px(1.), whole.top() + px(1.));
        drag_between(corner, whole.center(), window, cx);
        assert!(!geometry(&browser, cx).crop.is_whole());

        // Esc takes the crop back, and stays in edit mode.
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!shows("edit-crop", window, cx));
        assert!(editing(&browser, cx));
        assert!(geometry(&browser, cx).is_identity());
        assert_eq!(menu("Edit", cx)[0], "(Undo)");

        // Applied with the rail's button, a crop is an edit that leaving asks about.
        act(window, cx, |window, cx| window.click("edit-tool-crop", cx));
        let whole = crops_on_screen(&browser, cx)[0];
        let corner = point(whole.left() + px(1.), whole.top() + px(1.));
        drag_between(corner, whole.center(), window, cx);
        act(window, cx, |window, cx| window.click("edit-tool-crop", cx));
        assert!(!shows("edit-crop", window, cx));
        assert_eq!(menu("Edit", cx)[0], "Undo Crop");
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(dialog_open(window, cx));
        assert_eq!(
            says("unsaved-question", window, cx),
            "Save your edit of a.png?"
        );
    }

    #[gpui_kit::test]
    fn rotating_turns_the_photo_and_its_jpeg_and_flipping_mirrors_them(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        halves(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        assert_eq!(size_of(&drawn(&browser, cx)), (300, 200));

        // Ctrl+] turns it a quarter clockwise: its left half, red, is its top now.
        act(window, cx, |window, cx| window.press("ctrl-]", cx));

        let turned = drawn(&browser, cx);
        assert_eq!(size_of(&turned), (200, 300));
        assert!(
            is_red(pixel_at(&turned, 100, 20)),
            "{:?}",
            pixel_at(&turned, 100, 20)
        );
        assert!(is_blue(pixel_at(&turned, 100, 280)));
        assert_eq!(menu("Edit", cx)[0], "Undo Rotate");
        assert_eq!(label("viewer-dimensions", window, cx), "200 × 300");

        // Flip Vertical, from the Tools menu, mirrors it top to bottom.
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(FlipVertical), cx)
        });
        let flipped = drawn(&browser, cx);
        assert!(is_blue(pixel_at(&flipped, 100, 20)));
        assert_eq!(menu("Edit", cx)[0], "Undo Flip");

        // Saved, the JPEG is turned and mirrored as it shows.
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        let saved = image::open(dir.path().join("a edit.jpg"))
            .unwrap()
            .to_rgb8();
        assert_eq!(saved.dimensions(), (200, 300));
        assert!(is_blue(saved.get_pixel(100, 20).0));
        assert!(is_red(saved.get_pixel(100, 280).0));
    }

    #[gpui_kit::test]
    fn the_whole_shot_is_cropped_alike_and_each_format_saved_cropped(cx: &mut TestAppContext) {
        let dir = two_formats();
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("shift-e", cx));
        act(window, cx, |window, cx| window.press("c", cx));
        assert_eq!(crops_on_screen(&browser, cx).len(), 2, "a crop over each");

        // 1:1 makes the crop square, as large as it can be, in the middle, and is kept.
        act(window, cx, |window, cx| {
            window.click(("crop-aspect", 2_usize), cx)
        });

        assert_eq!(geometry(&browser, cx).frame((300, 200)), (200, 200));
        assert_eq!(
            cx.read(|cx| AppSettings::get(cx).crop_aspect),
            Aspect::Square
        );
        act(window, cx, |window, cx| window.click("crop-done", cx));
        for (name, picture) in drawn_shown(&browser, cx) {
            assert_eq!(size_of(&picture), (200, 200), "{name}");
        }

        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        for name in ["DSC00001 edit JPG.jpg", "DSC00001 edit PNG.jpg"] {
            let size = image::image_dimensions(dir.path().join(name)).unwrap();
            assert_eq!(size, (200, 200), "{name}");
        }
    }

    #[gpui_kit::test]
    fn a_new_crop_starts_at_the_ratio_kept_and_moving_a_crop_keeps_its_size(
        cx: &mut TestAppContext,
    ) {
        let (_dir, window, browser) = open_to_edit(cx);
        cx.update(|cx| AppSettings::update(cx, |settings| settings.crop_aspect = Aspect::Square));

        // Not cropped yet, the photo starts at the ratio kept, as large as it can be, in the
        // middle.
        act(window, cx, |window, cx| window.press("c", cx));

        assert_eq!(
            geometry(&browser, cx).crop.pixels((300, 200)),
            [50, 0, 250, 200]
        );
        assert_eq!(says("crop-size", window, cx), "200 × 200 px");
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(geometry(&browser, cx).is_identity());

        // A crop of another shape, as another photo's ratio was kept since, moves as it is.
        cx.update(|cx| AppSettings::update(cx, |settings| settings.crop_aspect = Aspect::Free));
        act(window, cx, |window, cx| window.press("c", cx));
        let whole = crops_on_screen(&browser, cx)[0];
        let corner = point(whole.right() - px(1.), whole.bottom() - px(1.));
        let to = point(whole.center().x + px(10.), whole.center().y + px(20.));
        drag_between(corner, to, window, cx);
        let drawn_crop = geometry(&browser, cx).frame((300, 200));
        assert_ne!(drawn_crop.0, drawn_crop.1, "{drawn_crop:?} isn't square");
        cx.update(|cx| AppSettings::update(cx, |settings| settings.crop_aspect = Aspect::Square));
        let crop = crops_on_screen(&browser, cx)[0];
        let middle = crop.center();
        drag_between(middle, point(middle.x + px(15.), middle.y), window, cx);

        let moved = geometry(&browser, cx);
        assert_eq!(moved.frame((300, 200)), drawn_crop);
        assert!(moved.crop.pixels((300, 200))[0] > 0, "it moved right");
    }

    #[gpui_kit::test]
    fn the_original_shows_in_the_crop_at_the_same_zoom_and_the_edit_comes_back_at_once(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        png(&dir.path().join("a.png"), 2400, 1600);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        pick_look("Mono", window, cx);
        act(window, cx, |window, cx| window.press("c", cx));
        let whole = crops_on_screen(&browser, cx)[0];
        let corner = point(whole.right() - px(1.), whole.bottom() - px(1.));
        drag_between(corner, whole.center(), window, cx);
        act(window, cx, |window, cx| window.press("enter", cx));
        let frame = geometry(&browser, cx).frame((2400, 1600));
        act(window, cx, |window, cx| window.press("ctrl-=", cx));
        let zoomed = zoom(&browser, cx);
        let bounds = photo_bounds(&browser, cx);
        let graded = drawn(&browser, cx);
        assert!(is_grey(middle(&graded)), "{:?}", middle(&graded));

        // The original shows its own colors in the crop, at the same zoom, in the same place.
        act(window, cx, |window, cx| window.press("\\", cx));

        assert_eq!(zoom(&browser, cx), zoomed);
        assert_eq!(photo_bounds(&browser, cx), bounds);
        let original = drawn(&browser, cx);
        assert_eq!(size_of(&original), size_of(&graded));
        assert!(!is_grey(middle(&original)), "{:?}", middle(&original));
        assert_eq!(
            label("viewer-dimensions", window, cx),
            format!("{} × {} of 2400 × 1600", frame.0, frame.1)
        );

        // The edit comes back as it was, not made again.
        act(window, cx, |window, cx| window.press("\\", cx));
        assert_eq!(zoom(&browser, cx), zoomed);
        assert_eq!(drawn(&browser, cx).id, graded.id);
    }

    #[gpui_kit::test]
    fn while_the_crop_is_chosen_the_keyboard_changes_no_colors(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_to_edit(cx);
        // A press gives a slider the keyboard, and its arrows move it.
        click_at(
            on_slider(Control::Exposure, false, window, cx),
            1,
            window,
            cx,
        );
        let pressed = adjustments(&browser, cx).grade.exposure;
        act(window, cx, |window, cx| window.press("right", cx));
        let before = adjustments(&browser, cx);
        assert!(
            before.grade.exposure > pressed,
            "{before:?} after {pressed}"
        );

        act(window, cx, |window, cx| window.press("c", cx));
        let whole = crops_on_screen(&browser, cx)[0];
        let corner = point(whole.right() - px(1.), whole.bottom() - px(1.));
        drag_between(corner, whole.center(), window, cx);

        // Neither the slider that has the keyboard, nor what Tab goes on to, moves.
        act(window, cx, |window, cx| window.press("right", cx));
        for _ in 0..40 {
            act(window, cx, |window, cx| {
                window.press("tab", cx);
                window.press("right", cx);
                window.press("up", cx);
            });
        }

        assert_eq!(adjustments(&browser, cx).grade, before.grade);
        assert!(shows("edit-crop", window, cx), "still cropping");
        assert_eq!(menu("Edit", cx)[0], "Undo Crop", "not a step yet");
        // Tab goes on to the menu bar too: the keyboard goes back to the photo for Esc.
        cx.update_window(window, |_, window, cx| {
            let viewer = browser.read(cx).viewer.clone().expect("an open photo");
            let handle = gpui_kit::Focusable::focus_handle(viewer.read(cx), cx);
            handle.focus(window, cx);
        })
        .unwrap();
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(geometry(&browser, cx).is_identity());
        assert_eq!(adjustments(&browser, cx).grade, before.grade);
    }

    #[gpui_kit::test]
    fn a_save_or_copy_refused_while_a_job_runs_leaves_the_crop_as_it_is(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_to_edit(cx);
        let cropping = |cx: &TestAppContext| {
            cx.read(|cx| {
                let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
                viewer.read(cx).is_cropping()
            })
        };
        pick_look("Mono", window, cx);
        // The edit's Copy is a job, which runs only once the test lets it.
        cx.update_window(window, |_, window, cx| window.press("ctrl-c", cx))
            .expect("press in the viewer");
        cx.update_window(window, |_, window, cx| {
            window.press("c", cx);
            window.press("ctrl-]", cx);
        })
        .expect("press in the viewer");
        let turned = geometry(&browser, cx);
        assert!(cropping(cx));
        assert!(!turned.is_identity());

        // The browser refuses both while the job runs: the crop is still being chosen.
        cx.update_window(window, |_, window, cx| {
            window.press("ctrl-s", cx);
            window.press("ctrl-c", cx);
        })
        .expect("press in the viewer");

        assert!(cropping(cx));
        assert_eq!(geometry(&browser, cx), turned);
        settle(window, cx);
        assert!(cropping(cx), "the job done, still cropping");
        assert_eq!(geometry(&browser, cx), turned);
    }

    /// Saves a grey picture `width` by `height` with a red square in its middle third, as a PNG
    /// or a JPEG by its extension.
    fn grey_with_red(path: &Path, width: u32, height: u32) {
        RgbImage::from_fn(width, height, |x, y| {
            let inside = (width / 3..2 * width / 3).contains(&x)
                && (height / 3..2 * height / 3).contains(&y);
            if inside {
                Rgb([220, 30, 30])
            } else {
                Rgb([128, 128, 128])
            }
        })
        .save(path)
        .unwrap();
    }

    /// A lasso round the square [`grey_with_red`] draws, wider than it each way.
    fn around_the_square() -> retouch::Area {
        retouch::Area::lasso([[0.3, 0.3], [0.7, 0.3], [0.7, 0.7], [0.3, 0.7]])
    }

    /// Adds a Remove of `area` to the edit, through the edit panel, as the retouch tools will.
    fn add_remove(
        area: retouch::Area,
        browser: &Entity<Browser>,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) {
        let viewer = browser.read(cx).viewer.clone().expect("an open photo");
        viewer.update(cx, |viewer, cx| {
            let kind = retouch::Kind::Remove {
                seed: 1,
                engine: retouch::FillEngine::BuiltIn,
            };
            viewer.change_edit(|state| state.add_retouch(kind, area).is_some(), window, cx);
        });
    }

    /// The fills under way, each as its photo's file name and the number of its Remove.
    fn fills_under_way(browser: &Entity<Browser>, cx: &gpui_kit::App) -> Vec<(String, u64)> {
        let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
        viewer.read(cx).fills_under_way()
    }

    /// Whether any pixel of a picture the viewer draws, whose pixels are BGRA, is red.
    fn has_red(image: &RenderImage) -> bool {
        let bytes = image.as_bytes(0).expect("the picture's pixels");
        bytes
            .chunks_exact(4)
            .any(|bgra| is_red([bgra[2], bgra[1], bgra[0]]))
    }

    /// Whether a color is about the grey [`grey_with_red`] draws.
    fn is_the_grey([r, g, b]: [u8; 3]) -> bool {
        [r, g, b].iter().all(|level| level.abs_diff(128) <= 6)
    }

    #[gpui_kit::test]
    fn a_remove_fills_its_area_on_screen_and_in_the_jpeg_as_a_step_of_its_own(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        assert!(is_red(middle(&drawn(&browser, cx))));

        // Its fill starts at once, and runs once the test lets it.
        cx.update_window(window, |_, window, cx| {
            add_remove(around_the_square(), &browser, window, cx);
        })
        .unwrap();
        assert_eq!(
            cx.read(|cx| fills_under_way(&browser, cx)),
            [("a.png".to_owned(), 1)]
        );
        settle(window, cx);

        let filled = drawn(&browser, cx);
        assert!(!has_red(&filled), "the square is gone");
        assert!(is_the_grey(middle(&filled)), "{:?}", middle(&filled));
        assert!(cx.read(|cx| fills_under_way(&browser, cx)).is_empty());
        assert_eq!(menu("Edit", cx)[0], "Undo Remove");

        // Undone, the square is back; done again, its fill shows at once, kept.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        assert!(is_red(middle(&drawn(&browser, cx))));
        assert_eq!(menu("Edit", cx)[1], "Redo Remove");
        cx.update_window(window, |_, window, cx| window.press("ctrl-y", cx))
            .unwrap();
        assert!(cx.read(|cx| fills_under_way(&browser, cx)).is_empty());
        settle(window, cx);
        assert!(!has_red(&drawn(&browser, cx)));

        // Saved, the JPEG has the square filled too.
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        let saved = image::open(dir.path().join("a edit.jpg"))
            .unwrap()
            .to_rgb8();
        assert!(!saved.pixels().any(|pixel| is_red(pixel.0)));
        assert!(is_the_grey(saved.get_pixel(150, 100).0));
    }

    #[gpui_kit::test]
    fn a_remove_stays_on_its_part_of_the_photo_turned_and_cropped(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        act(window, cx, |window, cx| {
            add_remove(around_the_square(), &browser, window, cx);
        });

        // The crop tool shows the photo whole, retouched.
        act(window, cx, |window, cx| window.press("c", cx));
        assert!(shows("edit-crop", window, cx));
        let whole = drawn(&browser, cx);
        assert_eq!(size_of(&whole), (300, 200));
        assert!(!has_red(&whole));

        // Turned a quarter clockwise, the square's from (67, 100) to (133, 200), and the top left
        // quarter kept takes in its corner.
        act(window, cx, |window, cx| window.press("ctrl-]", cx));
        let crop = crops_on_screen(&browser, cx)[0];
        let corner = point(crop.right() - px(1.), crop.bottom() - px(1.));
        drag_between(corner, crop.center(), window, cx);
        act(window, cx, |window, cx| window.press("enter", cx));

        let framed = drawn(&browser, cx);
        let (width, height) = size_of(&framed);
        assert!(
            width.abs_diff(100) <= 2 && height.abs_diff(150) <= 2,
            "{width} × {height}"
        );
        assert!(!has_red(&framed), "gone, turned and cropped");
        assert!(is_the_grey(pixel_at(&framed, 85, 125)));
        assert_eq!(
            adjustments(&browser, cx).retouches().len(),
            1,
            "the Remove stays"
        );

        // Saved, the JPEG is turned and cropped, with the square gone.
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        let saved = image::open(dir.path().join("a edit.jpg"))
            .unwrap()
            .to_rgb8();
        assert_eq!(saved.dimensions(), (width, height));
        assert!(!saved.pixels().any(|pixel| is_red(pixel.0)));
        assert!(is_the_grey(saved.get_pixel(85, 125).0));
    }

    #[gpui_kit::test]
    fn the_whole_shot_has_each_format_filled(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("DSC00001.jpg"), 300, 200);
        grey_with_red(&dir.path().join("DSC00001.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("shift-e", cx));
        assert_eq!(cell_names(window, cx), ["DSC00001.jpg", "DSC00001.png"]);

        cx.update_window(window, |_, window, cx| {
            add_remove(around_the_square(), &browser, window, cx);
        })
        .unwrap();
        let mut under_way = cx.read(|cx| fills_under_way(&browser, cx));
        under_way.sort();
        assert_eq!(
            under_way,
            [
                ("DSC00001.jpg".to_owned(), 1),
                ("DSC00001.png".to_owned(), 1)
            ],
            "a fill for each format"
        );
        settle(window, cx);

        for (name, picture) in drawn_shown(&browser, cx) {
            assert!(!has_red(&picture), "{name}");
            assert!(
                is_the_grey(middle(&picture)),
                "{name}: {:?}",
                middle(&picture)
            );
        }
    }

    #[gpui_kit::test]
    fn previous_carries_the_colors_of_an_edit_but_not_its_retouches(cx: &mut TestAppContext) {
        let (_dir, window, browser) = open_to_edit(cx);
        pick_look("Warm", window, cx);
        act(window, cx, |window, cx| {
            add_remove(around_the_square(), &browser, window, cx);
        });
        assert_eq!(adjustments(&browser, cx).retouches().len(), 1);

        act(window, cx, |window, cx| window.press("escape", cx));
        act(window, cx, |window, cx| window.click("unsaved-discard", cx));
        act(window, cx, |window, cx| window.press("right", cx));
        act(window, cx, |window, cx| window.press("e", cx));
        act(window, cx, |window, cx| {
            window.click("edit-look-previous", cx)
        });

        let previous = adjustments(&browser, cx);
        assert_eq!(previous.look, Some(Picked::BuiltIn(look_at("Warm"))));
        assert!(previous.retouches().is_empty());
    }

    #[gpui_kit::test]
    fn leaving_edit_mode_cancels_a_fill_under_way(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));

        // The fill runs only once the test lets it: meanwhile, the edit is left without saving.
        cx.update_window(window, |_, window, cx| {
            add_remove(around_the_square(), &browser, window, cx);
        })
        .unwrap();
        assert_eq!(cx.read(|cx| fills_under_way(&browser, cx)).len(), 1);
        cx.update_window(window, |_, window, cx| window.press("escape", cx))
            .unwrap();
        cx.update_window(window, |_, window, cx| window.click("unsaved-discard", cx))
            .unwrap();
        settle(window, cx);

        assert!(!editing(&browser, cx));
        let kept = cx.update(|cx| viewer::patches(cx).bytes());
        assert_eq!(kept, 0, "nothing was filled");
        assert!(is_red(middle(&viewer_picture(&browser, cx))));
    }

    /// Where the photo open is drawn in the window, its frame as the edit shows it.
    fn photo_on_screen(browser: &Entity<Browser>, cx: &TestAppContext) -> Bounds<Pixels> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).photo_on_screen().expect("the photo drawn")
        })
    }

    /// Whether anything is selected for the retouch tools.
    fn has_selection(browser: &Entity<Browser>, cx: &TestAppContext) -> bool {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).has_selection()
        })
    }

    /// Points round the part of `bounds` from `from` to `to` of its width and height each way,
    /// as a lasso drawn round it goes.
    fn round(bounds: Bounds<Pixels>, from: f32, to: f32) -> Vec<Point<Pixels>> {
        let at = |x: f32, y: f32| {
            point(
                bounds.left() + bounds.size.width * x,
                bounds.top() + bounds.size.height * y,
            )
        };
        let along = |step: usize| from + (to - from) * step as f32 / 8.;
        let mut points = Vec::new();
        points.extend((0..8).map(|step| at(along(step), from)));
        points.extend((0..8).map(|step| at(to, along(step))));
        points.extend((0..8).map(|step| at(along(8 - step), to)));
        points.extend((0..8).map(|step| at(from, along(8 - step))));
        points
    }

    /// Draws a lasso through `points` with the left button, `modifiers` held: pressed at the
    /// first, moved through the others, let go at the last.
    fn draw_lasso(
        points: &[Point<Pixels>],
        modifiers: Modifiers,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) {
        act(window, cx, |window, cx| {
            window.render_frame(cx);
            let first = points[0];
            let moved = MouseMoveEvent {
                position: first,
                pressed_button: None,
                modifiers,
            };
            window.dispatch_event(moved.to_platform_input(), cx);
            let down = MouseDownEvent {
                button: MouseButton::Left,
                position: first,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            window.dispatch_event(down.to_platform_input(), cx);
            for &position in &points[1..] {
                let moved = MouseMoveEvent {
                    position,
                    pressed_button: Some(MouseButton::Left),
                    modifiers,
                };
                window.dispatch_event(moved.to_platform_input(), cx);
            }
            let up = MouseUpEvent {
                button: MouseButton::Left,
                position: points[points.len() - 1],
                modifiers,
                click_count: 1,
            };
            window.dispatch_event(up.to_platform_input(), cx);
        });
    }

    /// Holds Space down, with `held`, or lets it go.
    fn hold_space(held: bool, window: AnyWindowHandle, cx: &mut TestAppContext) {
        act(window, cx, |window, cx| {
            let keystroke = gpui_kit::Keystroke::parse("space").unwrap();
            let event = if held {
                gpui_kit::KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input: false,
                }
                .to_platform_input()
            } else {
                gpui_kit::KeyUpEvent { keystroke }.to_platform_input()
            };
            window.dispatch_event(event, cx);
        });
    }

    #[gpui_kit::test]
    fn the_lasso_opens_with_q_or_from_the_rail_and_its_bar_removes_what_it_selects(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });

        // Q, from the viewer, opens the edit panel with the Lasso; again, it closes it.
        act(window, cx, |window, cx| window.press("q", cx));
        assert!(editing(&browser, cx));
        assert!(shows("edit-retouch", window, cx));
        assert_eq!(menu("Tools", cx)[1], "✓ Lasso");
        act(window, cx, |window, cx| window.press("q", cx));
        assert!(!shows("edit-retouch", window, cx));
        assert!(editing(&browser, cx));
        act(window, cx, |window, cx| window.click("edit-tool-lasso", cx));
        assert!(shows("edit-retouch", window, cx));

        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);

        assert!(has_selection(&browser, cx));
        assert!(shows("retouch-bar", window, cx));
        assert_eq!(
            submenu("Tools", "Selection", cx),
            ["Remove", "Blur", "Pixelate", "Adjust", "Drop"]
        );
        act(window, cx, |window, cx| window.click("retouch-remove", cx));

        assert!(!has_selection(&browser, cx));
        assert!(!shows("retouch-bar", window, cx));
        let filled = drawn(&browser, cx);
        assert!(!has_red(&filled), "the square is gone");
        assert!(is_the_grey(middle(&filled)), "{:?}", middle(&filled));
        assert_eq!(menu("Edit", cx)[0], "Undo Remove");
        // The Layers section lists it, picked, with what a Remove has: Fill again and its Feather.
        assert_eq!(says(("retouch-row", 1_u64), window, cx), "Remove");
        assert!(shows("retouch-refill", window, cx));
        assert_eq!(says(("retouch-slider", 2_usize), window, cx), "Feather 10");
    }

    #[gpui_kit::test]
    fn enter_retouches_the_selection_and_esc_drops_it_closes_the_tool_then_leaves(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);

        // Esc drops the selection, then closes the tool, then leaves edit mode.
        draw_lasso(&round(photo, 0.2, 0.4), Modifiers::default(), window, cx);
        assert!(has_selection(&browser, cx));
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!has_selection(&browser, cx));
        assert!(shows("edit-retouch", window, cx), "the tool stays open");
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!shows("edit-retouch", window, cx));
        assert!(editing(&browser, cx));
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!editing(&browser, cx), "nothing to save");

        // Enter removes what's selected, as the bar's Remove does.
        act(window, cx, |window, cx| window.press("q", cx));
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.press("enter", cx));
        assert!(!has_selection(&browser, cx));
        assert!(!has_red(&drawn(&browser, cx)));
        assert_eq!(adjustments(&browser, cx).retouches().len(), 1);
    }

    #[gpui_kit::test]
    fn space_held_a_drag_pans_with_the_lasso_open_as_a_drag_does_without_it(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        // At 100%, larger than the pane, as the test's display has 2 pixels to a point.
        png(&dir.path().join("a.png"), 3000, 2000);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("ctrl-alt-0", cx));
        let before = photo_on_screen(&browser, cx);
        let start = bounds_of("viewer-picture", window, cx).center();
        let to = point(start.x + px(40.), start.y + px(30.));

        // Without the Lasso, a drag pans.
        drag_between(start, to, window, cx);
        let panned = photo_on_screen(&browser, cx);
        assert_ne!(panned.origin, before.origin);

        // With it open, a drag draws a lasso; with Space held, it pans.
        act(window, cx, |window, cx| window.press("q", cx));
        let open = photo_on_screen(&browser, cx);
        let start = bounds_of("viewer-picture", window, cx).center();
        let to = point(start.x + px(40.), start.y + px(30.));
        hold_space(true, window, cx);
        drag_between(start, to, window, cx);
        hold_space(false, window, cx);
        assert_ne!(photo_on_screen(&browser, cx).origin, open.origin);
        assert!(!has_selection(&browser, cx), "no lasso was drawn");
        let still = photo_on_screen(&browser, cx);
        draw_lasso(&round(still, 0.45, 0.55), Modifiers::default(), window, cx);
        assert_eq!(photo_on_screen(&browser, cx).origin, still.origin);
        assert!(has_selection(&browser, cx));
    }

    #[gpui_kit::test]
    fn a_lasso_over_the_photo_turned_and_cropped_selects_the_part_under_it(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        halves(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        // Turned a quarter clockwise, the red left half is the top; cropped to the top left
        // quarter of that, it's the photo's bottom left quarter, red.
        act(window, cx, |window, cx| window.press("ctrl-]", cx));
        act(window, cx, |window, cx| window.press("c", cx));
        let crop = crops_on_screen(&browser, cx)[0];
        let corner = point(crop.right() - px(1.), crop.bottom() - px(1.));
        drag_between(corner, crop.center(), window, cx);

        // The Lasso applies the crop as it opens.
        act(window, cx, |window, cx| window.press("q", cx));
        assert!(!shows("edit-crop", window, cx));
        assert_eq!(menu("Edit", cx)[0], "Undo Crop");
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| {
            window.click("retouch-pixelate", cx)
        });

        let retouches = adjustments(&browser, cx).retouches();
        assert_eq!(retouches.len(), 1);
        let lasso = &retouches[0].area.shapes[0].1;
        assert!(matches!(lasso, retouch::Shape::Lasso(_)));
        for &[x, y] in lasso.points() {
            assert!(
                x < 0.5 && y > 0.5,
                "({x}, {y}) is in the bottom left quarter"
            );
        }
        assert!(is_red(middle(&drawn(&browser, cx))));
    }

    /// Saves a grey PNG `width` by `height` with a red dot 3 pixels round its middle.
    fn grey_with_dot(path: &Path, width: u32, height: u32) {
        let middle = (width as f32 / 2., height as f32 / 2.);
        RgbImage::from_fn(width, height, |x, y| {
            let (across, down) = (x as f32 + 0.5 - middle.0, y as f32 + 0.5 - middle.1);
            if across.hypot(down) <= 3. {
                Rgb([220, 30, 30])
            } else {
                Rgb([128, 128, 128])
            }
        })
        .save(path)
        .unwrap();
    }

    /// Presses `key` `times` times.
    fn press_times(
        key: &'static str,
        times: usize,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) {
        for _ in 0..times {
            act(window, cx, |window, cx| window.press(key, cx));
        }
    }

    #[gpui_kit::test]
    fn the_brush_paints_strokes_which_alt_cuts_into_and_brackets_resize_it(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("b", cx));
        assert!(shows("edit-retouch", window, cx));
        assert_eq!(menu("Tools", cx)[2], "✓ Brush");

        // `]` makes it larger and `[` smaller, which its Size says.
        assert_eq!(says(("retouch-slider", 3_usize), window, cx), "Size 20");
        act(window, cx, |window, cx| window.press("]", cx));
        assert_eq!(says(("retouch-slider", 3_usize), window, cx), "Size 23");
        act(window, cx, |window, cx| window.press("[", cx));
        assert_eq!(says(("retouch-slider", 3_usize), window, cx), "Size 20");
        // As large as it goes: 10% of the photo's long side round, 30 of its 300 pixels.
        press_times("]", 12, window, cx);
        assert_eq!(says(("retouch-slider", 3_usize), window, cx), "Size 100");

        // Two strokes over the square, then with Alt, one through their middle.
        let photo = photo_on_screen(&browser, cx);
        let at = |x: f32, y: f32| {
            point(
                photo.left() + photo.size.width * x,
                photo.top() + photo.size.height * y,
            )
        };
        let paint = Modifiers::default();
        draw_lasso(
            &[at(0.3, 0.42), at(0.5, 0.42), at(0.7, 0.42)],
            paint,
            window,
            cx,
        );
        draw_lasso(
            &[at(0.3, 0.58), at(0.5, 0.58), at(0.7, 0.58)],
            paint,
            window,
            cx,
        );
        assert!(shows("retouch-bar", window, cx));
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        draw_lasso(&[at(0.2, 0.5), at(0.8, 0.5)], alt, window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));

        let retouches = adjustments(&browser, cx).retouches();
        let shapes = &retouches[0].area.shapes;
        let ops: Vec<retouch::Op> = shapes.iter().map(|(op, _)| *op).collect();
        assert_eq!(
            ops,
            [retouch::Op::Add, retouch::Op::Add, retouch::Op::Subtract]
        );
        for (_, shape) in shapes {
            assert!(
                matches!(shape, retouch::Shape::Stroke { radius, .. } if (*radius - 0.1).abs() < 1e-6),
                "{shape:?}"
            );
        }
    }

    #[gpui_kit::test]
    fn heal_takes_out_a_spot_at_once_where_it_is_clicked(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_dot(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("j", cx));
        assert_eq!(menu("Tools", cx)[4], "✓ Heal");
        // Size 46: a brush 6 of the photo's 300 pixels round, over the dot's 3.
        press_times("]", 6, window, cx);
        assert_eq!(says(("retouch-slider", 3_usize), window, cx), "Size 46");
        assert!(is_red(middle(&drawn(&browser, cx))));

        let photo = photo_on_screen(&browser, cx);
        click_at(photo.center(), 1, window, cx);

        let healed = drawn(&browser, cx);
        assert!(!has_red(&healed), "the dot is gone");
        assert!(is_the_grey(middle(&healed)), "{:?}", middle(&healed));
        assert!(!has_selection(&browser, cx), "Heal selects nothing");
        let retouches = adjustments(&browser, cx).retouches();
        assert_eq!(retouches.len(), 1);
        assert_eq!(
            retouches[0].kind,
            retouch::Kind::Remove {
                seed: 1,
                engine: retouch::FillEngine::BuiltIn
            }
        );
        assert!(matches!(
            &retouches[0].area.shapes[0].1,
            retouch::Shape::Stroke { points, .. } if points.len() == 1
        ));
        assert_eq!(menu("Edit", cx)[0], "Undo Remove");
    }

    /// The kind of the retouch at `at` among the edit's, in turn.
    fn retouch_kind(at: usize, browser: &Entity<Browser>, cx: &TestAppContext) -> retouch::Kind {
        adjustments(browser, cx).retouches()[at].kind.clone()
    }

    /// A Remove from seed 1 filling with `engine`.
    fn remove_with(engine: retouch::FillEngine) -> retouch::Kind {
        retouch::Kind::Remove { seed: 1, engine }
    }

    #[gpui_kit::test]
    fn the_lasso_removes_with_lama_and_heal_with_the_fill_built_in_at_first(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });

        // The Lasso's settings say what its Remove fills with.
        act(window, cx, |window, cx| window.press("q", cx));
        assert_eq!(says("retouch-fill", window, cx), "Fill with LaMa");
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.32, 0.68), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-remove", cx));
        settle(window, cx);

        let filled = drawn(&browser, cx);
        assert!(!has_red(&filled), "the square is gone");
        assert!(is_the_grey(middle(&filled)), "{:?}", middle(&filled));
        assert_eq!(
            retouch_kind(0, &browser, cx),
            remove_with(retouch::FillEngine::Lama)
        );
        assert_eq!(doubles.lama.asked(), 1);
        // Its settings say so too.
        assert_eq!(says(("card-fill", 1_u64), window, cx), "Fill with LaMa");

        // Heal's is the fill built in.
        act(window, cx, |window, cx| window.press("j", cx));
        assert_eq!(says("retouch-fill", window, cx), "Fill with Built-in");
        let corner = point(photo.left() + px(30.), photo.top() + px(30.));
        click_at(corner, 1, window, cx);
        settle(window, cx);
        assert_eq!(
            retouch_kind(1, &browser, cx),
            remove_with(retouch::FillEngine::BuiltIn)
        );
        assert_eq!(doubles.lama.asked(), 1, "LaMa filled the lasso's alone");

        // LaMa's model goes as edit mode ends.
        assert!(cx.update(|cx| viewer::engines(cx).is_loaded()));
        act(window, cx, |window, cx| window.press("escape", cx));
        act(window, cx, |window, cx| window.press("escape", cx));
        act(window, cx, |window, cx| window.click("unsaved-discard", cx));
        assert!(!editing(&browser, cx));
        assert!(!cx.update(|cx| viewer::engines(cx).is_loaded()));
    }

    #[gpui_kit::test]
    fn a_tools_fill_with_menu_picks_its_fill_from_then_on_and_the_settings_keep_it(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));

        act(window, cx, |window, cx| {
            window.click("retouch-fill-with", cx)
        });
        assert_eq!(popup(window, cx), ["LaMa", "Built-in"]);
        choose("Built-in", window, cx);

        assert_eq!(says("retouch-fill", window, cx), "Fill with Built-in");
        let kept = cx.read(|cx| AppSettings::get(cx).fill_with);
        assert_eq!(kept.lasso, retouch::FillEngine::BuiltIn);
        // The others keep their own.
        assert_eq!(kept.wand, retouch::FillEngine::Lama);
        act(window, cx, |window, cx| window.press("w", cx));
        assert_eq!(says("retouch-fill", window, cx), "Fill with LaMa");

        // The Lasso's Remove fills with the fill built in now.
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.32, 0.68), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.press("enter", cx));
        settle(window, cx);
        assert_eq!(
            retouch_kind(0, &browser, cx),
            remove_with(retouch::FillEngine::BuiltIn)
        );
        assert!(!has_red(&drawn(&browser, cx)));
        assert_eq!(doubles.lama.asked(), 0);
    }

    #[gpui_kit::test]
    fn a_remove_given_the_other_fill_is_filled_again_as_a_step_of_its_own(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.32, 0.68), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-remove", cx));
        settle(window, cx);
        assert_eq!(doubles.lama.asked(), 1);

        act(window, cx, |window, cx| {
            window.click(("card-fill-with", 1_u64), cx)
        });
        assert_eq!(popup(window, cx), ["LaMa", "Built-in"]);
        choose("Built-in", window, cx);
        settle(window, cx);

        assert_eq!(says(("card-fill", 1_u64), window, cx), "Fill with Built-in");
        assert_eq!(
            retouch_kind(0, &browser, cx),
            remove_with(retouch::FillEngine::BuiltIn)
        );
        assert_eq!(menu("Edit", cx)[0], "Undo Fill with Built-in");
        assert!(!has_red(&drawn(&browser, cx)));
        // The tool keeps its own.
        let kept = cx.read(|cx| AppSettings::get(cx).fill_with);
        assert_eq!(kept.lasso, retouch::FillEngine::Lama);

        // Undone, LaMa's fill, kept, shows again: LaMa isn't asked again.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        settle(window, cx);
        assert_eq!(
            retouch_kind(0, &browser, cx),
            remove_with(retouch::FillEngine::Lama)
        );
        assert!(!has_red(&drawn(&browser, cx)));
        assert_eq!(doubles.lama.asked(), 1);
    }

    /// Changes the edit as `change` says, through the edit panel, in an update of its own, so
    /// nothing it starts in the background has run yet.
    fn change_edit(
        change: impl FnOnce(&mut EditState) -> bool,
        browser: &Entity<Browser>,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) {
        cx.update_window(window, |_, window, cx| {
            let viewer = browser.read(cx).viewer.clone().expect("an open photo");
            viewer.update(cx, |viewer, cx| viewer.change_edit(change, window, cx));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn a_change_to_a_remove_fills_again_only_what_it_reaches_showing_the_last_fill_meanwhile(
        cx: &mut TestAppContext,
    ) {
        // So wide that what either Remove's fill reads lies far from the other.
        let dir = tempfile::tempdir().unwrap();
        grey_with_two_squares(&dir.path().join("a.png"), 1600, 300);
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("e", cx));
        let square = |left: f32, right: f32| {
            retouch::Area::lasso([[left, 0.3], [right, 0.3], [right, 0.7], [left, 0.7]])
        };
        let lama = remove_with(retouch::FillEngine::Lama);
        let mut ids = Vec::new();
        for area in [square(0.08, 0.32), square(0.68, 0.92)] {
            let kind = lama.clone();
            change_edit(
                |state| {
                    ids.extend(state.add_retouch(kind, area));
                    true
                },
                &browser,
                window,
                cx,
            );
            settle(window, cx);
        }
        let (left, right) = (ids[0], ids[1]);
        assert!(!has_red(&drawn(&browser, cx)), "both squares are gone");
        assert_eq!(doubles.lama.asked(), 2);

        // While the left one's Feather is dragged, nothing fills, and it shows the fill it had.
        change_edit(
            |state| state.set_retouch(left, RetouchControl::Feather, 40.0),
            &browser,
            window,
            cx,
        );
        settle(window, cx);
        assert!(cx.read(|cx| fills_under_way(&browser, cx)).is_empty());
        let meanwhile = drawn(&browser, cx);
        assert!(!has_red(&meanwhile), "nothing taken out shows meanwhile");
        let (width, height) = size_of(&meanwhile);
        let middle_of_left = pixel_at(&meanwhile, width as usize / 5, height as usize / 2);
        assert!(is_the_grey(middle_of_left), "{middle_of_left:?}");

        // Let go of, it fills again alone: the right one reads nothing it changes.
        change_edit(|state| state.commit(), &browser, window, cx);
        assert_eq!(
            cx.read(|cx| fills_under_way(&browser, cx)),
            [("a.png".to_owned(), left)]
        );
        settle(window, cx);
        assert_eq!(doubles.lama.asked(), 3, "the right one's fill stays");
        assert!(!has_red(&drawn(&browser, cx)));

        // Given the fill built in, it fills again alone too, the right one's fill staying.
        change_edit(
            |state| state.set_fill_engine(left, retouch::FillEngine::BuiltIn),
            &browser,
            window,
            cx,
        );
        assert_eq!(
            cx.read(|cx| fills_under_way(&browser, cx)),
            [("a.png".to_owned(), left)]
        );
        settle(window, cx);
        assert_eq!(doubles.lama.asked(), 3);
        assert!(!has_red(&drawn(&browser, cx)));
        assert_eq!(
            retouch_kind(1, &browser, cx),
            remove_with(retouch::FillEngine::Lama),
            "the right one's fill, {right}, is LaMa's still"
        );

        // Taken away whole, it covers nothing: it fills nothing, and its last fill goes.
        let all_of_it = retouch::Area::lasso([[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]]);
        change_edit(
            |state| state.reshape_retouch(left, retouch::Op::Subtract, &all_of_it),
            &browser,
            window,
            cx,
        );
        settle(window, cx);
        assert!(cx.read(|cx| fills_under_way(&browser, cx)).is_empty());
        let emptied = drawn(&browser, cx);
        let (width, height) = size_of(&emptied);
        let (across, down) = (width as usize, height as usize / 2);
        assert!(
            is_red(pixel_at(&emptied, across / 5, down)),
            "the left square is back"
        );
        assert!(!is_red(pixel_at(&emptied, 4 * across / 5, down)));
    }

    #[gpui_kit::test]
    fn parts_selected_far_apart_are_removed_each_on_its_own(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_two_squares(&dir.path().join("a.png"), 1600, 300);
        let (window, browser, doubles) = open_doubled(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        // Round the part of the photo from `left` to `right` across, and its middle half down.
        let round_part = |left: f32, right: f32| {
            let part = Bounds {
                origin: point(
                    photo.left() + photo.size.width * left,
                    photo.top() + photo.size.height * 0.25,
                ),
                size: size(photo.size.width * (right - left), photo.size.height * 0.5),
            };
            round(part, 0.0, 1.0)
        };
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };

        // Each square selected, the second with Shift, and removed at once: one Remove.
        draw_lasso(&round_part(0.08, 0.32), Modifiers::default(), window, cx);
        draw_lasso(&round_part(0.68, 0.92), shift, window, cx);
        act(window, cx, |window, cx| window.press("enter", cx));
        settle(window, cx);

        assert_eq!(adjustments(&browser, cx).retouches().len(), 1);
        assert!(!has_red(&drawn(&browser, cx)), "both squares are gone");
        assert_eq!(
            doubles.lama.asked(),
            2,
            "LaMa filled each in a square of its own"
        );
    }

    #[gpui_kit::test]
    fn the_lassos_mode_says_what_a_lasso_does_with_no_key_held_and_the_settings_keep_it(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_two_squares(&dir.path().join("a.png"), 1600, 300);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        assert_eq!(says("retouch-selecting", window, cx), "Selection: New");
        let photo = photo_on_screen(&browser, cx);
        let round_part = |left: f32, right: f32| {
            let part = Bounds {
                origin: point(
                    photo.left() + photo.size.width * left,
                    photo.top() + photo.size.height * 0.25,
                ),
                size: size(photo.size.width * (right - left), photo.size.height * 0.5),
            };
            round(part, 0.0, 1.0)
        };
        let ops = |cx: &TestAppContext| -> Vec<retouch::Op> {
            (selected_shapes(&browser, cx).iter())
                .map(|(op, _)| *op)
                .collect()
        };
        let none = Modifiers::default();

        // Adding, each lasso with no key held adds to the selection.
        act(window, cx, |window, cx| window.click("select-add", cx));
        assert_eq!(says("retouch-selecting", window, cx), "Selection: Add");
        let kept = cx.read(|cx| AppSettings::get(cx).selecting);
        assert_eq!((kept.lasso, kept.wand), (Making::Add, Making::New));
        draw_lasso(&round_part(0.08, 0.32), none, window, cx);
        draw_lasso(&round_part(0.68, 0.92), none, window, cx);
        assert_eq!(ops(cx), [retouch::Op::Add, retouch::Op::Add]);
        // Alt still takes away, and Shift with Alt makes a new one.
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        draw_lasso(&round_part(0.1, 0.2), alt, window, cx);
        assert_eq!(
            ops(cx),
            [retouch::Op::Add, retouch::Op::Add, retouch::Op::Subtract]
        );
        let both = Modifiers {
            shift: true,
            alt: true,
            ..Modifiers::default()
        };
        draw_lasso(&round_part(0.68, 0.92), both, window, cx);
        assert_eq!(ops(cx), [retouch::Op::Add]);
        // Taking away, a lasso with no key held takes away.
        act(window, cx, |window, cx| window.click("select-subtract", cx));
        draw_lasso(&round_part(0.7, 0.8), none, window, cx);
        assert_eq!(ops(cx), [retouch::Op::Add, retouch::Op::Subtract]);
        // The Wand has a way of its own.
        act(window, cx, |window, cx| window.press("w", cx));
        assert_eq!(says("retouch-selecting", window, cx), "Selection: New");
        act(window, cx, |window, cx| window.press("q", cx));
        assert_eq!(says("retouch-selecting", window, cx), "Selection: Subtract");
    }

    #[gpui_kit::test]
    fn a_layer_changed_to_a_remove_fills_as_the_tool_open_says_or_with_lama(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        cx.update(|cx| {
            AppSettings::update(cx, |settings| {
                settings.fill_with.brush = retouch::FillEngine::BuiltIn;
            });
        });
        act(window, cx, |window, cx| window.press("b", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.4, 0.6), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));

        // With the Brush open, as it fills.
        act(window, cx, |window, cx| {
            window.click(("card-change", 1_u64), cx)
        });
        choose("Remove", window, cx);
        assert_eq!(
            retouch_kind(0, &browser, cx),
            remove_with(retouch::FillEngine::BuiltIn)
        );

        // With no tool open, with LaMa. Closing the tool let go of the retouch: a click picks it.
        act(window, cx, |window, cx| window.press("ctrl-z", cx));
        act(window, cx, |window, cx| window.press("b", cx));
        act(window, cx, |window, cx| {
            window.click(("retouch-row", 1_u64), cx)
        });
        act(window, cx, |window, cx| {
            window.click(("card-change", 1_u64), cx)
        });
        choose("Remove", window, cx);
        assert_eq!(
            retouch_kind(0, &browser, cx),
            remove_with(retouch::FillEngine::Lama)
        );
    }

    #[gpui_kit::test]
    fn without_lamas_model_its_menus_say_so_and_its_removes_take_the_fill_built_in(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        init(cx);
        let (_, mut system) = doubled();
        let missing = dir.path().join("models").join("lama_fp16.onnx");
        system.engines = Arc::new(retouch::Engines::with_lama_file(missing));
        let window_size = size(px(1000.), px(700.));
        let (window, browser) = open_window_on(dir.path(), None, system, window_size, cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));

        assert_eq!(
            says("retouch-fill", window, cx),
            "Fill with LaMa (not installed)"
        );
        act(window, cx, |window, cx| {
            window.click("retouch-fill-with", cx)
        });
        assert_eq!(popup(window, cx), ["LaMa (not installed)", "Built-in"]);
        choose("LaMa (not installed)", window, cx);
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.32, 0.68), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-remove", cx));
        settle(window, cx);

        // Filled with the fill built in all the same, which a notification says.
        assert!(!has_red(&drawn(&browser, cx)), "the square is gone");
        assert_eq!(
            retouch_kind(0, &browser, cx),
            remove_with(retouch::FillEngine::Lama)
        );
        let notice = says("file-notice", window, cx);
        assert!(
            notice.starts_with("Removed with the built-in fill: LaMa's model isn't installed"),
            "{notice}"
        );

        // Once: another Remove says nothing more. Cleared, the notification goes as it fades.
        act(window, cx, |window, cx| window.clear_notifications(cx));
        cx.executor().advance_clock(Duration::from_secs(1));
        settle(window, cx);
        assert!(!shows("file-notice", window, cx));
        draw_lasso(&round(photo, 0.05, 0.2), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-remove", cx));
        settle(window, cx);
        assert_eq!(adjustments(&browser, cx).retouches().len(), 2);
        let shown = cx
            .update_window(window, |_, window, cx| window.notifications(cx).len())
            .unwrap();
        assert_eq!(shown, 0);
    }

    /// The shapes the retouch tools have selected, each added or taken away, in turn.
    fn selected_shapes(
        browser: &Entity<Browser>,
        cx: &TestAppContext,
    ) -> Vec<(retouch::Op, retouch::Shape)> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).selected()
        })
    }

    /// The runs of the pixels a bitmap picks, which it has to be.
    fn runs_of(shape: &retouch::Shape) -> Vec<[u32; 3]> {
        match shape {
            retouch::Shape::Bitmap { runs, .. } => runs.to_vec(),
            _ => panic!("not what the wand picks: {shape:?}"),
        }
    }

    #[gpui_kit::test]
    fn the_wand_selects_what_is_like_the_pixel_clicked_and_its_bar_removes_it(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });

        // W, from the viewer, opens the edit panel with the Wand, its Tolerance and Contiguous
        // among its settings.
        act(window, cx, |window, cx| window.press("w", cx));
        assert!(editing(&browser, cx));
        assert_eq!(menu("Tools", cx)[3], "✓ Wand");
        assert_eq!(
            says(("retouch-slider", 4_usize), window, cx),
            "Tolerance 20"
        );
        assert!(shows("wand-contiguous", window, cx));
        act(window, cx, |window, cx| window.press("w", cx));
        assert!(!shows("edit-retouch", window, cx));
        act(window, cx, |window, cx| window.click("edit-tool-wand", cx));
        assert!(shows("edit-retouch", window, cx));

        // A click on the square picks it, at the photo's own size, as it's small.
        let photo = photo_on_screen(&browser, cx);
        click_at(photo.center(), 1, window, cx);

        let shapes = selected_shapes(&browser, cx);
        assert_eq!(shapes.len(), 1);
        let square: Vec<[u32; 3]> = (66..133).map(|row| [row, 100, 200]).collect();
        assert_eq!(runs_of(&shapes[0].1), square);
        assert!(matches!(
            shapes[0].1,
            retouch::Shape::Bitmap {
                width: 300,
                height: 200,
                ..
            }
        ));
        assert!(shows("retouch-bar", window, cx));
        act(window, cx, |window, cx| window.click("retouch-remove", cx));

        assert!(!has_selection(&browser, cx));
        let filled = drawn(&browser, cx);
        assert!(!has_red(&filled), "the square is gone");
        assert!(is_the_grey(middle(&filled)), "{:?}", middle(&filled));
        let retouches = adjustments(&browser, cx).retouches();
        assert_eq!(retouches.len(), 1);
        assert_eq!(runs_of(&retouches[0].area.shapes[0].1), square);
        assert_eq!(menu("Edit", cx)[0], "Undo Remove");
        // Picked in the panel, what the wand picked of it shows in white.
        assert!(cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).has_veils()
        }));
    }

    /// Saves a grey PNG `width` by `height` with two red squares, in its left and right thirds.
    fn grey_with_two_squares(path: &Path, width: u32, height: u32) {
        RgbImage::from_fn(width, height, |x, y| {
            let across = (width / 10..3 * width / 10).contains(&x)
                || (7 * width / 10..9 * width / 10).contains(&x);
            if across && (height / 3..2 * height / 3).contains(&y) {
                Rgb([220, 30, 30])
            } else {
                Rgb([128, 128, 128])
            }
        })
        .save(path)
        .unwrap();
    }

    #[gpui_kit::test]
    fn shift_adds_to_what_the_wand_picks_alt_takes_away_and_unticked_it_picks_all_alike(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_two_squares(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("w", cx));
        let photo = photo_on_screen(&browser, cx);
        let at = |x: f32| {
            point(
                photo.left() + photo.size.width * x,
                photo.top() + photo.size.height * 0.5,
            )
        };
        let left: Vec<[u32; 3]> = (66..133).map(|row| [row, 30, 90]).collect();
        let right: Vec<[u32; 3]> = (66..133).map(|row| [row, 210, 270]).collect();

        // One square, then with Shift the other, then with Alt the first taken away.
        click_at(at(0.2), 1, window, cx);
        assert_eq!(runs_of(&selected_shapes(&browser, cx)[0].1), left);
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        draw_lasso(&[at(0.8)], shift, window, cx);
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        draw_lasso(&[at(0.2)], alt, window, cx);
        let shapes = selected_shapes(&browser, cx);
        let ops: Vec<retouch::Op> = shapes.iter().map(|(op, _)| *op).collect();
        assert_eq!(
            ops,
            [retouch::Op::Add, retouch::Op::Add, retouch::Op::Subtract]
        );
        assert_eq!(runs_of(&shapes[1].1), right);
        assert_eq!(runs_of(&shapes[2].1), left);

        // Contiguous unticked, a click picks both squares, in place of what was selected.
        act(window, cx, |window, cx| window.click("wand-contiguous", cx));
        click_at(at(0.2), 1, window, cx);
        let shapes = selected_shapes(&browser, cx);
        assert_eq!(shapes.len(), 1);
        let mut both = left.clone();
        both.extend(&right);
        both.sort_unstable();
        assert_eq!(runs_of(&shapes[0].1), both);

        // Beside the photo, drawn at its own size, smaller than the pane, a click picks nothing;
        // Esc drops what's selected.
        let pane = bounds_of("viewer-picture", window, cx);
        let beside = point(pane.left() + px(4.), pane.top() + px(4.));
        assert!(!photo.contains(&beside));
        click_at(beside, 1, window, cx);
        assert_eq!(runs_of(&selected_shapes(&browser, cx)[0].1), both);
        act(window, cx, |window, cx| window.press("escape", cx));
        assert!(!has_selection(&browser, cx));
        assert!(shows("edit-retouch", window, cx), "the Wand stays open");
    }

    #[gpui_kit::test]
    fn an_adjustment_brightens_only_its_area_on_screen_and_in_the_jpeg(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        RgbImage::from_pixel(300, 200, Rgb([100, 100, 100]))
            .save(dir.path().join("a.png"))
            .unwrap();
        init(cx);
        let (window, browser) = open_window_sized(dir.path(), None, EDITING_WINDOW, cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.1, 0.45), Modifiers::default(), window, cx);

        // Adjust gives it Light & Color of its own, picked, its sliders showing.
        act(window, cx, |window, cx| window.click("retouch-adjust", cx));
        assert!(shows("adjust-settings", window, cx));
        assert_eq!(says(("retouch-row", 1_u64), window, cx), "Adjust");
        assert_eq!(menu("Edit", cx)[0], "Undo Adjust");
        // Its Exposure, toward its highest.
        let bar = bounds_of(("adjust-slider-bar", Control::Exposure.index()), window, cx);
        click_at(point(bar.right() - px(4.), bar.center().y), 1, window, cx);

        assert_eq!(menu("Edit", cx)[0], "Undo Adjust Exposure");
        let adjusted = drawn(&browser, cx);
        let inside = pixel_at(&adjusted, 75, 50);
        let outside = pixel_at(&adjusted, 240, 160);
        assert!(inside[0] > 160, "brighter inside: {inside:?}");
        assert_eq!(outside, [100, 100, 100], "as it was outside");
        assert!(
            !adjustments(&browser, cx).changes_colors(),
            "the edit's colors stay"
        );

        // The JPEG has it as the screen does.
        act(window, cx, |window, cx| window.press("ctrl-s", cx));
        act(window, cx, |window, cx| window.press("enter", cx));
        let saved = image::open(dir.path().join("a edit.jpg"))
            .unwrap()
            .to_rgb8();
        let [r, g, b] = saved.get_pixel(75, 50).0;
        assert!(
            r.abs_diff(inside[0]) <= 3 && g.abs_diff(inside[1]) <= 3 && b.abs_diff(inside[2]) <= 3
        );
        let [r, ..] = saved.get_pixel(240, 160).0;
        assert!(r.abs_diff(100) <= 2, "{r}");
    }

    /// The active layer, by its number.
    fn active_layer(browser: &Entity<Browser>, cx: &TestAppContext) -> Option<u64> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).active_layer(cx)
        })
    }

    /// The numbers of the edit's layers, the first made first.
    fn layer_ids(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<u64> {
        adjustments(browser, cx)
            .layers
            .iter()
            .map(|layer| layer.id)
            .collect()
    }

    /// The numbers of the retouches of the edit's layers, hidden or not, in the order they're
    /// made.
    fn retouch_ids(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<u64> {
        adjustments(browser, cx)
            .layers
            .iter()
            .flat_map(|layer| layer.retouches.iter().map(|retouch| retouch.id))
            .collect()
    }

    /// The retouches whose areas are tinted over the photo open, by their numbers.
    fn tinted(browser: &Entity<Browser>, cx: &TestAppContext) -> Vec<u64> {
        cx.read(|cx| {
            let viewer = browser.read(cx).viewer.as_ref().expect("an open photo");
            viewer.read(cx).tinted()
        })
    }

    /// The pin of the retouch numbered `id` over the photo open, what it says and where it's
    /// drawn, if it's there.
    fn retouch_pin(
        id: u64,
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
    ) -> Option<(String, Bounds<Pixels>)> {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(("viewer-pins", 0_usize))?;
            let pin = window
                .within(("viewer-pins", 0_usize))
                .try_find(("retouch-pin", id))?;
            Some((pin.label().unwrap_or_default().to_owned(), pin.bounds()))
        })
        .expect("look for a pin")
    }

    #[gpui_kit::test]
    fn the_layers_section_lists_the_active_layers_retouches_under_it_and_an_eye_hides_it(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        assert!(shows("edit-layers", window, cx), "where the layers will go");
        assert_eq!(active_layer(&browser, cx), None);
        let photo = photo_on_screen(&browser, cx);
        // A Remove over the square, then a Pixelate in a corner: the first makes Layer 1.
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-remove", cx));
        draw_lasso(&round(photo, 0.05, 0.2), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| {
            window.click("retouch-pixelate", cx)
        });

        let layer = active_layer(&browser, cx).expect("Layer 1, made for the first");
        assert_eq!(layer_ids(&browser, cx), [layer]);
        assert_eq!(
            says(("layer-row", layer), window, cx),
            "Layer 1 · 1 remove · 1 pixelate"
        );
        // Its retouches under it, the newest first, the Pixelate picked, its settings under it.
        let ids = retouch_ids(&browser, cx);
        let [remove, pixelate] = ids[..] else {
            panic!("two retouches: {ids:?}")
        };
        let above = bounds_of(("retouch-row", pixelate), window, cx);
        let below = bounds_of(("retouch-row", remove), window, cx);
        assert!(above.top() < below.top());
        assert!(bounds_of(("layer-row", layer), window, cx).top() < above.top());
        assert_eq!(says(("retouch-row", pixelate), window, cx), "Pixelate 20");
        assert_eq!(says(("retouch-number", pixelate), window, cx), "2");
        assert_eq!(says("retouch-card", window, cx), "2 · Pixelate");
        assert!(!has_red(&drawn(&browser, cx)));

        // The eye hides the layer: the square shows again, the edit keeping it.
        act(window, cx, |window, cx| {
            window.click(("layer-eye", layer), cx)
        });
        assert_eq!(
            says(("layer-row", layer), window, cx),
            "Layer 1 · 1 remove · 1 pixelate (hidden)"
        );
        assert!(is_red(middle(&drawn(&browser, cx))));
        assert!(adjustments(&browser, cx).retouches().is_empty());
        assert_eq!(retouch_ids(&browser, cx).len(), 2, "kept");
        assert_eq!(menu("Edit", cx)[0], "Undo Hide Layer");
        // Closed, the section says how many layers there are.
        act(window, cx, |window, cx| {
            window.click("edit-layers-header", cx)
        });
        assert!(!shows(("layer-row", layer), window, cx));
        assert_eq!(
            says("edit-layers-summary", window, cx),
            "1 layer · 1 hidden"
        );
        act(window, cx, |window, cx| {
            window.click("edit-layers-header", cx)
        });
        // Shown again, the square is gone again, from the fill kept.
        act(window, cx, |window, cx| {
            window.click(("layer-eye", layer), cx)
        });
        assert!(!has_red(&drawn(&browser, cx)));
        // The section stays as the tool closes.
        act(window, cx, |window, cx| window.press("q", cx));
        assert!(!shows("edit-retouch", window, cx));
        assert!(shows(("retouch-row", remove), window, cx));
    }

    #[gpui_kit::test]
    fn a_new_layer_takes_the_next_retouches_and_a_click_makes_another_active(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 600, 400);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));
        let first = active_layer(&browser, cx).unwrap();

        // The button in the header makes Layer 2, empty, on top, active.
        act(window, cx, |window, cx| window.click("edit-layers-new", cx));
        let second = active_layer(&browser, cx).unwrap();
        assert_ne!(second, first);
        assert_eq!(says(("layer-row", second), window, cx), "Layer 2 · Empty");
        let top = bounds_of(("layer-row", second), window, cx);
        assert!(top.top() < bounds_of(("layer-row", first), window, cx).top());
        assert_eq!(menu("Edit", cx)[0], "Undo New Layer");
        // The next retouch goes into it, and only its retouches are listed.
        draw_lasso(&round(photo, 0.05, 0.2), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| {
            window.click("retouch-pixelate", cx)
        });
        assert_eq!(
            says(("layer-row", second), window, cx),
            "Layer 2 · 1 pixelate"
        );
        let blur = retouch_ids(&browser, cx)[0];
        assert!(!shows(("retouch-row", blur), window, cx));

        // A click on the first makes it active, its retouches listed, and the next goes into it.
        act(window, cx, |window, cx| {
            window.click(("layer-row", first), cx)
        });
        assert_eq!(active_layer(&browser, cx), Some(first));
        assert!(shows(("retouch-row", blur), window, cx));
        draw_lasso(&round(photo, 0.75, 0.95), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-remove", cx));
        assert_eq!(
            says(("layer-row", first), window, cx),
            "Layer 1 · 1 blur · 1 remove"
        );
        // Made while it's hidden, a retouch shows its layer again, in the same step.
        act(window, cx, |window, cx| {
            window.click(("layer-eye", first), cx)
        });
        draw_lasso(&round(photo, 0.6, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));
        assert_eq!(
            says(("layer-row", first), window, cx),
            "Layer 1 · 2 blurs · 1 remove"
        );
        assert_eq!(menu("Edit", cx)[0], "Undo Blur");
    }

    #[gpui_kit::test]
    fn a_layers_menu_renames_duplicates_merges_and_deletes_it(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));
        let first = active_layer(&browser, cx).unwrap();
        act(window, cx, |window, cx| window.click("edit-layers-new", cx));
        let second = active_layer(&browser, cx).unwrap();
        draw_lasso(&round(photo, 0.05, 0.2), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| {
            window.click("retouch-pixelate", cx)
        });

        // Its menu renames it.
        act(window, cx, |window, cx| {
            window.click(("layer-more", second), cx)
        });
        assert_eq!(
            popup(window, cx),
            [
                "Rename…",
                "Duplicate",
                "Merge Down",
                "Select Area",
                "---",
                "Move Up",
                "Move Down",
                "---",
                "Delete"
            ]
        );
        choose("Rename…", window, cx);
        assert_eq!(says("name-title", window, cx), "Rename Layer");
        act(window, cx, |window, cx| {
            window.click("name-input", cx);
            window.press("ctrl-a", cx);
            window.input("Face", cx);
        });
        act(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(says(("layer-row", second), window, cx), "Face · 1 pixelate");
        assert_eq!(menu("Edit", cx)[0], "Undo Rename Layer");
        // The keyboard goes back to the photo once the dialog has gone.
        cx.executor().advance_clock(Duration::from_millis(300));
        settle(window, cx);

        // Duplicated, a copy just above it, active.
        act(window, cx, |window, cx| {
            window.click(("layer-more", second), cx)
        });
        choose("Duplicate", window, cx);
        let copy = active_layer(&browser, cx).unwrap();
        assert_eq!(layer_ids(&browser, cx), [first, second, copy]);
        assert_eq!(
            says(("layer-row", copy), window, cx),
            "Face copy · 1 pixelate"
        );
        assert_eq!(menu("Edit", cx)[0], "Undo Duplicate Layer");

        // Merged down, its retouches go into the one under it, after its own.
        act(window, cx, |window, cx| {
            window.click(("layer-more", copy), cx)
        });
        choose("Merge Down", window, cx);
        assert_eq!(layer_ids(&browser, cx), [first, second]);
        assert_eq!(
            says(("layer-row", second), window, cx),
            "Face · 2 pixelates"
        );
        assert_eq!(active_layer(&browser, cx), Some(second));
        assert_eq!(menu("Edit", cx)[0], "Undo Merge Down");

        // A right-click on its row opens its menu too; Delete takes its retouches with it.
        act(window, cx, |window, cx| {
            window.right_click(("layer-row", second), cx)
        });
        choose("Delete", window, cx);
        assert!(!shows(("layer-row", second), window, cx));
        assert_eq!(retouch_ids(&browser, cx).len(), 1);
        assert_eq!(menu("Edit", cx)[0], "Undo Delete Layer");

        // Reset Layers deletes them all, as a step Undo takes back.
        act(window, cx, |window, cx| {
            window.click("edit-layers-reset", cx)
        });
        assert!(adjustments(&browser, cx).layers.is_empty());
        assert_eq!(menu("Edit", cx)[0], "Undo Reset Layers");
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(Undo), cx)
        });
        assert_eq!(layer_ids(&browser, cx), [first]);
    }

    #[gpui_kit::test]
    fn a_retouchs_settings_change_duplicate_and_delete_it_its_layer_staying(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));
        let layer = active_layer(&browser, cx).unwrap();
        let blur = retouch_ids(&browser, cx)[0];
        assert_eq!(says("retouch-card", window, cx), "1 · Blur");

        // Given another effect, it keeps its area.
        act(window, cx, |window, cx| {
            window.click(("card-change", blur), cx)
        });
        assert_eq!(popup(window, cx), ["Remove", "Blur", "Pixelate", "Adjust"]);
        choose("Pixelate", window, cx);
        assert_eq!(says("retouch-card", window, cx), "1 · Pixelate");
        assert_eq!(menu("Edit", cx)[0], "Undo Change to Pixelate");
        assert_eq!(
            retouch_kind(0, &browser, cx),
            retouch::Kind::Pixelate { size: 20.0 }
        );

        // Duplicated, its copy is just after it, picked.
        act(window, cx, |window, cx| {
            window.click(("card-duplicate", blur), cx)
        });
        let ids = retouch_ids(&browser, cx);
        assert_eq!(ids.len(), 2);
        let copy = ids[1];
        assert_eq!(says("retouch-card", window, cx), "2 · Pixelate");
        assert_eq!(menu("Edit", cx)[0], "Undo Duplicate Pixelate");
        let retouches = adjustments(&browser, cx).layers[0].retouches.clone();
        assert_eq!(retouches[1].area, retouches[0].area);

        // Deleted, each is a step of its own, and the layer stays, empty once the last goes.
        act(window, cx, |window, cx| {
            window.click(("card-delete", copy), cx)
        });
        assert_eq!(menu("Edit", cx)[0], "Undo Delete Pixelate");
        act(window, cx, |window, cx| {
            window.click(("retouch-row", blur), cx)
        });
        act(window, cx, |window, cx| {
            window.click(("card-delete", blur), cx)
        });
        assert_eq!(layer_ids(&browser, cx), [layer]);
        assert_eq!(says(("layer-row", layer), window, cx), "Layer 1 · Empty");
    }

    #[gpui_kit::test]
    fn pins_number_the_active_layers_retouches_and_a_press_on_one_picks_it(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 600, 400);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        // A Blur over the square, then a Pixelate in a corner.
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));
        draw_lasso(&round(photo, 0.05, 0.25), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| {
            window.click("retouch-pixelate", cx)
        });
        let ids = retouch_ids(&browser, cx);
        let [blur, pixelate] = ids[..] else {
            panic!("two retouches: {ids:?}")
        };

        // Each has a pin in the middle of its area, numbered as its row is, the first made 1.
        let near = |at: Point<Pixels>, x: f32, y: f32| {
            let wanted = point(
                photo.left() + photo.size.width * x,
                photo.top() + photo.size.height * y,
            );
            (at.x - wanted.x).abs() < px(1.) && (at.y - wanted.y).abs() < px(1.)
        };
        let (label, at) = retouch_pin(blur, window, cx).expect("the Blur's pin");
        assert_eq!(label, "1 · Blur 40");
        assert!(near(at.center(), 0.5, 0.5), "{at:?} on {photo:?}");
        let (label, at) = retouch_pin(pixelate, window, cx).expect("the Pixelate's pin");
        assert_eq!(label, "2 · Pixelate 20");
        assert!(near(at.center(), 0.15, 0.15), "{at:?} on {photo:?}");
        assert_eq!(says(("retouch-number", blur), window, cx), "1");
        assert_eq!(says(("retouch-number", pixelate), window, cx), "2");

        // A press on one picks it, beginning no selection.
        act(window, cx, |window, cx| {
            window
                .within(("viewer-pins", 0_usize))
                .click(("retouch-pin", blur), cx)
        });
        assert_eq!(says("retouch-card", window, cx), "1 · Blur");
        assert!(!has_selection(&browser, cx));
        // The pointer on one tints its area.
        act(window, cx, |window, cx| {
            window
                .within(("viewer-pins", 0_usize))
                .hover(("retouch-pin", pixelate), cx)
        });
        assert_eq!(tinted(&browser, cx), [pixelate]);

        // A copy has its pin beside the other's, rather than over it, numbered as it is in the
        // layer.
        act(window, cx, |window, cx| {
            window.click(("card-duplicate", blur), cx)
        });
        let copy = retouch_ids(&browser, cx)[1];
        let (_, first) = retouch_pin(blur, window, cx).unwrap();
        let (label, beside) = retouch_pin(copy, window, cx).expect("the copy's pin");
        assert_eq!(label, "2 · Blur 40");
        assert!((beside.top() - first.top()).abs() < px(0.6));
        assert!((beside.left() - first.left() - px(22.)).abs() < px(0.6));
        assert_eq!(
            retouch_pin(pixelate, window, cx).unwrap().0,
            "3 · Pixelate 20"
        );

        // Another layer active, its retouches alone have pins: a new one, none.
        act(window, cx, |window, cx| window.click("edit-layers-new", cx));
        assert_eq!(retouch_pin(blur, window, cx), None);
        let layer = layer_ids(&browser, cx)[0];
        act(window, cx, |window, cx| {
            window.click(("layer-row", layer), cx)
        });
        assert!(retouch_pin(blur, window, cx).is_some());

        // With Heal open, whose clicks would land on them, or no tool, there are none.
        act(window, cx, |window, cx| window.press("j", cx));
        assert!(shows("edit-retouch", window, cx));
        assert_eq!(retouch_pin(blur, window, cx), None);
        act(window, cx, |window, cx| window.press("j", cx));
        assert!(!shows("edit-retouch", window, cx));
        assert_eq!(retouch_pin(blur, window, cx), None);
    }

    #[gpui_kit::test]
    fn the_pointer_on_a_row_tints_its_area_or_its_layers_with_a_tool_open_or_not(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));
        draw_lasso(&round(photo, 0.05, 0.2), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| {
            window.click("retouch-pixelate", cx)
        });
        let ids = retouch_ids(&browser, cx);
        let [blur, pixelate] = ids[..] else {
            panic!("two retouches: {ids:?}")
        };
        let layer = layer_ids(&browser, cx)[0];
        // Picked, the Pixelate is outlined rather than tinted, so what it does shows.
        assert!(tinted(&browser, cx).is_empty());

        act(window, cx, |window, cx| {
            window.hover(("retouch-row", blur), cx)
        });
        assert_eq!(tinted(&browser, cx), [blur]);
        // A layer's row tints all its retouches' areas.
        act(window, cx, |window, cx| {
            window.hover(("layer-row", layer), cx)
        });
        assert_eq!(tinted(&browser, cx), [blur, pixelate]);
        act(window, cx, |window, cx| window.hover("edit-subject", cx));
        assert!(tinted(&browser, cx).is_empty());
        // With the tool closed too, but not while the crop is chosen.
        act(window, cx, |window, cx| window.press("q", cx));
        act(window, cx, |window, cx| {
            window.hover(("layer-row", layer), cx)
        });
        assert_eq!(tinted(&browser, cx), [blur, pixelate]);
        act(window, cx, |window, cx| window.press("c", cx));
        assert!(shows("edit-crop", window, cx));
        assert!(tinted(&browser, cx).is_empty());
    }

    #[gpui_kit::test]
    fn add_to_and_take_from_reshape_the_retouch_picked(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 600, 400);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));
        let blur = retouch_ids(&browser, cx)[0];
        let shapes = |cx: &TestAppContext| {
            adjustments(&browser, cx).layers[0].retouches[0]
                .area
                .shapes
                .clone()
        };

        // With the Blur picked, the bar offers to add a selection to it, or take it away.
        draw_lasso(&round(photo, 0.05, 0.2), Modifiers::default(), window, cx);
        assert_eq!(says("retouch-add-to", window, cx), "Add to 1");
        assert_eq!(says("retouch-take-from", window, cx), "Take from 1");
        act(window, cx, |window, cx| window.hover("retouch-add-to", cx));
        assert_eq!(tinted(&browser, cx), [blur], "the retouch's area shows");
        act(window, cx, |window, cx| window.click("retouch-add-to", cx));
        assert!(!has_selection(&browser, cx));
        let added = shapes(cx);
        assert_eq!(added.len(), 2);
        assert!(added.iter().all(|(op, _)| *op == retouch::Op::Add));
        assert_eq!(menu("Edit", cx)[0], "Undo Add to Blur");

        // Part of it taken away, as a step Undo takes back.
        draw_lasso(&round(photo, 0.5, 0.65), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| {
            window.click("retouch-take-from", cx)
        });
        let taken = shapes(cx);
        assert_eq!(taken.len(), 3);
        assert_eq!(taken[2].0, retouch::Op::Subtract);
        assert_eq!(menu("Edit", cx)[0], "Undo Take from Blur");
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(Undo), cx)
        });
        assert_eq!(shapes(cx).len(), 2);

        // With none picked, the bar offers neither.
        act(window, cx, |window, cx| {
            window.click(("retouch-row", blur), cx)
        });
        assert!(!shows("retouch-card", window, cx));
        draw_lasso(&round(photo, 0.05, 0.2), Modifiers::default(), window, cx);
        assert!(shows("retouch-bar", window, cx));
        assert!(!shows("retouch-add-to", window, cx));
    }

    #[gpui_kit::test]
    fn select_area_makes_a_layers_or_a_retouchs_area_the_selection(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        // A stroke of the brush, blurred, and a lasso, pixelated, then the tool closed.
        act(window, cx, |window, cx| window.press("b", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));
        act(window, cx, |window, cx| window.press("q", cx));
        draw_lasso(&round(photo, 0.05, 0.2), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| {
            window.click("retouch-pixelate", cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        assert!(!shows("edit-retouch", window, cx));
        let layer = layer_ids(&browser, cx)[0];
        let retouches = adjustments(&browser, cx).layers[0].retouches.clone();

        // The layer's menu's Select Area makes both areas the selection, the Lasso open for it.
        act(window, cx, |window, cx| {
            window.click(("layer-more", layer), cx)
        });
        choose("Select Area", window, cx);
        assert_eq!(menu("Tools", cx)[1], "✓ Lasso");
        let selected = selected_shapes(&browser, cx);
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[0].1, retouches[0].area.shapes[0].1);
        assert_eq!(selected[1].1, retouches[1].area.shapes[0].1);
        assert!(shows("retouch-bar", window, cx));

        // A retouch's own, from its settings, selects its area alone.
        act(window, cx, |window, cx| {
            window.click(("retouch-row", retouches[0].id), cx)
        });
        act(window, cx, |window, cx| {
            window.click(("card-select", retouches[0].id), cx)
        });
        assert_eq!(selected_shapes(&browser, cx), retouches[0].area.shapes);
        // Pixelated, it's a retouch of its own over the same area, in the same layer.
        act(window, cx, |window, cx| {
            window.click("retouch-pixelate", cx)
        });
        let layers = adjustments(&browser, cx).layers;
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].retouches.len(), 3);
        assert_eq!(layers[0].retouches[2].area.shapes, retouches[0].area.shapes);
    }

    #[gpui_kit::test]
    fn move_up_move_down_and_a_drag_put_a_layer_elsewhere_among_them(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 600, 400);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));
        act(window, cx, |window, cx| window.click("edit-layers-new", cx));
        draw_lasso(&round(photo, 0.05, 0.2), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| {
            window.click("retouch-pixelate", cx)
        });
        let layers = layer_ids(&browser, cx);
        let [first, second] = layers[..] else {
            panic!("two layers: {layers:?}")
        };
        let ids = retouch_ids(&browser, cx);
        let [blur, pixelate] = ids[..] else {
            panic!("two retouches: {ids:?}")
        };

        // The top one's menu moves it down, a step of its own: its retouches are made first.
        act(window, cx, |window, cx| {
            window.click(("layer-more", second), cx)
        });
        choose("Move Down", window, cx);
        assert_eq!(layer_ids(&browser, cx), [second, first]);
        assert_eq!(retouch_ids(&browser, cx), [pixelate, blur]);
        assert_eq!(menu("Edit", cx)[0], "Undo Move Layer");
        let on_top = bounds_of(("layer-row", first), window, cx);
        assert!(on_top.top() < bounds_of(("layer-row", second), window, cx).top());
        // At the bottom, it goes no further down.
        act(window, cx, |window, cx| {
            window.right_click(("layer-row", second), cx)
        });
        choose("Move Down", window, cx);
        assert_eq!(layer_ids(&browser, cx), [second, first]);
        act(window, cx, |window, cx| window.press("escape", cx));

        // Dragged onto the other's row, it takes its place on top again.
        act(window, cx, |window, cx| {
            window.drag_to(("layer-row", second), ("layer-row", first), cx)
        });
        assert_eq!(layer_ids(&browser, cx), [first, second]);
        assert_eq!(menu("Edit", cx)[0], "Undo Move Layer");
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(Undo), cx)
        });
        assert_eq!(layer_ids(&browser, cx), [second, first]);
    }

    #[gpui_kit::test]
    fn crop_drops_the_selection_and_the_list_deletes_a_retouch_as_a_step(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        grey_with_red(&dir.path().join("a.png"), 300, 200);
        let (window, browser) = open(dir.path(), cx);
        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        act(window, cx, |window, cx| window.press("q", cx));
        let photo = photo_on_screen(&browser, cx);
        draw_lasso(&round(photo, 0.3, 0.7), Modifiers::default(), window, cx);
        act(window, cx, |window, cx| window.click("retouch-blur", cx));

        // The Layers section shows the Blur, picked, with its Amount.
        assert_eq!(says(("retouch-row", 1_u64), window, cx), "Blur 40");
        assert_eq!(says(("retouch-slider", 1_usize), window, cx), "Amount 40");
        assert_eq!(menu("Edit", cx)[0], "Undo Blur");

        // Undo and Redo, as the Edit menu dispatches them.
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(Undo), cx)
        });
        assert!(adjustments(&browser, cx).retouches().is_empty());
        assert!(!shows(("retouch-row", 1_u64), window, cx));
        assert_eq!(menu("Edit", cx)[1], "Redo Blur");
        act(window, cx, |window, cx| {
            window.dispatch_action(Box::new(Redo), cx)
        });
        assert_eq!(adjustments(&browser, cx).retouches().len(), 1);

        // A selection not acted on goes as the crop opens, which shows the photo retouched.
        draw_lasso(&round(photo, 0.1, 0.25), Modifiers::default(), window, cx);
        assert!(has_selection(&browser, cx));
        act(window, cx, |window, cx| window.press("c", cx));
        assert!(shows("edit-crop", window, cx));
        assert!(!has_selection(&browser, cx));
        assert!(!shows("retouch-bar", window, cx));
        act(window, cx, |window, cx| window.press("escape", cx));

        // Deleted from its settings in the Layers section, it's a step of its own.
        act(window, cx, |window, cx| window.press("q", cx));
        act(window, cx, |window, cx| {
            window.click(("card-delete", 1_u64), cx)
        });
        assert!(adjustments(&browser, cx).retouches().is_empty());
        assert_eq!(menu("Edit", cx)[0], "Undo Delete Blur");
    }
}
