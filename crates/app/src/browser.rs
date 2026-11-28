//! The explorer: a toolbar with the path, the folder tree, the open folder's contents in Details
//! mode, and a status bar.

mod details_table;
mod folder_tree;
mod path_bar;
mod selection;
mod state;
mod status_bar;
mod toolbar;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{
    ActiveTheme as _, FocusableExt as _, Icon, IconName, Theme, h_resizable, resizable_panel,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, KeyBinding, SharedString, Subscription, Task,
    Window, div, px,
};
use rawexporter_core::browse::list_folder;

use details_table::{DetailsTable, OpenRow};
use folder_tree::{FolderTree, FolderTreeEvent};
use path_bar::{PathBar, PathBarEvent};
use selection::Movement;
use state::{BrowserState, Contents, LoadRequest};

gpui_kit::actions!(
    browser,
    [
        OpenSelected,
        SelectPrevious,
        SelectNext,
        SelectPageUp,
        SelectPageDown,
        SelectFirst,
        SelectLast,
        ExtendPrevious,
        ExtendNext,
        ExtendPageUp,
        ExtendPageDown,
        ExtendFirst,
        ExtendLast,
        SelectAll,
        GoBack,
        GoForward,
        GoUp,
        Refresh,
    ]
);

const KEY_CONTEXT: &str = "Browser";
/// The table binds the arrow, Home, End and page keys to its own selection, which is off. Binding
/// ours to the same context after it makes ours win.
const TABLE_KEY_CONTEXT: &str = "Browser > DataTable";

/// Registers the browser's key bindings. Call once at start-up, after `gpui_kit::init`.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", OpenSelected, Some(KEY_CONTEXT)),
        KeyBinding::new("backspace", GoUp, Some(KEY_CONTEXT)),
        KeyBinding::new("alt-up", GoUp, Some(KEY_CONTEXT)),
        KeyBinding::new("alt-left", GoBack, Some(KEY_CONTEXT)),
        KeyBinding::new("alt-right", GoForward, Some(KEY_CONTEXT)),
        KeyBinding::new("f5", Refresh, Some(KEY_CONTEXT)),
        KeyBinding::new("up", SelectPrevious, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("pageup", SelectPageUp, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("pagedown", SelectPageDown, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("home", SelectFirst, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("end", SelectLast, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("shift-up", ExtendPrevious, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("shift-down", ExtendNext, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("shift-pageup", ExtendPageUp, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("shift-pagedown", ExtendPageDown, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("shift-home", ExtendFirst, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("shift-end", ExtendLast, Some(TABLE_KEY_CONTEXT)),
        KeyBinding::new("ctrl-a", SelectAll, Some(TABLE_KEY_CONTEXT)),
    ]);
}

/// The folder to open at start-up: the user's Pictures folder, or else their home folder.
pub fn start_folder() -> Option<PathBuf> {
    dirs::picture_dir()
        .filter(|path| path.is_dir())
        .or_else(dirs::home_dir)
}

pub struct Browser {
    state: Entity<BrowserState>,
    tree: Entity<FolderTree>,
    path_bar: Entity<PathBar>,
    table: Entity<TableState<DetailsTable>>,
    /// Lists the open folder; replacing it drops the previous listing's result.
    listing: Option<Task<()>>,
    /// The folder the path bar and tree were last pointed at.
    shown_location: Option<PathBuf>,
    _subscriptions: Vec<Subscription>,
}

impl Browser {
    pub fn new(start: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Follow the Windows light or dark setting, now and whenever it changes.
        Theme::sync_system_appearance(Some(window), cx);

        let state = cx.new(|_| BrowserState::default());
        let tree = cx.new(FolderTree::new);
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
        let subscriptions = vec![
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
            }),
            cx.observe(&state, Self::on_state_changed),
            cx.subscribe_in(&tree, window, Self::on_tree_event),
            cx.subscribe_in(&path_bar, window, Self::on_path_bar_event),
        ];

        let mut browser = Self {
            state,
            tree,
            path_bar,
            table,
            listing: None,
            shown_location: None,
            _subscriptions: subscriptions,
        };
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
        let listing =
            cx.background_spawn(
                async move { list_folder(&path).map_err(|error| format!("{error:#}")) },
            );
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

    fn on_state_changed(&mut self, state: Entity<BrowserState>, cx: &mut Context<Self>) {
        let location = state.read(cx).location().map(Path::to_path_buf);
        if location != self.shown_location {
            self.shown_location = location.clone();
            self.path_bar
                .update(cx, |path_bar, cx| path_bar.set_path(location.clone(), cx));
            self.tree.update(cx, |tree, cx| tree.reveal(location, cx));
            self.table
                .update(cx, |table, cx| table.scroll_to_row(0, cx));
        }
        if let Some(row) = state.update(cx, |state, _| state.take_reveal()) {
            self.reveal_row(row, cx);
        }
        self.table.update(cx, |_, cx| cx.notify());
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
            .key_context(KEY_CONTEXT)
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
            .size_full()
            .bg(background)
            .text_color(foreground)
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
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Bounds, Entity, Modifiers, TestAppContext, WindowBounds,
        WindowOptions, point, px, size,
    };
    use tempfile::TempDir;

    use super::Browser;

    /// Opens a browser in a test window on `start`, with the folder listed.
    fn open(start: &Path, cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Browser>) {
        let start = start.to_path_buf();
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::init(cx);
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
            window.double_click(("row", 0_usize), cx)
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
}
