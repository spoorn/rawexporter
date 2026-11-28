//! The explorer: a toolbar with the path, the folder tree, the open folder's contents in Details
//! mode, and a status bar.

mod details_table;
mod folder_tree;
mod path_bar;
mod state;
mod status_bar;
mod toolbar;

use std::path::{Path, PathBuf};

use gpui_kit::component::table::{DataTable, TableEvent, TableState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Theme, h_resizable, resizable_panel, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, KeyBinding, SharedString, Subscription, Task, Window, div, px,
};
use rawexporter_core::browse::list_folder;

use details_table::DetailsTable;
use folder_tree::{FolderTree, FolderTreeEvent};
use path_bar::{PathBar, PathBarEvent};
use state::{BrowserState, Contents, LoadRequest};

gpui_kit::actions!(browser, [OpenSelected]);

const KEY_CONTEXT: &str = "Browser";

/// Registers the browser's key bindings. Call once at start-up, after `gpui_kit::init`.
pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("enter", OpenSelected, Some(KEY_CONTEXT))]);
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
        let table = cx.new(|cx| TableState::new(DetailsTable::new(state.clone()), window, cx));
        let subscriptions = vec![
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
            }),
            cx.observe(&state, Self::on_state_changed),
            cx.subscribe_in(&tree, window, Self::on_tree_event),
            cx.subscribe_in(&path_bar, window, Self::on_path_bar_event),
            cx.subscribe_in(&table, window, Self::on_table_event),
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
        if let Some(start) = start {
            browser.navigate(start, cx);
        }
        browser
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
        if let Some(row) = self.table.read(cx).selected_row() {
            self.open_row(row, cx);
        }
    }

    fn on_state_changed(&mut self, state: Entity<BrowserState>, cx: &mut Context<Self>) {
        let location = state.read(cx).location().map(Path::to_path_buf);
        if location != self.shown_location {
            self.shown_location = location.clone();
            self.path_bar
                .update(cx, |path_bar, cx| path_bar.set_path(location.clone(), cx));
            self.tree.update(cx, |tree, cx| tree.reveal(location, cx));
            self.table.update(cx, |table, cx| {
                table.clear_selection(cx);
                table.scroll_to_row(0, cx);
            });
        }
        self.table.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn on_tree_event(
        &mut self,
        _: &Entity<FolderTree>,
        event: &FolderTreeEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let FolderTreeEvent::Open(path) = event;
        self.navigate(path.clone(), cx);
    }

    fn on_path_bar_event(
        &mut self,
        _: &Entity<PathBar>,
        event: &PathBarEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PathBarEvent::Open(path) = event;
        self.navigate(path.clone(), cx);
    }

    fn on_table_event(
        &mut self,
        _: &Entity<TableState<DetailsTable>>,
        event: &TableEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let TableEvent::DoubleClickedRow(row) = event {
            self.open_row(*row, cx);
        }
    }

    fn render_contents(&self, cx: &Context<Self>) -> AnyElement {
        match self.state.read(cx).contents() {
            Contents::Empty => notice(None, "Choose a folder on the left.", None, cx),
            Contents::Loading => notice(None, "Loading…", None, cx),
            Contents::Failed(message) => notice(
                Some(IconName::TriangleAlert),
                "Can't open this folder",
                Some(message.clone()),
                cx,
            ),
            Contents::Loaded { entries, .. } if entries.is_empty() => {
                notice(None, "No folders or images here.", None, cx)
            }
            Contents::Loaded { .. } => DataTable::new(&self.table)
                .stripe(false)
                .bordered(false)
                .into_any_element(),
        }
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
        AnyWindowHandle, AppContext as _, Bounds, Entity, TestAppContext, WindowBounds,
        WindowOptions, point, px, size,
    };

    use super::Browser;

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

    fn status(window: AnyWindowHandle, cx: &mut TestAppContext) -> String {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window
                .find("status-summary")
                .label()
                .unwrap_or_default()
                .to_owned()
        })
        .expect("read the status bar")
    }

    #[gpui_kit::test]
    fn browses_and_sorts_a_folder(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Selects")).unwrap();
        fs::write(dir.path().join("DSC00001.ARW"), "small").unwrap();
        fs::write(dir.path().join("DSC00001.HIF"), "a little larger").unwrap();
        fs::write(dir.path().join("notes.txt"), "not an image").unwrap();
        let start = dir.path().to_path_buf();

        cx.update(|cx| {
            gpui_kit::init(cx);
            super::init(cx);
        });
        let (window, browser) = cx.update(|cx| {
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

        assert_eq!(status(window, cx), "1 folder, 2 images");
        assert_eq!(
            names(&browser, cx),
            ["Selects", "DSC00001.ARW", "DSC00001.HIF"]
        );

        // Sort by size, largest first, the way the Size header's first click does.
        cx.update_window(window, |_, window, cx| {
            let table = browser.read(cx).table.clone();
            table.update(cx, |table, cx| {
                table
                    .delegate_mut()
                    .perform_sort(2, ColumnSort::Descending, window, cx);
            });
        })
        .expect("sort the table");
        cx.run_until_parked();
        assert_eq!(
            names(&browser, cx),
            ["Selects", "DSC00001.HIF", "DSC00001.ARW"]
        );

        // Open the folder in the first row, as a double-click does, then go back.
        browser.update(cx, |browser, cx| browser.open_row(0, cx));
        cx.run_until_parked();
        let location = cx.read(|cx| {
            let state = browser.read(cx).state.read(cx);
            state.location().map(Path::to_path_buf)
        });
        assert_eq!(location, Some(dir.path().join("Selects")));
        assert_eq!(status(window, cx), "0 folders, 0 images");

        browser.update(cx, |browser, cx| browser.go_back(cx));
        cx.run_until_parked();
        assert_eq!(status(window, cx), "1 folder, 2 images");
        assert_eq!(
            names(&browser, cx),
            ["Selects", "DSC00001.HIF", "DSC00001.ARW"]
        );
    }
}
