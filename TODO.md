# To do

Work that's planned but not in a milestone yet. Each entry says what's
missing, what's known, and the ways to do it.

## Deleting a shot's other formats with it

Delete… on the browser's selection deletes the photos selected and no
others: an ARW selected without its HIF leaves the HIF, where side by side
the viewer offers every format of the name, and Rename… renames them
together.

What's known:

- The Delete dialog (`crates/app/src/delete.rs`) lists up to eight photos
  with a tick each, and sums up more as a count and their size.

Ways to do it:

1. Offer the photos of a selected name as one, as side by side does, so
   deleting `DSC01234.ARW` can take its HIF with it, as Rename… offers.
   Whether that's the default, or a tick in the dialog, is to decide.

## Listing the folder again when Explorer moves its photos

Photos cut here and pasted in Explorer stay listed here until F5: nothing
watches the folder. A drag out lists the folder again once the drop is done,
Explorer's work in the background included, but a cut has no such end.

Ways to do it:

1. When the window gets the keyboard back, and the clipboard no longer holds
   the files cut from the folder open, list it again.
2. Watch the open folder (`ReadDirectoryChangesW`), which would also catch
   photos added by the camera's software or another program.

## Folders changed outside the app, in the folder tree

The folder tree shows files added, removed or renamed outside the app, by
Explorer or the camera's software, only once their folder is listed again:
when the browser lists it as the open folder, on opening it or F5.

What's known:

- The tree lists a folder again whenever the browser lists the open folder
  (`FolderTree::relist`), and merges what it finds into what it shows
  (`TreeModel::relisted`), keeping what's expanded under it.

Ways to do it:

1. Watch the folders the tree shows expanded, with `ReadDirectoryChangesW`,
   and list one again when it changes. With the open folder watched, as in
   the entry above, the same watcher would serve both.

## Open the right-click menu from the keyboard

Shift+F10 and the Menu key don't open the menus: GPUI Kit's `ContextMenu`
opens only on a right press, or a long press.

What's known:

- GPUI on Windows reads the Menu key as `menu` (`VK_APPS`), so both keys can
  be bound.
- `commands::context_menu` builds the items without any pointer; the menus
  only need somewhere to open.

Ways to do it:

1. Bind both keys to an action that builds a `PopupMenu` from
   `context_menu` and shows it with `anchored()` at the focused entry's
   tile or row, which the views know as they draw it.

## More file commands

Not in the menus yet, each a command of its own in `commands.rs`:

- A right-click menu in the folder tree, for the folder or file under the
  pointer.
- Rename for several photos at once, with a pattern such as a name and a
  number.
- Recent folders under Move to… and Copy to…, as Explorer's Move to has.
- Export as JPEG for ARWs, from `core::export`, the camera's own full-size
  JPEG with its EXIF.
- Moving, copying and deleting folders with Move to…, Copy to… and Delete…:
  they act on the photos selected, and the folders selected with them stay,
  as their dialogs say. Paste and drops move and copy folders already,
  through `core::fileops::folders`, which these could use too.
- Sidecar files, such as an `.xmp` beside a photo, which the browser doesn't
  list, don't move or get renamed with it.

## Browse… opening on the folder typed

Browse… in Save as JPEG…, Move by Format, Move to… and Copy to… opens
Windows' folder picker wherever Windows last left it, usually on the folder
picked last, rather than on the folder in the field.

What's known:

- GPUI's `prompt_for_paths` takes no folder to start in: its Windows picker
  (`file_open_dialog` in `gpui-pre-windows` 0.3.14's `platform.rs`) never
  calls `IFileDialog::SetFolder`. Its `prompt_for_new_path` does, but asks
  for a file, not a folder.

Ways to do it:

1. A folder picker of the app's own in core: `IFileOpenDialog` with
   `FOS_PICKFOLDERS`, `SetFolder` on the field's folder, or the nearest
   folder above it that's there, run on a thread of its own as the shell's
   calls are, owned by the window. Tests would answer it through a double of
   `System`'s, as they do the shell, in place of
   `simulate_path_prompt_response`.

## Move by Format in the background

Move by Format shows its progress in its dialog, which stays until the move
is done: a large move to another drive, such as a card's photos to the PC,
keeps the browser out of reach for minutes.

What's known:

- The move is `run` in `crates/app/src/move_by_format.rs`, a loop that
  hands each photo to `core::fileops::move_file` in the background and tells
  the dialog's model (`MoveState`) what became of it. The model holds the
  progress and the report, not the view.
- The browser lists the folder again once the move ends, and nothing watches
  folders, so a folder open while photos move into or out of it is out of
  date until then.

- The browser runs Copy as JPEG and Delete as a job (`browser/job.rs`),
  shown in the status bar with Cancel, the file commands greyed out
  meanwhile, one job at a time.

Ways to do it:

1. Make the move a job, its report a notification or a dialog opened from
   it. The job lists again the open folder whenever a photo leaves or joins
   it. Browsing would go on, but the file commands would wait for the move.

## Undo and Redo, further

Undo and Redo cover the commands that change files, for as long as the app is
open. Left for later:

- Undoing a copy of a folder sends each file to the Recycle Bin on its own,
  then removes the folders the copy made: a large folder takes a while, and
  the Recycle Bin lists every file. Recycling the folder whole, when nothing
  was put in it since, would be one item, and quicker.
- A photo moved back to another drive can't be stopped part way: Cancel
  waits for the file under way, as the copy is checked before it takes its
  name.
- The history goes when the app closes. Keeping it would mean checking every
  change again at start, as files change meanwhile.
- A drag out isn't in the history: the program it's dropped on moves or
  copies the files, and Explorer keeps its own undo.

What's known:

- `core::delete::recycle` says where a file went in the Recycle Bin from what
  the shell tells the progress sink (`PostDeleteItem`'s `psiNewlyCreated`).
  When it doesn't say, the delete can't be undone, and the notification says
  to restore the photo from the Recycle Bin.

Ways to do it:

1. When the shell doesn't say, find the file by the `$I` files of the drive's
   Recycle Bin (`X:\$Recycle.Bin\<user>\`), the newest naming its path, as
   `delete::restore` reads them.

## Thumbnails of moved and renamed photos

The disk cache keys thumbnails by path, so photos that moved, or were
renamed or copied, get their thumbnails made again under their new path, and
the old entries stay until the cache trims them.

Ways to do it:

1. Have Move by Format, Move to…, Copy to…, Rename…, Paste, drops, Undo and
   Redo move or copy each photo's cache entries along: the cache can rename
   an entry to the new path's hash, rewriting the path in its header, since
   the size and modified time stay the same. A folder moved whole by a rename
   would need its photos' entries found by path.

## More of drag and drop

What a drag does now is in `AGENTS.md`. Not done yet:

- A drag with the right button acts as one with the left. Explorer then asks,
  on its drop, with a menu: Copy here, Move here, Create shortcuts here.
  The drop target knows the button (`MK_RBUTTON`), and the menu would be a
  `PopupMenu` at the drop's point.
- Dragging a photo out of the viewer: there, a drag pans the photo. A drag
  from a cell's name, or with a key held, could start one.
- Dragging as JPEGs, for a chat app: an ARW dropped on Discord goes as the
  30 MB raw, which it can't show. A drag that offers what Copy as JPEG makes
  needs the JPEGs before the drop, which takes a moment for a HIF; a data
  object can promise files (`CFSTR_FILEDESCRIPTOR` and
  `CFSTR_FILECONTENTS`) and make them when asked.
- Files that aren't files yet: a drop without `CF_HDROP`, as from a camera
  over USB (MTP), a zip file's contents or an email's attachment, is
  refused. Those come as `CFSTR_FILEDESCRIPTOR` and `CFSTR_FILECONTENTS`,
  read as streams.
- The path bar's folders could take drops, as Explorer's do.
- GPUI starts a drag once the pointer moves 2 pixels; Windows' own distance
  (`SM_CXDRAG`, `SM_CYDRAG`) is 4. A click that wobbles becomes a drag sooner
  than in Explorer. Should it show, the tiles and rows can notice the drag
  themselves, at Windows' distance, in place of `on_drag`.

## Edit mode, further

What the edit milestone (its plan is in the project's knowledge, "Edit
milestone: color grading in the viewer") left out, and what it did more
simply than it could:

- Keeping each photo's edit across restarts, or as the photo is left: an
  edit lasts while edit mode is open. Previous and My looks carry a grade to
  other photos.
- Grading several photos at once.
- Grading an ARW's raw data. An ARW is graded from its full-size embedded
  JPEG, the picture the viewer shows: 8-bit and processed by the camera
  already, so blown highlights and deep shadows can't be brought back. That
  needs RAW development, which the app doesn't do.
- Importing `.cube` LUT files.
- Asking about an edit not saved when the window closes, as Esc and Close
  Photo do.
- A double-click on a slider's track moves it with the first click, a step of
  the edit's history, before the second puts it back. A double-click on the
  thumb or the name takes no step on the way.
- Color grading's tints are a hue slider and a strength slider each, where
  Lightroom has a color wheel to drag across: a `canvas` like the curve
  editor's, hue round it and strength out from its middle.
- A gradient map's colors are evenly spaced from dark to light; the looks'
  own put theirs anywhere. Dragging a color along the strip would place it.
- The curve editor takes the mouse alone: no keys to nudge a point.
- My looks are shown newest first and can only be renamed or deleted: not
  put in an order of the user's, changed in place, or shared as a file. A
  look deleted can't be brought back.
- The looks strip takes the mouse alone: no keys go from look to look, trying
  each on the photo, nor from group to group. Its row scrolls with the wheel
  or a touchpad, without a scrollbar to show there's more of it.

## The crop tool, further

What the crop tool left out, in `crates/app/src/viewer/crop.rs`,
`viewer/tools.rs` and `core::geometry`:

- Straightening by any angle, as a slider or by dragging outside the crop, as
  Lightroom does. `Geometry` turns a quarter at a time; any angle needs the
  frame resampled, and a crop kept inside the turned photo's corners.
- Keys to nudge the crop, or a handle, a pixel or ten at a time; the tool
  takes the mouse alone.
- Zooming while the crop is chosen: the photo shows at Fit, so a crop is
  placed to a pixel only on a photo shown at 100% or more. The crop is never
  drawn smaller than 24 pixels on screen, so a tight crop of a full-size
  photo needs a second pass.
- Ratios of the user's own, as `2.35:1`, beside the eight offered.
- Guides besides the thirds while dragging, as a grid, the golden ratio or
  diagonals, and the thirds shown while the pointer is over the crop.
- Formats of a shot of different shapes cropped alike: the crop is kept as
  parts of each photo's frame, so the same part of a 3:2 ARW and of a 4:3 JPEG
  of the shot isn't the same ratio. An a6700's ARW and HIF are the same size.

## The retouch tools, further

What the retouch tools left out (their plan, "Retouch tools in edit mode", is
in the project's knowledge), in `core::retouch`, `viewer/selection.rs`,
`viewer/tools.rs` and `viewer.rs`:

- Choosing where a Remove's fill takes from: the fill built in takes from a
  window round its hole, 1.5 times the hole's thickness and at least 128
  pixels (`fill::window`), and LaMa from its square, the hole's longer side
  and 128 pixels each side (`fill/lama.rs`). Photoshop's content-aware fill
  lets the user paint where it may take from, or may not.
- LaMa on the GPU, if its second or two a fill feels slow: rten runs it on
  the CPU alone. ONNX Runtime with DirectML would run it on any GPU Windows
  has, but is a native library to ship beside the app; step 10 of the retouch
  plan measured ONNX Runtime on the CPU no faster than rten.
- On a large hole, LaMa's fill is softer than the photo round it, as it fills
  at 512 pixels and the fill is enlarged: the built-in fill's texture, or
  grain like the photo's, laid over it would match the rest.
- Stopping a LaMa fill under way: leaving edit mode, or deleting its Remove,
  stops it between pieces, as rten can't stop a run, so a second or two more.
- A Copy Retouch Areas command, putting the edit's areas on the clipboard as
  JSON, for `tools/fill-compare`'s masks (`samples/masks/<photo>-<name>.json`,
  an `Area`), so the holes compared are the ones drawn in the app.
- A polygon lasso, its sides straight from click to click.
- Retouches in the looks strip's thumbnails, which are made of the photo as
  edited, without them.
- Telling the user when a fill fails, as when the photo can't be read: its
  area stops shimmering, and nothing is filled. Nor is a click of the wand
  told when its picture can't be made: it selects nothing.
- A double-click on a local adjustment's slider, or its name, doesn't put it
  back, as the panel's sliders do.
- The Wand's Tolerance and Contiguous count for the next click: moving the
  slider doesn't pick the last click again, as Lightroom's range masks follow
  theirs.
- The Wand compares colors with the pixel clicked alone; the mean of the few
  round it would be steadier where there's noise. It picks from the photo's
  own colors, with the retouches before it, not as they're graded.
- What the wand picked of an area waiting for its fill shows in white, still,
  where a lasso's or a stroke's area shimmers: GPUI draws a picture at one
  opacity, as `Window::with_element_opacity` is private to it.
- Showing a retouch's area as a mask, as Lightroom's O shows one in red,
  rather than its outline, or for what the wand picked, a veil of white.
- Moving a retouch from one layer to another, as by dragging its row onto
  another layer's: layers move whole, and a retouch stays in the layer it
  was made in, unless its layer is merged down.
- A Remove of parts far apart lands part by part, but its whole area
  shimmers until every part shows: the shimmer could leave the parts done.
- A layer's opacity, or a blend of its retouches with the photo, as
  Photoshop's layers have: a layer only groups its retouches and hides them.

## Selecting the subject or the sky

The retouch tools select by hand, with a lasso, a brush or the wand. Lightroom
and Photoshop also select the subject, the sky or the people in a photo with a
click, through models trained for it.

What's known:

- A selection is shapes in the whole upright photo's coordinates, and
  `retouch::Shape::Bitmap`, what the wand picks, holds any mask of a picture
  of the photo as runs of its pixels: a model's mask can go into a selection,
  and a retouch, as it is.
- Remove fills with LaMa, run by rten in the app (`retouch::fill::lama`), its
  model in the setup: loaded with the first fill that asks for it, with its
  operators alone, let go of as edit mode ends. That holds for a model that
  selects too, as does what step 10 of the retouch plan found of ONNX Runtime,
  tract and rten.

Ways to do it:

1. A model that finds the subject (salient object detection), one that finds
   the sky (segmentation), or one that selects what's clicked (Segment
   Anything), run on a picture of the photo in the background, its mask a
   `Shape::Bitmap`, from Select Subject and Select Sky in the Tools menu's
   Selection submenu. Their licenses and sizes need checking first.

## The colour profile of a HEIF file

A JPEG's or PNG's ICC profile goes with its saved edit, but a HEIF file's
doesn't, nor with its Copy as JPEG: the a6700's HIFs say sRGB with an `nclx`
`colr` box, but a phone's HEIC can hold a Display P3 profile, in a `colr` box
of type `prof`, whose colours then look duller elsewhere.

What's known:

- `parse_property` in `crates/core/src/heif.rs` reads `colr` boxes of type
  `nclx` alone; the profile follows the type in a `prof` or `rICC` box.
- `core::jpeg::encode` takes an ICC profile, and `FullPicture` carries one.

Ways to do it:

1. Read the profile as a property of its own, find it on the main picture or
   its first tile, and give it to `FullPicture` and `write_heif_jpeg`.

## JPEGs a few percent smaller

The JPEGs the app makes use the standard Huffman tables. Tables made for each
picture would save about 7%, as measured on a test picture.

What's known:

- `jpeg-encoder` 0.6.1 makes such tables only with a scan for each
  component, which JPEG allows but few encoders write. zune-jpeg, the decoder
  `image` 0.25 uses, reads a flat picture written so over 200 levels off, as
  `jpeg::tests::decodes_alike_in_the_decoders_at_hand` describes; jpeg-decoder,
  FFmpeg and Windows read it right.

Ways to do it:

1. Ask `jpeg-encoder` for tables made for the picture with one interleaved
   scan, or tell zune-jpeg of what it misreads, then turn them on.

## Checking a move's copy on the disk itself

A move to another drive reads its copy back to check it, but Windows may
answer from its cache rather than the disk, and the card is read once.

Ways to do it:

1. Read the copy back with the cache bypassed (`FILE_FLAG_NO_BUFFERING`, in
   whole sectors), and the original a second time, before removing it. It
   about doubles a card's reading.

## Crisp pixels when zoomed in past 100%

Above 100%, the viewer blurs a photo's pixels into each other rather than
showing them as sharp squares, which makes focus hard to judge at 400% to
1600%. Photo viewers commonly show crisp pixels there, often as an option.

What's known:

- GPUI samples every picture bilinearly. Its DirectX sampler is
  `D3D11_FILTER_MIN_MAG_MIP_LINEAR` for all sprites, with no option per
  picture (`directx_renderer.rs` in `gpui-pre-windows` 0.3.14).
- The viewer draws the full picture with `paint_image` and lets the pane
  clip it (`render_picture` in `crates/app/src/viewer.rs`).
- Few photo pixels are in view at high zoom: a 2560x1440 pane shows 640x360
  of them at 400%, and 160x90 at 1600%.

Ways to do it:

1. Make an enlarged copy of the part in view on the CPU, each photo pixel
   repeated to whole screen pixels, and draw it 1:1, as the copies below 50%
   are made (`pictures::shrink`). It's at most the pane's size, about 15 MB at
   2560x1440, but has to be made again as the photo pans, so the blurred
   picture would stand in while dragging.
2. Enlarge the part in view by a whole factor on the CPU, such as 4x, and let
   GPUI scale the rest: each photo pixel becomes a square with edges only a
   screen pixel soft. A copy of a larger part lasts for more panning.
3. From 800% up, draw each photo pixel in view as a square with
   `paint_quad`: at most 320x180 of them, 57,600 squares, in a 2560x1440
   pane. There's no copy to make, but that's many squares a frame; measure
   it first.
4. Give GPUI a point-sampled picture. That's a change to the pinned GPUI Kit,
   so a fork until upstream takes it.

To decide: from which zoom pixels show as squares, and whether it's a
setting.

## A log of the installed app's panics

A panic in the installed app ends it without a word: the window goes, and
nothing says why or where.

What's known:

- Release builds are Windows programs without a console
  (`windows_subsystem = "windows"` in `crates/app/src/main.rs`), so what they
  write to stderr, a panic's message included, goes nowhere. Debug builds
  print it to the terminal that started them.
- A release build's function names are in its PDB, beside the build in
  `target\release\imangoe.pdb` (4 MB with `strip = true`), which the setup
  doesn't install: a backtrace of the installed app would have addresses
  alone once that build's PDB is gone.
- GPUI reports its own errors through the `log` crate, and the app sets no
  logger, so those go nowhere in either build.

Ways to do it:

1. A panic hook (`std::panic::set_hook`) that appends the message, where it
   happened and a backtrace to a log in `%LOCALAPPDATA%\imangoe\logs`, kept
   small, and a notification at the next start that offers to show it. The
   uninstaller would remove the folder, as it does the thumbnails.
2. A logger for the `log` crate writing to the same file, warnings and errors
   alone in a release build, so GPUI's errors are there too.
3. Function names in the backtrace: the setup installs the PDB beside the
   exe, or `just local-deploy` keeps each build's, to read the addresses with
   later.

## Pin to Start through package identity

Help > Pin to Taskbar, and the installer's tick, pin the app to the taskbar,
but nothing pins it to Start: the user right-clicks it in Start's list of
apps.

What's known:

- An app asks to be pinned to Start through `StartScreenManager`
  (`RequestAddAppListEntryAsync`), which takes the request only from an app
  with package identity. Unlike `TaskbarManager`, it has nothing for a
  desktop app known by its AppUserModelID alone.
- A desktop app gets package identity from a sparse package: an MSIX that
  names the exe and installs nothing of its own, registered with the folder
  the exe is in (`Add-AppxPackage -Register ... -ExternalLocation`). Windows
  takes it only signed with a certificate the PC trusts: one of the user's
  own, added to the machine's Trusted People once, as an administrator, or
  one bought from a certificate authority.
- The exe's manifest has to name the package (its `msix` element: the
  publisher, the package's name and the app's ID in it). GPUI embeds a
  manifest of its own (`gpui-pre`'s `windows-manifest` feature, on by default,
  which GPUI Kit gives the app no way to turn off), so the element would be
  merged in after linking, with the Windows SDK's `mt.exe`.
- The package's app gets an entry of its own in Start, besides the
  installer's shortcut, and an app ID of its own, the package's: Pin to
  Taskbar and Open with, which go by `Spoorn.Imangoe`, would go by that.

Ways to do it:

1. A sparse package the installer registers, signed with the user's own
   certificate, with Help > Pin to Start asking `StartScreenManager` as Pin to
   Taskbar asks `TaskbarManager`, and the installer's Start menu shortcut
   dropped for the package's entry.
2. The whole app packaged as an MSIX, in place of the Inno Setup installer.
