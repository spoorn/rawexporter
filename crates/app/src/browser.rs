//! The explorer: the menu bar, a toolbar with the path, the folder tree, the open folder's
//! contents as thumbnails or in Details mode, and a status bar.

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
    Subscription, Task, Window, canvas, div, px,
};
use imangoe_core::browse::{ListOptions, list_folder};
use imangoe_core::thumbnail::ThumbnailCache;

use crate::commands::{
    self, Availability, BROWSER_CONTEXT, Exit, ExtendDown, ExtendFirst, ExtendLast, ExtendNext,
    ExtendPageDown, ExtendPageUp, ExtendPrevious, ExtendUp, GoBack, GoForward, GoUp, OpenSelected,
    OpenSettings, Refresh, SelectAll, SelectDown, SelectFirst, SelectLast, SelectNext,
    SelectPageDown, SelectPageUp, SelectPrevious, SelectUp, ShowDetails, ShowShortcuts,
    ShowThumbnails,
};
use crate::dialogs;
use crate::settings::{self, AppSettings, Settings, TREE_WIDTHS};
use details_table::DetailsTable;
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
    _subscriptions: Vec<Subscription>,
}

impl Browser {
    /// Opens the browser on `start`, keeping thumbnails on disk in `thumbnail_cache`. The settings
    /// and key bindings have to be set up first: [`AppSettings::init`] and [`commands::init`].
    pub fn new(
        start: Option<PathBuf>,
        thumbnail_cache: Option<Arc<ThumbnailCache>>,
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
        let open_entry: OpenEntry = Rc::new(move |index, _, cx| {
            let _ = browser.update(cx, |browser, cx| browser.open_entry(index, cx));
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

    /// Opens the entry at `index` if it's a folder. Opening images comes with the viewer.
    fn open_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let folder = self
            .state
            .read(cx)
            .entries()
            .get(index)
            .filter(|entry| entry.is_folder())
            .map(|entry| entry.path.clone());
        if let Some(folder) = folder {
            self.navigate(folder, cx);
        }
    }

    fn open_selected(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.state.read(cx).focus_index() {
            self.open_entry(index, cx);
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

    /// What the menus offer right now.
    fn availability(&self, cx: &App) -> Availability {
        let state = self.state.read(cx);
        let focused_folder = state
            .focus_index()
            .and_then(|row| state.entries().get(row))
            .is_some_and(|entry| entry.is_folder());
        Availability {
            open: focused_folder,
            back: state.can_go_back(),
            forward: state.can_go_forward(),
            up: state.can_go_up(),
            folder: state.location().is_some(),
            entries: !state.entries().is_empty(),
            thumbnails: state.view() == ViewMode::Thumbnails,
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
        self.update_menus(cx);
        self.table.update(cx, |_, cx| cx.notify());
        self.grid.update(cx, |_, cx| cx.notify());
        cx.notify();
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

/// A message centered in the content pane, with an optional icon and detail line.
fn notice(
    icon: Option<IconName>,
    title: &'static str,
    detail: Option<String>,
    action: Option<Button>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    v_flex()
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

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        v_flex()
            .id("browser")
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
            .child(self.render_menu_bar(cx))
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use gpui_kit::component::table::{ColumnSort, TableDelegate as _};
    use gpui_kit::component::{GlobalState, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Bounds, Entity, Modifiers, OwnedMenuItem, RenderImage,
        TestAppContext, WindowBounds, WindowOptions, point, px, size,
    };
    use image::{Rgba, RgbaImage};
    use tempfile::TempDir;

    use gpui_kit::component::slider::SliderEvent;
    use imangoe_core::info::ImageInfo;
    use imangoe_core::thumbnail::ThumbnailCache;

    use super::Browser;
    use super::folder_tree::FolderTreeEvent;
    use super::state::ViewMode;
    use crate::commands::{self, OpenSettings, ShowDetails, ShowShortcuts};
    use crate::settings::{AppSettings, SavedSort, SortBy};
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
        let start = start.to_path_buf();
        let (window, browser) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1000.), px(700.)),
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Browser::new(Some(start), cache, window, cx))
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
        assert_eq!(menu("Go", cx), ["(Back)", "(Forward)", "Up"]);

        act(window, cx, |window, cx| {
            window.double_click(("tile", 0_usize), cx)
        });
        assert_eq!(menu("Go", cx), ["Back", "(Forward)", "Up"]);

        act(window, cx, |window, cx| window.press("alt-left", cx));
        assert_eq!(menu("Go", cx), ["(Back)", "Forward", "Up"]);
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
}
