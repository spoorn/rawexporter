//! Every command, listed once with its label, its keys and its place in the menus. The key
//! bindings, the menu bar and the Keyboard Shortcuts dialog are all built from [`commands`], so
//! they always agree. Add new commands, such as file actions, here.

use gpui_kit::component::kbd::Kbd;
use gpui_kit::{Action, App, KeyBinding, Keystroke, Menu, MenuItem, OwnedMenu};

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

/// The browser's key context.
pub const BROWSER_CONTEXT: &str = "Browser";
/// The key context of the table inside the browser. The table binds the arrow, Home, End and
/// page keys to its own selection, which is off; bindings here are added after it, so they win.
pub const TABLE_CONTEXT: &str = "Browser > DataTable";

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

/// What can run right now, to grey out the menu items that can't.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Availability {
    /// The focused entry is a folder.
    pub open: bool,
    pub back: bool,
    pub forward: bool,
    pub up: bool,
    /// A folder is open.
    pub folder: bool,
    /// The open folder has entries.
    pub entries: bool,
}

pub struct Command {
    pub label: &'static str,
    /// The keys that run it. The first is the one the menus show.
    pub keys: &'static [&'static str],
    pub context: &'static str,
    /// The menu it's in, and its group there; groups are separated by a line.
    pub menu: Option<(MenuName, u8)>,
    action: fn() -> Box<dyn Action>,
    bind: fn(&'static str, Option<&'static str>) -> KeyBinding,
    available: fn(&Availability) -> bool,
}

impl Command {
    fn new<A: Action + Default>(label: &'static str) -> Self {
        Self {
            label,
            keys: &[],
            context: BROWSER_CONTEXT,
            menu: None,
            action: || Box::new(A::default()),
            bind: |keys, context| KeyBinding::new(keys, A::default(), context),
            available: |_| true,
        }
    }

    fn keys(mut self, keys: &'static [&'static str]) -> Self {
        self.keys = keys;
        self
    }

    fn in_table(mut self) -> Self {
        self.context = TABLE_CONTEXT;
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

    pub fn action(&self) -> Box<dyn Action> {
        (self.action)()
    }

    pub fn is_available(&self, availability: &Availability) -> bool {
        (self.available)(availability)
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
        Command::new::<OpenSettings>("Settings…")
            .keys(&["ctrl-,"])
            .menu(File, 1),
        Command::new::<Exit>("Exit").keys(&["alt-f4"]).menu(File, 2),
        Command::new::<SelectAll>("Select All")
            .keys(&["ctrl-a"])
            .in_table()
            .menu(Edit, 0)
            .available_when(|available| available.entries),
        Command::new::<Refresh>("Refresh")
            .keys(&["f5"])
            .menu(View, 0)
            .available_when(|available| available.folder),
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
        Command::new::<ShowShortcuts>("Keyboard Shortcuts").menu(Help, 0),
        // Moving the selection has keys but no menu items; the Edit menu mentions them.
        Command::new::<SelectPrevious>("Select previous")
            .keys(&["up"])
            .in_table(),
        Command::new::<SelectNext>("Select next")
            .keys(&["down"])
            .in_table(),
        Command::new::<SelectPageUp>("Select a page up")
            .keys(&["pageup"])
            .in_table(),
        Command::new::<SelectPageDown>("Select a page down")
            .keys(&["pagedown"])
            .in_table(),
        Command::new::<SelectFirst>("Select first")
            .keys(&["home"])
            .in_table(),
        Command::new::<SelectLast>("Select last")
            .keys(&["end"])
            .in_table(),
        Command::new::<ExtendPrevious>("Extend to previous")
            .keys(&["shift-up"])
            .in_table(),
        Command::new::<ExtendNext>("Extend to next")
            .keys(&["shift-down"])
            .in_table(),
        Command::new::<ExtendPageUp>("Extend a page up")
            .keys(&["shift-pageup"])
            .in_table(),
        Command::new::<ExtendPageDown>("Extend a page down")
            .keys(&["shift-pagedown"])
            .in_table(),
        Command::new::<ExtendFirst>("Extend to first")
            .keys(&["shift-home"])
            .in_table(),
        Command::new::<ExtendLast>("Extend to last")
            .keys(&["shift-end"])
            .in_table(),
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
    ("Open a folder", "Double-click"),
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
            command
                .keys
                .iter()
                .rev()
                .map(|keys| (command.bind)(keys, Some(command.context)))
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
                    checked: false,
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

    /// The items of a menu as text: `---` for a separator, `(x)` around a disabled item.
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
                OwnedMenuItem::Action { name, .. } => name.clone(),
                _ => "?".to_owned(),
            })
            .collect()
    }

    fn everything_available() -> Availability {
        Availability {
            open: true,
            back: true,
            forward: true,
            up: true,
            folder: true,
            entries: true,
        }
    }

    #[test]
    fn no_two_commands_share_a_key_in_the_same_context() {
        let mut seen = HashSet::new();
        for command in commands() {
            for key in command.keys {
                assert!(
                    seen.insert((command.context, *key)),
                    "{key} is bound twice in {}",
                    command.context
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
            ["Open", "---", "Settings…", "---", "Exit"]
        );
        assert_eq!(items(&menus, "Go"), ["Back", "Forward", "Up"]);
        assert_eq!(items(&menus, "Help"), ["Keyboard Shortcuts"]);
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

        let menus = menus(&availability);

        assert_eq!(items(&menus, "Go"), ["Back", "(Forward)", "(Up)"]);
        assert_eq!(items(&menus, "View"), ["Refresh"]);
        assert_eq!(items(&menus, "File")[0], "(Open)");
        assert_eq!(items(&menus, "Edit")[0], "(Select All)");
    }
}
