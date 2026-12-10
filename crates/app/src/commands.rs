//! Every command, listed once with its label, its keys and its place in the menus. The key
//! bindings, the menu bar, the right-click menus and the Keyboard Shortcuts dialog are all built
//! from [`commands`], so they always agree. Add new commands, such as file actions, here.

use std::collections::HashMap;
use std::sync::LazyLock;

use gpui_kit::component::kbd::Kbd;
use gpui_kit::{Action, App, KeyBinding, Keystroke, Menu, MenuItem, OwnedMenu, SharedString};
use imangoe_core::browse::{SortDirection, SortKey, SortOrder};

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
        /// Fits the thumbnails into 3:2 tiles, the camera's shape.
        ThreeByTwoThumbnails,
        /// Fits the thumbnails into square tiles, as Explorer does.
        SquareThumbnails,
        SortByName,
        SortByModified,
        SortBySize,
        SortByType,
        SortAscending,
        SortDescending,
        /// Moves the photos selected into a folder for each format.
        MoveSelectedByFormat,
        /// Moves every photo of the folder into a folder for each format.
        MoveAllByFormat,
    ]
);

gpui_kit::actions!(
    file,
    [
        /// Takes back the last change a file command made to the files, as its menu item names
        /// it, such as `Undo Move`.
        Undo,
        /// Does again what Undo took back.
        Redo,
        /// Puts what's selected on the clipboard as files, as Explorer's Copy does, to paste in
        /// Explorer, a chat or the app. One photo goes with a picture of it too, for Paint and
        /// editors, made only once one asks.
        CopyFiles,
        /// As Copy, marked to move: a paste moves the files.
        CutFiles,
        /// Copies the photos on the clipboard into the open folder, or moves them once they were
        /// cut.
        PasteFiles,
        /// Puts a JPEG of each photo selected, or of the one shown, on the clipboard as files,
        /// for sharing: the camera's own JPEG of an ARW, one made of a HIF.
        CopyAsJpeg,
        /// Puts the paths of what's selected on the clipboard, or with nothing selected, the
        /// open folder's.
        CopyPath,
        /// Asks for a new name for what's selected, or for the photo shown.
        Rename,
        /// Moves the photos selected, or those shown, into a folder chosen in a dialog.
        MoveTo,
        /// Copies the photos selected, or those shown, into a folder chosen in a dialog.
        CopyTo,
        /// Asks before deleting every photo of the folder.
        DeleteAllPhotos,
        /// Opens Explorer with what's selected selected, or on the open folder.
        ShowInExplorer,
        /// Opens Windows' Properties window for what's selected, or for the open folder.
        ShowProperties,
        /// Shows what the photo's file and metadata say about it.
        ShowPhotoDetails,
        /// Asks for a name, and makes a folder of that name in the open folder.
        NewFolder,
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
        /// Shows the photo with the folder's other photos of the same name, or alone again,
        /// stepping as it did before.
        ToggleSideBySide,
        /// With the photo shown alone, steps from one name to the next, as side by side does,
        /// showing the format open, or steps photo by photo again.
        ToggleStepByShot,
        /// Steps photo by photo, each photo shown alone.
        StepByPhoto,
        /// Stepping by shot, shows the photo of the shot before the one shown in its place,
        /// going round.
        PreviousFormat,
        /// Stepping by shot, shows the photo of the shot after the one shown in its place, going
        /// round.
        NextFormat,
        /// Asks before deleting the photos selected, or in the viewer, the photo shown, or side
        /// by side, the photos of its name.
        DeletePhoto,
        /// Opens the edit panel beside the photo, to edit it alone, or closes it, as Done Editing
        /// does; while the whole shot is edited, edits the photo alone.
        EditPhoto,
        /// Opens the edit panel to edit every format of the photo's name with one edit, side by
        /// side, or closes it; while the photo is edited alone, edits the whole shot.
        EditWholeShot,
        /// Closes the edit panel, asking first about an edit that hasn't been saved.
        DoneEditing,
        /// Shows the photo as it is in place of the edit, or the edit again.
        ShowOriginal,
        /// Shows the looks under the photo while editing, or folds them to their bar, giving the
        /// photo the room.
        ShowLooks,
        /// Puts every setting of the edit back where it changes nothing.
        ResetEdit,
        /// Saves the edit as a new JPEG, in a folder and under a name asked for.
        SaveAsJpeg,
        /// Saves the edit as one of My looks, under a name asked for, to use on other photos.
        SaveAsLook,
        /// Opens the crop tool over the photo, opening the edit panel first if it isn't, or while
        /// it's open, applies the crop.
        CropPhoto,
        /// Turns what the photo shows a quarter anticlockwise, its crop with it.
        RotateLeft,
        /// Turns what the photo shows a quarter clockwise, its crop with it.
        RotateRight,
        /// Mirrors what the photo shows left to right, its crop with it.
        FlipHorizontal,
        /// Mirrors what the photo shows top to bottom, its crop with it.
        FlipVertical,
        /// Closes the crop tool, keeping the crop as a step of the edit.
        ApplyCrop,
        /// Closes the crop tool, taking back what was done in it.
        CancelCrop,
        /// Makes the crop taller than wide if it's wider, or the other way round.
        SwapCropOrientation,
        /// Uncrops the photo, keeping how it's turned and mirrored.
        FullPhoto,
        /// Turns the photo upright and uncrops it.
        ResetCrop,
        /// Opens the Lasso over the photo, opening the edit panel first if it isn't, or closes
        /// it while it's open.
        UseLasso,
        /// Fills the part of the photo selected from around it, taking out what's there.
        RemoveSelection,
        /// Blurs the part of the photo selected.
        BlurSelection,
        /// Makes the part of the photo selected blocks of one color each.
        PixelateSelection,
        /// Gives the part of the photo selected Light & Color of its own.
        AdjustSelection,
        /// Drops the selection, or with none, closes the retouch tool.
        DropSelection,
        /// Opens the Brush over the photo, opening the edit panel first if it isn't, or closes
        /// it while it's open.
        UseBrush,
        /// Opens the Wand over the photo, opening the edit panel first if it isn't, or closes it
        /// while it's open.
        UseWand,
        /// Opens Heal over the photo, opening the edit panel first if it isn't, or closes it
        /// while it's open.
        UseHeal,
        /// Makes the brush smaller.
        SmallerBrush,
        /// Makes the brush larger.
        LargerBrush,
    ]
);

gpui_kit::actions!(
    app,
    [
        OpenSettings,
        ShowShortcuts,
        /// Asks Windows to pin the app to the taskbar, which asks the user first.
        PinToTaskbar,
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
/// The key context of edit mode, which the viewer adds to its own while the edit panel is open.
/// Its keys are bound after the viewer's, so where both bind a key, as Esc, edit mode's wins.
pub const EDIT_CONTEXT: &str = "Editing";
/// The viewer's key context while editing: both the viewer's and edit mode's.
pub const VIEWER_EDITING_CONTEXT: &str = "Viewer Editing";
/// The key context of the crop tool, which the viewer adds to edit mode's while the tool is open.
/// Its keys are bound after edit mode's, so Esc cancels the crop rather than leaving edit mode.
pub const CROP_CONTEXT: &str = "Cropping";
/// The viewer's key context while the crop tool is open: the viewer's, edit mode's and the
/// tool's.
pub const VIEWER_CROPPING_CONTEXT: &str = "Viewer Editing Cropping";
/// The key context of the retouch tools, which the viewer adds to edit mode's while one is open.
/// Its keys are bound after edit mode's, so Esc drops the selection rather than leaving edit
/// mode.
pub const RETOUCH_CONTEXT: &str = "Retouching";
/// The viewer's key context while a retouch tool is open: the viewer's, edit mode's and the
/// tool's.
pub const VIEWER_RETOUCHING_CONTEXT: &str = "Viewer Editing Retouching";
/// The key context of the table inside the browser. The table binds the arrow, Home, End and
/// page keys to its own selection, which is off; bindings here are added after it, so they win.
pub const TABLE_CONTEXT: &str = "Browser > DataTable";
/// The thumbnail grid's own key context.
pub const GRID_KEY_CONTEXT: &str = "ThumbnailGrid";
/// The key context of the thumbnail grid inside the browser.
pub const GRID_CONTEXT: &str = "Browser > ThumbnailGrid";
/// Where the selection keys work: in either view of the folder.
const CONTENTS: &[&str] = &[TABLE_CONTEXT, GRID_CONTEXT];
/// Where the keys of the file commands work: in either view of the folder, for what's selected,
/// and in the viewer, for the photo shown. Not in the folder tree or the path bar, where Delete or
/// F2 would act on photos out of sight.
const FILES: &[&str] = &[TABLE_CONTEXT, GRID_CONTEXT, VIEWER_CONTEXT];

/// The menus in the menu bar, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuName {
    File,
    Edit,
    View,
    /// Edit mode's tools, as the rail beside the photo has them.
    Tools,
    Go,
    Help,
}

impl MenuName {
    pub const ALL: [Self; 6] = [
        Self::File,
        Self::Edit,
        Self::View,
        Self::Tools,
        Self::Go,
        Self::Help,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::View => "View",
            Self::Tools => "Tools",
            Self::Go => "Go",
            Self::Help => "Help",
        }
    }
}

/// The right-click menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextMenu {
    /// On a photo or folder of the open folder: for what's selected, once the click has
    /// selected what it's on.
    Selection,
    /// On the space around them: for the open folder.
    Folder,
    /// On a photo open in the viewer.
    Viewer,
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
    /// One entry is selected, and it's a photo: to copy as a picture, or to show the details of.
    pub one_photo: bool,
    /// One entry is selected, a photo or a folder, to rename.
    pub one_entry: bool,
    /// Something is selected, to copy or cut.
    pub selected: bool,
    /// The clipboard holds files, to paste.
    pub clipboard_files: bool,
    /// A delete, a rename or Copy as JPEG is under way: the commands that change files or the
    /// clipboard wait until it's done.
    pub busy: bool,
    /// The folder shows as thumbnails rather than details.
    pub thumbnails: bool,
    /// The thumbnails' tiles are square rather than 3:2, for the View menu's check mark.
    pub square_thumbnails: bool,
    /// The order the folder is sorted in, for the Sort by menu's check marks.
    pub sort: SortOrder,
    /// A photo is open in the viewer.
    pub viewing: bool,
    /// The photo open in the viewer is in the folder, for the file commands there.
    pub viewer_photo: bool,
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
    /// Step by Shot is on: the photo shown alone steps from one name to the next, as it does
    /// side by side, and does again once side by side is off.
    pub by_shot: bool,
    /// The photos selected, or in the viewer those shown, can be deleted: there's a photo among
    /// them, and no delete is under way.
    pub delete: bool,
    /// What Undo would take back, as its menu item says it, such as `Undo Move`; `None` with
    /// nothing to undo.
    pub undo: Option<&'static str>,
    /// What Redo would do again, as `Redo Move`; `None` with nothing to redo.
    pub redo: Option<&'static str>,
    /// The photo open can be edited: it's in the folder and can be shown.
    pub editable: bool,
    /// The folder has other photos of the photo open's name: other formats of its shot.
    pub formats: bool,
    /// The edit panel is open. Undo and Redo, and `undo` and `redo`, are the edit's then.
    pub editing: bool,
    /// The edit panel edits the whole shot, every format of the name, rather than the photo
    /// alone.
    pub whole_shot: bool,
    /// The original shows in place of the edit.
    pub original: bool,
    /// The looks show under the photo while editing, rather than only their bar.
    pub looks: bool,
    /// The edit changes the photo, so there's something to save or copy.
    pub edit_changes: bool,
    /// Some setting of the edit isn't where it changes nothing, so Reset Edit has something to
    /// do.
    pub edit_resettable: bool,
    /// The edit changes the photo's colors, which Save as Look… keeps; a crop stays with the
    /// photo.
    pub edit_colors: bool,
    /// The crop tool is open.
    pub cropping: bool,
    /// The edit turns, mirrors or crops the photo, so Reset Crop has something to do.
    pub cropped: bool,
    /// The crop cuts part of the photo away, so Full Photo has something to do.
    pub crop_cuts: bool,
    /// The Lasso is open.
    pub lasso: bool,
    /// The Brush is open.
    pub brush: bool,
    /// The Wand is open.
    pub wand: bool,
    /// Heal is open.
    pub heal: bool,
    /// A part of the photo is selected, to retouch.
    pub selection: bool,
    /// Windows takes a request to pin the app to the taskbar, which isn't pinned, and none is
    /// under way.
    pub can_pin: bool,
}

/// The commands that act on files, for a view that chooses the files itself: the viewer's menu
/// acts on the photo under the pointer, which isn't always the one its keys act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    Copy,
    CopyAsJpeg,
    CopyPath,
    Rename,
    MoveTo,
    CopyTo,
    Delete,
    ShowInExplorer,
    ShowProperties,
    ShowPhotoDetails,
}

impl FileAction {
    /// The file command `action` is, if it's one.
    pub fn of(action: &dyn Action) -> Option<Self> {
        let any = action.as_any();
        let actions = [
            (any.is::<CopyFiles>(), Self::Copy),
            (any.is::<CopyAsJpeg>(), Self::CopyAsJpeg),
            (any.is::<CopyPath>(), Self::CopyPath),
            (any.is::<Rename>(), Self::Rename),
            (any.is::<MoveTo>(), Self::MoveTo),
            (any.is::<CopyTo>(), Self::CopyTo),
            (any.is::<DeletePhoto>(), Self::Delete),
            (any.is::<ShowInExplorer>(), Self::ShowInExplorer),
            (any.is::<ShowProperties>(), Self::ShowProperties),
            (any.is::<ShowPhotoDetails>(), Self::ShowPhotoDetails),
        ];
        actions
            .into_iter()
            .find(|(is, _)| *is)
            .map(|(_, file_action)| file_action)
    }
}

pub struct Command {
    pub label: &'static str,
    /// The keys that run it. The first is the one the menus show.
    pub keys: &'static [&'static str],
    /// Where the keys work.
    pub contexts: &'static [&'static str],
    /// The menu it's in, and its group there; groups are separated by a line.
    pub menu: Option<(MenuName, u8)>,
    /// The submenu of that menu it's in, and its group there.
    submenu: Option<(&'static str, u8)>,
    /// What its menu item says, when that's shorter than its label.
    menu_label: Option<&'static str>,
    /// The right-click menus it's in, and its group in each.
    context_menus: &'static [(ContextMenu, u8)],
    /// What the right-click menus call it, when that's shorter than its label.
    context_label: Option<&'static str>,
    /// What its menu items say right now, in place of its label, when that changes.
    label_in: Option<fn(&Availability) -> Option<&'static str>>,
    action: fn() -> Box<dyn Action>,
    bind: fn(&'static str, Option<&'static str>) -> KeyBinding,
    available: fn(&Availability) -> bool,
    /// Whether its item has a check mark, when it can have one.
    checked: Option<fn(&Availability) -> bool>,
}

impl Command {
    fn new<A: Action + Default>(label: &'static str) -> Self {
        Self {
            label,
            keys: &[],
            contexts: &[BROWSER_CONTEXT],
            menu: None,
            submenu: None,
            menu_label: None,
            context_menus: &[],
            context_label: None,
            label_in: None,
            action: || Box::new(A::default()),
            bind: |keys, context| KeyBinding::new(keys, A::default(), context),
            available: |_| true,
            checked: None,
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

    /// The keys work on files: in either view of the folder and in the viewer.
    fn on_files(mut self) -> Self {
        self.contexts = FILES;
        self
    }

    /// The keys work while the edit panel is open, in place of the viewer's.
    fn in_editing(mut self) -> Self {
        self.contexts = &[EDIT_CONTEXT];
        self
    }

    /// The keys work while the crop tool is open, in place of edit mode's.
    fn in_cropping(mut self) -> Self {
        self.contexts = &[CROP_CONTEXT];
        self
    }

    /// The keys work while a retouch tool is open, in place of edit mode's.
    fn in_retouching(mut self) -> Self {
        self.contexts = &[RETOUCH_CONTEXT];
        self
    }

    /// The keys work everywhere in the window.
    fn in_app(mut self) -> Self {
        self.contexts = &[APP_CONTEXT];
        self
    }

    /// Each key that runs it, with each context it works in, for the tests that look at them all.
    #[cfg(test)]
    pub fn bindings(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        self.keys
            .iter()
            .flat_map(|&key| self.contexts.iter().map(move |&context| (key, context)))
    }

    fn menu(mut self, menu: MenuName, group: u8) -> Self {
        self.menu = Some((menu, group));
        self
    }

    /// It's in a submenu of its menu, `title`, in `group` there. The submenu takes the place of
    /// the first of its commands.
    fn in_submenu(mut self, title: &'static str, group: u8) -> Self {
        self.submenu = Some((title, group));
        self
    }

    /// Its menu item says `label`, shorter than its own, as in a submenu whose title says the
    /// rest. The right-click menus, the tooltips and the Keyboard Shortcuts dialog keep its own.
    fn menu_label(mut self, label: &'static str) -> Self {
        self.menu_label = Some(label);
        self
    }

    /// It's in these right-click menus, in the group given for each.
    fn in_context_menus(mut self, menus: &'static [(ContextMenu, u8)]) -> Self {
        self.context_menus = menus;
        self
    }

    /// The right-click menus call it `label`, shorter than its own.
    fn context_label(mut self, label: &'static str) -> Self {
        self.context_label = Some(label);
        self
    }

    /// Its menu items say what `label` gives, as `Undo Move`, or its own label when that's
    /// `None`.
    fn label_when(mut self, label: fn(&Availability) -> Option<&'static str>) -> Self {
        self.label_in = Some(label);
        self
    }

    /// What its menu items say right now.
    pub fn label_for(&self, availability: &Availability) -> &'static str {
        self.label_in
            .and_then(|label| label(availability))
            .unwrap_or(self.label)
    }

    fn available_when(mut self, available: fn(&Availability) -> bool) -> Self {
        self.available = available;
        self
    }

    /// The menu item has a check mark when `checked` says so.
    fn checked_when(mut self, checked: fn(&Availability) -> bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn action(&self) -> Box<dyn Action> {
        (self.action)()
    }

    pub fn is_available(&self, availability: &Availability) -> bool {
        (self.available)(availability)
    }

    pub fn is_checked(&self, availability: &Availability) -> bool {
        self.checked.is_some_and(|checked| checked(availability))
    }
}

/// Whether the folder is sorted by `key`, for the Sort by menu.
fn sorted_by(availability: &Availability, key: SortKey) -> bool {
    availability.sort.key == key
}

/// Whether the viewer steps photo by photo, each photo alone.
fn by_photo(availability: &Availability) -> bool {
    availability.viewing && !availability.by_shot && !availability.side_by_side
}

/// Whether the viewer steps by shot with the photo shown alone: Step by Shot, side by side off.
fn by_shot_alone(availability: &Availability) -> bool {
    availability.viewing && availability.by_shot && !availability.side_by_side
}

/// What a command that steps says, as `Previous Shot`, while the viewer steps from one name to
/// the next, alone or side by side, in place of `Previous Photo`.
fn by_shot_label(availability: &Availability, label: &'static str) -> Option<&'static str> {
    let by_shot = availability.viewing && (availability.by_shot || availability.side_by_side);
    by_shot.then_some(label)
}

/// Every command, in menu order: made once, as the toolbars ask for their tooltips at every
/// frame.
pub fn commands() -> &'static [Command] {
    static COMMANDS: LazyLock<Vec<Command>> = LazyLock::new(every_command);
    &COMMANDS
}

/// Every command, in menu order, as [`commands`] has them.
fn every_command() -> Vec<Command> {
    use ContextMenu::{Folder, Selection, Viewer};
    use MenuName::{Edit, File, Go, Help, Tools, View};
    vec![
        Command::new::<OpenSelected>("Open")
            .keys(&["enter"])
            .menu(File, 0)
            .in_context_menus(&[(Selection, 0)])
            .available_when(|available| available.open),
        Command::new::<ClosePhoto>("Close Photo")
            .keys(&["escape"])
            .in_viewer()
            .menu(File, 0)
            .in_context_menus(&[(Viewer, 6)])
            .available_when(|available| available.viewing),
        // Windows' key for Save As in most apps that edit: the photo itself is never saved over.
        Command::new::<SaveAsJpeg>("Save as JPEG…")
            .keys(&["ctrl-s"])
            .in_editing()
            .menu(File, 0)
            .available_when(|available| {
                available.editing && available.edit_changes && !available.busy
            }),
        // No key: a look is saved now and then, and Ctrl+Shift+S is Save As elsewhere.
        // A look is of colors: a crop or a turn alone stays with the photo.
        Command::new::<SaveAsLook>("Save as Look…")
            .in_editing()
            .menu(File, 0)
            .available_when(|available| available.editing && available.edit_colors),
        // Esc leaves edit mode rather than the photo: bound after Close Photo, it takes Esc from
        // it while editing.
        Command::new::<DoneEditing>("Done Editing")
            .keys(&["escape"])
            .in_editing()
            .available_when(|available| available.editing),
        // Not Explorer's Ctrl+Shift+N alone: it works from the folder tree too, for the folder
        // that's open, as nothing else is affected.
        Command::new::<NewFolder>("New Folder…")
            .keys(&["ctrl-shift-n"])
            .menu(File, 1)
            .in_context_menus(&[(Folder, 4)])
            .available_when(|available| !available.viewing && available.folder && !available.busy),
        // The photo being edited stays where it is, under its name, until editing is done.
        Command::new::<Rename>("Rename…")
            .keys(&["f2"])
            .on_files()
            .menu(File, 1)
            .in_context_menus(&[(Selection, 2), (Viewer, 1)])
            .available_when(|available| {
                !available.busy
                    && !available.editing
                    && if available.viewing {
                        available.viewer_photo
                    } else {
                        available.one_entry
                    }
            }),
        Command::new::<MoveTo>("Move to…")
            .menu(File, 1)
            .in_context_menus(&[(Selection, 2), (Viewer, 1)])
            .available_when(|available| {
                !available.busy
                    && !available.editing
                    && if available.viewing {
                        available.viewer_photo
                    } else {
                        available.selected_photos
                    }
            }),
        Command::new::<CopyTo>("Copy to…")
            .menu(File, 1)
            .in_context_menus(&[(Selection, 2), (Viewer, 1)])
            .available_when(|available| {
                !available.busy
                    && !available.editing
                    && if available.viewing {
                        available.viewer_photo
                    } else {
                        available.selected_photos
                    }
            }),
        // The selection gets the plain key, as actions go to it; Shift widens it to the folder.
        // Windows types Ctrl+M as a carriage return, which GPUI drops: it's no Enter. Both are in
        // a submenu of their own, which keeps the File menu short enough to show whole.
        Command::new::<MoveSelectedByFormat>("Move Selected Photos by Format…")
            .keys(&["ctrl-m"])
            .menu(File, 1)
            .in_submenu("Move by Format", 0)
            .menu_label("Selected Photos…")
            .in_context_menus(&[(Selection, 2)])
            .context_label("Move by Format…")
            .available_when(|available| available.selected_photos && !available.busy),
        Command::new::<MoveAllByFormat>("Move All Photos by Format…")
            .keys(&["ctrl-shift-m"])
            .menu(File, 1)
            .in_submenu("Move by Format", 0)
            .menu_label("All Photos…")
            .in_context_menus(&[(Folder, 4)])
            .available_when(|available| available.photos && !available.busy),
        // Shift+Delete, which deletes for good in Explorer, stays unbound: photos go to the Recycle
        // Bin wherever there's one.
        Command::new::<DeletePhoto>("Delete…")
            .keys(&["delete"])
            .on_files()
            .menu(File, 2)
            .in_context_menus(&[(Selection, 3), (Viewer, 2)])
            .available_when(|available| available.delete),
        Command::new::<DeleteAllPhotos>("Delete All Photos…")
            .menu(File, 2)
            .in_context_menus(&[(Folder, 5)])
            .available_when(|available| !available.viewing && available.photos && !available.busy),
        Command::new::<ShowInExplorer>("Show in Explorer")
            .menu(File, 3)
            .in_context_menus(&[(Selection, 4), (Folder, 6), (Viewer, 3)])
            .available_when(|available| {
                if available.viewing {
                    available.viewer_photo
                } else {
                    available.folder
                }
            }),
        // Explorer's key for it.
        Command::new::<ShowProperties>("Properties")
            .keys(&["alt-enter"])
            .on_files()
            .menu(File, 3)
            .in_context_menus(&[(Selection, 4), (Folder, 6), (Viewer, 3)])
            .available_when(|available| {
                if available.viewing {
                    available.viewer_photo
                } else {
                    available.folder
                }
            }),
        // Windows types Ctrl+I as a tab, which GPUI drops: it's no Tab.
        Command::new::<ShowPhotoDetails>("Photo Details…")
            .keys(&["ctrl-i"])
            .on_files()
            .menu(File, 3)
            .in_context_menus(&[(Selection, 4), (Viewer, 3)])
            .available_when(|available| {
                if available.viewing {
                    available.viewer_photo
                } else {
                    available.one_photo
                }
            }),
        Command::new::<OpenSettings>("Settings…")
            .keys(&["ctrl-,"])
            .in_app()
            .menu(File, 4),
        // With Settings…, without a line of its own: the File menu has no entry to spare.
        Command::new::<Exit>("Exit")
            .keys(&["alt-f4"])
            .in_app()
            .menu(File, 4),
        // Explorer's keys, and Ctrl+Shift+Z as other programs have it, in either view of the
        // folder and the viewer. The path bar's text has its own, as the dialogs' fields do.
        // While editing, they go through the edit's own history, which changes no files, so they
        // don't wait for a job.
        Command::new::<Undo>("Undo")
            .keys(&["ctrl-z"])
            .on_files()
            .menu(Edit, 0)
            .in_context_menus(&[(Folder, 3)])
            .label_when(|available| available.undo)
            .available_when(|available| {
                available.undo.is_some() && (available.editing || !available.busy)
            }),
        Command::new::<Redo>("Redo")
            .keys(&["ctrl-y", "ctrl-shift-z"])
            .on_files()
            .menu(Edit, 0)
            .in_context_menus(&[(Folder, 3)])
            .label_when(|available| available.redo)
            .available_when(|available| {
                available.redo.is_some() && (available.editing || !available.busy)
            }),
        // The keys Explorer has, on the files selected; folders go too, for Explorer to paste.
        Command::new::<CutFiles>("Cut")
            .keys(&["ctrl-x"])
            .in_contents()
            .menu(Edit, 1)
            .in_context_menus(&[(Selection, 1)])
            .available_when(|available| {
                !available.viewing && available.selected && !available.busy
            }),
        // One photo goes with its picture, so Ctrl+C pastes into Paint as into Explorer. The
        // clipboard's commands wait for a job too: Copy as JPEG would replace what they copied.
        Command::new::<CopyFiles>("Copy")
            .keys(&["ctrl-c"])
            .on_files()
            .menu(Edit, 1)
            .in_context_menus(&[(Selection, 1), (Viewer, 0)])
            .available_when(|available| {
                !available.busy
                    && if available.viewing {
                        available.viewer_photo
                    } else {
                        available.selected
                    }
            }),
        // For chats, under their limits: an ARW's 30 MB raw can't be shown there.
        Command::new::<CopyAsJpeg>("Copy as JPEG")
            .keys(&["ctrl-shift-c"])
            .on_files()
            .menu(Edit, 1)
            .in_context_menus(&[(Selection, 1), (Viewer, 0)])
            .available_when(|available| {
                !available.busy
                    && if available.viewing {
                        available.viewer_photo
                    } else {
                        available.selected_photos
                    }
            }),
        Command::new::<PasteFiles>("Paste")
            .keys(&["ctrl-v"])
            .in_contents()
            .menu(Edit, 1)
            .in_context_menus(&[(Folder, 2)])
            .available_when(|available| {
                !available.viewing
                    && available.folder
                    && available.clipboard_files
                    && !available.busy
            }),
        // VS Code's key for it: Ctrl+Shift+C copies as JPEG.
        Command::new::<CopyPath>("Copy Path")
            .keys(&["alt-shift-c"])
            .on_files()
            .menu(Edit, 1)
            .in_context_menus(&[(Selection, 1), (Folder, 6), (Viewer, 0)])
            .available_when(|available| {
                !available.busy
                    && if available.viewing {
                        available.viewer_photo
                    } else {
                        available.folder
                    }
            }),
        Command::new::<SelectAll>("Select All")
            .keys(&["ctrl-a"])
            .in_contents()
            .menu(Edit, 2)
            .in_context_menus(&[(Folder, 1)])
            .available_when(|available| available.entries),
        // Lightroom's E is its loupe; here E is the edit panel, as in many photo viewers. From
        // the right-click menu, they edit the photo under the pointer.
        Command::new::<EditPhoto>("Edit Photo")
            .keys(&["e"])
            .in_viewer()
            .menu(Edit, 3)
            .in_context_menus(&[(Viewer, 5)])
            .available_when(|available| available.editable || available.editing)
            .checked_when(|available| available.editing && !available.whole_shot),
        // GPUI reads Shift with a letter as Shift and the letter, whatever the keyboard's layout.
        Command::new::<EditWholeShot>("Edit Whole Shot")
            .keys(&["shift-e"])
            .in_viewer()
            .menu(Edit, 3)
            .in_context_menus(&[(Viewer, 5)])
            .available_when(|available| {
                (available.editable || available.editing) && available.formats
            })
            .checked_when(|available| available.whole_shot),
        // The tools of edit mode, in a menu of their own, as more come. C for crop, as Photoshop
        // has it; from the viewer it opens the edit panel with the tool, and with the tool open,
        // applies it.
        Command::new::<CropPhoto>("Crop")
            .keys(&["c"])
            .in_viewer()
            .menu(Tools, 0)
            .in_context_menus(&[(Viewer, 5)])
            .available_when(|available| available.editable || available.editing)
            .checked_when(|available| available.cropping),
        // Q, as Lightroom's Remove tool has it, as L is Show Looks; from the viewer it opens the
        // edit panel with the tool, and with the tool open, closes it.
        Command::new::<UseLasso>("Lasso")
            .keys(&["q"])
            .in_viewer()
            .menu(Tools, 0)
            .available_when(|available| available.editable || available.editing)
            .checked_when(|available| available.lasso),
        // B, as brushes are in most editors, W, Photoshop's key for the magic wand, and J, its
        // key for healing.
        Command::new::<UseBrush>("Brush")
            .keys(&["b"])
            .in_viewer()
            .menu(Tools, 0)
            .available_when(|available| available.editable || available.editing)
            .checked_when(|available| available.brush),
        Command::new::<UseWand>("Wand")
            .keys(&["w"])
            .in_viewer()
            .menu(Tools, 0)
            .available_when(|available| available.editable || available.editing)
            .checked_when(|available| available.wand),
        Command::new::<UseHeal>("Heal")
            .keys(&["j"])
            .in_viewer()
            .menu(Tools, 0)
            .available_when(|available| available.editable || available.editing)
            .checked_when(|available| available.heal),
        // Lightroom's keys for turning. GPUI on Windows reads the key by its character without
        // the modifiers, which is `[` on a US keyboard.
        Command::new::<RotateLeft>("Rotate Left")
            .keys(&["ctrl-["])
            .in_editing()
            .menu(Tools, 1)
            .available_when(|available| available.editing),
        Command::new::<RotateRight>("Rotate Right")
            .keys(&["ctrl-]"])
            .in_editing()
            .menu(Tools, 1)
            .available_when(|available| available.editing),
        Command::new::<FlipHorizontal>("Flip Horizontal")
            .in_editing()
            .menu(Tools, 1)
            .available_when(|available| available.editing),
        Command::new::<FlipVertical>("Flip Vertical")
            .in_editing()
            .menu(Tools, 1)
            .available_when(|available| available.editing),
        Command::new::<ApplyCrop>("Apply Crop")
            .keys(&["enter"])
            .in_cropping()
            .menu(Tools, 2)
            .available_when(|available| available.cropping),
        // Bound after Done Editing, so while the tool is open Esc cancels it instead.
        Command::new::<CancelCrop>("Cancel Crop")
            .keys(&["escape"])
            .in_cropping()
            .menu(Tools, 2)
            .available_when(|available| available.cropping),
        // X, as Lightroom swaps a crop's orientation.
        Command::new::<SwapCropOrientation>("Swap Crop Orientation")
            .keys(&["x"])
            .in_cropping()
            .menu(Tools, 2)
            .available_when(|available| available.cropping),
        Command::new::<FullPhoto>("Full Photo")
            .in_editing()
            .menu(Tools, 2)
            .available_when(|available| available.editing && available.crop_cuts),
        Command::new::<ResetCrop>("Reset Crop")
            .in_editing()
            .menu(Tools, 2)
            .available_when(|available| {
                available.editing && (available.cropping || available.cropped)
            }),
        // What's selected goes as the action bar beside it says, in a submenu of its own, which
        // keeps the Tools menu short enough to show whole. Enter removes it, as the bar's first
        // button does; bound after Done Editing, Esc drops it, or with none, closes the tool.
        Command::new::<RemoveSelection>("Remove Selection")
            .keys(&["enter"])
            .in_retouching()
            .menu(Tools, 3)
            .in_submenu("Selection", 0)
            .menu_label("Remove")
            .available_when(|available| available.selection),
        Command::new::<BlurSelection>("Blur Selection")
            .in_retouching()
            .menu(Tools, 3)
            .in_submenu("Selection", 0)
            .menu_label("Blur")
            .available_when(|available| available.selection),
        Command::new::<PixelateSelection>("Pixelate Selection")
            .in_retouching()
            .menu(Tools, 3)
            .in_submenu("Selection", 0)
            .menu_label("Pixelate")
            .available_when(|available| available.selection),
        Command::new::<AdjustSelection>("Adjust Selection")
            .in_retouching()
            .menu(Tools, 3)
            .in_submenu("Selection", 0)
            .menu_label("Adjust")
            .available_when(|available| available.selection),
        Command::new::<DropSelection>("Drop Selection")
            .keys(&["escape"])
            .in_retouching()
            .menu(Tools, 3)
            .in_submenu("Selection", 1)
            .menu_label("Drop")
            .available_when(|available| available.selection),
        // Photoshop's keys for the brush's size; with Ctrl they turn the photo.
        Command::new::<SmallerBrush>("Smaller Brush")
            .keys(&["["])
            .in_retouching()
            .menu(Tools, 3)
            .in_submenu("Brush Size", 0)
            .menu_label("Smaller")
            .available_when(|available| available.brush || available.heal),
        Command::new::<LargerBrush>("Larger Brush")
            .keys(&["]"])
            .in_retouching()
            .menu(Tools, 3)
            .in_submenu("Brush Size", 0)
            .menu_label("Larger")
            .available_when(|available| available.brush || available.heal),
        // Lightroom's key for before and after. The crop waits for neither.
        Command::new::<ShowOriginal>("Show Original")
            .keys(&["\\"])
            .in_editing()
            .menu(Edit, 3)
            .available_when(|available| available.editing && !available.cropping)
            .checked_when(|available| available.original),
        // L for looks: folded, the strip under the photo gives the photo its room.
        Command::new::<ShowLooks>("Show Looks")
            .keys(&["l"])
            .in_editing()
            .menu(Edit, 3)
            .available_when(|available| available.editing)
            .checked_when(|available| available.looks),
        Command::new::<ResetEdit>("Reset Edit")
            .menu(Edit, 3)
            .available_when(|available| {
                available.editing && available.edit_resettable && !available.cropping
            }),
        // Not Explorer's Ctrl+Shift+2 and Ctrl+Shift+6: GPUI on Windows reads Shift with a digit as
        // the character it types, such as `@`, which depends on the keyboard layout.
        Command::new::<ShowThumbnails>("Thumbnails")
            .keys(&["ctrl-1"])
            .menu(View, 0)
            .in_context_menus(&[(Folder, 0)])
            .available_when(|available| !available.viewing)
            .checked_when(|available| available.thumbnails),
        Command::new::<ShowDetails>("Details")
            .keys(&["ctrl-2"])
            .menu(View, 0)
            .in_context_menus(&[(Folder, 0)])
            .available_when(|available| !available.viewing)
            .checked_when(|available| !available.thumbnails),
        // The order the Details headers sort by too. No keys: Explorer has none either.
        Command::new::<SortByName>("Name")
            .menu(View, 0)
            .in_submenu("Sort by", 0)
            .available_when(|available| !available.viewing)
            .checked_when(|available| sorted_by(available, SortKey::Name)),
        Command::new::<SortByModified>("Date modified")
            .menu(View, 0)
            .in_submenu("Sort by", 0)
            .available_when(|available| !available.viewing)
            .checked_when(|available| sorted_by(available, SortKey::Modified)),
        Command::new::<SortBySize>("Size")
            .menu(View, 0)
            .in_submenu("Sort by", 0)
            .available_when(|available| !available.viewing)
            .checked_when(|available| sorted_by(available, SortKey::Size)),
        Command::new::<SortByType>("Type")
            .menu(View, 0)
            .in_submenu("Sort by", 0)
            .available_when(|available| !available.viewing)
            .checked_when(|available| sorted_by(available, SortKey::Type)),
        Command::new::<SortAscending>("Ascending")
            .menu(View, 0)
            .in_submenu("Sort by", 1)
            .available_when(|available| !available.viewing)
            .checked_when(|available| available.sort.direction == SortDirection::Ascending),
        Command::new::<SortDescending>("Descending")
            .menu(View, 0)
            .in_submenu("Sort by", 1)
            .available_when(|available| !available.viewing)
            .checked_when(|available| available.sort.direction == SortDirection::Descending),
        // Only Thumbnails mode has tiles, so Details greys these out.
        Command::new::<ThreeByTwoThumbnails>("3:2 Thumbnails")
            .menu(View, 1)
            .available_when(|available| available.thumbnails && !available.viewing)
            .checked_when(|available| !available.square_thumbnails),
        Command::new::<SquareThumbnails>("Square Thumbnails")
            .menu(View, 1)
            .available_when(|available| available.thumbnails && !available.viewing)
            .checked_when(|available| available.square_thumbnails),
        Command::new::<Refresh>("Refresh")
            .keys(&["f5"])
            .menu(View, 2)
            .in_context_menus(&[(Folder, 1)])
            .available_when(|available| available.folder),
        // Zooming. Besides the keys Windows apps use, `+` and `-` alone, the numeric keypad's
        // included, as photo viewers do; the viewer has no text to type into.
        Command::new::<ZoomIn>("Zoom In")
            .keys(&["ctrl-=", "ctrl-+", "=", "+"])
            .in_viewer()
            .menu(View, 3)
            .available_when(|available| available.zoom_in),
        Command::new::<ZoomOut>("Zoom Out")
            .keys(&["ctrl--", "-"])
            .in_viewer()
            .menu(View, 3)
            .available_when(|available| available.zoom_out),
        // The crop is chosen at Fit.
        Command::new::<FitToWindow>("Fit to Window")
            .keys(&["ctrl-0"])
            .in_viewer()
            .menu(View, 3)
            .in_context_menus(&[(Viewer, 4)])
            .available_when(|available| available.viewing && !available.cropping)
            .checked_when(|available| available.fitted),
        // Not Ctrl+1, though the browser's Ctrl+1 can't reach the viewer: one key, one meaning.
        Command::new::<ActualSize>("100%")
            .keys(&["ctrl-alt-0"])
            .in_viewer()
            .menu(View, 3)
            .in_context_menus(&[(Viewer, 4)])
            .available_when(|available| available.viewing && !available.cropping)
            .checked_when(|available| available.actual_size),
        // The three ways the viewer steps, one of which is checked, as the toolbar's control has
        // them. No key: Shift+S goes back to it from stepping by shot. Editing doesn't step at
        // all, and shows the photo alone or the whole shot as the edit is.
        Command::new::<StepByPhoto>("Step by Photo")
            .in_viewer()
            .menu(View, 4)
            .available_when(|available| available.viewing && !available.editing)
            .checked_when(by_photo),
        // The formats of a name one at a time, from side by side too.
        Command::new::<ToggleStepByShot>("Step by Shot")
            .keys(&["shift-s"])
            .in_viewer()
            .menu(View, 4)
            .available_when(|available| available.viewing && !available.editing)
            .checked_when(by_shot_alone),
        // The photo is edited alone, in the window, with the panel beside it.
        Command::new::<ToggleSideBySide>("Formats Side by Side")
            .keys(&["s"])
            .in_viewer()
            .menu(View, 4)
            .in_context_menus(&[(Viewer, 5)])
            .available_when(|available| available.viewing && !available.editing)
            .checked_when(|available| available.side_by_side),
        // The menu bar hides in full screen, so the item never needs a check mark.
        Command::new::<ToggleFullScreen>("Full Screen")
            .keys(&["f11"])
            .in_viewer()
            .menu(View, 4)
            .in_context_menus(&[(Viewer, 5)])
            .available_when(|available| available.viewing && !available.editing),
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
        // Stepping by shot, they go from name to name, and say so.
        Command::new::<PreviousPhoto>("Previous Photo")
            .keys(&["left", "pageup"])
            .in_viewer()
            .menu(Go, 1)
            .label_when(|available| by_shot_label(available, "Previous Shot"))
            .available_when(|available| available.previous_photo),
        Command::new::<NextPhoto>("Next Photo")
            .keys(&["right", "pagedown"])
            .in_viewer()
            .menu(Go, 1)
            .label_when(|available| by_shot_label(available, "Next Shot"))
            .available_when(|available| available.next_photo),
        Command::new::<FirstPhoto>("First Photo")
            .keys(&["home"])
            .in_viewer()
            .menu(Go, 1)
            .label_when(|available| by_shot_label(available, "First Shot"))
            .available_when(|available| available.first_photo),
        Command::new::<LastPhoto>("Last Photo")
            .keys(&["end"])
            .in_viewer()
            .menu(Go, 1)
            .label_when(|available| by_shot_label(available, "Last Shot"))
            .available_when(|available| available.last_photo),
        // Up and Down, across from stepping, go round the formats of the shot shown, stepping by
        // shot alone. While editing, they go on to the slider that has the keyboard.
        Command::new::<PreviousFormat>("Previous Format")
            .keys(&["up"])
            .in_viewer()
            .menu(Go, 2)
            .available_when(|available| {
                by_shot_alone(available) && available.formats && !available.editing
            }),
        Command::new::<NextFormat>("Next Format")
            .keys(&["down"])
            .in_viewer()
            .menu(Go, 2)
            .available_when(|available| {
                by_shot_alone(available) && available.formats && !available.editing
            }),
        Command::new::<ShowShortcuts>("Keyboard Shortcuts")
            .in_app()
            .menu(Help, 0),
        // Windows takes the request only from the installed app, which has a Start menu entry.
        Command::new::<PinToTaskbar>("Pin to Taskbar")
            .in_app()
            .menu(Help, 0)
            .available_when(|available| available.can_pin),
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

/// How the selection is moved and extended, which the Edit menu's Mouse and Keys submenu and the
/// Keyboard Shortcuts dialog spell out instead of listing every key: what it does, and how.
pub const SELECTION_HINTS: [(&str, &str); 5] = [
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
    ("Commands for what's under the pointer", "Right-click"),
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

/// A command's label with its first key, such as `Back (Alt+Left)`, for a tooltip: worked out
/// once, as the toolbars ask at every frame.
pub fn tooltip(label: &'static str) -> SharedString {
    static TOOLTIPS: LazyLock<HashMap<&'static str, SharedString>> = LazyLock::new(|| {
        let mut tooltips = HashMap::new();
        // The first command of a label, should two have it.
        for command in commands() {
            tooltips
                .entry(command.label)
                .or_insert_with(|| tooltip_of(command));
        }
        tooltips
    });
    TOOLTIPS
        .get(label)
        .cloned()
        .unwrap_or_else(|| SharedString::new_static(label))
}

/// A command's tooltip as [`tooltip`] gives it, saying `name` in place of its label, as
/// `Previous Shot (Left)` for Previous Photo while the viewer steps by shot.
pub fn tooltip_as(label: &'static str, name: &str) -> SharedString {
    let tooltip = tooltip(label);
    let key = tooltip.strip_prefix(label).unwrap_or_default();
    format!("{name}{key}").into()
}

/// What a command's tooltip says: its label, with its first key.
fn tooltip_of(command: &Command) -> SharedString {
    let label = command.label;
    let key = command
        .keys
        .first()
        .and_then(|&key| Keystroke::parse(key).ok());
    match key {
        Some(key) => format!("{label} ({})", Kbd::format(&key)).into(),
        None => SharedString::new_static(label),
    }
}

/// A command's item in a menu.
fn menu_item(command: &Command, availability: &Availability) -> MenuItem {
    MenuItem::Action {
        name: command
            .menu_label
            .unwrap_or_else(|| command.label_for(availability))
            .into(),
        action: command.action(),
        os_action: None,
        checked: command.is_checked(availability),
        disabled: !command.is_available(availability),
    }
}

/// The items of a menu for `commands`, which are in it, in order: a line between groups, and the
/// commands of a submenu in one item, where the first of them is.
fn menu_items(commands: &[&Command], availability: &Availability) -> Vec<MenuItem> {
    let mut items = Vec::new();
    let mut last_group = None;
    let mut at = 0;
    while at < commands.len() {
        let command = commands[at];
        let group = command.menu.map(|(_, group)| group);
        if last_group.is_some() && last_group != group {
            items.push(MenuItem::separator());
        }
        last_group = group;
        let Some((title, _)) = command.submenu else {
            items.push(menu_item(command, availability));
            at += 1;
            continue;
        };
        let end = commands[at..]
            .iter()
            .position(|command| command.submenu.map(|(title, _)| title) != Some(title))
            .map_or(commands.len(), |count| at + count);
        let mut submenu = Vec::new();
        let mut last_subgroup = None;
        for command in &commands[at..end] {
            let subgroup = command.submenu.map(|(_, group)| group);
            if last_subgroup.is_some() && last_subgroup != subgroup {
                submenu.push(MenuItem::separator());
            }
            last_subgroup = subgroup;
            submenu.push(menu_item(command, availability));
        }
        let disabled = commands[at..end]
            .iter()
            .all(|command| !command.is_available(availability));
        items.push(MenuItem::submenu(Menu {
            name: title.into(),
            items: submenu,
            disabled,
        }));
        at = end;
    }
    items
}

/// The menu bar, with the commands that can't run right now greyed out.
///
/// GPUI Kit's `AppMenuBar` makes a menu of more than 20 entries scroll, separators and submenus
/// counting one each, no higher than half the window and 450 pixels, its scrollbar hidden until it
/// scrolls unless Windows always shows scrollbars. So no menu has more: a group goes into a
/// submenu instead, as Move by Format and the Edit menu's Mouse and Keys do.
pub fn menus(availability: &Availability) -> Vec<OwnedMenu> {
    let commands = commands();
    MenuName::ALL
        .iter()
        .map(|&name| {
            let in_menu: Vec<&Command> = commands
                .iter()
                .filter(|command| command.menu.is_some_and(|(menu, _)| menu == name))
                .collect();
            let mut items = menu_items(&in_menu, availability);
            if name == MenuName::Edit {
                items.push(MenuItem::separator());
                items.push(MenuItem::submenu(Menu {
                    name: "Mouse and Keys".into(),
                    items: SELECTION_HINTS
                        .iter()
                        .map(|(what, how)| MenuItem::Action {
                            name: format!("{what}: {how}").into(),
                            action: Box::new(ShowHint),
                            os_action: None,
                            checked: false,
                            disabled: true,
                        })
                        .collect(),
                    disabled: false,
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

/// An item of a right-click menu.
pub enum ContextItem {
    Separator,
    Command {
        label: &'static str,
        action: Box<dyn Action>,
        disabled: bool,
        /// Whether it has a check mark, for a command that can have one.
        checked: Option<bool>,
    },
}

/// The items of a right-click menu, with a line between groups and the commands that can't run
/// right now greyed out.
pub fn context_menu(menu: ContextMenu, availability: &Availability) -> Vec<ContextItem> {
    let commands = commands();
    let mut chosen: Vec<(u8, usize, &Command)> = commands
        .iter()
        .enumerate()
        .filter_map(|(at, command)| {
            let (_, group) = command
                .context_menus
                .iter()
                .find(|(which, _)| *which == menu)?;
            Some((*group, at, command))
        })
        .collect();
    chosen.sort_by_key(|(group, at, _)| (*group, *at));
    let mut items = Vec::new();
    let mut last_group = None;
    for (group, _, command) in chosen {
        if last_group.is_some_and(|last| last != group) {
            items.push(ContextItem::Separator);
        }
        last_group = Some(group);
        items.push(ContextItem::Command {
            label: command
                .context_label
                .unwrap_or_else(|| command.label_for(availability)),
            action: command.action(),
            disabled: !command.is_available(availability),
            checked: command.checked.map(|checked| checked(availability)),
        });
    }
    items
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui_kit::OwnedMenuItem;

    use super::*;

    /// A menu's items as text: `---` for a separator, `(x)` around a disabled item, a `✓ `
    /// before a checked one, and a submenu as its title and items in brackets.
    fn texts(items: &[OwnedMenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                OwnedMenuItem::Separator => "---".to_owned(),
                OwnedMenuItem::Action { name, disabled, .. } if *disabled => format!("({name})"),
                OwnedMenuItem::Action { name, checked, .. } if *checked => format!("✓ {name}"),
                OwnedMenuItem::Action { name, .. } => name.clone(),
                OwnedMenuItem::Submenu(menu) => {
                    format!("{} [{}]", menu.name, texts(&menu.items).join(", "))
                }
                _ => "?".to_owned(),
            })
            .collect()
    }

    fn items(menus: &[OwnedMenu], name: &str) -> Vec<String> {
        let menu = menus
            .iter()
            .find(|menu| menu.name.as_ref() == name)
            .unwrap_or_else(|| panic!("no {name} menu"));
        texts(&menu.items)
    }

    /// The items of the submenu `title` of a menu, as [`items`] gives a menu's.
    fn submenu(menus: &[OwnedMenu], name: &str, title: &str) -> Vec<String> {
        let menu = menus
            .iter()
            .find(|menu| menu.name.as_ref() == name)
            .unwrap_or_else(|| panic!("no {name} menu"));
        menu.items
            .iter()
            .find_map(|item| match item {
                OwnedMenuItem::Submenu(submenu) if submenu.name.as_ref() == title => {
                    Some(texts(&submenu.items))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {title} in the {name} menu"))
    }

    /// The most entries a menu of the menu bar has, separators and submenus counting one each:
    /// GPUI Kit's `AppMenuBar` makes a longer one scroll, no higher than half the window and 450
    /// pixels, so its last items are out of sight, and unless Windows always shows scrollbars,
    /// the scrollbar that would say so shows only while it scrolls.
    const MOST_ENTRIES: usize = 20;

    #[test]
    fn every_menu_shows_whole_without_scrolling() {
        for availability in [
            Availability::default(),
            everything_available(),
            viewing(),
            editing(),
        ] {
            let mut menus: Vec<OwnedMenu> = super::menus(&availability);
            while let Some(menu) = menus.pop() {
                let entries = menu.items.len();
                assert!(
                    entries <= MOST_ENTRIES,
                    "the {} menu has {entries} entries, and GPUI Kit scrolls one of more than \
                     {MOST_ENTRIES}: put a group of them in a submenu, with `in_submenu`",
                    menu.name
                );
                menus.extend(menu.items.into_iter().filter_map(|item| match item {
                    OwnedMenuItem::Submenu(submenu) => Some(submenu),
                    _ => None,
                }));
            }
        }
    }

    #[test]
    fn the_file_menu_moves_by_format_from_a_submenu_that_names_the_rest() {
        assert_eq!(
            submenu(&menus(&everything_available()), "File", "Move by Format"),
            ["Selected Photos…", "All Photos…"]
        );
        // The tooltips, the right-click menus and the Keyboard Shortcuts dialog keep the
        // commands' own names.
        assert_eq!(
            tooltip("Move Selected Photos by Format…"),
            "Move Selected Photos by Format… (Ctrl+M)"
        );
    }

    /// A right-click menu's items as text, as [`items`] gives a menu's.
    fn context_items(menu: ContextMenu, availability: &Availability) -> Vec<String> {
        context_menu(menu, availability)
            .into_iter()
            .map(|item| match item {
                ContextItem::Separator => "---".to_owned(),
                ContextItem::Command {
                    label, disabled, ..
                } if disabled => format!("({label})"),
                ContextItem::Command {
                    label,
                    checked: Some(true),
                    ..
                } => format!("✓ {label}"),
                ContextItem::Command { label, .. } => label.to_owned(),
            })
            .collect()
    }

    /// Browsing a folder where everything the browser does can run, with one photo selected.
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
            one_photo: true,
            one_entry: true,
            selected: true,
            clipboard_files: true,
            thumbnails: true,
            delete: true,
            undo: Some("Undo Rename"),
            redo: Some("Redo Move"),
            can_pin: true,
            ..Availability::default()
        }
    }

    /// Viewing a photo in the middle of the folder, fitted to the window, as the browser
    /// describes it then.
    fn viewing() -> Availability {
        Availability {
            thumbnails: true,
            viewing: true,
            viewer_photo: true,
            previous_photo: true,
            next_photo: true,
            first_photo: true,
            last_photo: true,
            zoom_in: true,
            fitted: true,
            delete: true,
            undo: Some("Undo Delete"),
            editable: true,
            ..Availability::default()
        }
    }

    /// Editing that photo, with a look picked, as the browser describes it then.
    fn editing() -> Availability {
        Availability {
            previous_photo: false,
            next_photo: false,
            first_photo: false,
            last_photo: false,
            delete: false,
            undo: Some("Undo Look"),
            redo: None,
            editing: true,
            looks: true,
            edit_changes: true,
            edit_resettable: true,
            edit_colors: true,
            ..viewing()
        }
    }

    const SORT_BY: &str =
        "Sort by [✓ Name, Date modified, Size, Type, ---, ✓ Ascending, Descending]";
    const SORT_BY_GREYED_OUT: &str =
        "Sort by [(Name), (Date modified), (Size), (Type), ---, (Ascending), (Descending)]";

    #[test]
    fn no_two_commands_share_a_key_in_the_same_context() {
        let mut seen = HashSet::new();
        for command in commands() {
            for (key, context) in command.bindings() {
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
        assert_eq!(names, ["File", "Edit", "View", "Tools", "Go", "Help"]);
        assert_eq!(
            items(&menus, "File"),
            [
                "Open",
                "(Close Photo)",
                "(Save as JPEG…)",
                "(Save as Look…)",
                "---",
                "New Folder…",
                "Rename…",
                "Move to…",
                "Copy to…",
                "Move by Format [Selected Photos…, All Photos…]",
                "---",
                "Delete…",
                "Delete All Photos…",
                "---",
                "Show in Explorer",
                "Properties",
                "Photo Details…",
                "---",
                "Settings…",
                "Exit"
            ]
        );
        assert_eq!(
            items(&menus, "View"),
            [
                "✓ Thumbnails",
                "Details",
                SORT_BY,
                "---",
                "✓ 3:2 Thumbnails",
                "Square Thumbnails",
                "---",
                "Refresh",
                "---",
                "(Zoom In)",
                "(Zoom Out)",
                "(Fit to Window)",
                "(100%)",
                "---",
                "(Step by Photo)",
                "(Step by Shot)",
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
                "(Last Photo)",
                "---",
                "(Previous Format)",
                "(Next Format)"
            ]
        );
        assert_eq!(
            items(&menus, "Help"),
            ["Keyboard Shortcuts", "Pin to Taskbar"]
        );
    }

    #[test]
    fn while_a_photo_is_open_only_the_viewer_and_the_app_commands_run() {
        let menus = menus(&viewing());

        assert_eq!(
            items(&menus, "File"),
            [
                "(Open)",
                "Close Photo",
                "(Save as JPEG…)",
                "(Save as Look…)",
                "---",
                "(New Folder…)",
                "Rename…",
                "Move to…",
                "Copy to…",
                "Move by Format [(Selected Photos…), (All Photos…)]",
                "---",
                "Delete…",
                "(Delete All Photos…)",
                "---",
                "Show in Explorer",
                "Properties",
                "Photo Details…",
                "---",
                "Settings…",
                "Exit"
            ]
        );
        // The photo shown can be copied, as a file or a picture; nothing is cut or pasted there.
        // A delete there can be undone.
        assert_eq!(
            items(&menus, "Edit")[..10],
            [
                "Undo Delete",
                "(Redo)",
                "---",
                "(Cut)",
                "Copy",
                "Copy as JPEG",
                "(Paste)",
                "Copy Path",
                "---",
                "(Select All)"
            ]
        );
        assert_eq!(
            items(&menus, "View"),
            [
                "(Thumbnails)",
                "(Details)",
                SORT_BY_GREYED_OUT,
                "---",
                "(3:2 Thumbnails)",
                "(Square Thumbnails)",
                "---",
                "(Refresh)",
                "---",
                "Zoom In",
                "(Zoom Out)",
                "✓ Fit to Window",
                "100%",
                "---",
                "✓ Step by Photo",
                "Step by Shot",
                "Formats Side by Side",
                "Full Screen"
            ]
        );
        // Zoomed in to 100%, with the other formats of the photo side by side, as the browser
        // describes it then, Step by Shot kept for once side by side is off. Each way of stepping
        // is a click away.
        let actual_size = Availability {
            zoom_out: true,
            fitted: false,
            actual_size: true,
            side_by_side: true,
            by_shot: true,
            formats: true,
            ..viewing()
        };
        let view = items(&super::menus(&actual_size), "View");
        assert_eq!(
            view[9..13],
            ["Zoom In", "Zoom Out", "Fit to Window", "✓ 100%"]
        );
        assert_eq!(
            view[14..17],
            ["Step by Photo", "Step by Shot", "✓ Formats Side by Side"]
        );
        // Side by side steps by shot, and has no format to switch to.
        assert_eq!(
            items(&super::menus(&actual_size), "Go")[4..],
            [
                "Previous Shot",
                "Next Shot",
                "First Shot",
                "Last Shot",
                "---",
                "(Previous Format)",
                "(Next Format)"
            ]
        );
        // Alone, stepping by shot, the formats of the shot shown go round.
        let by_shot = Availability {
            by_shot: true,
            formats: true,
            ..viewing()
        };
        assert_eq!(
            items(&super::menus(&by_shot), "View")[14..17],
            ["Step by Photo", "✓ Step by Shot", "Formats Side by Side"]
        );
        assert_eq!(
            items(&super::menus(&by_shot), "Go")[8..],
            ["---", "Previous Format", "Next Format"]
        );
        // A shot of one photo has none to switch to, and while editing nothing steps.
        let alone = Availability {
            formats: false,
            ..by_shot
        };
        assert_eq!(
            items(&super::menus(&alone), "Go")[9..],
            ["(Previous Format)", "(Next Format)"]
        );
        let editing = Availability {
            editing: true,
            ..by_shot
        };
        assert_eq!(
            items(&super::menus(&editing), "View")[14..17],
            [
                "(Step by Photo)",
                "(Step by Shot)",
                "(Formats Side by Side)"
            ]
        );
        assert_eq!(
            items(&super::menus(&editing), "Go")[9..],
            ["(Previous Format)", "(Next Format)"]
        );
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
                "Last Photo",
                "---",
                "(Previous Format)",
                "(Next Format)"
            ]
        );
        // Windows takes no request to pin here.
        assert_eq!(
            items(&menus, "Help"),
            ["Keyboard Shortcuts", "(Pin to Taskbar)"]
        );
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

    #[test]
    fn checks_the_shape_of_the_thumbnails_which_details_has_none_of() {
        let square = Availability {
            square_thumbnails: true,
            ..everything_available()
        };
        assert_eq!(
            items(&menus(&square), "View")[3..7],
            ["---", "3:2 Thumbnails", "✓ Square Thumbnails", "---"]
        );

        let details = Availability {
            thumbnails: false,
            ..square
        };
        assert_eq!(
            items(&menus(&details), "View")[4..6],
            ["(3:2 Thumbnails)", "(Square Thumbnails)"]
        );
    }

    #[test]
    fn checks_the_order_the_folder_is_sorted_in() {
        let by_size_descending = Availability {
            sort: SortOrder {
                key: SortKey::Size,
                direction: SortDirection::Descending,
            },
            ..everything_available()
        };

        assert_eq!(
            items(&menus(&by_size_descending), "View")[2],
            "Sort by [Name, Date modified, ✓ Size, Type, ---, Ascending, ✓ Descending]"
        );
    }

    /// The key contexts where `key` runs a command, in alphabetical order.
    fn contexts_of(key: &str) -> Vec<&'static str> {
        let mut contexts: Vec<&str> = commands()
            .iter()
            .flat_map(|command| command.bindings().collect::<Vec<_>>())
            .filter(|(bound, _)| *bound == key)
            .map(|(_, context)| context)
            .collect();
        contexts.sort_unstable();
        contexts
    }

    /// The label of the command `key` runs in `context`.
    fn command_of(key: &str, context: &str) -> Option<&'static str> {
        commands()
            .iter()
            .find(|command| {
                command
                    .bindings()
                    .any(|(bound, bound_in)| bound == key && bound_in == context)
            })
            .map(|command| command.label)
    }

    #[test]
    fn the_selection_keys_work_in_both_views_and_left_and_right_in_the_grid() {
        // In the viewer, Up and Down go round the formats of the shot shown.
        assert_eq!(
            contexts_of("down"),
            [TABLE_CONTEXT, GRID_CONTEXT, VIEWER_CONTEXT]
        );
        assert_eq!(command_of("down", VIEWER_CONTEXT), Some("Next Format"));
        assert_eq!(command_of("up", VIEWER_CONTEXT), Some("Previous Format"));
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
        // While editing, Esc leaves edit mode rather than the photo, while cropping, cancels the
        // crop, and while retouching, drops what's selected.
        assert_eq!(
            contexts_of("escape"),
            [CROP_CONTEXT, EDIT_CONTEXT, RETOUCH_CONTEXT, VIEWER_CONTEXT]
        );
        assert_eq!(
            contexts_of("pagedown"),
            [TABLE_CONTEXT, GRID_CONTEXT, VIEWER_CONTEXT]
        );
        // Up a folder, and opening, are the browser's alone.
        assert_eq!(contexts_of("backspace"), [BROWSER_CONTEXT]);
        assert_eq!(
            contexts_of("enter"),
            [BROWSER_CONTEXT, CROP_CONTEXT, RETOUCH_CONTEXT]
        );
        assert_eq!(contexts_of("ctrl-,"), [APP_CONTEXT]);
        assert_eq!(contexts_of("alt-f4"), [APP_CONTEXT]);
        // Zooming is the viewer's, and so is showing a photo's formats side by side, or stepping
        // through them by shot.
        assert_eq!(contexts_of("ctrl-0"), [VIEWER_CONTEXT]);
        assert_eq!(contexts_of("-"), [VIEWER_CONTEXT]);
        assert_eq!(contexts_of("s"), [VIEWER_CONTEXT]);
        assert_eq!(command_of("shift-s", VIEWER_CONTEXT), Some("Step by Shot"));
        assert_eq!(tooltip("Step by Shot"), "Step by Shot (Shift+S)");
        assert_eq!(tooltip("Step by Photo"), "Step by Photo");
        // Stepping by shot, the toolbar's buttons say so, with the same keys.
        assert_eq!(
            tooltip_as("Previous Photo", "Previous Shot"),
            "Previous Shot (Left)"
        );
        assert!(contexts_of("shift-delete").is_empty());
        // Moving by format is the browser's, with the folder shown.
        assert_eq!(contexts_of("ctrl-m"), [BROWSER_CONTEXT]);
        assert_eq!(contexts_of("ctrl-shift-m"), [BROWSER_CONTEXT]);
    }

    #[test]
    fn the_file_keys_work_on_the_folder_shown_and_in_the_viewer_but_not_in_the_tree() {
        for key in [
            "delete",
            "ctrl-c",
            "ctrl-shift-c",
            "alt-shift-c",
            "f2",
            "alt-enter",
            "ctrl-i",
            "ctrl-z",
            "ctrl-y",
            "ctrl-shift-z",
        ] {
            assert_eq!(
                contexts_of(key),
                [TABLE_CONTEXT, GRID_CONTEXT, VIEWER_CONTEXT],
                "{key}"
            );
        }
        // Cut and Paste are the folder's.
        for key in ["ctrl-x", "ctrl-v"] {
            assert_eq!(contexts_of(key), [TABLE_CONTEXT, GRID_CONTEXT], "{key}");
        }
        assert_eq!(contexts_of("ctrl-shift-n"), [BROWSER_CONTEXT]);
    }

    #[test]
    fn ctrl_c_copies_and_ctrl_shift_c_copies_as_jpeg_in_the_folder_and_the_viewer() {
        for context in [GRID_CONTEXT, TABLE_CONTEXT, VIEWER_CONTEXT] {
            assert_eq!(command_of("ctrl-c", context), Some("Copy"), "{context}");
            assert_eq!(
                command_of("ctrl-shift-c", context),
                Some("Copy as JPEG"),
                "{context}"
            );
            assert_eq!(
                command_of("alt-shift-c", context),
                Some("Copy Path"),
                "{context}"
            );
        }
    }

    #[test]
    fn every_key_is_one_gpui_reads() {
        for command in commands() {
            for (key, _) in command.bindings() {
                assert!(Keystroke::parse(key).is_ok(), "{}: {key}", command.label);
            }
        }
    }

    #[test]
    fn the_edit_menu_explains_the_selection_keys() {
        let menus = menus(&everything_available());
        let edit = items(&menus, "Edit");

        assert_eq!(
            edit[..17],
            [
                "Undo Rename",
                "Redo Move",
                "---",
                "Cut",
                "Copy",
                "Copy as JPEG",
                "Paste",
                "Copy Path",
                "---",
                "Select All",
                "---",
                "(Edit Photo)",
                "(Edit Whole Shot)",
                "(Show Original)",
                "(Show Looks)",
                "(Reset Edit)",
                "---"
            ]
        );
        // In a submenu of their own, last, so the menu shows whole.
        assert_eq!(edit.len(), 18);
        assert!(edit[17].starts_with("Mouse and Keys ["), "{}", edit[17]);
        let hints = submenu(&menus, "Edit", "Mouse and Keys");
        assert_eq!(
            hints[0],
            "(Move the selection: Arrow keys, Page Up, Page Down, Home, End)"
        );
        assert_eq!(hints.len(), SELECTION_HINTS.len());
    }

    #[test]
    fn the_whole_shot_is_edited_where_the_photo_has_other_formats() {
        // Alone in its name, a photo is edited alone.
        assert_eq!(
            items(&menus(&viewing()), "Edit")[11..13],
            ["Edit Photo", "(Edit Whole Shot)"]
        );
        let formats = Availability {
            formats: true,
            ..viewing()
        };
        assert_eq!(
            items(&menus(&formats), "Edit")[11..13],
            ["Edit Photo", "Edit Whole Shot"]
        );
        // Editing the whole shot, Edit Photo goes to the photo alone; Edit Whole Shot leaves.
        let whole_shot = Availability {
            formats: true,
            whole_shot: true,
            ..editing()
        };
        assert_eq!(
            items(&menus(&whole_shot), "Edit")[11..13],
            ["Edit Photo", "✓ Edit Whole Shot"]
        );
        assert_eq!(
            context_items(ContextMenu::Viewer, &whole_shot)[17..19],
            ["Edit Photo", "✓ Edit Whole Shot"]
        );
        assert_eq!(
            command_of("shift-e", VIEWER_CONTEXT),
            Some("Edit Whole Shot")
        );
        assert_eq!(tooltip("Edit Whole Shot"), "Edit Whole Shot (Shift+E)");
    }

    #[test]
    fn while_editing_the_edit_has_the_keys_and_the_photo_stays_as_it_is() {
        let menus = menus(&editing());

        // Undo and Redo are the edit's, and go on during a job, which changes no edit.
        assert_eq!(
            items(&menus, "Edit")[..2],
            ["Undo Look", "(Redo)"],
            "the browser names the edit's step"
        );
        let busy = Availability {
            busy: true,
            ..editing()
        };
        assert_eq!(items(&super::menus(&busy), "Edit")[0], "Undo Look");
        assert_eq!(
            items(&menus, "Edit")[11..16],
            [
                "✓ Edit Photo",
                "(Edit Whole Shot)",
                "Show Original",
                "✓ Show Looks",
                "Reset Edit"
            ]
        );
        let original = Availability {
            original: true,
            looks: false,
            ..editing()
        };
        assert_eq!(
            items(&super::menus(&original), "Edit")[13..15],
            ["✓ Show Original", "Show Looks"]
        );
        // The edit is saved as a JPEG; the photo isn't renamed, moved or deleted meanwhile.
        assert_eq!(
            items(&menus, "File")[..9],
            [
                "(Open)",
                "Close Photo",
                "Save as JPEG…",
                "Save as Look…",
                "---",
                "(New Folder…)",
                "(Rename…)",
                "(Move to…)",
                "(Copy to…)"
            ]
        );
        assert!(items(&menus, "File").contains(&"(Delete…)".to_owned()));
        assert_eq!(
            items(&super::menus(&busy), "File")[2],
            "(Save as JPEG…)",
            "saving waits for a job"
        );
        // It shows alone, in the window, and doesn't step.
        assert_eq!(
            items(&menus, "View")[14..],
            [
                "(Step by Photo)",
                "(Step by Shot)",
                "(Formats Side by Side)",
                "(Full Screen)"
            ]
        );
        assert_eq!(items(&menus, "Go")[4], "(Previous Photo)");
        assert_eq!(
            context_items(ContextMenu::Viewer, &editing())[17],
            "✓ Edit Photo"
        );

        // Its keys work while editing, Esc among them, in place of Close Photo.
        assert_eq!(command_of("escape", EDIT_CONTEXT), Some("Done Editing"));
        assert_eq!(command_of("ctrl-s", EDIT_CONTEXT), Some("Save as JPEG…"));
        assert_eq!(command_of("\\", EDIT_CONTEXT), Some("Show Original"));
        assert_eq!(command_of("l", EDIT_CONTEXT), Some("Show Looks"));
        assert_eq!(command_of("e", VIEWER_CONTEXT), Some("Edit Photo"));
        assert_eq!(tooltip("Show Original"), "Show Original (\\)");
        assert_eq!(tooltip("Show Looks"), "Show Looks (L)");
        let position = |label: &str| {
            commands()
                .iter()
                .position(|command| command.label == label)
                .unwrap()
        };
        assert!(
            position("Done Editing") > position("Close Photo"),
            "bound later, Done Editing takes Esc at the same depth"
        );
    }

    #[test]
    fn the_tools_menu_crops_from_the_viewer_and_turns_while_editing() {
        let tools = |availability: &Availability| items(&menus(availability), "Tools");
        assert_eq!(
            tools(&everything_available()),
            [
                "(Crop)",
                "(Lasso)",
                "(Brush)",
                "(Wand)",
                "(Heal)",
                "---",
                "(Rotate Left)",
                "(Rotate Right)",
                "(Flip Horizontal)",
                "(Flip Vertical)",
                "---",
                "(Apply Crop)",
                "(Cancel Crop)",
                "(Swap Crop Orientation)",
                "(Full Photo)",
                "(Reset Crop)",
                "---",
                "Selection [(Remove), (Blur), (Pixelate), (Adjust), ---, (Drop)]",
                "Brush Size [(Smaller), (Larger)]"
            ]
        );
        // From the viewer, Crop opens the edit panel with the tool, as the others do.
        assert_eq!(
            tools(&viewing())[..5],
            ["Crop", "Lasso", "Brush", "Wand", "Heal"]
        );
        assert_eq!(tools(&editing())[5..7], ["---", "Rotate Left"]);
        assert_eq!(tools(&editing())[14..16], ["(Full Photo)", "(Reset Crop)"]);
        let cropping = Availability {
            cropping: true,
            ..editing()
        };
        assert_eq!(
            tools(&cropping)[10..16],
            [
                "---",
                "Apply Crop",
                "Cancel Crop",
                "Swap Crop Orientation",
                "(Full Photo)",
                "Reset Crop"
            ]
        );
        assert_eq!(tools(&cropping)[0], "✓ Crop");
        // Meanwhile the original, Reset Edit and the zoom wait.
        let edit = items(&menus(&cropping), "Edit");
        assert!(edit.contains(&"(Show Original)".to_owned()));
        assert!(edit.contains(&"(Reset Edit)".to_owned()));
        let at_fit = Availability {
            zoom_in: false,
            ..cropping
        };
        let view = items(&menus(&at_fit), "View");
        assert_eq!(
            view[9..13],
            ["(Zoom In)", "(Zoom Out)", "(Fit to Window)", "(100%)"]
        );
        let menu = context_items(ContextMenu::Viewer, &at_fit);
        assert!(menu.contains(&"(Fit to Window)".to_owned()), "{menu:?}");
        let cropped = Availability {
            cropped: true,
            edit_colors: false,
            ..editing()
        };
        assert_eq!(tools(&cropped)[14..16], ["(Full Photo)", "Reset Crop"]);
        // Full Photo uncrops, keeping the turn: only while the crop cuts something away.
        let cut = Availability {
            crop_cuts: true,
            ..cropped
        };
        assert_eq!(tools(&cut)[14], "Full Photo");
        // A crop alone is saved, but isn't a look.
        let file = items(&menus(&cropped), "File");
        assert_eq!(file[2..4], ["Save as JPEG…", "(Save as Look…)"]);
        assert_eq!(
            context_items(ContextMenu::Viewer, &editing())[17..20],
            ["✓ Edit Photo", "(Edit Whole Shot)", "Crop"]
        );

        assert_eq!(command_of("c", VIEWER_CONTEXT), Some("Crop"));
        assert_eq!(command_of("escape", CROP_CONTEXT), Some("Cancel Crop"));
        assert_eq!(command_of("enter", CROP_CONTEXT), Some("Apply Crop"));
        assert_eq!(command_of("x", CROP_CONTEXT), Some("Swap Crop Orientation"));
        assert_eq!(command_of("ctrl-]", EDIT_CONTEXT), Some("Rotate Right"));
        assert_eq!(tooltip("Crop"), "Crop (C)");
        assert_eq!(tooltip("Rotate Left"), "Rotate Left (Ctrl+[)");
        let position = |label: &str| {
            commands()
                .iter()
                .position(|command| command.label == label)
                .unwrap()
        };
        assert!(
            position("Cancel Crop") > position("Done Editing"),
            "bound later, Cancel Crop takes Esc at the same depth"
        );
    }

    #[test]
    fn the_lasso_is_a_tool_whose_selection_has_a_submenu_of_its_own() {
        let tools = |availability: &Availability| items(&menus(availability), "Tools");
        let lasso = Availability {
            lasso: true,
            ..editing()
        };
        assert_eq!(tools(&lasso)[1], "✓ Lasso");
        assert_eq!(
            tools(&lasso)[17],
            "Selection [(Remove), (Blur), (Pixelate), (Adjust), ---, (Drop)]"
        );
        let selected = Availability {
            selection: true,
            ..lasso
        };
        assert_eq!(
            submenu(&menus(&selected), "Tools", "Selection"),
            ["Remove", "Blur", "Pixelate", "Adjust", "---", "Drop"]
        );

        // Q opens it, from the viewer too; while it's open, Enter removes what's selected and
        // Esc drops it.
        assert_eq!(command_of("q", VIEWER_CONTEXT), Some("Lasso"));
        assert_eq!(
            command_of("enter", RETOUCH_CONTEXT),
            Some("Remove Selection")
        );
        assert_eq!(
            command_of("escape", RETOUCH_CONTEXT),
            Some("Drop Selection")
        );
        assert_eq!(tooltip("Lasso"), "Lasso (Q)");
        let position = |label: &str| {
            commands()
                .iter()
                .position(|command| command.label == label)
                .unwrap()
        };
        assert!(
            position("Drop Selection") > position("Done Editing"),
            "bound later, Drop Selection takes Esc at the same depth"
        );
    }

    #[test]
    fn the_brush_and_heal_are_tools_whose_size_brackets_change() {
        let tools = |availability: &Availability| items(&menus(availability), "Tools");
        let brush = Availability {
            brush: true,
            ..editing()
        };
        assert_eq!(tools(&brush)[2], "✓ Brush");
        assert_eq!(tools(&brush)[18], "Brush Size [Smaller, Larger]");
        let heal = Availability {
            heal: true,
            ..editing()
        };
        assert_eq!(tools(&heal)[4], "✓ Heal");
        assert_eq!(tools(&heal)[18], "Brush Size [Smaller, Larger]");
        assert_eq!(tools(&editing())[18], "Brush Size [(Smaller), (Larger)]");

        assert_eq!(command_of("b", VIEWER_CONTEXT), Some("Brush"));
        assert_eq!(command_of("j", VIEWER_CONTEXT), Some("Heal"));
        assert_eq!(command_of("[", RETOUCH_CONTEXT), Some("Smaller Brush"));
        assert_eq!(command_of("]", RETOUCH_CONTEXT), Some("Larger Brush"));
        // With Ctrl, they turn the photo still.
        assert_eq!(command_of("ctrl-[", EDIT_CONTEXT), Some("Rotate Left"));
        assert_eq!(tooltip("Heal"), "Heal (J)");
    }

    #[test]
    fn the_wand_is_a_tool_between_the_brush_and_heal() {
        let tools = |availability: &Availability| items(&menus(availability), "Tools");
        let wand = Availability {
            wand: true,
            ..editing()
        };
        assert_eq!(tools(&wand)[2..5], ["Brush", "✓ Wand", "Heal"]);
        // Its selection is the Lasso's; it has no brush.
        assert_eq!(
            tools(&wand)[17],
            "Selection [(Remove), (Blur), (Pixelate), (Adjust), ---, (Drop)]"
        );
        assert_eq!(tools(&wand)[18], "Brush Size [(Smaller), (Larger)]");

        assert_eq!(command_of("w", VIEWER_CONTEXT), Some("Wand"));
        assert_eq!(tooltip("Wand"), "Wand (W)");
    }

    #[test]
    fn undo_and_redo_name_what_they_take_back_and_wait_for_a_job() {
        let nothing = Availability {
            undo: None,
            redo: None,
            ..everything_available()
        };
        assert_eq!(items(&menus(&nothing), "Edit")[..2], ["(Undo)", "(Redo)"]);

        let busy = Availability {
            busy: true,
            ..everything_available()
        };
        assert_eq!(
            items(&menus(&busy), "Edit")[..2],
            ["(Undo Rename)", "(Redo Move)"]
        );
        // The Keyboard Shortcuts dialog and the tooltips go by the command's own label.
        assert_eq!(tooltip("Undo"), "Undo (Ctrl+Z)");
        assert_eq!(command_of("ctrl-shift-z", VIEWER_CONTEXT), Some("Redo"));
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
        assert_eq!(items(&shown, "View")[7], "Refresh");
        assert_eq!(items(&shown, "File")[0], "(Open)");
        // Nothing selected and nothing to paste or undo: only the folder's path can be copied.
        assert_eq!(
            items(&shown, "Edit")[..10],
            [
                "(Undo)",
                "(Redo)",
                "---",
                "(Cut)",
                "(Copy)",
                "(Copy as JPEG)",
                "(Paste)",
                "Copy Path",
                "---",
                "(Select All)"
            ]
        );
        // No photos to move, or none selected.
        assert_eq!(
            items(&shown, "File")[5..10],
            [
                "New Folder…",
                "(Rename…)",
                "(Move to…)",
                "(Copy to…)",
                "Move by Format [(Selected Photos…), (All Photos…)]"
            ]
        );
        let unselected = Availability {
            photos: true,
            ..availability
        };
        assert_eq!(
            submenu(&menus(&unselected), "File", "Move by Format"),
            ["(Selected Photos…)", "All Photos…"]
        );
        // A job under way, or a rename: nothing else is made, renamed, moved or deleted
        // meanwhile, and nothing goes on the clipboard, which Copy as JPEG would replace.
        let busy = Availability {
            busy: true,
            delete: false,
            ..everything_available()
        };
        assert_eq!(
            items(&menus(&busy), "Edit")[..8],
            [
                "(Undo Rename)",
                "(Redo Move)",
                "---",
                "(Cut)",
                "(Copy)",
                "(Copy as JPEG)",
                "(Paste)",
                "(Copy Path)"
            ]
        );
        assert_eq!(
            items(&menus(&busy), "File")[5..13],
            [
                "(New Folder…)",
                "(Rename…)",
                "(Move to…)",
                "(Copy to…)",
                "Move by Format [(Selected Photos…), (All Photos…)]",
                "---",
                "(Delete…)",
                "(Delete All Photos…)"
            ]
        );

        // Viewing the first photo: nothing comes before it.
        let first = Availability {
            previous_photo: false,
            first_photo: false,
            ..viewing()
        };
        assert_eq!(
            items(&menus(&first), "Go")[4..8],
            [
                "(Previous Photo)",
                "Next Photo",
                "(First Photo)",
                "Last Photo"
            ]
        );
    }

    #[test]
    fn the_selection_menu_has_the_commands_for_what_is_selected() {
        assert_eq!(
            context_items(ContextMenu::Selection, &everything_available()),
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
        // A folder and a photo selected: both can be copied, and the photo as a JPEG, but not
        // both renamed at once.
        let two = Availability {
            one_photo: false,
            one_entry: false,
            ..everything_available()
        };
        let items = context_items(ContextMenu::Selection, &two);
        assert_eq!(items[3], "Copy");
        assert_eq!(items[4], "Copy as JPEG");
        assert_eq!(items[7], "(Rename…)");
        assert_eq!(items[16], "(Photo Details…)");
        // Folders alone: nothing to make JPEGs of.
        let folders = Availability {
            selected_photos: false,
            ..two
        };
        assert_eq!(
            context_items(ContextMenu::Selection, &folders)[4],
            "(Copy as JPEG)"
        );
    }

    #[test]
    fn the_folder_menu_has_the_commands_for_the_folder() {
        let details = Availability {
            thumbnails: false,
            ..everything_available()
        };

        assert_eq!(
            context_items(ContextMenu::Folder, &details),
            [
                "Thumbnails",
                "✓ Details",
                "---",
                "Select All",
                "Refresh",
                "---",
                "Paste",
                "---",
                "Undo Rename",
                "Redo Move",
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
        // Nothing on the clipboard to paste.
        let empty = Availability {
            clipboard_files: false,
            ..details
        };
        assert_eq!(context_items(ContextMenu::Folder, &empty)[6], "(Paste)");
    }

    #[test]
    fn the_viewer_menu_has_the_file_commands_and_the_view() {
        assert_eq!(
            context_items(ContextMenu::Viewer, &viewing()),
            [
                "Copy",
                "Copy as JPEG",
                "Copy Path",
                "---",
                "Rename…",
                "Move to…",
                "Copy to…",
                "---",
                "Delete…",
                "---",
                "Show in Explorer",
                "Properties",
                "Photo Details…",
                "---",
                "✓ Fit to Window",
                "100%",
                "---",
                "Edit Photo",
                "(Edit Whole Shot)",
                "Crop",
                "Formats Side by Side",
                "Full Screen",
                "---",
                "Close Photo"
            ]
        );
    }

    #[test]
    fn tells_the_file_commands_from_the_others() {
        assert_eq!(FileAction::of(&CopyFiles), Some(FileAction::Copy));
        assert_eq!(FileAction::of(&CopyAsJpeg), Some(FileAction::CopyAsJpeg));
        assert_eq!(FileAction::of(&DeletePhoto), Some(FileAction::Delete));
        assert_eq!(
            FileAction::of(&ShowPhotoDetails),
            Some(FileAction::ShowPhotoDetails)
        );
        assert_eq!(FileAction::of(&FitToWindow), None);
        assert_eq!(FileAction::of(&ClosePhoto), None);
    }
}
