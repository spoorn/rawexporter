# Step by Shot with a format picker

Make the viewer's way of stepping obvious and quick to change, and let Step by Shot switch the format shown. Today the toolbar has two icon buttons, Formats Side by Side and Step by Shot. Side by side always steps by shot, so the Step by Shot button shows pressed but greyed out meanwhile, and the only way to see another format of the shot is to step photo by photo or go side by side.

Done: every step below is finished. Where the work differs from the plan, AGENTS.md and the README say what was built: a review after step 5 found the `ToggleGroup`'s own click handler deaf to Enter and Space, so the control is a `ButtonGroup` of buttons with clicks of their own; and a format switched to waits for the picture its zoom needs, keeps the zoom through a second switch before the first one's size is read, and draws a run of switches in one rectangle.

## Steps

- [x] 1. Stepping modes and switching the format in `ViewerState`
- [x] 2. The mode control: Photo, Shot and Side by side, each a click from any other, and S, Shift+S and the View menu the same way
- [x] 3. The format menu in Shot mode, with Up and Down (Previous Format, Next Format)
- [x] 4. The indicators: the photo's name on it in Shot mode, `shots` in the status bar, Previous Shot and Next Shot
- [x] 5. README and AGENTS.md
- [x] 6. Look at the toolbar in a window, launched with `IMANGOE_NO_FOCUS=1` once the user agrees

## Decisions

- **Three modes, one choice:** Photo (every file), Shot (one format of each name) and Side by side. The settings keep their two flags, `side_by_side` and `step_by_shot`, so nothing in the settings file changes: side by side keeps the mode it came from in `step_by_shot`.
- **Keys:** S turns side by side on, and off back to the mode it came from. Shift+S goes to Shot from either other mode, and from Shot back to Photo. Step by Photo has no key. The View menu lists Step by Photo, Step by Shot and Formats Side by Side, the one on checked. Nothing is greyed out but while editing.
- **The control:** GPUI Kit's segmented `ToggleGroup`, the mode on drawn in the accent. A click on the mode already on does nothing, and every click gives the keyboard back to the viewer. Below a window width the labels go and the icons stay (the window can be 640 wide).
- **The format menu**, in Shot mode only: a button naming the format shown by its extension, as `HIF` (Move by Format names formats so), whose menu lists the shot's photos, the one shown checked. Picking one shows it at the same zoom and the same part of the photo, selects it in the folder as a step does, and later shots open that format. Greyed out for a shot of one photo. Where the shot has no photo in the format kept, `no HIF` beside it says so.
- **Up and Down:** Previous Format and Next Format, in the Go menu after Last Photo, go round the shot's formats in folder order. Only in Shot mode, with other formats, not while editing; otherwise the key goes on, as Left and Right do while editing, to a slider that has the keyboard.
- **The name on the photo:** in Shot mode, `DSC01234.HIF` in the pane's top left, as side by side's cells have, full screen too, as full screen has no toolbar or status bar. Its id is `viewer-shot-name`, apart from `viewer-cell`, which the side-by-side tests count. It keeps the name on screen until the next photo's picture is there. Hidden while editing: the panel's header names the photo, and it would sit over what's retouched.
- **Status bar:** `3 / 120 shots` in Shot and Side by side (`1 / 1 shot` for one); photo by photo `5 / 240` as now. The toolbar's Previous and Next and the Go menu's items say Shot for Photo while stepping by shot.
- **Ahead of a switch:** in Shot mode, the shot's other formats get the picture Fit draws made ahead, as the photos next to it do, so a switch at Fit shows at once. Zoomed in, the new format's full picture is decoded on the switch; what's on screen stays until it has a picture, as through a step.

## Facts this plan relies on (checked)

- `ViewerState` (`crates/app/src/viewer/state.rs`) keeps `side_by_side` and `by_shot`; `steps_by_shot` is either. `regroup` puts the photos in shots again, keeping the photo open. `format` is the format a step to a shot opens (`lead`), set by the photo opened, a step photo by photo, `open_shown` and `keep_format`.
- `open_shown` keeps the zoom and the part in view for another photo shown side by side, whose size is known. Alone, the other format isn't shown, so its size isn't known until it's read: the zoom has to wait for it.
- `Viewer::go` (`crates/app/src/viewer.rs`) keeps what's on screen (`stale`, from `on_screen`) until the photos stepped to have pictures, takes what was made of them ahead (`sync_shown` from `neighbors`), and keeps the photos left as neighbors.
- `neighbor_paths` decides what's made ahead (`destination_shot` of the heading and back); `keep_neighbors` lets go of the rest.
- GPUI Kit 0.11's `Toggle` registers for the test helpers (`test_support`, role Button, `aria_toggled`), so tests click it by id. `ToggleGroup::single` clears an item clicked while checked: the handler ignores that. Its pressed colours are the theme's `accent`, faint in One Dark Pro; instance styles refine them.
- `Button::dropdown_menu` (`fill_row` in `viewer/edit_panel.rs`) opens a `PopupMenu` the tests read with `popup` and `choose`.
- `Command::label_when` gives a menu item another label by the `Availability`; `commands::tooltip` keeps the command's own.
- `commands.rs`' `the_selection_keys_work_in_both_views_and_left_and_right_in_the_grid` lists where Down is bound; the viewer adds itself there.
- The undo of a delete opens the viewer again on the format it kept (`reopen_format` in `crates/app/src/browser.rs`, from `browser/undo.rs`): it carries the format's extension too now.

## 1. Stepping modes and switching the format in `ViewerState`

- `Stepping` (`Photo`, `Shot`, `SideBySide`) from the two flags, and `set_stepping`, which regroups once.
- The format kept keeps the extension it was taken from (`KeptFormat`), for `no HIF`.
- `open_format(path)`: another photo of the shot open, stepping by shot alone. It becomes the photo open, its format kept; zoomed in, the rectangle the photo was drawn in is kept, and once the new photo's size is read, the zoom and pan draw it there, as `open_shown` does side by side.
- `other_formats`, for what's made ahead, and the format before and after, for Up and Down.
- Unit tests in `state.rs`.

## 2. The mode control

- `Viewer::set_stepping` in place of `toggle_step_by_shot`'s early return; both settings written in one `AppSettings::update`.
- The toolbar's `ToggleGroup` in place of the two buttons. Commands: Step by Photo (new), Step by Shot, Formats Side by Side, checked as the mode is.

## 3. The format menu, Up and Down

- The button and its menu, as `fill_row`; `Viewer::open_format`, as `go` does a step.
- Previous Format and Next Format on Up and Down, `in_viewer`, propagating where they don't apply.
- The other formats made ahead in Shot mode.

## 4. The indicators

- The name on the photo, `shots` in the status bar, Previous Shot and Next Shot.

## 6. Looked at in a window

- The debug build, launched with `IMANGOE_NO_FOCUS=1` on copies of the core's a6700 fixtures in a temp folder (two RAW+HEIF shots and an ARW alone), at 96 DPI, pushed behind the other windows. Its client area was captured with `PrintWindow` (`PW_CLIENTONLY | PW_RENDERFULLCONTENT`), which draws it behind the others too, and clicks and keys were posted to its window (`PostMessage`), so the desktop's foreground, mouse and keyboard were left alone. The settings file was backed up first and put back after, byte for byte, as the app writes the last folder and the way it steps.
- Seen, in One Dark Pro with a light accent and in GPUI Kit's light theme: the way on filled with the accent (black in the light theme), the others outlined; `HIF ▾` beside Shot, its menu listing the shot's photos with the one shown checked; the name in the pane's top left; `1 / 3 shots`; `ARW` greyed out with `no HIF` beside it on the shot of an ARW alone; at 100%, Down drawing the cut-down ARW at 382% in the HIF's rectangle and Up the HIF at 100% again; side by side with the cells' names and no menu or corner name; icons alone in a window 700 wide; while editing, the ways and the menu waiting, the way on faintly filled, no corner name.
- Once, the first Down after the first pick from the menu did nothing; it didn't happen again in the same steps, on a fresh launch, or in the headless test, which presses Up and Down right after a pick since. Taken as a quirk of messages posted to a window never made active.

## Tests

- `state.rs`: the modes, the format switch and its zoom, the extension kept.
- `browser.rs`: `steps_by_shot_with_the_format_open_shown_alone` rewritten, as the button isn't greyed out any more; switching modes from the toolbar, the keys and the menu; the format menu and Up and Down; the name on the photo after a step and a switch, full screen too, and not while editing; the status bar's `shots` where the tests read the place.
- `commands.rs`: the View and Go menus, Down's contexts, every menu under 20 entries.