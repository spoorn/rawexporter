//! The explorer: the menu bar, a toolbar with the path, the folder tree, the open folder's
//! contents in Details mode, and a status bar.

mod details_table;
mod folder_tree;
mod path_bar;
mod selection;
mod state;
mod status_bar;
mod toolbar;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{
    ActiveTheme as _, FocusableExt as _, GlobalState, Icon, IconName, h_resizable, resizable_panel,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, SharedString, Subscription, Task, Window,
    div, px,
};
use imangoe_core::browse::{ListOptions, list_folder};

use crate::commands::{
    self, Availability, BROWSER_CONTEXT, Exit, ExtendFirst, ExtendLast, ExtendNext, ExtendPageDown,
    ExtendPageUp, ExtendPrevious, GoBack, GoForward, GoUp, OpenSelected, OpenSettings, Refresh,
    SelectAll, SelectFirst, SelectLast, SelectNext, SelectPageDown, SelectPageUp, SelectPrevious,
    ShowShortcuts,
};
use crate::dialogs;
use crate::settings::{self, AppSettings, Settings};
use details_table::{DetailsTable, OpenRow};
use folder_tree::{FolderTree, FolderTreeEvent};
use path_bar::{PathBar, PathBarEvent};
use selection::Movement;
use state::{BrowserState, Contents, LoadRequest};

pub struct Browser {
    state: Entity<BrowserState>,
    tree: Entity<FolderTree>,
    path_bar: Entity<PathBar>,
    table: Entity<TableState<DetailsTable>>,
    menu_bar: Entity<AppMenuBar>,
    /// What the menus last showed as available, to rebuild them only when that changes.
    availability: Option<Availability>,
    /// The settings last applied, to tell what changed.
    settings: Settings,
    /// Lists the open folder; replacing it drops the previous listing's result.
    listing: Option<Task<()>>,
    /// The folder the path bar and tree were last pointed at.
    shown_location: Option<PathBuf>,
    _subscriptions: Vec<Subscription>,
}

impl Browser {
    /// Opens the browser on `start`. The settings and key bindings have to be set up first:
    /// [`AppSettings::init`] and [`commands::init`].
    pub fn new(start: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        settings::apply_theme(Some(window), cx);
        let settings = AppSettings::get(cx).clone();

        let state = cx.new(|_| BrowserState::default());
        let tree = cx.new(|cx| FolderTree::new(list_options(&settings), cx));
        let path_bar = cx.new(|cx| PathBar::new(window, cx));
        let browser = cx.weak_entity();
        let open_row: OpenRow = Rc::new(move |row, _, cx| {
            let _ = browser.update(cx, |browser, cx| browser.open_row(row, cx));
        });
        let table = cx.new(|cx| {
            TableState::new(DetailsTable::new(state.clone(), open_row), window, cx)
                .row_selectable(false)
                .col_selectable(false)
        });
        GlobalState::global_mut(cx).set_app_menus(commands::menus(&Availability::default()));
        let menu_bar = AppMenuBar::new(cx);
        let subscriptions = vec![
            // The Windows light or dark setting matters while the theme follows it.
            cx.observe_window_appearance(window, |_, window, cx| {
                settings::apply_theme(Some(window), cx);
            }),
            cx.observe_global::<AppSettings>(Self::on_settings_changed),
            cx.observe(&state, Self::on_state_changed),
            cx.subscribe_in(&tree, window, Self::on_tree_event),
            cx.subscribe_in(&path_bar, window, Self::on_path_bar_event),
        ];

        let mut browser = Self {
            state,
            tree,
            path_bar,
            table,
            menu_bar,
            availability: None,
            settings,
            listing: None,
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

    /// Gives the keyboard to the contents, so the arrow keys move the selection.
    fn focus_contents(&self, window: &mut Window, cx: &mut App) {
        let handle = self.table.read(cx).focus_handle(cx);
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

    /// Opens the entry in a row if it's a folder. Opening images comes with the viewer.
    fn open_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let folder = self
            .state
            .read(cx)
            .entries()
            .get(row)
            .filter(|entry| entry.is_folder())
            .map(|entry| entry.path.clone());
        if let Some(folder) = folder {
            self.navigate(folder, cx);
        }
    }

    fn open_selected(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.state.read(cx).focus_index() {
            self.open_row(row, cx);
        }
    }

    fn move_selection(&mut self, movement: Movement, extend: bool, cx: &mut Context<Self>) {
        // Page Up and Page Down move by a screenful of rows, less one to keep some context.
        let page = self
            .table
            .read(cx)
            .visible_range()
            .rows()
            .len()
            .saturating_sub(1);
        self.state.update(cx, |state, cx| {
            if state.move_focus(movement, page, extend).is_some() {
                cx.notify();
            }
        });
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
            self.table
                .update(cx, |table, cx| table.scroll_to_row(0, cx));
            if let Some(folder) = location {
                AppSettings::update(cx, |settings| settings.last_folder = Some(folder));
            }
        }
        if let Some(row) = state.update(cx, |state, _| state.take_reveal()) {
            self.reveal_row(row, cx);
        }
        self.update_menus(cx);
        self.table.update(cx, |_, cx| cx.notify());
        cx.notify();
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
        let FolderTreeEvent::Open(path) = event;
        self.navigate(path.clone(), cx);
        self.focus_contents(window, cx);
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
            Contents::Empty => Some(notice(None, "Choose a folder on the left.", None, cx)),
            Contents::Loading => Some(notice(None, "Loading…", None, cx)),
            Contents::Failed(message) => Some(notice(
                Some(IconName::TriangleAlert),
                "Can't open this folder",
                Some(message.clone()),
                cx,
            )),
            Contents::Loaded { entries, .. } if entries.is_empty() => {
                Some(notice(None, "No folders or images here.", None, cx))
            }
            Contents::Loaded { .. } => None,
        };
        // The table stays while a notice shows over it, so it keeps the keyboard focus.
        div()
            .relative()
            .size_full()
            .child(
                DataTable::new(&self.table)
                    .stripe(false)
                    .bordered(false)
                    .focus_ring(false),
            )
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
                        .child(
                            resizable_panel()
                                .size(px(260.))
                                .size_range(px(160.)..px(600.))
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
    use std::path::Path;

    use gpui_kit::component::table::{ColumnSort, TableDelegate as _};
    use gpui_kit::component::{GlobalState, WindowExt as _};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Bounds, Entity, Modifiers, OwnedMenuItem, TestAppContext,
        WindowBounds, WindowOptions, point, px, size,
    };
    use tempfile::TempDir;

    use super::Browser;
    use crate::commands::{self, OpenSettings, ShowShortcuts};
    use crate::settings::AppSettings;

    /// Opens a browser in a test window on `start`, with the folder listed. The settings are
    /// kept in memory, so the test never touches the real settings file.
    fn open(start: &Path, cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Browser>) {
        let start = start.to_path_buf();
        cx.update(|cx| {
            gpui_kit::init(cx);
            AppSettings::init(None, cx);
            commands::init(cx);
        });
        let opened = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1000.), px(700.)),
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Browser::new(Some(start), window, cx))
            })
            .expect("open the browser in a test window")
        });
        cx.run_until_parked();
        opened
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

    /// The text of a status bar element, read the way assistive technology reads it.
    fn label(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) -> String {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).label().unwrap_or_default().to_owned()
        })
        .expect("read the status bar")
    }

    /// Runs `act` in the window, then lets the browser finish any listing it started.
    fn act(
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
    ) {
        cx.update_window(window, |_, window, cx| act(window, cx))
            .expect("act in the window");
        cx.run_until_parked();
    }

    /// The items of the Go menu, with `(x)` around the greyed-out ones.
    fn go_menu(cx: &TestAppContext) -> Vec<String> {
        cx.read(|cx| {
            let menus = GlobalState::global(cx).app_menus();
            let go = menus
                .iter()
                .find(|menu| menu.name.as_ref() == "Go")
                .unwrap();
            go.items
                .iter()
                .filter_map(|item| match item {
                    OwnedMenuItem::Action { name, disabled, .. } if *disabled => {
                        Some(format!("({name})"))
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

    #[gpui_kit::test]
    fn browses_and_sorts_a_folder(cx: &mut TestAppContext) {
        let dir = folder();
        let (window, browser) = open(dir.path(), cx);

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
        let (window, _) = open(dir.path(), cx);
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
        assert_eq!(go_menu(cx), ["(Back)", "(Forward)", "Up"]);

        act(window, cx, |window, cx| {
            window.double_click(("row", 0_usize), cx)
        });
        assert_eq!(go_menu(cx), ["Back", "(Forward)", "Up"]);

        act(window, cx, |window, cx| window.press("alt-left", cx));
        assert_eq!(go_menu(cx), ["(Back)", "Forward", "Up"]);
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
            window.double_click(("row", 0_usize), cx)
        });

        let last_folder = cx.read(|cx| AppSettings::get(cx).last_folder.clone());

        assert_eq!(last_folder, Some(dir.path().join("Selects")));
    }
}
