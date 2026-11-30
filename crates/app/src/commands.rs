//! Every command, listed once with its label, its keys and its place in the menus. The key
//! bindings, the menu bar and the Keyboard Shortcuts dialog are all built from [`commands`], so
//! they always agree. Add new commands, such as file actions, here.

use gpui_kit::component::kbd::Kbd;
use gpui_kit::{Action, App, KeyBinding, Keystroke, Menu, MenuItem, OwnedMenu};

gpui_kit::actions!(
    browser,
    [
        OpenSelected,
        /// The entry before, as Left in Thumbnails mode.
        SelectPrevious,
        /// The entry after, as Right in Thumbnails mode.
        SelectNext,
        SelectUp,
        SelectDown,
        SelectPageUp,
        SelectPageDown,
        SelectFirst,
        SelectLast,
        ExtendPrevious,
        ExtendNext,
        ExtendUp,
        ExtendDown,
        ExtendPageUp,
        ExtendPageDown,
        ExtendFirst,
        ExtendLast,
        SelectAll,
        GoBack,
        GoForward,
        GoUp,
        Refresh,
        ShowThumbnails,
        ShowDetails,
        /// Moves the photos selected into a folder for each format.
        MoveSelectedByFormat,
        /// Moves every photo of the folder into a folder for each format.
        MoveAllByFormat,
    ]
);

gpui_kit::actions!(
    viewer,
    [
        /// Back from the photo to the folder.
        ClosePhoto,
        PreviousPhoto,
        NextPhoto,
        FirstPhoto,
        LastPhoto,
        ZoomIn,
        ZoomOut,
        FitToWindow,
        /// Zooms to 100%: a photo pixel to a screen pixel.
        ActualSize,
        /// Shows the photo alone on black, filling the screen, or back in the window.
        ToggleFullScreen,
        /// Shows the photo with the folder's other photos of the same name, or alone.
        ToggleSideBySide,
        /// Asks before deleting the photo shown, or side by side, the photos of its name.
        DeletePhoto,
    ]
);

gpui_kit::actions!(
    app,
    [
        OpenSettings,
        ShowShortcuts,
        Exit,
        /// Stands behind the informational lines in the menus; they're disabled, so it's never
        /// dispatched.
        ShowHint,
    ]
);

/// The window's key context, where the commands that work everywhere are bound. The browser and
/// the viewer sit inside it side by side, never one inside the other, so neither gets the other's
/// keys: Backspace goes up a folder in the browser and does nothing in the viewer.
pub const APP_CONTEXT: &str = "Imangoe";
/// The browser's key context.
pub const BROWSER_CONTEXT: &str = "Browser";
/// The viewer's key context.
pub const VIEWER_CONTEXT: &str = "Viewer";
/// The key context of the table inside the browser. The table binds the arrow, Home, End and
/// page keys to its own selection, which is off; bindings here are added after it, so they win.
pub const TABLE_CONTEXT: &str = "Browser > DataTable";
/// The thumbnail grid's own key context.
pub const GRID_KEY_CONTEXT: &str = "ThumbnailGrid";
/// The key context of the thumbnail grid inside the browser.
pub const GRID_CONTEXT: &str = "Browser > ThumbnailGrid";
/// Where the selection keys work: in either view of the folder.
const CONTENTS: &[&str] = &[TABLE_CONTEXT, GRID_CONTEXT];

/// The menus in the menu bar, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuName {
    File,
    Edit,
    View,
    Go,
    Help,
}

impl MenuName {
    pub const ALL: [Self; 5] = [Self::File, Self::Edit, Self::View, Self::Go, Self::Help];

    pub fn title(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::View => "View",
            Self::Go => "Go",
            Self::Help => "Help",
        }
    }
}

/// What can run right now, to grey out the menu items that can't, and which view is on, for the
/// View menu's check mark. While a photo is open, the browser's commands wait for it to close.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Availability {
    /// There's a focused entry, a folder or a photo, to open.
    pub open: bool,
    pub back: bool,
    pub forward: bool,
    pub up: bool,
    /// A folder is open.
    pub folder: bool,
    /// The open folder has entries.
    pub entries: bool,
    /// The open folder lists a photo, to move by format.
    pub photos: bool,
    /// A photo is selected, to move by format.
    pub selected_photos: bool,
    /// The folder shows as thumbnails rather than details.
    pub thumbnails: bool,
    /// A photo is open in the viewer.
    pub viewing: bool,
    /// The photos the viewer can step to.
    pub previous_photo: bool,
    pub next_photo: bool,
    pub first_photo: bool,
    pub last_photo: bool,
    /// The viewer can zoom in further, or out towards Fit.
    pub zoom_in: bool,
    pub zoom_out: bool,
    /// The photo is fitted to the window, or shown at 100%, for the View menu's check marks.
    pub fitted: bool,
    pub actual_size: bool,
    /// The photo is shown with the others of its name.
    pub side_by_side: bool,
    /// The photos shown can be deleted: they're in the folder, and no delete is under way.
    pub delete: bool,
}

pub struct Command {
    pub label: &'static str,
    /// The keys that run it. The first is the one the menus show.
    pub keys: &'static [&'static str],
    /// Where the keys work.
    pub contexts: &'static [&'static str],
    /// The menu it's in, and its group there; groups are separated by a line.
    pub menu: Option<(MenuName, u8)>,
    action: fn() -> Box<dyn Action>,
    bind: fn(&'static str, Option<&'static str>) -> KeyBinding,
    available: fn(&Availability) -> bool,
    checked: fn(&Availability) -> bool,
}

impl Command {
    fn new<A: Action + Default>(label: &'static str) -> Self {
        Self {
            label,
            keys: &[],
            contexts: &[BROWSER_CONTEXT],
            menu: None,
            action: || Box::new(A::default()),
            bind: |keys, context| KeyBinding::new(keys, A::default(), context),
            available: |_| true,
            checked: |_| false,
        }
    }

    fn keys(mut self, keys: &'static [&'static str]) -> Self {
        self.keys = keys;
        self
    }

    /// The keys work in either view of the folder, Details or Thumbnails.
    fn in_contents(mut self) -> Self {
        self.contexts = CONTENTS;
        self
    }

    /// The keys work in Thumbnails mode only.
    fn in_grid(mut self) -> Self {
        self.contexts = &[GRID_CONTEXT];
        self
    }

    /// The keys work while a photo is open.
    fn in_viewer(mut self) -> Self {
        self.contexts = &[VIEWER_CONTEXT];
        self
    }

    /// The keys work everywhere in the window.
    fn in_app(mut self) -> Self {
        self.contexts = &[APP_CONTEXT];
        self
    }

    fn menu(mut self, menu: MenuName, group: u8) -> Self {
        self.menu = Some((menu, group));
        self
    }

    fn available_when(mut self, available: fn(&Availability) -> bool) -> Self {
        self.available = available;
        self
    }

    /// The menu item has a check mark when `checked` says so.
    fn checked_when(mut self, checked: fn(&Availability) -> bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn action(&self) -> Box<dyn Action> {
        (self.action)()
    }

    pub fn is_available(&self, availability: &Availability) -> bool {
        (self.available)(availability)
    }

    pub fn is_checked(&self, availability: &Availability) -> bool {
        (self.checked)(availability)
    }
}

/// Every command, in menu order.
pub fn commands() -> Vec<Command> {
    use MenuName::{Edit, File, Go, Help, View};
    vec![
        Command::new::<OpenSelected>("Open")
            .keys(&["enter"])
            .menu(File, 0)
            .available_when(|available| available.open),
        Command::new::<ClosePhoto>("Close Photo")
            .keys(&["escape"])
            .in_viewer()
            .menu(File, 0)
            .available_when(|available| available.viewing),
        // The selection gets the plain key, as actions go to it; Shift widens it to the folder.
        // Windows types Ctrl+M as a carriage return, which GPUI drops: it's no Enter.
        Command::new::<MoveSelectedByFormat>("Move Selected Photos by Format…")
            .keys(&["ctrl-m"])
            .menu(File, 1)
            .available_when(|available| available.selected_photos),
        Command::new::<MoveAllByFormat>("Move All Photos by Format…")
            .keys(&["ctrl-shift-m"])
            .menu(File, 1)
            .available_when(|available| available.photos),
        // Shift+Delete, which deletes for good in Explorer, stays unbound: photos go to the Recycle
        // Bin wherever there's one.
        Command::new::<DeletePhoto>("Delete…")
            .keys(&["delete"])
            .in_viewer()
            .menu(File, 1)
            .available_when(|available| available.delete),
        Command::new::<OpenSettings>("Settings…")
            .keys(&["ctrl-,"])
            .in_app()
            .menu(File, 2),
        Command::new::<Exit>("Exit")
            .keys(&["alt-f4"])
            .in_app()
            .menu(File, 3),
        Command::new::<SelectAll>("Select All")
            .keys(&["ctrl-a"])
            .in_contents()
            .menu(Edit, 0)
            .available_when(|available| available.entries),
        // Not Explorer's Ctrl+Shift+2 and Ctrl+Shift+6: GPUI on Windows reads Shift with a digit as
        // the character it types, such as `@`, which depends on the keyboard layout.
        Command::new::<ShowThumbnails>("Thumbnails")
            .keys(&["ctrl-1"])
            .menu(View, 0)
            .available_when(|available| !available.viewing)
            .checked_when(|available| available.thumbnails),
        Command::new::<ShowDetails>("Details")
            .keys(&["ctrl-2"])
            .menu(View, 0)
            .available_when(|available| !available.viewing)
            .checked_when(|available| !available.thumbnails),
        Command::new::<Refresh>("Refresh")
            .keys(&["f5"])
            .menu(View, 1)
            .available_when(|available| available.folder),
        // Zooming. Besides the keys Windows apps use, `+` and `-` alone, the numeric keypad's
        // included, as photo viewers do; the viewer has no text to type into.
        Command::new::<ZoomIn>("Zoom In")
            .keys(&["ctrl-=", "ctrl-+", "=", "+"])
            .in_viewer()
            .menu(View, 2)
            .available_when(|available| available.zoom_in),
        Command::new::<ZoomOut>("Zoom Out")
            .keys(&["ctrl--", "-"])
            .in_viewer()
            .menu(View, 2)
            .available_when(|available| available.zoom_out),
        Command::new::<FitToWindow>("Fit to Window")
            .keys(&["ctrl-0"])
            .in_viewer()
            .menu(View, 2)
            .available_when(|available| available.viewing)
            .checked_when(|available| available.fitted),
        // Not Ctrl+1, though the browser's Ctrl+1 can't reach the viewer: one key, one meaning.
        Command::new::<ActualSize>("100%")
            .keys(&["ctrl-alt-0"])
            .in_viewer()
            .menu(View, 2)
            .available_when(|available| available.viewing)
            .checked_when(|available| available.actual_size),
        Command::new::<ToggleSideBySide>("Formats Side by Side")
            .keys(&["s"])
            .in_viewer()
            .menu(View, 3)
            .available_when(|available| available.viewing)
            .checked_when(|available| available.side_by_side),
        // The menu bar hides in full screen, so the item never needs a check mark.
        Command::new::<ToggleFullScreen>("Full Screen")
            .keys(&["f11"])
            .in_viewer()
            .menu(View, 3)
            .available_when(|available| available.viewing),
        Command::new::<GoBack>("Back")
            .keys(&["alt-left"])
            .menu(Go, 0)
            .available_when(|available| available.back),
        Command::new::<GoForward>("Forward")
            .keys(&["alt-right"])
            .menu(Go, 0)
            .available_when(|available| available.forward),
        Command::new::<GoUp>("Up")
            .keys(&["alt-up", "backspace"])
            .menu(Go, 0)
            .available_when(|available| available.up),
        // Stepping through the folder's photos, in the browser's order. The keys are the ones that
        // move the selection in the browser, so Left and Right go through the photos either way.
        Command::new::<PreviousPhoto>("Previous Photo")
            .keys(&["left", "pageup"])
            .in_viewer()
            .menu(Go, 1)
            .available_when(|available| available.previous_photo),
        Command::new::<NextPhoto>("Next Photo")
            .keys(&["right", "pagedown"])
            .in_viewer()
            .menu(Go, 1)
            .available_when(|available| available.next_photo),
        Command::new::<FirstPhoto>("First Photo")
            .keys(&["home"])
            .in_viewer()
            .menu(Go, 1)
            .available_when(|available| available.first_photo),
        Command::new::<LastPhoto>("Last Photo")
            .keys(&["end"])
            .in_viewer()
            .menu(Go, 1)
            .available_when(|available| available.last_photo),
        Command::new::<ShowShortcuts>("Keyboard Shortcuts")
            .in_app()
            .menu(Help, 0),
        // Moving the selection has keys but no menu items; the Edit menu mentions them. Left and
        // Right only move it in Thumbnails mode, where entries sit side by side.
        Command::new::<SelectPrevious>("Select previous")
            .keys(&["left"])
            .in_grid(),
        Command::new::<SelectNext>("Select next")
            .keys(&["right"])
            .in_grid(),
        Command::new::<SelectUp>("Select up")
            .keys(&["up"])
            .in_contents(),
        Command::new::<SelectDown>("Select down")
            .keys(&["down"])
            .in_contents(),
        Command::new::<SelectPageUp>("Select a page up")
            .keys(&["pageup"])
            .in_contents(),
        Command::new::<SelectPageDown>("Select a page down")
            .keys(&["pagedown"])
            .in_contents(),
        Command::new::<SelectFirst>("Select first")
            .keys(&["home"])
            .in_contents(),
        Command::new::<SelectLast>("Select last")
            .keys(&["end"])
            .in_contents(),
        Command::new::<ExtendPrevious>("Extend to previous")
            .keys(&["shift-left"])
            .in_grid(),
        Command::new::<ExtendNext>("Extend to next")
            .keys(&["shift-right"])
            .in_grid(),
        Command::new::<ExtendUp>("Extend up")
            .keys(&["shift-up"])
            .in_contents(),
        Command::new::<ExtendDown>("Extend down")
            .keys(&["shift-down"])
            .in_contents(),
        Command::new::<ExtendPageUp>("Extend a page up")
            .keys(&["shift-pageup"])
            .in_contents(),
        Command::new::<ExtendPageDown>("Extend a page down")
            .keys(&["shift-pagedown"])
            .in_contents(),
        Command::new::<ExtendFirst>("Extend to first")
            .keys(&["shift-home"])
            .in_contents(),
        Command::new::<ExtendLast>("Extend to last")
            .keys(&["shift-end"])
            .in_contents(),
    ]
}

/// How the selection is moved and extended, which the Edit menu and the Keyboard Shortcuts
/// dialog spell out instead of listing every key: what it does, and how.
pub const SELECTION_HINTS: [(&str, &str); 4] = [
    (
        "Move the selection",
        "Arrow keys, Page Up, Page Down, Home, End",
    ),
    (
        "Extend the selection",
        "Shift with those keys, or Shift+click",
    ),
    ("Add or remove an item", "Ctrl+click"),
    ("Open a folder or photo", "Double-click"),
];

/// Binds every command's keys. Call once at start-up, after `gpui_kit::init`, so that these
/// bindings take precedence over the components' own.
pub fn init(cx: &mut App) {
    let commands = commands();
    // At equal depth the binding added last wins, and the menus show the winner. Adding each
    // command's keys in reverse makes its first key the one shown.
    let bindings: Vec<KeyBinding> = commands
        .iter()
        .flat_map(|command| {
            command.contexts.iter().flat_map(move |&context| {
                command
                    .keys
                    .iter()
                    .rev()
                    .map(move |keys| (command.bind)(keys, Some(context)))
            })
        })
        .collect();
    cx.bind_keys(bindings);
}

/// A command's label with its first key, such as `Back (Alt+Left)`, for a tooltip.
pub fn tooltip(label: &'static str) -> String {
    let key = commands()
        .into_iter()
        .find(|command| command.label == label)
        .and_then(|command| command.keys.first().copied())
        .and_then(|key| Keystroke::parse(key).ok());
    match key {
        Some(key) => format!("{label} ({})", Kbd::format(&key)),
        None => label.to_owned(),
    }
}

/// The menu bar, with the commands that can't run right now greyed out.
pub fn menus(availability: &Availability) -> Vec<OwnedMenu> {
    let commands = commands();
    MenuName::ALL
        .iter()
        .map(|&name| {
            let mut items = Vec::new();
            let mut last_group = None;
            for command in &commands {
                let Some((menu, group)) = command.menu else {
                    continue;
                };
                if menu != name {
                    continue;
                }
                if last_group.is_some_and(|last| last != group) {
                    items.push(MenuItem::separator());
                }
                last_group = Some(group);
                items.push(MenuItem::Action {
                    name: command.label.into(),
                    action: command.action(),
                    os_action: None,
                    checked: command.is_checked(availability),
                    disabled: !command.is_available(availability),
                });
            }
            if name == MenuName::Edit {
                items.push(MenuItem::separator());
                items.extend(SELECTION_HINTS.iter().map(|(what, how)| MenuItem::Action {
                    name: format!("{what}: {how}").into(),
                    action: Box::new(ShowHint),
                    os_action: None,
                    checked: false,
                    disabled: true,
                }));
            }
            Menu {
                name: name.title().into(),
                items,
                disabled: false,
            }
            .owned()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui_kit::OwnedMenuItem;

    use super::*;

    /// The items of a menu as text: `---` for a separator, `(x)` around a disabled item and a
    /// `✓ ` before a checked one.
    fn items(menus: &[OwnedMenu], name: &str) -> Vec<String> {
        let menu = menus
            .iter()
            .find(|menu| menu.name.as_ref() == name)
            .unwrap_or_else(|| panic!("no {name} menu"));
        menu.items
            .iter()
            .map(|item| match item {
                OwnedMenuItem::Separator => "---".to_owned(),
                OwnedMenuItem::Action { name, disabled, .. } if *disabled => format!("({name})"),
                OwnedMenuItem::Action { name, checked, .. } if *checked => format!("✓ {name}"),
                OwnedMenuItem::Action { name, .. } => name.clone(),
                _ => "?".to_owned(),
            })
            .collect()
    }

    /// Browsing a folder where everything the browser does can run.
    fn everything_available() -> Availability {
        Availability {
            open: true,
            back: true,
            forward: true,
            up: true,
            folder: true,
            entries: true,
            photos: true,
            selected_photos: true,
            thumbnails: true,
            ..Availability::default()
        }
    }

    /// Viewing a photo in the middle of the folder, fitted to the window, as the browser
    /// describes it then.
    fn viewing() -> Availability {
        Availability {
            thumbnails: true,
            viewing: true,
            previous_photo: true,
            next_photo: true,
            first_photo: true,
            last_photo: true,
            zoom_in: true,
            fitted: true,
            delete: true,
            ..Availability::default()
        }
    }

    #[test]
    fn no_two_commands_share_a_key_in_the_same_context() {
        let mut seen = HashSet::new();
        for command in commands() {
            for (key, context) in command
                .keys
                .iter()
                .flat_map(|key| command.contexts.iter().map(move |context| (key, context)))
            {
                assert!(
                    seen.insert((context, key)),
                    "{key} is bound twice in {context}"
                );
            }
        }
    }

    #[test]
    fn builds_the_menus_from_the_table() {
        let menus = menus(&everything_available());

        let names: Vec<&str> = menus.iter().map(|menu| menu.name.as_ref()).collect();
        assert_eq!(names, ["File", "Edit", "View", "Go", "Help"]);
        assert_eq!(
            items(&menus, "File"),
            [
                "Open",
                "(Close Photo)",
                "---",
                "Move Selected Photos by Format…",
                "Move All Photos by Format…",
                "(Delete…)",
                "---",
                "Settings…",
                "---",
                "Exit"
            ]
        );
        assert_eq!(
            items(&menus, "View"),
            [
                "✓ Thumbnails",
                "Details",
                "---",
                "Refresh",
                "---",
                "(Zoom In)",
                "(Zoom Out)",
                "(Fit to Window)",
                "(100%)",
                "---",
                "(Formats Side by Side)",
                "(Full Screen)"
            ]
        );
        assert_eq!(
            items(&menus, "Go"),
            [
                "Back",
                "Forward",
                "Up",
                "---",
                "(Previous Photo)",
                "(Next Photo)",
                "(First Photo)",
                "(Last Photo)"
            ]
        );
        assert_eq!(items(&menus, "Help"), ["Keyboard Shortcuts"]);
    }

    #[test]
    fn while_a_photo_is_open_only_the_viewer_and_the_app_commands_run() {
        let menus = menus(&viewing());

        assert_eq!(
            items(&menus, "File"),
            [
                "(Open)",
                "Close Photo",
                "---",
                "(Move Selected Photos by Format…)",
                "(Move All Photos by Format…)",
                "Delete…",
                "---",
                "Settings…",
                "---",
                "Exit"
            ]
        );
        assert_eq!(items(&menus, "Edit")[0], "(Select All)");
        assert_eq!(
            items(&menus, "View"),
            [
                "(Thumbnails)",
                "(Details)",
                "---",
                "(Refresh)",
                "---",
                "Zoom In",
                "(Zoom Out)",
                "✓ Fit to Window",
                "100%",
                "---",
                "Formats Side by Side",
                "Full Screen"
            ]
        );
        // Zoomed in to 100%, with the other formats of the photo side by side.
        let actual_size = Availability {
            zoom_out: true,
            fitted: false,
            actual_size: true,
            side_by_side: true,
            ..viewing()
        };
        let view = items(&super::menus(&actual_size), "View");
        assert_eq!(
            view[5..9],
            ["Zoom In", "Zoom Out", "Fit to Window", "✓ 100%"]
        );
        assert_eq!(view[10], "✓ Formats Side by Side");
        assert_eq!(
            items(&menus, "Go"),
            [
                "(Back)",
                "(Forward)",
                "(Up)",
                "---",
                "Previous Photo",
                "Next Photo",
                "First Photo",
                "Last Photo"
            ]
        );
        assert_eq!(items(&menus, "Help"), ["Keyboard Shortcuts"]);
    }

    #[test]
    fn checks_the_mode_that_is_on() {
        let details = Availability {
            thumbnails: false,
            ..everything_available()
        };

        assert_eq!(
            items(&menus(&details), "View")[..2],
            ["Thumbnails", "✓ Details"]
        );
    }

    /// The key contexts where `key` runs a command, in alphabetical order.
    fn contexts_of(key: &str) -> Vec<&'static str> {
        let mut contexts: Vec<&str> = commands()
            .into_iter()
            .filter(|command| command.keys.contains(&key))
            .flat_map(|command| command.contexts.iter().copied())
            .collect();
        contexts.sort_unstable();
        contexts
    }

    #[test]
    fn the_selection_keys_work_in_both_views_and_left_and_right_in_the_grid() {
        assert_eq!(contexts_of("down"), [TABLE_CONTEXT, GRID_CONTEXT]);
        assert_eq!(contexts_of("ctrl-a"), [TABLE_CONTEXT, GRID_CONTEXT]);
        assert_eq!(contexts_of("right"), [GRID_CONTEXT, VIEWER_CONTEXT]);
        assert_eq!(contexts_of("shift-left"), [GRID_CONTEXT]);
        assert_eq!(
            contexts_of("home"),
            [TABLE_CONTEXT, GRID_CONTEXT, VIEWER_CONTEXT]
        );
    }

    #[test]
    fn the_viewer_gets_its_own_keys_and_the_app_wide_ones_only() {
        assert_eq!(contexts_of("escape"), [VIEWER_CONTEXT]);
        assert_eq!(
            contexts_of("pagedown"),
            [TABLE_CONTEXT, GRID_CONTEXT, VIEWER_CONTEXT]
        );
        // Up a folder, and opening, are the browser's alone.
        assert_eq!(contexts_of("backspace"), [BROWSER_CONTEXT]);
        assert_eq!(contexts_of("enter"), [BROWSER_CONTEXT]);
        assert_eq!(contexts_of("ctrl-,"), [APP_CONTEXT]);
        assert_eq!(contexts_of("alt-f4"), [APP_CONTEXT]);
        // Zooming is the viewer's, and so is showing a photo's formats side by side.
        assert_eq!(contexts_of("ctrl-0"), [VIEWER_CONTEXT]);
        assert_eq!(contexts_of("-"), [VIEWER_CONTEXT]);
        assert_eq!(contexts_of("s"), [VIEWER_CONTEXT]);
        // Deleting too, for now: the browser can't delete its selection yet.
        assert_eq!(contexts_of("delete"), [VIEWER_CONTEXT]);
        assert!(contexts_of("shift-delete").is_empty());
        // Moving by format is the browser's, with the folder shown.
        assert_eq!(contexts_of("ctrl-m"), [BROWSER_CONTEXT]);
        assert_eq!(contexts_of("ctrl-shift-m"), [BROWSER_CONTEXT]);
    }

    #[test]
    fn every_key_is_one_gpui_reads() {
        for command in commands() {
            for key in command.keys {
                assert!(Keystroke::parse(key).is_ok(), "{}: {key}", command.label);
            }
        }
    }

    #[test]
    fn the_edit_menu_explains_the_selection_keys() {
        let edit = items(&menus(&everything_available()), "Edit");

        assert_eq!(edit[..2], ["Select All", "---"]);
        assert_eq!(
            edit[2],
            "(Move the selection: Arrow keys, Page Up, Page Down, Home, End)"
        );
        assert_eq!(edit.len(), 2 + SELECTION_HINTS.len());
    }

    #[test]
    fn greys_out_what_cannot_run() {
        let availability = Availability {
            back: true,
            folder: true,
            ..Availability::default()
        };

        let shown = menus(&availability);

        assert_eq!(items(&shown, "Go")[..3], ["Back", "(Forward)", "(Up)"]);
        assert_eq!(items(&shown, "View")[3], "Refresh");
        assert_eq!(items(&shown, "File")[0], "(Open)");
        assert_eq!(items(&shown, "Edit")[0], "(Select All)");
        // No photos to move, or none selected.
        assert_eq!(
            items(&shown, "File")[3..5],
            [
                "(Move Selected Photos by Format…)",
                "(Move All Photos by Format…)"
            ]
        );
        let unselected = Availability {
            photos: true,
            ..availability
        };
        assert_eq!(
            items(&menus(&unselected), "File")[3..5],
            [
                "(Move Selected Photos by Format…)",
                "Move All Photos by Format…"
            ]
        );

        // Viewing the first photo: nothing comes before it.
        let first = Availability {
            previous_photo: false,
            first_photo: false,
            ..viewing()
        };
        assert_eq!(
            items(&menus(&first), "Go")[4..],
            [
                "(Previous Photo)",
                "Next Photo",
                "(First Photo)",
                "Last Photo"
            ]
        );
    }
}
