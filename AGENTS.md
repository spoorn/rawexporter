# AGENTS.md

## Goal

imangoe is a desktop photo browser and viewer in Rust, built around a Sony
a6700 (ILCE-6700) workflow, targeting Windows. It works like FastStone Image
Viewer or XnView MP: browse the filesystem like a file explorer, see ARW raws
and HIF files next to JPEG and PNG in one place, double-click a photo to focus
on it, and run actions on it. Actions are added over time, starting with move,
copy and convert.

Scope for now:

- Formats: JPEG (`.jpg`, `.jpeg`), PNG, HEIF (`.hif`, `.heif`, `.heic`) and
  Sony RAW (`.arw`). Extensions match case-insensitively; the camera writes
  `.ARW` and `.HIF`. The thumbnail grid and Details table show folders and
  these files only; the folder tree shows every file, as a file explorer does.
- ARW displays the camera's embedded JPEG, and edit mode grades that JPEG. No
  RAW development (demosaicing).
- Edits are color grading, turning a quarter at a time, mirroring and
  cropping, and retouching: removing part of the photo, filled from around
  it by LaMa, an AI model run on the CPU, or a content-aware fill of the
  app's own, blurring or pixelating it, or giving it Light & Color of its
  own, in the viewer's edit mode, saved as new JPEGs; the photo never
  changes. Not yet:
  straightening by any angle, selecting the subject or sky by a model, keeping
  an edit with its photo, or a catalog database.

## Current state

The app is an explorer with a first viewer: a menu bar, a folder tree, a path
bar, the open folder as a grid of thumbnails or in a Details table, with
multi-selection and keyboard navigation in both, and a status bar, plus
Settings and Keyboard Shortcuts dialogs. It's light or dark as Windows is, or
always one of them, dark in One Dark Pro, in an accent of the user's, or
Black, the title bar too on Windows 11. The window and the executable have the
app's icon, a lens whose blades are a mango's colors, with a leaf on its rim,
at each size Windows shows it, and Help > Pin to Taskbar has Windows ask the
user to pin the installed app. An Inno Setup installer installs it for the
user, with a Start menu entry, Open with for its photos and Browse with
imangoe on folders and drives in Explorer, and on its last page a tick that
has the app ask to be pinned as it opens: `just local-deploy` builds the
working tree's release build and opens its setup, to install it over the
install there. Several windows of the app may be open at once, each a process
of its own, and each saves only the settings changed in it. All four formats
get thumbnails, which are kept on disk, so a folder shown before shows them at
once. The Details table also shows each image's dimensions and date taken, the
tree follows cards put in and taken out, and the browser opens the way it was
left, or on what its command line names: a folder or drive, or a photo in
the viewer with its folder behind it. The tree lists each folder's files
under its folders, every file, and highlights the entry selected in the
folder where it shows it; a
double-click there opens a folder, a photo in the viewer, or another file in
its app once a dialog has asked. Double-click or Enter on a photo opens it in
the viewer, fitted to the window, which zooms and pans, steps through the
folder's photos with the ones next to it made ahead, and shows a photo full
screen; Esc goes back.
Formats Side by Side shows the photo with the folder's other photos of the
same name, such as an ARW with its HIF, in cells that zoom and pan together.
Step by Shot steps from name to name with the photo shown alone, and either
way a step shows the next name in the format open, or another of its formats.
The toolbar has the three ways of stepping as one control, photo by photo, by
shot and side by side, the one on in the accent, and stepping by shot alone,
a menu of the shot's formats, which Up and Down go round too, the one picked
shown where the last was, at the same zoom, with its name on the photo.
Delete moves the photo shown, or side by side or by shot the formats ticked,
to the Recycle Bin after asking, or on a drive without one, as the camera's
card, deletes them for good once the dialog has said so. Move by Format moves
the folder's photos, or those selected, into a folder for each format, such
as the ARWs to one and the HIFs to another, making the folders, and says
how it went. Right-click menus, in both views and the viewer, and the File
and Edit menus have the file commands for the selection or the photo shown:
Cut, Copy and Paste of files as in Explorer, Copy as JPEG, Copy Path, Rename…
(with the other formats of a shot), Move to…, Copy to…, Delete…, Show in
Explorer, Windows' Properties and Photo Details…, and for the folder New
Folder… and Delete All Photos…. Copy as JPEG and Delete run as a job, shown
in the status bar, the viewer's too, with its progress and a Cancel button,
while the commands that change files or the clipboard wait. Paste takes files
of every kind and folders with everything in them, merging with what's
there, as Explorer does. Files and folders drag in and out as in Explorer:
the selection drags out to Explorer, a chat or an editor, and what's dragged
in, from those or from the app itself, moves or is copied into the folder,
tile, row or tree folder it's dropped on, as a paste does. Undo (Ctrl+Z) and
Redo (Ctrl+Y) go back and forth through what the commands that change files
did, renames, new folders, deletes, moves, copies, pastes and drops, as a job,
never over anything, naming what couldn't be undone. The View menu sorts, and
makes the thumbnails' tiles 3:2, the camera's shape, or square. Edit Photo (E)
opens an edit panel beside the photo in the viewer, and a strip of looks under
the photo: 38 built-in looks, shown as thumbnails of the photo, which the
photo shows while the pointer rests on one, and My looks, edits saved as looks
of the user's own with Save as Look…, kept in the settings. The strip folds to
a bar (L). The panel, whose edge drags it wider or narrower, has the look
picked with its Amount at the top, then the Light and Color sliders, the color
mixer, a palette of colors to pull toward, color grading, a gradient map of
colors picked, curves over the histogram, a vignette and grain, which the
photo follows as they move, each section's header saying what it changes and
resetting it alone; the edit's own Undo and Redo, Show Original and Reset;
Save as JPEG… into a folder typed or picked, which it shows in full, beside
the photo at first and then where the last save went, which Undo takes back,
and Copy of the edit as a JPEG. Esc leaves, asking about an edit not yet
saved. A rail of tools on the photo's left, and a Tools menu, have Crop (C,
from the viewer too): the photo shows whole and turned, with the crop over it
to drag by its handles, move or draw anew, keeping an aspect ratio picked in
the panel, which also turns and mirrors the photo; Enter applies it and Esc
takes it back. Rotate and Flip work outside the tool too, and the JPEG saved
is turned and cropped as the photo shows. The rail and the Tools menu have
the retouch tools too: the Lasso (Q), the Brush (B) and the Wand (W) select
part of the photo, which a bar beside the selection removes, filled from
around it, blurs, pixelates or gives Light & Color of its own, and Heal (J)
takes out a spot or a stroke at once. A Remove fills with LaMa, an AI model
the setup carries, run in the app by rten, or with a content-aware fill of
the app's own, as each tool's Fill with says, LaMa but for Heal at first,
parts of it far apart each on its own. Each retouch is a step of the edit,
goes into the active layer of the panel's Layers, the first making Layer 1,
each layer with an eye that hides its retouches, and shows at any zoom, in
any crop, and in the JPEG saved. The Lasso's and the Wand's Selection says
what they do with no key held: New, Add or Subtract.
Edit Whole Shot (Shift+E) edits every format of a name with one edit, side by
side, and saves a JPEG of each; a cell's right-click menu edits that format.

The repo started as `rawexporter`, a command-line tool that extracted the
embedded JPEG from ARW files; the checkout folder still has that name. The
tool has been removed, and its code is the start of `core`:

- `crates/core/src/arw.rs` reads the ARW's TIFF IFD chain by seeking, and
  lists every embedded JPEG with its size, plus the orientation. An a6700 ARW
  holds a small thumbnail, an HD preview and a full-size 6192x4128 JPEG.
- `crates/core/src/jpeg.rs` reads JPEG frame dimensions and inserts an EXIF
  segment, replacing any existing one, without touching the image data. Its
  `encode`, through `jpeg-encoder`, makes every JPEG the app makes of a
  picture, at `QUALITY` (95): baseline, 4:4:4, one interleaved scan with the
  standard Huffman tables, each coefficient rounded to its step, with a JFIF
  segment, then the EXIF and an ICC profile when given. `image`'s encoder cuts
  each coefficient short before rounding it. Tables made for the picture would
  save a few percent, but `jpeg-encoder` then writes a scan for each
  component, which `image`'s decoder, zune-jpeg, reads tens of levels off on
  flat areas.
- `crates/core/src/metadata.rs` copies the ARW's standard EXIF fields with
  `kamadak-exif`, dropping MakerNotes. For a JPEG of pixels turned upright
  (`encode_upright_exif`), Orientation is 1; where the stored orientation
  turned them, and always for pixels an edit crops or turns
  (`encode_edited_exif`), SubjectArea and SubjectLocation go, as they're in
  the stored picture's pixels.
- `crates/core/src/export.rs` writes an ARW's embedded JPEG to a file of its
  own, through `fileops::write_new`, never over anything, even a file made
  meanwhile. Copy as JPEG makes an ARW's JPEG with it; it becomes the app's
  ARW → JPEG action too, which will replace a file only through the Recycle
  Bin.

For the explorer, `core` also has:

- `crates/core/src/format.rs`: the four formats, recognized by extension and
  by their first bytes.
- `crates/core/src/browse/`: the drive list and whether it has changed
  (`drives_changed`), what kind of drive a path is on (`drive_kind`), a
  volume's serial number (`volume_serial`), which tells one card from another
  in the same reader, folder
  listings and sort orders, and `shot_key`, which says which files of a
  folder are one shot: the file name without its extension, in lower case. A
  listing has folders and photos, or with `ListOptions::all_files`, as the
  folder tree asks, every file, the others as `EntryKind::File`.
  `Entry::is_image` tells a photo; code that decodes or acts on photos goes by
  it rather than by "not a folder".
- `crates/core/src/delete.rs`: deleting photos. `recycle` moves files to the
  Recycle Bin through the shell's `IFileOperation` (`delete/windows.rs`, COM
  on a thread of its own) and stops the shell from deleting any of them
  outright: a file it can't recycle, as on a card, stays where it is and comes
  back as `Outcome::NoRecycleBin`. One that went is `Outcome::Recycled`, with
  where it went when the shell said: its `$R` file in the Recycle Bin, which
  the progress sink's `PostDeleteItem` gives (`psiNewlyCreated`, read with
  `SIGDN_FILESYSPATH`). `restore` puts one back, as the Recycle Bin's Restore
  does: only if the `$I` file beside it names where it's going, with the
  rename that never replaces, then removes the `$I` file and tells the shell
  (`SHChangeNotify`). It reads both kinds of `$I` file, Windows 10's and the
  earlier one (`original_path`). `delete_permanently` deletes for good, never
  a read-only file, and `has_recycle_bin` says beforehand whether a folder's
  drive has a Recycle Bin: fixed drives only.
- `crates/core/src/fileops.rs`: moving files. `move_file` moves one into a
  folder with a rename that never replaces a file (`MoveFileExW` without
  `MOVEFILE_REPLACE_EXISTING`, in `fileops/windows.rs`, given both paths in
  their `\\?\` form so a path of any length goes; a hard link elsewhere, for
  the tests). To another drive it copies, named streams too, as the
  `Zone.Identifier` mark of a file from the internet (`named_streams`,
  `FindFirstStreamW`), reads the copy back to check its CRC-32, and only then
  removes the original. Meanwhile it holds the original open, on Windows for
  reading alone (`open_to_move`: `FILE_SHARE_READ`, with the right to
  delete), and each named stream it copied (`open_stream_to_move`), so
  nothing else can write to them, delete it or put another file in its
  place, and it removes it through that handle (`delete_open`, a
  `FileDispositionInfo`): what goes is what was copied, unless a stream was
  added meanwhile, which its streams listed again just before tell
  (`CHANGED_WHILE_MOVED`). Elsewhere, for the tests, it removes it by its
  path only while that's the same file, unchanged. A link, as a symbolic
  link, moves as itself in a rename on its drive, and stays rather than go
  to another (`LINK_STAYS`): copied, it would be the file it leads to,
  removed from where that is. An original whose streams of its own the
  other drive can't keep, as a card's FAT can't, stays (`STREAMS_STAY`);
  `Zone.Identifier` alone is dropped there, as Explorer drops it. A drive
  that won't say whether it keeps streams, as a network share, is taken not
  to, and the original's are listed all the same: a listing that fails, but
  for finding none, keeps the original where it is. An original
  that stays, as a read-only one, says whether its copy replaced a file
  (`Outcome::CopiedOnly`'s `replaced`). A file of the same name is
  skipped, kept beside it with a number, or replaced (`OnConflict`), sent to
  the Recycle Bin through the recycle step it's given, which in the app is
  `delete::recycle`. A paste or a drop merges instead (`OnConflict::Merge`):
  the same file there, by its size and a modified time at most two seconds
  apart, as a card's FAT keeps times, stays, and so does the original, moving
  too (`Outcome::AlreadyThere`); a different one stays, and the new one takes
  the first number free, or that of the same file; one copied into its own
  folder always takes a number. `make_folder` makes a destination, saying
  which folders it made, and `what_is_at` says what's at one, for the
  dialogs' hints: for a path that isn't there, the nearest folder above it
  that's there decides, a file there being `Found::FileAbove`.
  `make_folders` makes a folder for files to be saved in, the photos' own
  folder too, as Save as JPEG does: each missing folder in turn, from the
  drive down, with `create_dir`, saying only those it made, not one another
  program made meanwhile, and removing those again if one can't be made.
  `remove_folders_made` removes them again while they're empty, when
  nothing was saved in them, and `names_in` lists the names of everything in
  a folder, hidden ones too, which a file made there can't take. `copy_file`
  copies the same way on any
  drive, keeping the original. `move_to` and `copy_to` move and copy to a
  name given, never over
  anything there, for Undo and Redo. `rename` and
  `rename_all` (a shot's formats, all or none, undone if one fails) and
  `new_folder` never replace anything, and `name_problem` says why Windows
  wouldn't take a name. `write_new` writes a new file through a temp file
  that takes its name with the rename that never replaces, for Copy as JPEG,
  the export and Save as JPEG. `same_drive`, `same_path` and `is_within`
  compare paths as Windows does, by their text alone, `is_one_file` says
  whether two paths lead to one file, by its volume's serial number and its
  index there, and `look_at` says what's at a path without Windows asking for
  a disk that isn't in its drive.
- `crates/core/src/fileops/folders.rs`: moving and copying folders with
  everything in them, for a paste or a drop. `plan_folder` plans one as
  `Step`s. A move on the same drive to a name that's free is one rename
  (`MoveFolder`); otherwise the folders are made (`MakeFolder`, which merges
  into one of the same name), each file is moved or copied, merging (`File`),
  and for a move, each folder it emptied is removed once nothing is left in
  it, the deepest first, and only once the folder it was emptied into is
  there (`RemoveEmptied { from, to }`; never a recursive delete). A file of
  the folder's name in the way, or a copy into the folder it's in, gives it a
  number at the end of its name, as `2026.11.29 (2)`. Links and junctions
  aren't followed: they stay. Planning stops once its Cancel is set, within a
  folder's listing too (`CANCELLED`). `run_step` runs one step; a
  `MoveFolder` that meets another drive hands back the steps that take its
  place (`Done::Planned`), as the drive can't be told from the paths for
  certain.
- `crates/core/src/undo.rs`: undoing and redoing what the file commands
  changed. A `Change` is one change: files renamed (a shot's formats
  together, each with its `Stamp` under its new name), a folder made, a
  folder a move emptied and removed, a file sent to the Recycle Bin (with its
  `Stamp` once an undo put it back, `restored`, so a redo deletes nothing
  else of its name), a file moved (with its `Stamp` where it went) or a
  folder moved whole, a copy made, with its `Stamp` (size and modified
  time), or a file
  made, as Save as JPEG writes one (`MadeFile`, from `made_file`), which an
  undo sends to the Recycle Bin and a redo puts back from there. A move or
  copy that replaced a file keeps where it went in the Recycle Bin
  (`Replaced`), a move whose read-only original stayed too. `undo` and `redo`
  run one, against a `RecycleBin` of closures (recycle, delete for good,
  restore), and say what became of it (`Ran`): done, with the change to keep
  for going the other way; done for good, with nothing to keep (`Final`), as
  a JPEG deleted for good; failed, with why; or a copy Windows wouldn't take
  into the Recycle Bin (`Refused`). Nothing goes over anything: a name taken
  now, a copy, or a file moved or renamed, changed since or another file in
  its place (`CHANGED_SINCE_MOVED`, `CHANGED_SINCE_RENAMED`), a folder with
  something in it, or a file no longer in the Recycle Bin fails the change. A
  copy is deleted for good only while its original is where it was, as it
  was (`original_is_there`), and isn't the copy itself, as through a link
  (`ORIGINAL_IS_COPY`, by `fileops::is_one_file`), so it's never the last
  one. `step_change` and `file_change` say what a step of
  a paste or drop, or a file moved or copied, changed, and `Change::effects`
  what undoing or redoing it did to what's where, for the browser. `volumes`
  reads the serial number of each card or drive the changes are on, and
  `drive_problem` finds one that's gone, as a card taken out
  (`DriveProblem::Missing`), or that's another one now, as another card in
  the same reader (`DriveProblem::Other`).
- `crates/core/src/clipboard.rs`: the clipboard's files, and a photo's
  picture. `put_files` puts files there as Explorer's Copy does
  (`CF_HDROP`), or as its Cut, with "Preferred DropEffect" saying move, and
  with a photo, promises its picture: `CF_DIB`, and "PNG" for a PNG photo,
  set with no data, which Windows asks the clipboard's owner for once a
  program pastes it (delayed rendering). The owner is a hidden window on a
  thread of the module's own (`clipboard/windows.rs`), which decodes the
  photo then, at full size, the right way up, into a 24-bit bottom-up DIB,
  over white where it's transparent. `shutdown`, as the app quits, has it make
  what's still promised before it goes. The copy is marked not for Windows'
  clipboard history or its cloud clipboard, which would otherwise ask for the
  picture after every copy. A promise that doesn't take leaves the files
  copied. `files` reads files back, with whether they were cut, `has_files`
  says whether there are any without opening the clipboard, and
  `clear_files` empties it once a cut is pasted. Copy as JPEG's `JpegBatch`
  makes a JPEG of each photo in `temp_folder`, one at a time (`jpegs_for`
  makes them all, `jpeg_for` one alone), each a `Shared`: the JPEG and what
  it's made of (`MadeOf`). A HIF gives one made of its picture at
  `jpeg::QUALITY`, with its EXIF and Orientation 1. An ARW gives the JPEG of
  the HIF of its shot when one is beside it (`heif_of_shot`: a HEIF file of
  the same `shot_key`, by its extension and first bytes, each folder read
  once a batch), which holds far more of the camera's picture than its own;
  without one, or if that HIF can't be read, even its first bytes, as when
  another program has it open (`CameraJpegInstead`, with why), the camera's
  JPEG with its EXIF. A JPEG or PNG is the photo itself. Both
  formats of a shot get the one JPEG, given once a batch. `edited_jpeg_for`
  makes one of a photo as an edit grades it, `DSC00273 edit.jpg`, through
  `grade::edited_jpeg`, numbered while the name is taken. A photo copied
  again gets the JPEG made before, found by the name and modified time of
  what it's made of; an ARW and the HIF of its shot have both the same, so
  the JFIF segment a JPEG encoded here has, and the camera's lacks, tells
  theirs apart. The newest `JPEGS_KEPT`
  stay, and all of the last batch, as a chat app may read a file pasted into
  it only when the message is sent. `remove_old` clears what's a day old at
  start, going on Windows by when a file was made, as a JPEG has its photo's
  modified time. GPUI's own clipboard writes only the registered "PNG"
  format, which many programs don't paste, and no files. A chat app pasting a
  77 MB DIB makes a PNG of it, over Discord's 20 MB: with a file there too, it
  sends the file instead.
- `crates/core/src/shell.rs`: Show in Explorer (`SHOpenFolderAndSelectItems`,
  or the "explore" verb for a folder alone), Windows' Properties window
  (the "properties" verb, `SHMultiFileProperties` for several), and opening
  a file in its app. `opener` says beforehand what opening one does
  (`Opener`): a program, by the extensions `PATHEXT` lists, the app Windows
  names (`AssocQueryStringW`, `ASSOCSTR_FRIENDLYAPPNAME`), a kind it knows by
  a key under `HKEY_CLASSES_ROOT` but names no app for, as a shortcut, or one
  with no app. The shell's own calls can't tell the last two apart: they
  answer for any kind. `open` is `ShellExecuteExW` with the default verb, from
  the file's folder, without `SEE_MASK_FLAG_NO_UI`, so the shell asks which
  app to use for a kind with none, warns about a program downloaded from the
  internet, and says itself what went wrong, as for a double-click in
  Explorer: only a file gone fails. In `shell/windows.rs`, every call runs on
  one thread kept for the app's life, COM as an STA, pumping messages between
  calls: the Properties window runs on a shell thread and may call back into
  the one that opened it.
- `crates/core/src/dragdrop.rs`: dragging files out of the window and
  dropping files in. `verdict` is Explorer's rule for a drop, from the paths
  alone, so it's quick at every move of the pointer: Ctrl copies, Shift
  moves, neither moves on the same drive and copies from another; Alt or
  Ctrl with Shift (shortcuts), and effects the source doesn't allow, are
  refused, as are a folder into itself or one in it, a move of files all in
  the folder already, and a whole drive. `Verdict::description` is what the
  pointer says, as `Move to %1` with the folder's name to put in.
  `drag_picture` makes the picture under the pointer: the thumbnail shrunk to
  `PICTURE_SIDE`, with the number of items in a badge, digits of a 5×7 font
  of its own. In `dragdrop/windows.rs`, `start_drag` leaves the drag to a
  hidden window of the UI thread's own, woken by a posted message, whose
  handler runs `SHDoDragDrop` once GPUI's handler that started the drag has
  returned: the drag's loop takes the thread's messages, which GPUI can't do
  from inside its own handling of an event. The files go as the shell's data
  object for them (`SHCreateDataObject` with the items' IDs, from
  `shell::windows::Pidl`, and `CF_HDROP` if it lacks it), wrapped
  (`Outgoing`) to answer `IDataObjectAsyncCapability`, so Explorer moves or
  copies them in the background and says when it's done; `ended` is called
  then, or once the drag returns. The picture goes through
  `IDragSourceHelper2` with drop descriptions allowed, its colours straight:
  `InitializeFromBitmap` multiplies them by their opacity itself (`bgra`).
  `register_drop_target`
  puts the app's drop target on the window in place of GPUI's
  (`RevokeDragDrop`, then `RegisterDragDrop`): it reads the paths
  (`clipboard::paths_in`, which reads a list in UTF-16, or one an old program
  wrote in the ANSI code page in that code page, `MultiByteToWideChar`), asks
  the app's `DropHandler` at each move, sets
  the effect and the drop description, has `IDropTargetHelper` draw the
  drag's picture over the window, and once the app takes a move, tells the
  source `DROPEFFECT_NONE` and a "Performed DropEffect" of none, with a
  "Logical Performed DropEffect" of move, as Explorer does after a move of
  its own, so the source removes nothing.
- `crates/core/src/title_bar.rs`: the window's title bar, which Windows
  draws, in the app's theme. `color` sets whether it's dark, which Windows
  draws its minimize, maximize and close buttons for, and its color, its
  title's and its border's (`TitleBar`, of `Rgb`s), through the Desktop
  Window Manager (`DwmSetWindowAttribute`, in `title_bar/windows.rs`).
  Windows 10 takes only whether it's dark; the colors are Windows 11's, and
  Windows 10 refusing them isn't an error. Elsewhere it does nothing.
- `crates/core/src/taskbar.rs`: pinning the app to the taskbar, as Windows
  lets an app ask the user to, through the Windows Runtime's
  `TaskbarManager` (`taskbar/windows.rs`, the `windows` crate's `UI_Shell`).
  `pinning` says whether the app can ask now, or is pinned (`Pinning`), in
  the order Microsoft's sample asks: whether this Windows takes a desktop
  app's request (the `ITaskbarManagerDesktopAppSupportStatics` factory, and
  no token wanted, `token_required`, read from the registry as Microsoft's
  own check reads it: builds before 26100.7705 and 26200.7705 wanted one from
  Microsoft), whether it's pinned (`IsCurrentAppPinnedAsync`, waited for),
  then whether it may ask (`IsPinningAllowed`, false for an app without a
  Start menu entry of its AppUserModelID). It asks the shell, off the UI
  thread; the `windows` crate joins the process's multithreaded apartment
  for it. `request_pin` makes the request, which Windows takes from the UI
  thread alone, with the window in front, and gives the answer to `await`:
  `IAsyncOperation` is `IntoFuture`. Elsewhere than on Windows the app can't
  ask.
- `crates/core/src/details.rs`: `photo_details`, for Photo Details…: the
  file's size, times and read-only attribute, `image_info`, and labelled EXIF
  lines (camera, lens, exposure, flash, time zone, GPS). An ARW's EXIF is
  read from its first IFD and the EXIF and GPS IFDs alone, never the
  pictures.
- `crates/core/src/heif.rs`: reads a HEIF file's item list by seeking (the
  pictures, their properties, thumbnails and grid tiles) and decodes a picture
  to RGBA (`decode`), or to 16-bit RGB for an edit saved (`decode_as`, by its
  `HeifPixel`), cropped and turned the right way up. The HEVC data goes to
  `hpvcd`, and `heif/convert.rs` makes its YCbCr RGB (`Conversion`, for
  BT.601, BT.709 and BT.2020's matrices in either range, from
  `VideoFrame::to_yuv`): each colour sample blended across the pixels it lies
  between, as HEVC places them, and rounded once. `hpvcd`'s own conversion,
  which other matrices and monochrome still take, cuts a 10-bit picture to 8
  rather than rounding, and gives a 4:2:2 picture's colour sample to two
  pixels alike. Each tile of a grid is converted alone, so at its right edge
  its last colour sample stands alone, a column at each seam. The colours go
  straight into the rows they're given (`convert_into`), as far across and
  down as those reach, in bands of rows shared out among threads: a picture
  alone's rows, or a tile's part of its grid's picture (`tile_parts`), so
  nothing is cropped or copied into place after. The samples past a
  corner's right and bottom edges blend into it as they would into the whole
  picture.
- `crates/core/src/info.rs`: `image_info`, an image's size the right way up
  and its date taken, from headers and EXIF alone, for the Details table.
- `crates/core/src/thumbnail/`: thumbnails of all four formats, the queue that
  decides which to make next, and `ThumbnailCache`, which keeps them on disk.
  A request names the file with its listed size and modified time, so a
  changed file is a new request. `preview` reads a quick first picture for
  the viewer without using this cache. `full_picture` (`full.rs`) gives a
  photo's full picture at the precision its file has, for an edit saved
  (`FullPixels`): 16-bit RGB for a HIF, 16 bits for a 16-bit PNG, with its
  alpha, and 8-bit RGBA otherwise, with the ICC profile a JPEG or PNG has,
  if it's of RGB colours (`rgb_profile`): one of grey or CMYK would misname
  the RGB JPEG made of it. A JPEG's RGB becomes RGBA in bands of rows on up
  to eight threads (`rgba_of`), unless the caller keeps the work on its own
  thread, as the thumbnail grid does. `swap_red_and_blue` makes RGBA pixels
  BGRA, as the app draws them, the same way.
- `crates/core/src/parallel.rs`: work on a large picture shared out among
  threads in runs of whole rows or pixels (`in_parallel`), as many as there's
  work for (`threads`): grading, a HEIF's colours, and copying pixels from
  one layout to another, which goes at memory's pace beyond eight threads
  (`COPYING`): a full-size picture became RGBA in 13 ms on eight, 11 on 28,
  and 52 on one as the `image` crate does it.
- `crates/core/src/geometry.rs`: the shape of an edit, for the crop tool. A
  `Turn` is one of the eight ways a picture can lie: mirrored left to right or
  not, then turned clockwise a quarter at a time (`rotated`, and `flipped`
  left to right or top to bottom, as what's shown is turned or mirrored). A
  `Crop` is the part kept, its edges as parts of the turned picture's width
  and height, so it's the same part of a fitted picture, the full one and
  another format of the shot; `Crop::of_pixels` and `pixels` go to and from
  whole pixels, which round back exactly. Its edges lie on a grid of 2⁻³²
  (`GRID`), which `1 - edge` keeps exactly, so turns and mirrors bring a crop
  back as it was. A `Geometry` is a turn with a crop,
  its default leaving the photo as it is; `rotated` and `flipped` carry the
  crop with what the picture shows (`with_turn`), `frame` gives the size of a
  picture turned and cropped, and `mapping` works out, for a picture of one
  size, which of its pixels each pixel of the frame is (`Mapping`, an origin
  and a step across and down, so a row of the frame is a run of the picture's
  pixels by a fixed step, `Mapping::row`, or side by side where the picture
  isn't turned or mirrored, `Mapping::run`, which `gather` copies and
  `Pipeline::render` reads whole: read pixel by pixel, a full-size render was
  about 9% slower). `gather` makes the frame of a picture of any number of
  samples a pixel, its rows shared out among threads for a large one, as
  copying goes (`COPYING`). `upright_point` takes a point of the frame, as
  parts of its width and height, to the upright picture's, through the crop
  and the turn back, as the pointer over a photo turned and cropped needs,
  and `frame_point` the other way.
- `crates/core/src/grade/`: color grading, for the viewer's edit mode. A
  `Grade` holds every setting of the edit panel, the vignette's and grain's
  shapes among them (`Vignette`'s size and feather, `Grain`'s size), and its
  default changes nothing; `Grade::scaled` is a look at an amount, each
  setting moved from neutral as far as its slider goes, shapes staying.
  `Grade::clamped` keeps one read from a file within its sliders. A grade goes
  to JSON and back with `serde`, leaving out what's where it starts. An `Edit`
  is a look at its amount, the look's grades in turn (one for a built-in look,
  those of the edit it was saved from for one of My looks), with the panel's
  settings on top, its `Geometry`, how the photo is turned, mirrored and
  cropped, and its `retouches` (`crate::retouch`), made of the photo upright
  before that, both of which grading ignores; `Edit::as_look` is the edit as a
  look of its own, for Save as Look…, without the geometry or the retouches.
  `Pipeline` works out what
  each color becomes, each grade a `Stage` in turn (`stage.rs`, the math in
  `color.rs`): white balance,
  exposure, contrast, highlights and shadows, the color mixer, the palette
  pull, vibrance, saturation, color grading, the gradient map, curves and
  fade. Through `Pipeline::lut`, a 33×33×33 `Lut` applied by tetrahedral
  interpolation to RGBA or BGRA pixels in place, counting a `Histogram`, it
  grades the picture on screen. `Pipeline::render` grades a `FullPixels` for
  a JPEG in one pass, a row at a time, in the frame a `Geometry` makes of it:
  each pixel read through the geometry's `Mapping`, its color exactly from
  every bit it has (its linear light from a table of each 8-bit or 16-bit
  level's), then the vignette and grain worked out exactly, measured from the
  frame, then over white where it isn't opaque, rounded to 8 bits once.
  `Pipeline::new` takes in the edit's local adjustments too (`Local`, none
  for one that changes nothing): each the edit's grades with its own Light &
  Color after them, mixed in over its area. `render` draws each area on the
  whole upright picture and reads it through the same `Mapping` as the
  pixels, working out a local's colors only where its area covers some of
  the pixel. On screen, `local_luts` gives their tables, `local_masks` their
  areas in the frame, read through the mapping, and `Lut::apply_mixed` grades
  through the edit's table, mixing each local's in by its mask, rounding
  once, within a level of `render`.
  `add_grain` adds the grain alone, for a picture of the whole photo while the
  crop is chosen, and `adds_vignette` and `adds_grain` say whether it has
  either. `Histogram::of` counts a picture as it
  is, and `Curve` works out a curve of `Curves` as grading does, for the
  panel to draw. `add_effects` adds the vignette, measured from the frame, and
  grain to a picture on screen (`effects.rs`), through tables of light; both
  it and `render` take each row's from `Shading` and each pixel's from its
  `Row::shade`, so the screen shows what's saved. The
  grades' vignettes and grains add up, each shaped by the last grade that
  shapes it, so the panel's Size and Feather shape a look's vignette too. A
  look at 0% isn't among the edit's grades (`Edit::grades`), so it shapes
  nothing.
  Grain is of grains 1 to 8 pixels of the full size across: those no larger
  than a pixel of the picture are each pixel's own noise, as faint as they'd
  look shrunk; larger ones are a lattice of the full size's, smoothed by a
  cubic B-spline (`Coarse`), so a fitted picture shows the grains a JPEG
  saved at full size has. All three share the work out among threads
  (`in_parallel`): one below 64 Ki items, then eight, or one for each 64 Ki
  if that's more, up to one per core (`threads_for`). Starting a thread takes
  tens of microseconds on Windows: on 28 cores, a look's thumbnail took three
  to four times as long on all of them as on eight.
  `looks` are the 38 built-in
  looks, in their `GROUPS`. `save_jpeg` saves an edit as a new JPEG, never over
  anything, at the name `edit_name` suggests, `DSC01234 edit.jpg` beside the
  photo, with its EXIF, Orientation 1, the frame's size, without the
  subject's place once turned or cropped, the ICC profile of a
  JPEG or PNG and its modified time; `edited_jpeg` makes it from
  `full_picture`, its retouches made first (`retouch::apply`, a Remove's
  patch from the `Patches` it's given, or filled then by the fill the
  `Engines` it's given give for it), through `render`,
  turned and cropped as the edit's geometry says, so what a PNG has
  transparent goes over white, as a JPEG has no transparency and the colors
  under it aren't to show. `save_jpeg` and `clipboard::edited_jpeg_for` take
  the `Patches` and the `Engines` too, the app's shared ones. The engine is a
  port of the JavaScript prototype the looks were tuned with, kept outside the
  repo in `~/.opencode/plan/color-grading-prototype/`.
- `crates/core/src/retouch.rs` and `retouch/`: retouching, which edit mode's
  retouch tools make (the plan "Retouch tools in edit mode" in the project's
  knowledge). A `Retouch` is a change to part of the photo, made before its
  colors are graded: a `Kind` (`Remove { seed, engine }`, filled from
  around it by the `FillEngine` it says, `BuiltIn` or `Lama`, stored as
  `built_in` and `lama`, `BuiltIn` for one written without, hashed into its
  patch's key by `chain`, so each fill's patches are kept apart;
  `Blur { amount }`, 0 to 100, its σ up to 2% of the photo's long side,
  `blur_sigma`; `Pixelate { size }`, blocks from 0.5% to 5% of the long side,
  `block_side`; or `Adjust`, a local adjustment, a boxed `Grade` whose Light
  & Color alone (`Grade::light_and_color`) the pipeline mixes in while
  grading, which changes no pixel before that, `changes_pixels`, so `apply`
  and `apply_scaled` pass it by and `chain` leaves it out), and an `Area`:
  `Shape`s added or taken away in turn (`Op`),
  a `Shape::Lasso` or a `Shape::Stroke`, what a round brush of a `radius`, a
  part of the long side, paints through its points (`Area::stroke`),
  their points (`Shape::points`) an `Arc` shared through the edit's history
  (serde's `rc`), as parts of the upright photo's width and height, so an
  area is the same part of any picture of the photo and of every format of a
  shot, or a `Shape::Bitmap`, what the wand picks: runs of the pixels picked
  of a picture of the whole upright photo `width` by `height`, each a row and
  its first pixel and the one past its last, an `Arc` too, with no points
  (`Shape::bitmap_bounds` is the rectangle they lie in), or a `Shape::Group`
  of shapes added and taken away in turn, taken as one: a selection with parts
  of its own taken away, added to an area or taken from it whole, which a flat
  list of shapes can't say (`Shape::leaves` gives the shapes it's made of that
  aren't groups); and a `feather`, a σ as a part of the long side.
  `Area::extent` is the rectangle the shapes added lie in on a photo, a
  stroke's as wide as its brush, within the photo, which a layer's pin goes
  in the middle of. Retouches go to
  JSON and back. `Area::mask` (`mask.rs`) draws an area at a size as a
  `Coverage`, how much of each pixel of a rectangle it covers: a lasso filled
  by the non-zero winding rule at four rows of samples to a pixel, each
  taking in exactly as much of each pixel as its spans cross, a stroke as the
  capsules between its points, a disc for a point alone, each pixel covered
  as far as its middle is within the radius, smoothed over a pixel
  (`fill_stroke`), a bitmap (`Grid`) drawn smaller as much as its pixels
  picked cover of each pixel, exactly, from a table of sums blended between
  its corners (`fill_shrunk`), and drawn as large or larger with its edges
  smoothed, each pixel covered as far as the bitmap's pixels around its
  middle, blended, are over half, over a pixel (`fill_enlarged`), its rows
  shared out among threads either way, a group as its shapes cover together;
  shapes added (the larger) and taken away (the smaller) in turn
  (`combine`), then feathered by
  blurring the coverage; `Coverage::hole` is every pixel it covers at all,
  grown by an exact Euclidean distance, for a Remove, `painted` a picture of
  it in one color, as a selection shows, `outlined` one of what it covers by
  half or more in one color, with a line along its edge and a shade inside
  that, as the area of the layer the pointer is on shows, `share_of` how much
  of a picture it covers, and `at` how much of a pixel. `blur.rs` blurs by three
  box blurs, running sums across then down, the widths as Kovesi chose them,
  the area grown by their reach read and mixed back by the coverage;
  `pixelate.rs` puts blocks on a grid from the photo's top left, a smaller
  picture's as much smaller, each pixel the mean of its whole block's.
  `pixels.rs` reads a part of either a full picture, at its precision, or a
  picture on screen, RGBA or BGRA (`Target`), as `f32` RGBA, and mixes it
  back, rounding once; `put` puts a patch in at any size, part by part, each
  pixel the mean of the part's pixels over it, as much as they cover. A
  Remove's fill is a `Patch` (`patches.rs`): the photo's full size, how many
  parts its hole is filled in (`part_count`), and a `Part` for each filled so
  far, shared (`Arc`): the rectangle it covers, its pixels at the photo's
  precision at the full size or 8 bits on the way (`halvings`), and its
  alpha. It's at the full size (`is_full`) once every part is there, and
  shows every part (`covers_all`) once each has one at least on the way; one
  on the way gives way only to one further on (`progress`: the parts at the
  full size, then the one on its way less halved). `Patches` keeps them,
  shared between threads,
  up to `PATCHES_KEPT` (256 MB), those used longest ago going first, by a
  `PatchKey`: the photo (`PhotoKey`: path, length and modified time) and
  `chain`'s number for what it makes of the photo, never the geometry; one on
  the way shows until the full size's is in. `chain`, for a photo of a size,
  hashes each retouch with the numbers of the retouches before it that reach
  it: those whose rectangle of what they can change meets its rectangle of
  what it reads (`reaches`, worked out from `Area::extent`, a few pixels for
  an edge smoothed, as a bitmap's half pixel, `bitmap_reach`, the feather's
  reach, `Area::feather_reach`, and for a Remove its hole widened and what
  either fill reads round it, `fill::window_reads` and LaMa's `reads`, never
  smaller than what's drawn and read, as a test checks), so a Remove's patch
  stays when a retouch far from it changes; `made_by` is one number for all of
  them, which a picture with them made is kept by. `apply` makes
  retouches in turn on a full picture, a Remove's patch kept or filled then
  (`removed`, the same either way), by the fill the `Engines` it's given give
  for its engine, and `apply_until_cancelled` the same,
  stopping once its Cancel is set, as a fill no longer wanted does;
  `apply_scaled` on a picture on screen,
  `Patches::shown` scaled for a Remove, over the patch it had last, which the
  map it's given names by the Remove's number, until every part of its own
  shows, a Blur
  and a Pixelate as they'd be at the full size, scaled. `removed` fills a
  Remove's hole, grown by `WIDENING`, in parts (`fill::parts`), one after the
  other, each from the part of the picture its fill takes (`Fill::window`),
  telling of each size on the way and of each part filled while others are
  still to fill (`OnTheWay`, `part_filled`, its `patch`, the patch so far,
  made on asking). `Engines` (`engines.rs`) are the
  fills Removes are made with, which the screen, Save and Copy share: the
  fill built in, and LaMa from its model's file (`with_lama_file`) or a model
  given (`with_lama`, as tests' fakes), loaded with the first fill that asks
  for it (`fill`, which gives a `Filler` for an engine) and let go of with
  `release`, about 220 MB. Without the model, or with one that won't load, a
  Remove asking for LaMa fills with the fill built in, and `trouble` says
  why; `has_lama` says whether there's a model to load, without loading it.
  `wand` (`wand.rs`) is the magic
  wand: of a picture of the whole photo, upright, at most `WAND_MOST` (2048)
  pixels long, the pixels whose colors are within a Tolerance, 0 to 100, of
  the one clicked, by their distance in OKLab with their opacity (0.5 apart
  at 100, `reach`, through `grade::oklab_of`), worked out on threads, and
  with Contiguous, only those reached from it across their sides (a scanline
  flood fill), as a `Shape::Bitmap` of that picture's size.
  The content-aware fill, `retouch/fill.rs`: a hole in a picture filled from
  the pixels around it, as removing something does.
  `Mask` is a hole in a picture (its rectangle and pixels, `trimmed`,
  `thickness`), `window` the part of the picture its sources are taken from
  (1.5 times its thickness around it, at least 128 pixels), `Region::of` that
  part of a `FullPixels` as an `Image` of `f32` samples, 0 to 255 with a
  16-bit picture's fractions, alpha too where the window isn't opaque, and
  `put` the filled hole back at the picture's precision. The `Fill` trait is
  how a fill is asked for: the part of a picture it takes from (`window`, the
  fill built in's by default), a rectangle holding that for any hole within a
  rectangle, from the rectangle alone (`reads`: `window_reads` for the fill
  built in, LaMa's squares for LaMa), and the fill, with a seed, a Cancel and
  a callback told of each size (`Level`: `halvings`, `size`, and `picture`,
  made on asking). `parts` splits a hole into the parts a Remove fills one
  after the other, each on its own: its pieces that don't touch, across or at
  a corner, found from its runs of pixels (`runs_of`, `pieces_of`, joined in
  `Joins`), each put together with those its fill would read or whose fill
  would read it, by `reads`, again as those put together reach further
  (`settle`), so each is filled from the picture as it is, with nothing of
  what's taken out of another; past `MOST_PARTS` (12), the two nearest are put
  together in turn (`join_nearest`), and past `MOST_APART` (256) pieces, as
  the wand's specks, those in a square of the picture first, from 64 pixels
  across, the squares doubled (`by_square`). A hole of one piece is itself,
  so it fills as it always has; each part fills as it would removed alone.
  The fill built in, `PatchMatch` (Wexler,
  Shechtman and Irani 2007, with Barnes and others' PatchMatch 2009), copies
  7×7 patches from the window into the hole: it halves the window until the
  hole reaches at most 7 pixels in from its edge (`START_REACH`) or its
  shorter side would be under 48, starts the hole there by peeling it ring by
  ring, each pixel taking the middle of the source most like its patch where
  that's known (`peel`), then at each size takes rounds of PatchMatch sweeps
  (`fill/search.rs`) and votes, each pixel the weighted mean of the patches
  over it (weights by how alike, against the cost three in four are within,
  and Wexler's 1.3 a pixel nearer the edge, `NEARER`). The matches of one size
  start the next (`upsample`, the nearest source where the doubled one isn't
  one). The smaller sizes compare a texture too, two samples after the colors
  (`texture_of`, Newson and others 2017: how much the lightness changes from
  pixel to pixel at the full size, times `TEXTURE`), so a busy part isn't
  filled from a smooth one a blurred start is more like; the full size
  compares colors alone. The picture a size gives (`finish`) copies each pixel
  of the hole from where the best patch over it copies it from, which keeps
  the grain (`best_offsets`, how far from it that is). Where neighbors copy
  from different places there's a cut, which the coarse sizes leave as
  steps, as large as their pixels: each pixel at one may take the place of
  a pixel beside it, carried on to it, where the cuts it's on then cost
  less by Kwatra and others' (2003) cost of a seam, how unlike the two
  places are at both pixels beside it (`recut`): half the pixels at a time,
  as on a chessboard, each half's changes found from what the other left,
  so the same on any number of threads, until none moves or `RECUTS` (24)
  times, a pixel outside the hole as the picture has it, and a place with
  nothing there taken as `UNSEEN`. A pixel moving alone can't move a
  straight cut, which would cost more on either side of it, but it eats
  into a step from its corners, so steps become slopes along where the
  places are alike. Then where a pixel within `FEATHER_REACH` (3) is copied
  from another place, it's blended with what that place has there, by a
  Gaussian of σ `FEATHER` (1.5) (`said_by`), as its own place's level plus
  the mean of the differences, so places alike, or one place, give it
  exactly. On the sample photos the cuts cost a quarter to nearly a half
  less, and the fill takes about a tenth longer. Last it evens out the light
  where it meets the rest (`fill/blend.rs`): the difference
  between the picture and what the fill says around the hole's edge,
  differences over 16 levels taken as something not carried on and damped by
  their square (`LIGHT`), spread across the hole by Laplace's equation, solved
  by multigrid on the rows where the hole is. The fill is the same, byte for
  byte, on any number of threads: random numbers come from the seed
  (`Random`, `mix`), and sweeps run in bands of 16 rows of targets
  (`BAND_ROWS`), each reading the rows beside it as they were before the
  sweep.
  LaMa, `retouch/fill/lama.rs` (Suvorov and others 2022), the other fill:
  `Lama` fills through the model it's given (`Inpaint`: a picture `SIDE`,
  512, pixels square, its planes from 0 to 1 and black in the hole, and the
  hole, to the picture filled, from 0 to 255), in the square MI-GAN's
  pipeline crops, its `window`: the hole's longer side and `MARGIN` (128)
  each side, at least 512, centered on it and moved inside the picture, or
  where the picture is shorter, padded by reflection on the side its edges
  cut (`span`, `reflected`). The square is shrunk to 512, each pixel the
  mean of the pixels it covers outside the hole, as much as it covers them,
  and in the hole wherever any of the hole's pixels is (`Square::shrunk`), so
  nothing of what's taken out bleeds into what LaMa sees. What LaMa gives is
  enlarged back by Catmull-Rom's cubic (`Cubic`, `sampled`) and blended in
  through the hole's outer ring (`kept`: what's outside the hole grown a
  pixel into it and blurred by a Gaussian of σ 1, measured from the whole
  hole, so pieces meet with nothing of what was taken out). A hole more than
  `LONG` (4) times as long as it's wide is filled in pieces (`pieces`) at
  least `PIECE_LEAST` (256) long and at most `MOST_PIECES` (12), each seeing
  those before it. The seed picks one of four ways in turn from 1, a new
  Remove's (`Variant`): the square as it is, mirrored, `WIDER` (1.5 times),
  and both, so Fill again goes through them. A picture with alpha round the
  hole, and a hole the model fails on, take `PatchMatch`, the failure kept
  (`Lama::trouble`); Cancel is looked at between pieces. `LamaModel`
  (`lama/model.rs`) is the model in rten: an ONNX file read with the 28
  operators LaMa's graph has alone (`op_registry!`), run on rten's own
  thread pool, a thread for each physical core, each of whose threads asks
  Windows not to throttle it once a model is loaded (`lama/windows.rs`,
  `SetThreadInformation` with `ThreadPowerThrottling`, through
  `rayon::broadcast`). A fill is the same bytes on any number of threads and
  every time.

The explorer itself is `crates/app/src/browser.rs`, the `Browser` view that
ties the parts together and lists folders off the UI thread, sorted there in
the order it has then, and its modules in `crates/app/src/browser/`:

- `state.rs`: `BrowserState`, which holds the open folder, its history, its
  contents, their sort order, the view mode and the selection, and takes
  deleted photos out without listing the folder again (`remove_entries`,
  which selects the entry that takes the place of the one focused), or gives
  renamed ones their new names (`rename_entries`). A photo double-clicked in
  the tree before its folder is listed opens once it is
  (`navigate_to_photo`, `open_when_listed`, then `take_open`), and so does
  one the command line names, found in the listing by its name in any case,
  as Windows takes it, the one named first (`listed_photo`). One the listing
  doesn't have, as a hidden photo opened from Explorer while hidden files
  are off, or one gone since, the browser says why it didn't open
  (`take_unlisted`, then `tell_unlisted`, which looks in the background at
  whether it's there, `launch::Why::Hidden` or `System`). It has no UI
  code and is unit-tested. `finish_load` sorts a listing, which takes a
  single pass for one sorted already. What takes many paths at once, as
  `remove_entries` and `Selection::select_paths`, looks each up in a set
  rather than searching the folder for it: Delete All Photos… and an undo
  of it go through thousands, and searching took over a second for 5,000 in
  a debug build.
- `selection.rs`: `Selection`, the selected entries by path, with the rules
  for clicks, right-clicks, Ctrl and Shift clicks and keyboard moves through
  a list or a grid (`Layout`), and `InView`, which keeps the same entries in
  view when the layout changes. Also UI-free.
- `thumbnail_grid.rs`: Thumbnails mode, rows of tiles on `uniform_list`,
  which asks for the thumbnails of the rows in view and around them. A tile
  fits its thumbnail into a space as wide as the thumbnail size, 3:2 or
  square (`ThumbnailShape`), and its row is as high as that space with the
  tile's margin, border, padding and name (`row_height`). The wheel turned
  over it with Ctrl held changes the size (`turn_wheel`, from `ctrl_wheel`'s
  listener), counted in notches (`WheelTurns`, `wheel_size`), and the grid
  tells the browser the size it came to (`ThumbnailGridEvent`). The browser
  moves the slider and keeps the size once the wheel has stopped for 500 ms
  (`TILE_SIZE_SAVE_DELAY`), or as the window closes, so a turn of several
  notches writes the settings once.
- `details_table.rs`: Details mode, a `DataTable` delegate. It reads the
  dimensions and date taken of the rows it draws in the background.
- `drag_drop.rs`: dragging files out and dropping files in. A press on a tile
  or row that moves starts GPUI's drag (`on_drag`, `DraggedEntry`), whose
  constructor calls the browser's `start_drag` (`StartDrag`): it selects the
  entry alone unless it's selected, as a right-click does, and hands the
  selection, with `drag_picture` of the thumbnail pressed on if the grid has
  it, to `System::drag`, unless a job runs (`busy`), which drags nothing out
  and says so. The end comes back through a channel
  (`async-channel`) to a task, which lists the folder again. Each view marks
  where files can be dropped as it draws (`mark`, a `canvas` inserting a
  `Normal` hitbox): folders' tiles and rows (`Zone::Folder`), drives and
  folders in the tree (`Zone::TreeFolder`) and the folder's pane
  (`Zone::Open`), and the lists that scroll for a drag (`Scroller`).
  `DropZones` keeps those of the frame being drawn and the one before, which
  the browser's render rotates (`new_frame`), and `at` finds the one under
  the pointer with `Hitbox::is_hovered_at`, which hit-tests the frame last
  drawn whatever the input modality, so what's in front, as a dialog, keeps
  it. The browser's `drag_over` decides with `dragdrop::verdict`,
  highlights the folder (`DropZones::target`), scrolls a list while the
  pointer is within `SCROLL_EDGE` of its top or bottom, a step every
  `SCROLL_TICK`, and expands a tree folder the drag stays over for
  `EXPAND_DELAY`; `dropped` hands the files to the transfer dialog
  (`take_dropped`). Nothing is taken while a photo is open, a dialog is, or a
  job runs. `over_window`, `left_window` and `dropped_on_window` send GPUI a
  `FileDropEvent`, so nothing shows as hovered meanwhile, then ask the
  browser; `BrowserDrops`, the `DropHandler` that `take_drops` registers from
  `main.rs`, calls them in an update of the window, and tests call them
  directly.
- `file_commands.rs`: the file commands, run on the selection or on the
  photos the viewer names (`file_command`, `viewer_command`), and the
  right-click menus of the folder (`context_menu`), which both views build
  through the browser's `BuildMenu`. What became of a command shows in a
  notification (`tell`).
- `job.rs`: `Job`, the model of a job, Copy as JPEG, a delete, an undo or
  redo, or edit mode's Save as JPEG and Copy (`copy_edit` and `save_edit` in
  `file_commands.rs`: once the save dialog, which opens at once, so the edit
  can't change meanwhile, has said where and under which name, a JPEG of
  each photo the edit names, after one name with what `edit_endings` gives
  each, as ` ARW.jpg` for a shot, in that folder, made first
  (`fileops::make_folders`), saved one
  at a time, a Remove's patch the viewer's fill made taken as it is and one
  still to make made then (`viewer::patches`, as Copy takes them too), and
  recorded as one action with the folders made, which
  `finish_saving` reports, keeping the folder for the next save; folders
  made for JPEGs none of which were saved are removed again), which
  works through photos in the background while the
  browser stays in use: what it does, which photo of how many it's at,
  whether Cancel was pressed, and what the status bar says. UI-free and
  unit-tested. The browser runs one at a time (`Running`), from a task that
  hands each photo to the background and checks for Cancel in between, as
  Move by Format's `run` does, and gives the viewer the job to show
  (`set_job`). While it runs, `Availability.busy` greys out the commands that
  change files or the clipboard, and Undo and Redo (`Browser::busy`); the
  menus follow the job as it starts and ends (`start_job`, `end_job`), not at
  each photo, as working out what they offer goes through the folder. A delete
  takes the photos gone out of the folder `FORGET_EVERY` (8) at a time, so the
  viewer doesn't show each format of a shot alone as the others go.
- `undo_stack.rs`: `UndoStack`, the history Undo and Redo go through, the
  last 100 actions (`LIMIT`), each an `Action` of an `ActionKind` (Rename,
  New Folder, Delete, Move, Move by Format, Copy, Save as JPEG) with the
  `Change`s it made, an id it's given as it's kept (`record`), and the
  `Volume`s its changes were on, read after (`note_volumes`), which the parts
  it splits into keep too;
  `ActionKind::label` names the Edit menu's items, as `Undo Move`. A new
  action ends what can be redone (`record`), as a delete for good does
  (`clear_redo`). An action is taken off to run (`take`), and `settle` sorts
  out what became of each change: what went goes on the other stack, what
  went for good (`went_for_good`, as a JPEG deleted for good) is only said,
  and so are the folders made for files deleted for good, which would come
  back empty, on their own, when nothing else went the other way,
  what the job didn't get to, or copies Windows wouldn't recycle, go back to
  try again (`put_back`), and what failed is dropped. `notice` says how it
  went, naming what couldn't be undone. UI-free and unit-tested.
- `undo.rs`: Undo and Redo in the browser. Each command that changes files
  records what it changed (`record`): Rename…, New Folder… and Save as JPEG
  (`undo::made_file`) in `file_commands.rs`, a delete as its job ends, and
  Move by Format, Move to…, Copy to…, a paste and a drop from their dialogs'
  events; `record` then reads the serial numbers of the cards and drives the
  changes are on in the background (`undo::volumes`). `take_back` first
  looks, in the background, for a drive the action is on that's gone, or
  that's another card or drive than it was (`undo::drive_problem`), which
  keeps it for when the right one's back, and for copies an undo removes, or
  a JPEG Save as JPEG made, whether their drive has a Recycle Bin; where it
  hasn't, the Delete dialog asks first (`ask_to_delete_copies`), once it has
  looked in the background which copies can be deleted for good
  (`to_delete`): a JPEG Save as JPEG made, and a copy whose original is
  there as it was. A copy whose original has gone or changed isn't offered:
  the undo leaves it, saying why. The dialog asks wherever the originals
  are, in no folder in common too, as on two drives
  (`CopiesOf::Originals(None)`). `run_history`
  runs the changes as a job, the last first for an undo, a change at a time
  in the background; a copy Windows won't recycle stops it to ask. It looks
  for a drive problem again as it starts, and, deleting copies for good,
  before each change, as a card could have been changed while the dialog
  asked: one found stops it, keeping the rest, with the notification
  `take_back` gives (`drive_notice`). Then
  `finish_history` puts back what's left, and `show_effects` shows the
  result: renames through `renamed`, a folder moved through `follow_moved`,
  what's gone through `forget_deleted`, and what came back by listing the
  open folder again with it selected (`refresh_selecting_all`), or in the
  viewer, opening the photo that came back (`open_when_listed`): of a shot's
  formats back together, the one in the format the viewer keeps, which the
  viewer opened again goes on keeping (`reopen_format`). The browser
  stays in its folder, unless that folder went: then it goes up to the
  nearest folder above it that the action didn't remove too.
- `folder_tree.rs`, `path_bar.rs`, `toolbar.rs` and `status_bar.rs`: the
  other views. `job_status` in `status_bar.rs` draws the job, with its bar
  and Cancel, for both status bars. What the status bar says the folder
  holds, and of what's selected, the browser works out as its state changes
  (`on_state_changed`), not at every frame, as both go through the folder.
  The tree's logic is the UI-free
  `TreeModel`: drives, folders, photos and other files (`NodeKind`), each
  folder's folders first, then its files, by name. The tree checks the
  drives every 2 seconds. It tells the browser of a click (`Select`) and a
  double-click (`Open`, `OpenFile`), and highlights the row clicked, or the
  entry selected in the open folder where it shows it (`follow`), or the
  open folder (`reveal`). It lists a folder when it's expanded, and again
  whenever the browser lists it as the open folder (`relist`), after a
  rename or a move into it (`show_made`), keeping what's expanded under it
  (`relisted`), at most one listing of a folder at a time. Deleted and moved
  photos leave it at once (`remove`). A listing comes sorted, each path's
  key worked out, off the UI thread (`Listed`). `remove` and `show_made`
  (`to_list_again`) find each folder once and look through its children
  once, not once a path, as thousands of photos can go or come back at once:
  `remove` as if one path at a time, each taking the first child of its name
  left, names differing only in case being one name to the tree.

The viewer is `crates/app/src/viewer.rs`, the `Viewer` view, which the
browser draws in place of the folder while a photo is open, and its modules
in `crates/app/src/viewer/`:

- `state.rs`: `ViewerState` holds the current photo by path and its
  position among the folder's photos in browser order. Stepping stops at the
  ends; each new photo starts centered in Fit. The model does no I/O and has
  no GPUI code. Its input and drawing rectangle use logical pixels of the
  photo's cell, which for a photo alone is the whole pane, zoom uses screen
  pixels per source pixel, and pan is stored in source pixels so resizing or
  changing display scale keeps the same center. The ways the user zooms
  (`zoom_in`, `zoom_out`, `zoom_wheel`, `zoom_by`, `toggle_actual_size`) go
  through `zoom_to`, which keeps the zoom between Fit and 1600%; `set_zoom`
  takes any zoom, for tests. `fit_side` gives what Fit would draw of another
  photo in a cell of the same pane.
- While a photo is edited, `ViewerState` shows it turned, mirrored and
  cropped as `set_frame` says, with a margin kept clear around it at Fit
  while the crop is chosen (`Viewport::margin`); a new frame starts at Fit.
  The zoom fits, places and pans the frame: `dimensions` is the frame's size,
  and `bounds_of` where it's drawn. The pictures are still of the whole photo,
  upright (`whole_dimensions`, `size_of`): `picture_size_of` and
  `drawn_side_of` give the whole photo's long side at the scale the frame is
  drawn at, so the part a crop keeps is as sharp as the frame needs.
- Side by side, `ViewerState` steps through shots instead, the photos of one
  `shot_key` in the order of their first photo, and `shot` lists the photos
  shown. `cells` splits the pane for them (`layout`), and `in_cell` puts a
  point in the cell under it. The zoom and pan are the open photo's, the
  lead; `bounds_of`, `picture_size_of` and `drawn_side_of` place each other
  photo in the lead's rectangle, as large as it fits there. A lead whose size
  can't be read (`set_unreadable`) hands the zoom to the first other photo
  with a size. `open_shown` makes another photo shown the lead, keeping it
  drawn where and as large as it was, and `formats` lists the open photo's
  formats, side by side or not, by each photo's `shot_key`, kept with the
  listing (`keys`).
- Stepping by shot (`set_by_shot`, Step by Shot), `ViewerState` steps through
  shots as side by side does, with the photo open shown alone (`members`);
  `steps_by_shot` says whether either does. `stepping` says how it steps as
  one of three (`Stepping`: `Photo`, `Shot` or `SideBySide`, side by side
  whichever way it steps alone), and `set_stepping` steps so, regrouping once:
  side by side keeps `by_shot` as it was, for when it's off. Either way, a
  step opens the shot's photo in the format kept (`format`, `lead`): that of
  the photo opened, stepped to photo by photo, made the one open side by side
  (`open_shown`), or switched to; a shot without one in it opens on its
  first. Steps by shot leave the format kept, so a shot without a HIF doesn't
  end a run of HIFs. The format kept is a `KeptFormat`: the `ImageFormat`,
  with the extension of the photo it was taken from in capitals
  (`extension_of`), as `HIF`, which the toolbar names it by.
  `destination_shot` gives the photo a step opens first, and alone what's
  shown alone. `whole_shot` is what the commands for the photos shown take:
  the shot, side by side or stepping by shot, whether its photos are shown or
  not, or else the photo open. Either way too, a photo gone from the listing
  gives way to the one of its name a step there would open, unless it's held
  (`hold`), as while it's edited alone. `kept_format` and `keep_format` read
  and set the format kept, for the viewer an undo opens again. Switching
  either way of stepping while the photo open is gone keeps its place among
  the others (`regroup`), counted by the first photo of each shot.
- Stepping by shot alone, `open_format` shows another photo of the shot open
  in its place, as the format menu and Up and Down do: it's the photo open,
  its format kept. Zoomed in, where the photo was drawn is kept (`KeptView`:
  its frame, scale and pan) until the new one's size is read
  (`set_dimensions`), which then draws it in that rectangle, as large as it
  fits there, within Fit and 1600%, with the same point of the shot in the
  middle (`draw_where`); until then, at Fit, and if its size can't be read,
  it's fitted. Switched again before that, the next takes the view waiting
  (`keeps_view` says one does), so two quick switches don't lose the zoom.
  A run of switches draws each format in the first one's rectangle
  (`Compared`, with the zoom and pan `draw_where` left), while the zoom and
  pan stay as the last switch left them, so formats of other shapes come back
  as they were rather than smaller at each round; zoomed or dragged since, a
  switch draws where the photo is now (`view_now`). A step, a regroup, a new
  frame or the photo replaced forgets both (`forget_views`). `other_format`
  gives the photo after the one open or before it, going round, and
  `other_formats` the others, which the viewer makes ahead. Stepping by shot,
  `formats` is the shot open (`whole_shot`), not the folder looked through,
  as the toolbar reads it at every frame.
- `pictures.rs`: making a photo's pictures in the background, `wanted`,
  which decides what to make next for a photo shown, `wanted_ahead`, what to
  make ahead for the photos next to them, and `best`, which picks the one to
  draw. The viewer keeps up to three of each photo shown: the fitted one (the
  quick picture, or one decoded to fit), the full one once zoomed in past
  Fit, and below 50% a copy of the full one shrunk to the zoom (`shrink`).
  `edited` makes a copy of a picture of the whole photo as an edit shows it:
  the part its geometry keeps, turned (`core::geometry::gather`), then, when
  its colors change it, graded through its table, with its grain, and its
  vignette unless the crop is being chosen, measured from that frame; with
  the histogram of the part kept, which the table counted or `Histogram::of`
  did. `graded` is the same for a picture as it lies, as the looks'
  thumbnails are, and `framed` the part kept alone. `retouched` makes a copy
  of a picture of the whole photo, upright, with an edit's retouches made of
  it (`core::retouch::apply_scaled`), a Remove's patch as the shared
  `Patches` keep it, or until it lands, the one it showed last, which
  `edited` then turns, crops and grades, through a
  `Grading`: an edit's pipeline, its table and its local adjustments'
  tables (`Grading::of`), each local's mixed in by its area's mask in the
  frame (`Pipeline::local_masks`, `Lut::apply_mixed`).
  `histogram` counts a picture as it is, and `look_grades` works out each
  built-in look with its table once a session, for the looks' thumbnails.
- `fills.rs`: the fills of an edit's Removes, for the photos shown. A
  `Fill` is one under way, of a photo and a Remove by its id and what the
  retouches up to it that reach it make of the photo (`retouch::chain`, by
  the photo's full size, which the `Request` carries), with the task
  making it and a Cancel set as it's dropped. `fill` does the work, in the
  background, as a `Request` asks: reads the photo's full picture, makes the
  retouches before the Remove (`retouch::apply_until_cancelled`), fills its
  hole (`retouch::removed`) with the fill the shared `Engines` give for its
  engine, and keeps its patch in the shared `Patches`, and
  on the way the patch so far: with each part of its hole filled while others
  are still to fill, and for each part, the size the screen shows first
  (`shown_halvings`: the coarsest as sharp as the fitted picture), if the
  fill fills one on the way, as the fill built in does and LaMa doesn't,
  telling of each as it lands and whether it shows every part; its
  `Outcome` says how it ended. `next_to_fill` picks the newest Remove a
  photo needs filled. A `Fill` is `shown` once a patch of it has landed
  showing every part of its hole, so its area no longer shimmers.
- `edit.rs`: `EditState`, edit mode's model, UI-free and unit-tested: the
  `Adjustments` the panel says (the look `Picked`: a built-in one by its
  place in `looks()`, or one of My looks by its id, with its grades as they
  were picked, so renaming or deleting it changes no edit; its Amount in
  percent; and the panel's own `Grade`), each slider a `Control` with its
  range, step, where it starts and how its value reads, as `+0.40` or
  `210°`: Amount, Light and Color, a band's `Mix` of the color mixer, a
  palette color's hue, Pull and Mute, a `ToneRange`'s tint of color grading
  and Balance, the gradient map's Amount, the vignette's Amount, Size and
  Feather, and the grain's Amount and Size (`Control::all`, each at its
  `index`, which the panel's ids use). A slider moved changes the edit at
  once (`set`), on the slider's steps, as does a curve dragged (`set_curve`,
  by `Channel`, a straight line kept as none) and a gradient map's color
  picked (`set_gradient_color`), and `commit` takes a step of the edit's own
  history once it's let go. Picking a look, Previous (`apply`), `reset`,
  adding or taking away a palette's color (`add_palette_color`, up to three,
  far apart on the wheel, the first pulling at 50) or a gradient map's
  (`add_gradient_color`, two to four, evenly spaced, starting from
  `GRADIENT_START` at 100%), and Keep the photo's light are steps of their
  own, as is a section's reset (`reset_section`, `Undo Reset Light`). `undo`
  and `redo` go through them, and `undo_label` names the step, as `Undo
  Exposure`, or for a section's settings the section, as `Undo Color Mixer`.
  `version` goes up at every change, for the graded pictures, and
  `changes_anything`, worked out with it, says whether the edit changes the
  photo: a palette without a pull or a mute, a gradient map at 0%, a
  vignette's shape without one, or a look at 0% don't. What its colors do is
  worked out through a `Pipeline` only when they're others (`Shades`), so a
  crop dragged works out nothing.
  `is_unsaved` says whether leaving would lose an edit that changes the photo
  and isn't what was last saved for each of the photos it's of now
  (`mark_saved`, with the photos the save offered, ticked or not, which add
  up while the edit stays as it was): saved of one format, then edited as
  the whole shot, it's unsaved again. `preview` shows other
  `Adjustments` in the edit's place, as a look tried before it's picked
  (`with_look`, what picking it would make): the version goes up, the photo
  is graded with `shown_edit`, and any change to the edit ends it; saving,
  copying and the history go by the edit. `Adjustments::geometry` is how the
  photo is turned, mirrored and cropped (`core::geometry::Geometry`), which
  `changes_anything` counts and `changes_colors` doesn't: a look tried keeps
  it, Previous (`apply`) leaves it as it is, and `colors` is the edit without
  it, which Previous carries. The crop tool is a `Tool` the state has open:
  `start_crop` commits what's pending, keeps the history as it is
  (`opened_with`) and opens it; what's done in it stays uncommitted, as a
  slider being dragged (`set_geometry`, `rotate`, `flip`, `reset_geometry`,
  `uncrop`, which keeps the turn),
  and the colors wait meanwhile (`colors_wait`): `set`, `commit`, a look
  picked or tried, a reset and every other change of the colors do nothing,
  while Undo still takes what the tool did as a step (`take_step`).
  `apply_crop` makes it one step, named by what changed (`Shaping`: `Undo
  Crop`, `Undo Rotate`, `Undo Flip`), and `cancel_crop` puts back the edit
  and its history as the tool found them, Redo's too, whatever Undo and Redo
  went through meanwhile. Outside the tool, each of those is a step of its
  own, `reset_geometry` `Undo Reset Crop` and `uncrop` `Undo Full Photo`.
  `showing` says what the edit
  shows now (`Showing`): the colors' own version (`colors_version`, which
  goes up only when the colors shown change, as `colors_of` tells, so a crop
  dragged grades nothing again), whether it's graded, whether the vignette
  shows (not while the crop is chosen: it's measured from the crop), and the
  geometry shown, whole and turned while the crop is chosen. While the
  original shows (`shows_original`, which waits while cropping), it's still
  what the edit shows: the viewer shows the photo's own colors in its frame.
  `Adjustments::layers` are the photo's retouches (`core::retouch`) in
  layers (`Layer`: a number no layer of the edit has had, `id`, a name the
  user gave it, whether it's `hidden`, and its `retouches`, the first made
  first; `label` is its name or `Layer 2` by its number, `contents` what it
  holds by effect, as `2 removes · 1 blur` or `Empty`, `number_of` a
  retouch's place in it from 1, and `area` its retouches' areas, each added
  whole, as a `Shape::Group` where it takes parts of itself away), the first
  layer first, which stay with the photo as the geometry does: `with_look`
  and Previous (`with_colors_of`) keep them, `colors` leaves them out,
  `changes_anything` counts their retouches, a hidden layer's too, as leaving
  would lose them, but not an empty layer (`has_retouches`, and
  `without_empty_layers`, which `is_unsaved` compares by), `reset` clears
  them, and `Showing::retouches` is the version of those shown
  (`retouches_version`, which goes up only when the retouches shown change),
  shown while the crop is chosen too. A hidden layer's retouches are left out
  of what the photo is made of: `Adjustments::retouches`,
  `EditState::retouches` and the `Edit` give those of the layers shown alone,
  each layer's in turn, the first layer's first, so the screen, the fills,
  the wand, Save and Copy go without them, and a Remove after them is filled
  as if they weren't there, its patch kept by what the retouches shown before
  it make; `layers`, `layer` by its number, `retouch` and `layer_of` by a
  retouch's give them all. One layer is active (`active_layer`): the one
  made active last (`set_active_layer`, `active`, kept beside the history,
  not in it) while the edit has it, or else the top one, so an undo that
  takes it away leaves the top one active and the redo makes it active
  again. `AreaOf` names a layer's area or a retouch's (`area_of`,
  `retouches_of`), for Select Area and the tints. `Touched` names a step that
  changed them (`Changed::Retouch`): `Undo Remove`, `Undo Delete Blur`, `Undo
  Blur Amount`, `Undo Pixelate Size`, `Undo Feather`, `Undo Fill Again`,
  `Undo Fill with LaMa`, `Undo Fill with Built-in`, `Undo Duplicate Blur`,
  `Undo Change to Pixelate`, `Undo Add to Blur`, `Undo Take from Blur`, `Undo
  New Layer`, `Undo Delete Layer`, `Undo Hide Layer`, `Undo Show Layer`,
  `Undo Rename Layer`, `Undo Move Layer`, `Undo Duplicate Layer`, `Undo Merge
  Down`, `Undo Reset Layers`, or `Undo Retouch` (`RetouchName::pick` gives
  each effect's, and `counted` its words in a count). `retouches_committed`
  says whether the layers are as the step the edit is at has them. A retouch
  is added to the active layer (`add_retouch`, with a number no retouch of the
  edit has had), showing it again if it's hidden, in the same step, or with no
  layer, to Layer 1, made for it and active; deleted, its layer staying, empty
  or not (`remove_retouch`); filled again from another seed (`refill`); given
  another fill to fill with, keeping its seed (`set_fill_engine`); made again
  just after itself with a number of its own (`duplicate_retouch`); given
  another effect keeping its area (`change_kind`); given what a selection
  covers or has it taken away, as one shape, a `Shape::Group` where the
  selection takes parts of itself away (`reshape_retouch`). A layer is made,
  empty, on top and active (`new_layer`, with a number no layer of the edit
  has had, `next_layer_id`, past `last_layer_id`), deleted with its retouches
  (`remove_layer`), hidden or shown (`set_hidden`), named or given back its
  number (`rename_layer`), moved among the layers (`move_layer`), made again
  just above itself, active, with numbers of its own for it and its retouches,
  called after it with ` copy` (`duplicate_layer`), or merged into the layer
  under it, its retouches after that one's, so they're made as before, while
  neither is hidden (`merge_down`, `can_merge_down`); all of them are deleted
  by `reset_layers`. None of this is done while the crop is chosen
  (`layer_at`, `retouch_at`), each is a step of its own (`change_layers`,
  `change_retouch`), and a retouch's settings move as a slider does
  (`set_retouch` by `RetouchControl`, 0 to 100, a Feather of `feather_of`:
  σ up to 1% of the long side); a local adjustment's Light & Color move as
  the panel's do, on their steps (`set_adjust`, `adjust_value`,
  `light_and_color`), each a step named for it once committed, as `Undo
  Adjust Exposure` (`Touched::Adjusted`); `retouch_label` names it in the
  panel's list, as `Blur 40` or `Adjust`, and `FEATHER_START`, `BLUR_START`
  and `PIXELATE_START`
  are where a selection's Feather, a Blur's Amount and a Pixelate's Size
  start. The Lasso, the Brush, the Wand and Heal are `Tool`s too, retouch
  tools (`Tool::retouches`, the Brush and Heal with a brush, `brushes`, each
  with its `name`): `start_tool` opens one, applying a crop being chosen
  first, `close_tool` closes it, and `retouch_tool` says which is open.
  Unlike the crop, nothing waits while one is open. A brush's Size, 1 to 100
  from `BRUSH_START` (20), is a radius by its square up to 10% of the long
  side (`brush_radius`), so small ones have the finer steps, and `[` and `]`
  step it by 15% (`brush_resized`). The wand's Tolerance starts at
  `TOLERANCE_START` (20), colors 0.1 apart in OKLab.
  The panel's
  sections are `PanelSection`s: `section_changes` says whether one's settings
  change the photo, as grading goes by them, `section_is_default` whether
  they're where they start, and `section_summary` what they change, as
  `SummaryPart`s of `Swatch`es and words (`summary_text`, `Exposure +0.40 ·
  Contrast +12`), for its header while it's closed.
- `my_looks.rs`: My looks, kept in the settings (`SavedLook`): `save`, which
  gives a look an id no look has had in this window or another, as a look
  deleted may still be picked in an edit by its id: the next after the
  highest this window gave (`last_look_id`) or the settings file names, which
  `AppSettings::update_with_ids` gives with the file locked until the look is
  written. The look is kept only once it's written: kept unwritten, another
  window could give out its id too, and one look would replace the other.
  Otherwise `save` says why, and the panel tells the user (`tell_unsaved`).
  `rename` and `delete` go through `AppSettings::update`. Also the
  names a look
  can't take (`names_taken`: the built-in looks' and the others of My
  looks'), the one a new look is offered (`offered_name`, `My look`, then
  numbered), and the dialog that asks before deleting one (`ask_to_delete`).
- `curves.rs`: the curve editor's rules, UI-free and unit-tested: the points
  a curve is edited as, its ends among them (`editable`), the point a press
  is on (`point_at`), adding one where pressed (`added`, not too close
  across to another), dragging one between its neighbors, an end only up and
  down (`moved`), and taking one away, never an end (`removed`).
- `crop.rs`: the crop tool's rules, UI-free and unit-tested, in pixels of the
  frame the crop is chosen in, the photo's full size turned (`Rect`,
  `rect_of`, `Framed`, `cropped_to`): the aspect ratios it keeps (`Aspect`,
  kept in the settings: Free, Original, 1:1, 5:4, 7:5, 3:2, 4:3 and 16:9, its
  `label` turned for a crop taller than wide, `ratio`, and `whole`, the ratio
  in whole numbers, none for an Original of numbers past `MOST_WHOLE`); what a
  press takes (`grip_at`: a `Handle` within reach, the corners first, inside
  a small crop no further than a quarter of it; the crop; or outside it); a
  handle's drag, its opposite sides staying or with Alt its middle, keeping
  the ratio picked or with Shift its own, a corner then following the side
  the pointer moved further, in as well as out, at least `Limits::least` and
  inside the frame; a move; and a crop drawn anew from the press, the other
  way along an axis with no room that way for the least crop, as from the
  margin beside the photo (`dragged`, giving the point that stays put); an
  aspect picked (`with_ratio`: as large, around the same middle, inside the
  frame) and the orientation swapped (`swapped`); whether the whole frame
  is of an aspect, to within a pixel (`Aspect::fits_whole`); and the crop put
  on whole
  pixels (`snapped`), a ratio of whole numbers kept exactly where the frame
  has room for its steps; a move is snapped without one, keeping its size.
- `selection.rs`: the retouch tools' selection, UI-free and unit-tested
  (`Selection`): the lassos and strokes closed, each added or taken away in
  turn, and the one being drawn, by a `Pen`, its points in the upright photo,
  as an area's are. A lasso begins at a press (`begin`), doing to the
  selection what its tool's mode says, or with Shift adding to it, with Alt
  taking away from it, and with both making a new one (`Making::of`; the
  modes, `Making` New, Add and Subtract, the settings' `selecting` keeps for
  the Lasso and the Wand, New at first), goes on with the
  pointer, leaving out points less than a screen pixel from the last
  (`extend`), and closes as the button is let go (`close`): one reaching
  less than 4 pixels either way, as a click, is let go of, and taking away
  from nothing selects nothing. A brush's stroke (`begin_stroke`, its points
  a step apart the viewer gives) adds to the selection, or with Alt takes
  away from it (`Making::painting`), and a click alone is a dot; Heal takes
  it whole, the selection left as it is (`take`). What the wand picks goes
  in as a lasso closed does (`put`): the selection, added to it, or taken
  away from it, as the Wand's mode and the keys say. A layer's or a
  retouch's area goes in whole, in place of the selection, as its Select
  Area does (`set`).
  `area` is what a retouch takes, with the tools' Feather. `upright_at`
  takes a point of the window to the upright photo, the frame drawn at a
  `Drawn` through `Geometry::upright_point`, and `drawn_at` the other way.
- `tools.rs`: the rail of tools on the photo's left while editing (`rail`,
  `RAIL_WIDTH`, a button for each tool, `edit-tool-crop`,
  `edit-tool-lasso`, `edit-tool-brush`, `edit-tool-wand` and
  `edit-tool-heal`, the one open pressed), what a retouch tool draws over
  each photo shown (`RetouchOverlay`, `paint_retouch`, in the frame drawn and
  its cell, each shape `Drawn` as a lasso or a stroke as wide as its brush:
  what the wand picked of the retouch marked and of the areas waiting, which
  has no lines, as pictures in white (`veils`), the areas
  waiting for their fills shimmering, white, the areas of the layer or the
  retouch the pointer is on tinted, a picture of each (`tints`), which show
  with or without a tool open, the selection's picture filled
  with the accent, the retouch picked in the panel in white, the
  lassos selected and being drawn outlined in the accent, over a darker
  line, a stroke being drawn in the accent, round at its ends and corners
  (`paint_stroke`), and the brush's circle where the pointer is), and what
  the crop tool
  draws over each photo shown (`CropOverlay`, `paint_crop`): the photo dimmed
  outside the crop, the crop's border, a handle at each corner, as an L, and
  in the middle of each side, and while it's dragged, lines at its thirds.
  `crop_hitboxes` gives the pointer its shape over each part (`cursor_for`),
  the handles last so they come first; `CROP_MARGIN` is the room the photo
  keeps around it meanwhile, `HANDLE_REACH` how far a handle takes a press,
  `LEAST_CROP` the least a crop is drawn, and `DRAW_AFTER` how far the
  pointer goes before a press outside draws a crop.
- `edit_panel.rs`: `EditPanel`, the panel beside the photo in edit mode,
  which keeps the `EditState`: a header naming what it edits (`Subject`,
  which the viewer sets: the file's name, or the shot's with its formats),
  with Whole shot where the photo has other formats, Show Original and Reset;
  the look picked (`render_look`: its thumbnail, from `LookThumbnails`, its
  name and group, Browse while the looks strip is folded, and Amount), then
  an `Accordion` of its `PanelSection`s: Light, Color, the color mixer (a
  swatch for each band, the one picked outlined, a band moved dotted, and its
  three sliders), the palette (each color a hue slider over the colors of the
  wheel, with a swatch and a button to take it away, Add color, Pull and
  Mute), color grading (a hue and a strength for each range under a swatch
  of its tint, and Balance), the gradient map (a strip of its colors, GPUI
  Kit's `ColorPicker` for each, opening to the left, Add color, Amount, and
  a `Checkbox` to keep the photo's light), curves (the channel, Reset, and
  the editor) and effects (the vignette's three sliders and the grain's
  two), and Done, Copy and Save as JPEG… at the bottom. A closed section
  draws nothing. While the crop tool is open, the crop's settings show under
  the header (`render_crop`, `edit-crop`): an `("crop-aspect", index)` button
  for each `Aspect` (`pick_aspect`, kept in the settings), the orientation
  (`crop-landscape`, `crop-portrait`, `swap_orientation`), the turns and
  mirrors (`crop-rotate-left`, `crop-rotate-right`, `crop-flip-horizontal`,
  `crop-flip-vertical`), the frame's size (`crop-size`), Full photo
  (`crop-full`, `uncrop`: the whole photo, turned as it is, an aspect ratio
  kept that the whole photo isn't of, `Aspect::fits_whole`, giving way to
  Original, kept in the settings), Reset (`crop-reset`, upright and
  unmirrored too), Cancel (`crop-cancel`) and Done (`crop-done`); the rest is
  dimmed under a div that occludes it (`edit-panel-waits`), its sliders
  turned off, so Tab passes them and the keys of one that had the keyboard
  move nothing, and Show Original and Reset Edit wait. A photo not cropped
  yet starts cropped to the aspect ratio kept, as large as it can be, in the
  middle, as the tool opens or once the photo's size is read
  (`start_at_aspect`, part of the tool's step). The viewer gives the panel
  the photo's upright size (`set_photo_size`) and drags the crop through
  `set_geometry`. While a retouch tool is open (`start_tool`,
  `close_tool`), its settings lead what scrolls (`render_retouch`,
  `edit-retouch`), the rest staying in use: the tool's name and what it
  does, the brush's Size for the Brush and Heal (`brush_radius`,
  `RetouchSlider::Brush`, `("retouch-slider", 3)`, `resize_brush` for `[`
  and `]`), the Wand's Tolerance and Contiguous, which the viewer reads as
  it clicks (`wand`, `RetouchSlider::Tolerance`, `("retouch-slider", 4)`,
  and a `Checkbox`, `wand-contiguous`), what its Remove fills with, as the
  settings' `fill_with` keep it (`render_tool_fill`, `retouch-fill` saying
  `Fill with LaMa`, its dropdown `retouch-fill-with`, `pick_tool_fill`),
  for the Lasso and the Wand what they do to the selection with no key held
  (`render_selecting`, `retouch-selecting` saying `Selection: Add`, a button
  for each, `select-new`, `select-add` and `select-subtract`, the one it does
  pressed, `pick_selecting`, as the settings' `selecting` keep it), and the
  tools' Feather (`tool_feather`, for the next retouch). A Fill with
  is a row of `fill_row`: "Fill with", then a button naming the fill, as
  `FillWith::label` says, "LaMa (not installed)" where the shared engines have
  no model (`viewer::has_lama`), whose menu offers each, the one it has
  checked. Under them, while the edit has layers or a retouch
  tool is open, is the Layers section (`render_layers`, `edit-layers`): its
  header (`edit-layers-header`) opens and closes it, kept for the session
  in `Layout::layers` and opened as a tool opens or a retouch or a layer is
  made (`open_layers`), says how many layers there are and are hidden while
  it's closed (`edit-layers-summary`, `layers_summary`, as `3 layers · 1
  hidden`), makes a new layer, empty, on top and active (`edit-layers-new`,
  `new_layer`), and resets them (`edit-layers-reset`, `reset_layers`). Each
  layer has a row, the top one first (`render_layer_row`,
  `("layer-row", id)` by the layer's number, saying `Layer 1 · 2 removes ·
  1 blur` for assistive technology, with ` (hidden)` while it's hidden),
  marked while it's active, which a click makes it (`activate`, letting go of
  the retouch picked unless it's in it): a grip, an eye that hides it or
  shows it (`("layer-eye", id)`, `toggle_hidden`), a picture of its
  retouches' areas in its box (`render_layer_thumbnail`, `THUMBNAIL_BOX`, 42
  by 28: `layer_thumbnail` draws `Layer::area` unfeathered, white, over the
  photo's frame as the edit turns and crops it, at twice that, kept as a
  `LayerThumbnail` for its shapes, geometry and photo and let go of from the
  GPU once those change, `update_layer_thumbnails`; none for an empty layer),
  its name, muted while it's hidden, what it holds (`Layer::contents`), and a
  menu (`("layer-more", id)`, a right click on the row too, `layer_menu`):
  Rename… (`ask_layer_name`, the name dialog's `Rules::Layer`, opened once the
  menu has closed, so it gives the keyboard back to the photo; its own name,
  `Layer 2`, lets it go by its number again), Duplicate (`duplicate_layer`),
  Merge Down (`merge_down`, greyed out where `can_merge_down` says it can't),
  Select Area (`select_area`, `AreaOf::Layer`, which the viewer does,
  `PanelEvent::SelectArea`, greyed out for an empty layer), Move Up and Move
  Down (`move_layer_by`, greyed out at the top and the bottom, by the row's
  `Place`), and Delete (`remove_layer`). A row dragged (`DraggedLayer`, GPUI's
  `on_drag`) onto another takes its place (`on_drop`, `move_layer_onto`), a
  line over or under that row saying where it goes (`drag_over`); GPUI drops
  the click of a press once its drag starts. Under the active layer's row,
  its retouches have rows of their own, the newest first
  (`render_retouch_row`, `("retouch-row", id)` by the retouch's number,
  saying what it does, as `Blur 40`, marked while the pointer is on its pin
  on the photo, `set_pin_hovered`): its number in the layer, from 1, the
  first made, as its pin says (`("retouch-number", id)`), in the accent while
  it's picked, and `retouch_label`, muted while the layer is hidden. A click
  on one picks it or lets it go (`pick`, `picked_retouch`), its layer active;
  a press on its pin picks it (`select_retouch`), opening the section;
  `picked_number` gives the one picked with its number, for Add to and Take
  from, which reshape it (`reshape_retouch`). The pointer on a layer's row or
  a retouch's tells the viewer (`hover`, `PanelEvent::Hover`, an `AreaOf`),
  which tints the area. The retouch picked shows its settings under its row
  (`render_retouch_card`, `retouch-card`, `2 · Blur`): Change to
  (`("card-change", id)`, `effects_menu`, from `effects`, each as it starts,
  a Remove filling as the retouch tool open's Fill with says, or with LaMa,
  `change_kind`), a Blur's Amount or a Pixelate's Size, or for a Remove, its
  Fill with (`("card-fill", id)`, its dropdown `("card-fill-with", id)`,
  `set_fill_engine`, which fills it again as a step of the edit) and Fill
  again (`retouch-refill`), wrapping under it where the card has no room, or
  for a local adjustment, Light & Color's sliders (`adjust-settings`,
  `("adjust-slider", index)` and `("adjust-slider-bar", index)` by the
  `Control`'s index, `adjust_slid`, drawn as the others are, `slider_row`),
  its Feather, Select Area (`("card-select", id)`, `AreaOf::Retouch`),
  Duplicate (`("card-duplicate", id)`, `duplicate_retouch`, the copy picked)
  and Delete (`("card-delete", id)`, the layer staying). Their
  sliders are a `RetouchSlider` each (`("retouch-slider", index)`), moving
  the edit at once and committing it once let go (`retouch_slid`). The
  layers' buttons and menus give the keyboard back to the photo
  (`keys_to_photo`, to `photo_keys`, the viewer's), as a button pressed takes
  it and may be gone once it's done, which would leave the photo's keys, as
  Ctrl+Z, with nothing. A retouch the viewer adds is picked (`add_retouch`).
  Each section's header is an element of the
  panel's (`render_section_title`, `("edit-section", index)`): its title with
  a dot
  while it changes the photo, closed, its summary (`render_summary`,
  `("edit-section-summary", index)`), and while it isn't where it starts, a
  reset button (`("edit-section-reset", index)`) whose click stops there, so
  the header doesn't toggle; its right-click menu has Open Only This,
  Collapse All, Expand All and Reset, and a click with Alt held opens it
  alone (`toggled`, by `Window::modifiers`). Which are open, the band and the
  channel are kept for the session in the `PanelLayout` global.
  The panel is `width` wide, from the settings, drawn within
  `EDIT_PANEL_WIDTHS` and leaving the photo `MIN_PHOTO_WIDTH` beside the rail
  of tools (`drawn_width`). Its left edge is GPUI Kit's `resize_handle`,
  straddling it, with a pill of its own that always shows
  (`grip_appearance`): dragging it (`PanelResize`) sets the width from the
  pointer (`render_resizing`, a `canvas` following the moves and the
  release), kept in the settings once
  let go (`end_resize`), and a double-click gives it its default
  (`reset_width`). From `ROWS_FROM` wide, a slider is on one line with its
  name and value, `LABEL_WIDTH` and `VALUE_WIDTH` wide, 4 pixels apart
  (`between`); narrower, they're above it; the slider itself is
  `("edit-slider-bar", index)`. A value moved from its start shows brighter.
  A slider's `SliderEvent::Change` sets the edit, and `Release` commits it. A
  double-click on a row is caught in the capture phase (`pressed`), before
  the slider's track hears the press, and puts the slider back, but for a
  hue; the Change that press makes is undone (`resetting`). A picker's
  `ColorPickerEvent::Change` sets its color at once (`picked`): one picked
  from its swatches, which close it, is a step of the history then, and one
  dragged in its sliders once it closes, which the panel observes it for
  (`picking`). The curve editor is a `canvas` as wide as the sections'
  content, from `MIN_CURVE_SIDE` to `MAX_CURVE_SIDE` square (`curve_side`),
  drawn with `PathBuilder` and quads (`paint_curve`): a grid, the histogram
  of its channel the viewer gives it (`set_histogram`), luma for RGB, the
  straight line, the curve as `Curve` works it out, and its points. It takes
  presses through a hitbox a point's reach wider than itself and
  `Window::on_mouse_event` (`curve_pressed`, `curve_dragged`,
  `curve_released`), and draws the points a drag has (`CurveDrag`), so one
  on the straight line doesn't vanish while dragged. The looks strip's tiles
  reach it through `choose` and `preview`. Save as Look… asks for a name
  with the name dialog's `Rules::Look` (`save_as_look`). It tells the viewer
  through `PanelEvent`: `Edited` whenever the edit, its history or the
  preview changed, `Done`, `Copy`, `Save`, `WholeShot`, `Browse` (the look's
  thumbnail or Browse), `LookSaved`, `Hover` as the pointer goes onto a
  layer or a retouch in the list or off them all, which the photo tints, and
  `SelectArea`, of a layer or a retouch.
- `look_thumbnails.rs`: `LookThumbnails`, the looks' thumbnails, a model the
  strip and the panel observe: made in the background of the photo edited's
  fitted picture, turned and cropped as the edit says, shrunk to 288 pixels
  (`set_source`; another photo, as another format of the shot edited alone,
  gets its own, and so does another geometry, though not while the crop is
  chosen), each look alone
  through its table, My looks' among them, the photo as it is for None and
  the last edit left for Previous; that picture is kept, so a look saved
  later gets its own (`make_mine`), and a look deleted lets go of its
  (`forget_mine`). Those let go of wait in `take_retired`, which the viewer's
  picture canvas drops from the GPU as it draws, and `take_images` hands
  them all over as edit mode ends.
- `looks_strip.rs`: `LooksStrip`, the strip under the photo in edit mode: a
  bar (`BAR_HEIGHT`) with the groups as buttons, `("edit-look-group", at)`,
  My looks last (`MY_LOOKS_GROUP`), the one holding the look picked marked
  while another shows, and a button that folds the strip (`looks-fold`);
  folded, the bar names the look picked instead (`looks-picked`). Under it, a
  row that scrolls sideways (`looks-tiles`, a `ScrollHandle`) of tiles 96 by
  64 (`edit-look-none`, `edit-look-previous`, `("edit-look", at)`), and for
  My looks Save as Look… (`edit-save-look`) and the user's newest first
  (`("edit-my-look", id)`, Rename… and Delete… in the right-click menu of a
  div of its own around each). A `Tile` is what one gives: `NoLook`,
  `Previous` or a `Look`. It tells the viewer through `StripEvent`: `Pick`
  on a click, `Preview` as the pointer comes onto a tile or leaves them all
  (`hover`, which waits a moment, `App::defer`, before saying it left, as
  the next tile says it's entered in the same move), `SaveLook` and `Fold`.
  The viewer gives it the look picked and whether the edit changes anything
  (`show_edit`). `browse` shows the group of the look picked with its tile in
  view, and `show_mine` My looks. The group shown is kept for the session in
  the `LookGroup` global; whether it's folded is the settings' `looks_strip`
  (`is_open`). `look_name`, `group_of` and `group_name` name looks and
  groups for it and for the panel.
- `unsaved.rs`: the dialog that asks before an edit not saved is left: Save
  as JPEG… (Enter), Discard, or Keep Editing (Esc), its `Answer`.

`Viewer` holds what it has of each photo as a `Photo`: one for each photo
shown, in the order of their cells, and the previous and next photos' size
and fitted picture, made ahead or kept from a step away, and stepping by shot
alone, the shot's other formats' (`neighbor_paths`, after what's ahead). It
tracks every load by the photo it's for (`Load`), so a result goes to a photo
shown, to a neighbor, or nowhere. It tells the browser through `ViewerEvent`:
`Showing(path)` after each step, which the browser selects, `Delete(paths)`
for the photos the user asked to delete, `Act(FileAction, paths)` for the
other file commands, `SaveEdit` and `CopyEdit` from edit mode, `CancelJob`
from the Cancel button of the job its status bar shows, `Undo` and `Redo`
from their keys, and `Close`. Its keys name the photo open, or for Delete,
Move to…, Copy to…, Copy Path and Show in Explorer, the whole shot side by
side or stepping by shot (`ViewerState::whole_shot`); its right-click menu,
the photo under the pointer (`photo_at`) for the others. The browser
gives the viewer the folder's entries again whenever they change
(`contents_version`), after a delete or a move through `deleted`, which
steps on from the photos gone, and after a rename through `renamed`, which
keeps the photo on screen under its new name. `update_entries` has the
browser select the photo of its name that takes the place of one gone;
shown alone, that one wasn't shown, so what was on screen stays there
(`stale`) until it has a picture, as through a step.
`set_stepping` steps photo by photo, by shot or side by side, writing both
settings, `side_by_side` and `step_by_shot`, in one update, which the
settings merge as one choice, but not while editing, and `shown_changed`
takes the photos shown then.
`toggle_step_by_shot` (Shift+S) goes to stepping by shot alone from either
other way, and from it back to photo by photo; `toggle_side_by_side` (S)
turns side by side on, or off back to how the photo alone stepped. The
toolbar's control is `render_stepping`: GPUI Kit's `ButtonGroup` of an
outline `Button` each (`STEPPINGS`: `viewer-step-by-photo`,
`viewer-step-by-shot` and `viewer-side-by-side`), the one on `selected`,
which the group gives as pressed, and filled with the accent (`primary`), or
while editing, when they wait, faintly; labelled but in a window narrower
than `NARROW_TOOLBAR` (860), where they're icons alone. Each button has its
own click, which Enter and Space make too: a group's own click handler, as
`ToggleGroup`'s, doesn't hear them. One on the way that's on changes
nothing, and gives the keyboard back to the photo like the others. Stepping
by shot alone, `render_format` names the format shown by its extension,
`viewer-format` (`HIF`, or `PNG, no JPG` for a shot with no photo in the
format kept, which only the photo open's format would get wrong after an
undo opens the photo that came back, with `no JPG` beside the button,
`viewer-format-missing`), its button, `viewer-format-menu`, a
dropdown of the shot's photos, greyed out for a shot of one and while
editing; one picked goes to `format_from_menu`. `open_format` shows it, as
`switch_format` does for Up and Down (Previous Format and Next Format), which
otherwise lets the key go on, as to a slider while editing. A switch is a
step in all but its heading (`moved_on`, which `go` shares): passing by as a
held key does, keeping what's on screen, the photo left kept as a neighbor,
and the browser told (`Showing`). Zoomed in, or switched again before the
last one's size was read, what's on screen stays until the photo has the
picture its zoom needs (`wait_for_sharp`, `sharp`: `pictures::wanted` asks
for nothing more, or what it asks for was made and came out no better), not
the fitted one made ahead, nor below 50% its full picture alone, beside
which `pictures::best` draws the fitted one until the copy at the zoom is
made, or until "Loading…" may show; at Fit, the one made ahead shows at
once. Stepping by shot alone, `render_shot_name` puts the photo open's name
in the pane's top left (`viewer-shot-name`, `name_chip`, as side by side's
cells have them), full screen too, and while the last photos' picture stays
on screen, that picture's photo's, whichever way the viewer stepped then,
and none over cells side by side; `shot_tag` is none while editing. The
status bar counts shots while stepping by shot, alone or side by side, as
`3 / 120 shots`, and Previous and Next say Shot (`commands::tooltip_as`).
While a photo is edited alone, the state
holds it (`hold_edited_photo`), so an edit never moves to another format of
its name: gone, the photo says so, as photo by photo.

While editing, the viewer holds an `Editing`: the panel, the looks strip and
the looks' thumbnails, made together in `start_editing`, the name of the look
the photo shows while the pointer is on its tile (`previewing`, which
`render_previewing` says at the photo's top, `viewer-previewing`), whether it
edits the whole shot (`shot`), whether side by side was on
(`show_side_by_side` turns it on or off for the edit and back after, without
the setting), what the panel last said of the edit (`Seen`, with its
`Showing` and how many patches of fills have landed), the shown photos'
pictures as the edit shows them (`Edited`, by its photo, the picture it was
made of and that picture's side, what it shows, an `EditKey` of the colors'
version, the vignette, the retouches' version with the patches landed, and
the geometry, and the edit's version), those pictures with their retouches
made, before they're turned, cropped and graded (`Retouched`, so a change of
the colors or the frame doesn't make the retouches again), what each shown
photo's file is (`files`, `core::retouch::PhotoKey`, looked at in the
background, `update_files`), the fills under way (`fills::Fill`), those that
ran to their end (`finished`), the patch each Remove of each photo showed
last (`landed`), and the crop being dragged (`CropDrag`). The
rail of tools
is on the photo's left (`tools::rail`), and the photo and the strip
are a column beside the panel, so the strip is as wide as the photo, and
folding it (`show_looks`, from Show Looks, L, or the strip's `Fold`) gives the
photo the room, measured as the pane is. The strip's `Pick` and `Preview` go
to the panel (`on_strip_event`), `SaveLook` to its `save_as_look`, and the
panel's `Browse` opens the strip on the look (`browse_looks`); its
`LookSaved` has the strip show My looks with the new look's thumbnail. The
photo open alone is edited with side by side off; the whole shot with it on,
every photo shown graded alike. `edit_command`
runs Edit Photo and Edit Whole Shot: it starts editing (`start_editing`),
switches between the two keeping the edit and its history
(`switch_editing`), or leaves when it edits as asked already. From the
right-click menu it takes the photo under the pointer, which `open_shown`
makes the open one first, as the browser selects (`Showing`). `subject`
names what's edited, in the panel's header (`update_subject`).
`edited` takes what the panel says, and gives the state the frame the edit
shows (`ViewerState::set_frame`), with `tools::CROP_MARGIN` while the crop is
chosen. `update_grading`, run with `update_loading`, makes one picture at a
time as the edit shows it (`pictures::edited`), the newest edit winning,
with what the photo shows (`shown_edit`, `Showing`): a look tried in the
edit's place is graded as an edit is: the fitted pictures at every change,
the photo open's first, and once the edit has kept still for
`EDIT_SETTLE_DELAY` (150 ms), the pictures zoomed in past Fit, where they're
others. A picture made for the same `EditKey` isn't made again, so a crop
dragged makes nothing. While the original shows, it's the photo's own colors
in the edit's frame (`EditKey::original`), so the zoom and the part in view
stay: those pictures are made first, then the edit's, which are kept, to
show again at once. A photo that can't be shown isn't graded. The edit's
`Pipeline` and tables are worked out once a version of its colors and
retouches (`worked_out`, a `pictures::Grading`), and with a local
adjustment, though the edit's own colors change nothing, as it's graded in.
`edited_picture` draws each photo's sharpest made for what
the photo shows now, by the side of the picture it was made of, or else its
newest made in the same frame, graded or not as now, so the last grade stays
on screen; the photo as it is while the edit changes nothing, or the
original shows of an edit that neither turns nor crops, and while it isn't
turned or cropped and has none yet. A photo in a frame of another shape,
with none yet, stays as the last frame drew it (`last_drawing`), as when a
crop is applied. Of each picture, the newest graded and the newest with its
own colors are kept (`made_edited`). Pictures made of photos no longer shown
go, and of pictures a photo no longer has once one it has is made
(`prune_graded`), and everything made once the edit changes nothing. The
histogram the photo open's fitted picture made counts as the edit shows it,
of the part a crop keeps, goes to the panel, for Curves, the newest
version's (`histogram_of`), never the original's shown in its place; while
the edit changes nothing, that picture is counted as it is
(`count_histogram`).
With retouches that change pixels, a picture is made of the photo's picture
with them made first (`pictures::retouched`), once the photo's size and file
are known, and kept (`Retouched`) for the same retouches, by what they make
of the photo (`retouch::made_by`), so a local adjustment's slider grades
again without making them again, and for the same patches; the original
shows without them. A Remove whose patch isn't kept, as while it's filled
again once it or a retouch it reaches has changed, shows the patch it
showed last whole (`Editing::last_landed`, from `landed`, which
`update_fills` notes of each Remove's patch at the full size), under its own
until every part of that shows, unless its fill has ended, as with
nothing to fill, so a change doesn't show for a moment what the Removes took
out. A Remove's number never comes back in an edit (`next_retouch_id`, past
`last_retouch_id`), so its last patch is its own. The patches of Removes'
fills are a global the viewer shares with Save as JPEG and Copy
(`SharedPatches`, from `patches`), and so are the fills they're made with
(`SharedEngines`, from `engines`), the
system's, which the browser sets as it's made (`set_engines`); `has_lama`
says whether LaMa has its model, for the menus. Edit mode's end lets go of
LaMa's model (`drop_editing`, `Engines::release`).
`update_fills`, run with `update_grading`, starts a fill (`start_fill`) for
each photo shown that has none under way, of its newest Remove whose patch
isn't kept, and drops those no longer wanted: their Removes gone, or making
something else of the photo, as when a retouch before one changed, or their
photos no longer shown, as leaving edit mode drops them all. None starts
while a retouch's slider is dragged (`retouches_committed`). A fill runs in
the background (`fills::fill`), and tells of each patch as it lands through
an `async-channel` channel: `fill_landed` counts it (`Seen`'s patches), so
the pictures with retouches are made again, the patch shown in them, as one
that ended with none does, as its Remove no longer shows the patch it had
last. Once
it's done (`fill_ended`), the next starts, and one that ran to its end isn't
asked for again: with nothing to fill, or a photo that couldn't be read, or
its patch gone from the shared patches past their budget, as two fills
evicting each other in turn would otherwise go on for ever. Where the shared
engines say a Remove that asked for LaMa was filled with the fill built in
(`Engines::trouble`), the viewer has the browser say so, once while the app
is open (`ViewerEvent::FilledWithBuiltIn`, `ToldFilledWithBuiltIn`), which
it does through `tell`: "Removed with the built-in fill", and why.
Crop (`crop_command`, from C, the rail, the Tools menu or the right-click
menu) opens the edit panel if it isn't, then the crop tool; with it open, it
applies the crop (`finish_crop`), which leaving, saving, copying and
switching to or from the whole shot do first, but for a save or a copy the
browser refuses as a job runs, and Esc takes it back. While
it's open, the picture canvas draws the crop over each photo shown
(`crop_overlays`) and inserts its hitboxes as it lays out; a press takes the
crop (`crop_pressed`, by `crop::grip_at` on the crop as drawn), a
double-click inside applies it, and the canvas's mouse listeners drag it
(`crop_dragged`), in pixels of the photo's frame (`CropFrame`, `in_frame`),
setting the panel's geometry at each move; zooming, the wheel and the
original wait, and the window's cursor follows the drag
(`crop_drag_cursor`).
The retouch tools, the Lasso, the Brush, the Wand and Heal
(`retouch_command`, from Q, B, W and J, the rail or the Tools menu), open
the edit panel if it isn't,
then the tool, applying a crop being chosen first and dropping a selection
made with another; with it open, its key or button closes it (`close_tool`,
`tool_command`). While one is open, `Seen::retouching` says which, the
viewer's key context is `VIEWER_RETOUCHING_CONTEXT`, and the pointer is a
crosshair: a press begins a lasso over the photo under it (`lasso_pressed`,
a point of the frame drawn, `frame_bounds`, `drawn_of`, taken to the
upright photo through the geometry shown), or with the Brush or Heal, a
stroke of the brush's size, its points a quarter of the brush apart on
screen (`stroke_pressed`, `brush_on_screen`); the canvas's listeners carry
it on (`lasso_dragged`; the drag functions take the window, for Heal), and
letting go closes it (`end_drag`), or with Heal, makes a Remove of it at
once, a click a round spot. With the Wand, a press inside the frame drawn
(`wand_pressed`; the second of a double-click does nothing) is a
`WandClick` waiting in turn (`wand_clicks`), with what it does to the
selection, as a lasso begun with the keys held does, and the panel's
Tolerance and Contiguous then: `update_wand` picks what the first picks in
the background, one thing at a time (`Wanding`), from the photo's
`WandSource`, a picture of it `WAND_MOST` long with the retouches that
change pixels made (`wand_picture`: `thumbnail`, then `apply_scaled` with
the shared patches and the last landed, as the screen shows them), kept for
each photo shown by what the retouches make
of it and the patches landed, made then unless it's kept, and made ahead
for the photo open while the Wand is open and nothing waits, once the
retouches are let go of, so a click picks in tens of milliseconds; one that
couldn't be made isn't made ahead again. `wand_done` puts what was picked in
the selection (`Selection::put`) while the Wand is open, then picks the
next. Dropping the selection drops the clicks waiting and what's being
picked (`Editing::drop_selection`), and closing the Wand all its work and
pictures. While a brush is open, its circle follows the
pointer (`pointer`, `pointer_moved`). The photo the selection was drawn on
is kept (`selected_on`) for the action bar, which then shows beside the
selection, as far out as its strokes reach, or the rectangle the wand's
picks lie in, under it or over it, inside the pane (`render_action_bar`,
`retouch-bar`): Remove (`retouch-remove`), Blur (`retouch-blur`), Pixelate
(`retouch-pixelate`) and Adjust (`retouch-adjust`, a local adjustment that
changes nothing yet, picked so the panel shows its sliders), which make a
retouch of the selection in the active layer with the tools' Feather and
drop it (`retouch_selection`, as Remove Selection, Blur Selection, Pixelate
Selection and Adjust Selection do), with a retouch picked
(`EditPanel::picked_number`), Add to and Take from (`retouch-add-to`,
`retouch-take-from`, `reshape_selection`), by its number in its layer, which
add the selection to its area or take it away as one shape, a step of the
edit (`Undo Add to Blur`), and drop it, the pointer on either tinting the
retouch's area (`bar_hovered`), and a button that drops it (`retouch-close`,
`drop_selection`). The bar is placed by its size as it was last drawn, which
a `canvas` inside it measures (`measured_bar`, `bar_size`, `BAR_SIZE` until
then), so it stays inside the pane however many buttons it has. While the
Lasso, the Brush or the Wand is open, each retouch of the active layer has a
pin over each photo shown, though not with Heal, whose clicks would land on
them over the spots healed
(`render_pins`, a box of each photo's, `("viewer-pins", at)`, of pins
`("retouch-pin", id)`, `2 · Blur 40`): a circle `PIN_SIDE` wide with its
number in the layer, in the middle of the part of its area in the frame
(`pin_places`, by `Area::extent`), moved along to the right while it would
be over one before it, as a copy's would; in the accent for the retouch
picked, white for one whose area is tinted, faint in a hidden layer. A press
on one picks its retouch (`pin_pressed`, `select_retouch`), stopping there,
so no selection begins, but with Space held, which pans; the pointer on one
tints its area and marks its row (`pin_hovered`, which a lasso being drawn
over it leaves as it is). A layer's or a retouch's Select Area makes its area
the selection over the photo open (`select_area`, `EditState::area_of`,
`Selection::set`), opening the Lasso if no retouch tool is. A new Remove
takes its fill from the settings as it's made
(`new_remove`, by the retouch tool open): Heal's, Remove Selection's, and
the action bar's Remove button's, which doesn't take one as the bar is
drawn, as a change of the setting doesn't draw the viewer again. A Remove a
part of which covers more than `LARGE_REMOVE` (15%) of the photo
(`covers_much`: its area at 256 pixels split by `fill::parts` into the
pieces that don't touch) is made, and a notification says it fills better
in parts (`tell_large_remove`). Esc lets go of the lasso being drawn, drops
the selection, or with none closes the tool (Drop Selection). A
double-click with nothing selected zooms, as without the tool. With Space
held (`space`, from the viewer's key listeners, as nothing binds it) a drag
pans instead, as one with the middle button does (`pan_pressed`,
`drag_button`). Crop drops the selection, as closing the tool does. The
canvas draws what the tool shows (`retouch_overlays`,
`tools::paint_retouch`): the selection's picture over each photo shown
(`SelectionPicture`, made as
the selection, its Feather, the accent or the turn changes,
`update_selection_pictures`: its area's `Coverage::painted` at
`SELECTION_SIDE` (1024) pixels, turned through `gather`), its lassos and the
one being drawn, the retouch picked in the panel, and the areas whose fills
haven't landed, shimmering as a timer steps it while any is
(`update_shimmer`, `SHIMMER_STEP`); what the wand picked of the retouch
picked and of the areas waiting is a picture of its own in white (`Veil`,
`VEIL_COLOR`), as it has no lines to draw, and doesn't shimmer. The areas
of the layer or the retouch the pointer is on in the panel's list
(`hovered`, an `AreaOf`, from `PanelEvent::Hover`), of the retouch whose pin
it's on, or of the one picked while it's on Add to or Take from
(`Editing::tinted`, `EditState::retouches_of`), are tinted, with or without a
tool open, but not while the crop is chosen: a `Veil` of all of each,
`tinted`, unfeathered, white at
`TINT_FILL` with a line and a shade along its edge (`tint_picture`,
`Coverage::outlined`, `TINT_LINE`, `TINT_SHADE`), which shows a group's
parts taken away and what the wand picked as they are. Veils are made as
`update_veils` finds them wanted, and kept by photo, retouch, its area's
shapes and turn, so one of an area reshaped is made again. The row hovered
stays as a tool closes; the pins and the bar go with it, and what the
pointer was on of them (`edited`). `done_editing` leaves at once, or
asks first (`unsaved::ask`), then does as a `Then` says: keep editing, stop
editing, or
close the photo. `SaveEdit` asks the browser for the save dialog, with the
photos to save: the one open, then while the whole shot is edited, the other
formats shown that can be, and the panel the edit is of. The dialog opens at
once, so the edit stays as it was asked to be saved. Once the folder and name
are given, the browser saves as a job, and once every JPEG is saved, calls
`saved`, which marks the edit saved, if it's of the panel still open, for
the photos the save offered, and goes on as `then` said, asking first if the
edit has changed meanwhile. `edited_photos` names the photos an edit is of,
for the save and for the question on leaving. A save that fails, or is
cancelled, leaves the edit open and unsaved.
Save as Look… goes to the panel (`save_as_look`), which asks for the name
itself, as a look is no file. The edit left is kept for Previous in the
`PreviousEdit` global. While editing, stepping is off (the keys go on to the
slider with the keyboard, `step_by_key`, as Up and Down do,
`switch_format`), and so are the ways of stepping, the format menu, Full
Screen, and the file commands that move, rename or delete the photo; Copy
copies the edit of the photo open once it changes the photo, or from a cell's
right-click menu, of the photo in that cell (`copy_edit`), and
Undo and Redo are the edit's.

Around the explorer and the viewer, in `crates/app/src/`:

- `thumbnails.rs`: `ThumbnailStore`, the thumbnails in memory within a
  256 MB budget, dropping the least recently shown first, and `make`, which
  takes a thumbnail from the disk cache or makes and keeps it there, and
  turns it into a picture GPUI can draw (`render_image`, through core's
  `swap_red_and_blue`). The store is unit-tested. Tests pass no cache, or one
  in a temp folder.
- `assets.rs`: the icons, GPUI Kit's default bundle plus the extra ones the
  app uses.
- `commands.rs`: every command, listed once with its label, keys, key
  context, menu (and submenu, as Sort by), right-click menus and when it's
  available. The key bindings, the menu bar, the right-click menus
  (`context_menu`, for `ContextMenu::Selection`, `Folder` or `Viewer`), the
  toolbar tooltips and the Keyboard Shortcuts dialog are all built from it.
  The list is made once (`commands`, a `LazyLock`), and so are the tooltips
  (`tooltip`), as the toolbars ask for theirs at every frame.
  Add new commands, such as file actions, there. Commands bind in `Browser`
  by default; `in_viewer` and `in_app` put them in the viewer or everywhere,
  `on_files` in either view of the folder and the viewer, but not the tree or
  the path bar, and `in_editing` in edit mode (`EDIT_CONTEXT`), which the
  viewer's element adds to its own context while editing
  (`VIEWER_EDITING_CONTEXT`). Its keys are bound after the viewer's, so at
  the same depth they win where both bind one, as Done Editing takes Esc
  from Close Photo; `in_cropping`'s (`CROP_CONTEXT`, the viewer's element
  `VIEWER_CROPPING_CONTEXT` while the crop tool is open) are bound after
  edit mode's, as Cancel Crop takes Esc from Done Editing and Apply Crop has
  Enter, and so are `in_retouching`'s (`RETOUCH_CONTEXT`, the viewer's
  element `VIEWER_RETOUCHING_CONTEXT` while a retouch tool is open), as Drop
  Selection takes Esc and Remove Selection has Enter. Edit mode's tools are
  in a Tools menu of their own
  (`MenuName::Tools`, between View and Go): Crop (C, in the viewer, which
  opens edit mode first), Lasso (Q, `UseLasso`), Brush (B, `UseBrush`),
  Wand (W, `UseWand`) and Heal (J, `UseHeal`), the same, Rotate Left and
  Right (Ctrl+[ and Ctrl+]),
  Flip
  Horizontal and Vertical, Apply Crop, Cancel Crop, Swap Crop Orientation
  (X), Full Photo (`FullPhoto`, while the crop cuts part of the photo away,
  `Availability::crop_cuts`) and Reset Crop, a Selection submenu of Remove,
  Blur, Pixelate, Adjust and
  Drop (`RemoveSelection`, `BlurSelection`, `PixelateSelection`,
  `AdjustSelection`, `DropSelection`), and a Brush Size submenu of Smaller
  (`[`, `SmallerBrush`) and Larger (`]`, `LargerBrush`), in `Retouching`;
  `Availability::lasso`, `brush`, `wand`, `heal` and `selection` say what
  they can do. Crop is in the viewer's right-click menu too. `FileAction`
  names the file commands, for the viewer's menu, which runs them on a photo
  of its choosing. A command whose menu items say more than its label, as
  Undo's `Undo Move`, takes it from
  `Availability` (`label_when`, `label_for`); the tooltips and the Keyboard
  Shortcuts dialog keep its label. So Previous Photo, Next Photo, First Photo
  and Last Photo say Shot while the viewer steps by shot (`by_shot_label`,
  from `Availability::by_shot`, Step by Shot on, and `side_by_side`), and the
  viewer's toolbar says so in its tooltips with `tooltip_as`, which keeps the
  key. The ways of stepping are Step by Photo (`StepByPhoto`, no key), Step by
  Shot (Shift+S) and Formats Side by Side (S), checked by `by_photo`,
  `by_shot_alone` and `side_by_side`; Previous Format and Next Format (Up and
  Down, `PreviousFormat`, `NextFormat`) are the Go menu's last group,
  available stepping by shot alone with other formats (`formats`), not
  editing. One whose menu bar item says less, as
  `Selected Photos…` in the File menu's Move by Format submenu, has a
  `menu_label`, which nothing else uses.
- `system.rs`: `System`, what the browser asks of Windows: the `Bin`, a
  `Clipboard` for files and pictures, which hands out the `Jpegs` Copy as
  JPEG makes and the JPEG of an edit (`edited_jpeg`, with the shared patches
  and engines of Removes' fills, which the test's records in `edited` and
  names without making), a `Shell` for Explorer's windows and
  the apps that open files,
  `Drag`, which drags files out of the window, `Taskbar`, which pins the
  app to the taskbar, and the `Engines` Removes fill with: the app's take
  LaMa's model from `lama_model`, `models\lama_fp16.onnx` beside the
  executable, as the installer puts it, or for a build run from the
  repository's `target` folder, `just dev`'s and `just release`'s too, the
  repository's `models`, which the executable keeps the path of
  (`CARGO_MANIFEST_DIR`). The app's call core; tests have `TestClipboard`,
  `TestShell`, `TestDrag`, `TestTaskbar` and `TestLama`, which remember what
  they were asked and touch nothing. `TestLama` is a model that fills its
  hole with the mean color of the rest of its picture, so a Remove from one
  color leaves that color, and counts how often it's asked (`asked`);
  `engines` gives the `Engines` of it a test's system has. `TestTaskbar` says what a test sets
  (`set_pinning`), that the app can't ask at first, counts the requests and
  answers each as a test says (`answer`), yes at first, which pins the app.
  `TestClipboard` holds files as the system's
  would, and takes some as if from Explorer (`put_from_elsewhere`). Its
  `Jpegs` give each photo itself as its JPEG, unless a test says otherwise
  (`fail`, or `share_as`, as for an ARW's JPEG made of its HIF).
  `TestShell` gives a kind of file no app, unless a test gives it one
  (`opens_with`). `TestDrag` keeps the drag it was given until a test ends it
  (`end`).
- `transfer.rs`: the dialog that moves or copies files and folders into a
  folder, for a paste or a drop (`open`, with an `Origin`). It starts at
  once: it counts what it's given in the background (`count`: each file is a
  `Step::File`, each folder `folders::plan_folder`'s steps; links and whole
  drives are left out, and a move of what's in the folder already is
  dropped; Cancel stops the counting too), then runs the steps one at a
  time in the background, with a progress bar by bytes and Cancel between
  steps, putting the steps a `MoveFolder` hands back before the next, and
  skipping what goes into a folder that couldn't be made, and the removal of
  a folder whose contents were to go there. It tells the browser through
  `TransferEvent`: `Finished { folders, gone, moved, cancelled, troubles,
  notice, copies, changes }`, so the folder is listed again, the tree lists
  the folders that changed, the viewer steps on from what's gone, the browser
  follows its open folder if it moved (`follow_moved`), one that went well
  closes with the notice, and what each step changed (`undo::step_change`)
  goes in the history; `Open(folder)` from the report. Its model is
  `transfer/state.rs`,
  UI-free and unit-tested: what was counted (`Counted`), how each item and
  step went, what went (`summary`, `notice`: photos, other files and folders
  every step of which went, files there already, files numbered beside
  another), and what didn't (`troubles`, shown as Move by Format shows its,
  through `render_troubles`).
- `open_file.rs`: the dialog that asks before opening a file that isn't a
  photo, double-clicked in the tree, saying what `core::shell::opener` said:
  the app's name, that a program runs, or that Windows will ask for an app.
- `name_dialog.rs`: the dialog that asks for a name, for Rename… and New
  Folder…: it keeps what follows the name, as a file's extension, offers
  other files along with it, each an `Other` with its tick's words and what
  follows the name in its own, as the shot's other formats, and says as the
  name is typed why it can't be used, for any of them (`names_problem`: a
  name Windows doesn't take, or one the folder has, by any case). With
  `Rules::Layer`, for a layer's Rename…, any name goes; with
  `Rules::Look`, for Save as Look… and a look's Rename…, any name goes but
  another look's, by any case. The names taken are a `Taken`, a set of them
  in lower case, made once, so each frame looks the name up rather than
  going through the folder. `free_file_name` gives the first name, or with a
  number, that's free with each of the endings given, for New Folder… and
  Save as JPEG….
- `save_dialog.rs`: the dialog Save as JPEG… asks with (`open_dialog`): the
  name, with what follows it in the photo open's JPEG after it, the folder
  as typed (Save in), a full path or a folder's name or path from the
  photos' folder, Browse… for Windows' folder picker, which fills it with
  the full path, and under them the full path of each JPEG to save, or why
  they can't go there (`save-where`). The other formats of a shot are ticks
  (`("save-other", at)`). It opens at once, showing the folder the settings
  keep (`save_jpeg_folder`) or else the photos' own, and looks in the
  background at where it starts (`look_for_start`: the kept one while
  `state::starts_in` says so, or the photos' own), taking that once it's
  found unless a folder was typed or picked meanwhile (`set_start`, whose
  `Refill` says what the fields show anew). Each change of the folder is
  looked at too (`look_at`: what's there, through `fileops::what_is_at`, and
  the names in it, `fileops::names_in`, as a `Taken`; a folder whose
  contents can't be read is a folder all the same, with no names known).
  Save waits until the folder has been looked at, and after
  `LOOKING_NOTICE_DELAY` (300 ms) without an answer, the lines say it's
  looking (`still_looking`), as on a network drive that's asleep or gone.
  A name offered anew is all selected, as at the start. `folder_to_keep` is
  how the browser keeps a folder saved to. Its model is
  `save_dialog/state.rs`, UI-free and unit-tested (`SaveState`): the photos'
  folder in full (`destination::full`), the name offered, `DSC01234 edit`
  or with a number while any JPEG's name is taken in the folder looked at,
  offered anew for each folder until the name is typed (`set_looked`); what
  was found there (`Looked`), which counts only while the folder typed is
  that one; the lines under the fields (`lines`: the paths, then that the
  folder is new, or a name taken, or that it's still being looked at; or
  alone, a folder that names none, no name, a file in the folder's place or
  in its way, or a drive that isn't there); and `chosen`, the folder, name
  and ticks once it can save. `to_keep` keeps a folder in the photos' by its
  path from there, the photos' own as nothing and any other by its full
  path; `kept_folder` reads it back for the next photos, and `starts_in`
  takes one kept by its path from there even if it isn't there yet, to be
  made, and one kept by its full path only while it's there.
- `destination.rs`: the folder a destination typed names (`resolve`): a
  folder's name, or a path that starts with one, in the photos' folder, `..`
  going up from it, quotes dropped (`unquoted`), and why one names none
  (`Problem`), for Move by Format's rows and Save as JPEG's Save in.
  `same_folder` compares two worked out, `inside` gives a folder's path from
  one it's in, and `full` makes a relative path, as one typed in the path
  bar, a full one, from the folder the app was started in. The browser opens
  every folder by its full path so (`navigate`), and so its entries' paths
  are full, as those the file commands and Undo name are.
- `launch.rs`: what the app opens as it starts (`launch`, from `main.rs`),
  UI-free and unit-tested: what the first argument on its command line names,
  looked at before the window opens (`fileops::what_is_at`), as the folder
  the settings say is, or else that folder (`AppSettings::start_folder`),
  only looked at then. A folder or drive opens in the browser, and a photo,
  by its extension, in the viewer once its folder is listed (`Start`), as one
  double-clicked in the folder tree does. One that couldn't be looked at, as
  on a card in a reader that isn't ready, is opened all the same, so the
  browser says why it can't list it. A file that isn't a photo, nothing
  there, or no drive (`Unopened`, `Why`) opens the folder the settings say,
  and `Browser::new` has a notification say why once the window's root is
  made (`defer_in`, `tell_unopened`), as it does for a photo its folder
  doesn't list (`Why::Hidden`, `Why::System`). A drive in quotes, `"E:\"`, comes as `E:"`, as the
  rules for a command line take `\"` for a quote in the argument, so a quote
  at the end is a `\` (`path_of`); a relative path is from the folder the app
  was started in (`destination::full`). The installer's tick to pin the app
  to the taskbar leaves a note, `%LOCALAPPDATA%\imangoe\pin-to-taskbar`
  (`pin_note`), which a release build takes as it starts, removing it so one
  window alone takes it (`take_note`, `Launch::pin_to_taskbar`); a debug
  build, which Windows can't pin, leaves it.
- `photo_details.rs`: the Photo Details dialog, from `core::details`.
- `themes.rs`: One Dark Pro, the dark theme besides GPUI Kit's own, which
  the settings call Black, in GPUI Kit's theme format
  (`themes/one-dark-pro.json`, colors alone, in its blue accent), read at
  start (`init`, before the settings, in `main.rs` and the tests' `init`)
  into a global of the app's own: GPUI Kit's `ThemeRegistry` puts its own
  theme of the same name in place of the dark one whenever it changes, which
  would drop the accent. `dark` gives the theme for the settings, One Dark
  Pro in the accent picked (`with_accent`), or Black's, also if One Dark Pro
  couldn't be read. `with_accent` sets the twelve colors an accent gives:
  `primary` and its text, `ring`, `caret`, `sidebar.primary` and its text,
  `list.active` and `table.active`, tinted 20%, with their borders,
  `drop_target` at 25% and `selection` at 30%; GPUI Kit works out sliders,
  progress bars and hovers from `primary`. The text on it (`text_on`) is One
  Dark Pro's light or dark, whichever has the higher WCAG contrast. `ACCENTS`
  are the 16 offered by name (`Preset`), from the blue around the color
  wheel, the 10 `in_picker` also the color picker's quick colors. `title_bar`
  gives the title bar a theme gives the window: its `title_bar` color,
  `foreground` for the title and `window_border`. The browser keeps the
  window's handle and colors the title bar (`color_title_bar`) at start, as
  Windows switches between light and dark, and as the theme or dark theme
  changes; the accent doesn't touch it.
- `settings.rs`: the settings (theme, dark theme, One Dark Pro's accent,
  hidden files, start folder, and what each retouch tool's Remove fills with,
  `fill_with`, a `FillWith` of the Lasso's, the Brush's, the Wand's and
  Heal's, LaMa but for Heal at first, each read on its own so one a later
  version adds starts over alone, `FillWith::of` by tool, LaMa for none, and
  `FillWith::label` naming one as the menus do, and what the Lasso and the
  Wand do to the selection with no key held, `selecting`, a `Selecting` of
  `Making`s, New at first, read tool by tool too, `Selecting::of` by tool,
  New for the others) and how
  the browser was left (last folder, view, sort order, thumbnail size and
  shape, tree width, whether the viewer showed formats side by side, whether
  it stepped by shot, `step_by_shot`, the edit
  panel's width, `edit_panel_width` within `EDIT_PANEL_WIDTHS`, whether the
  looks strip was open, `looks_strip`, the folder Save as JPEG… last saved
  to, `save_jpeg_folder`, as `save_dialog::folder_to_keep` gives it, the
  aspect ratio the crop tool last kept, `crop_aspect`, and where Move by
  Format last moved each format, with its choice for a name that's taken),
  and My looks (`SavedLook`: an id, a name and grades),
  kept in `%APPDATA%\imangoe\settings.json` and saved through a temp file
  whenever they change. A missing or damaged file gives the defaults;
  unknown fields are ignored and sizes out of range are clamped. A setting
  this version can't read, as a view or theme a later version added, or an
  accent that isn't `#rrggbb` (`Accent`, opaque, either case read, lower
  case kept), starts over alone, at the settings' own default: `load` reads
  each key on its own, leaving out those that don't read (`or_default` on
  the theme's too). `apply_theme` puts the dark
  theme picked, in its accent, in GPUI Kit's dark slot, then switches to the
  mode. `AppSettings::update_unsaved` changes the settings without writing
  them, as each write waits for the disk on the UI thread, for an accent
  dragged in the color picker and the folder open; `save` writes them if
  they changed since, which `update` does too, as the picker closes, as it
  goes with the dialog, once the browser has stayed in a folder for a second
  (`LAST_FOLDER_SAVE_DELAY`), and as the app quits. A look that
  can't be read is left out alone (`looks_that_read`), and the looks read are
  kept within their sliders, each with an id of its own (`tidy_looks`), the
  last id given never lower than theirs (`last_look_id`). Several windows of
  the app may be open, each a process with settings of its own, which share
  the file (`SharedFile`): a write takes the file's lock
  (`settings.json.lock` beside it, `File::lock`), reads the file again, and
  writes what this window changed since it last read or wrote the file
  (`base`) over what it holds (`merged`, on the file's JSON): each key this
  window changed takes its value, and every other keeps the file's, keys this
  version doesn't know or values it can't read among them, so an older
  version open beside a newer one drops nothing; a key the file lacks takes
  the window's. My looks go by their ids (`looks_merged`), Move by Format's
  folders by format (`moves_merged`), what each tool fills with and does to
  the selection by tool, and
  `last_look_id` is the larger. How the viewer steps is one choice kept as
  two keys, `side_by_side` and `step_by_shot` (`STEPPING`): a window that
  changed either writes both, so its choice isn't half another window's. A
  write writes nothing where the lock can't be taken, as another window could
  write meanwhile, or the file is there but can't be read (`read_saved`), as
  what the others wrote would be lost; one that isn't there yet, or is
  damaged, holds nothing and is replaced. A write that fails leaves what
  changed to be written with the next, or as the app quits (`unsaved` set
  again). A window doesn't take in
  what another changed until it's opened again. Tests
  pass no file, keeping the settings in memory.
- `dialogs.rs`: the Settings dialog, built with GPUI Kit's `setting`
  components, and the Keyboard Shortcuts dialog. Its Accent row
  (`accent_field`, through `SettingField::render`) has a swatch for each of
  `themes::ACCENTS`, `("accent", index)`, the one picked ringed, then GPUI
  Kit's `ColorSelect` on a `ColorPickerState` made before the dialog opens
  (`accent_picker`), which `open_settings` gives back for tests. A swatch
  saves at once and sets the picker, so it opens on it. A color dragged in
  the picker's sliders the theme takes at once (`update_unsaved`), and it's
  saved once the picker closes, or goes with the dialog; one picked from its
  swatches or hex field closes it and is saved at once. While the dark theme
  isn't One Dark Pro, the row is greyed out (`SettingItem::disabled`, which
  the field reads from `RenderOptions::is_disabled`), the swatches take no
  clicks and the picker is a copy of its field (`field_copy`), as
  `ColorSelect` can't be turned off. Its Editing page, a page of its own,
  has a group, "Remove fills with", of a dropdown for each retouch tool, the
  same settings as the tools' Fill with rows, LaMa saying it isn't installed
  where it has no model.
- `delete.rs`: `Bin`, where deleted photos go, and where Undo puts them back
  from (`restore`): `SystemBin`, core's, in the app, and in tests `TestBin`,
  a temp folder, each file in a folder of its own there, so no test touches
  the real Recycle Bin. Also the Delete dialog (`open_dialog`), which says
  where the photos would go and, offered a few, lists them with a tick each,
  or many, says how many and their size, and the notification of those that
  couldn't be deleted (`report_failures`). The browser asks the bin, opens the
  dialog and deletes in the background, one delete at a time. The same dialog
  asks before an undo deletes copies for good (`open_copies_dialog`): all or
  none, no ticks, saying where the originals stay (`CopiesOf::Originals`, the
  folder they're all in, or with none, as on two drives, that they stay where
  they are), or for the JPEGs Save as JPEG made, that the photos stay
  (`CopiesOf::Photos`),
  and how many copies stay as their originals have gone or changed.
- `move_by_format.rs`: the Move by Format dialog (`open_dialog`), and the
  move itself, which makes each format's folder, then moves its photos one at
  a time in the background through `core::fileops`, files replaced going to
  the browser's `Bin`. Move to… and Copy to… are the same dialog with one row
  for all the photos (`open_dialog_to`, `Kind::MoveTo` and `Kind::CopyTo`),
  remembering their folders under keys of their own. It tells the browser
  through `MoveEvent`: `Finished { folders, gone, kind, changes }`, so the
  folder is listed again, the tree shows the folders made, the viewer steps
  on from the photos moved away, and what the move changed goes in the
  history: the folders it made, and each photo moved or copied
  (`undo::file_change`), with where a file it replaced went in the Recycle
  Bin, which its recycle step notes. `Open(folder)` comes from the report. Its
  model is
  `move_by_format/state.rs`, UI-free and unit-tested: the rows, one per
  format, where each goes (`resolve`, which checks the text typed through
  `destination::resolve`, and refuses the photos' own folder), the hint
  under each row, and the run, then the report.

## Layout

A virtual Cargo workspace: the root `Cargo.toml` holds only the member list,
shared dependency versions (`[workspace.dependencies]`) and build profiles.
Update this section as code moves:

- `crates/core` (package `imangoe-core`): everything that isn't UI. Format
  detection, decoding, embedded previews, metadata, thumbnail cache, file
  operations, Windows' drag and drop, color grading, retouching with LaMa run
  by rten, conversions. No GUI dependencies, so it builds and tests in WSL.
- `models/`: LaMa's model, `lama_fp16.onnx`, as `just models` downloads it,
  and the models `tools/fill-compare` compares, which git ignores.
- `crates/app` (package `imangoe`): the desktop app. Views, UI state,
  actions and keybindings. All decoding and file I/O goes through `core`.
  Its `build.rs` puts the icon, `resources/imangoe.ico`, and the name
  Windows shows for the app into the executable (`winresource`).
- `tools/icon` (package `imangoe-icon`): draws the icon,
  `crates/app/resources/imangoe.svg`, at each size Windows shows it
  (`SIDES`, the 14 Microsoft lists, 16 to 256 pixels) into `imangoe.ico`
  beside it, with `resvg`, the version GPUI builds: `just icon`. Each size is
  drawn from the SVG, not shrunk from another. The pictures below 256 pixels
  are 32-bit bitmaps, with a mask set where they're wholly transparent, and
  the 256-pixel one a PNG. It draws the installer's pictures too, at each
  size Inno Setup's wizard takes for 100% to 250% scale, into PNGs with
  what's around the drawing transparent, so they're on the wizard's own light
  or dark: the one at the top corner of its pages (`WizardSmallImageFile`,
  `WIZARD_SMALL_SIDES`, 58 to 159 pixels square), as
  `crates/app/resources/setup/wizard-small-58.png` and on, and the one down
  the left of its last page (`WizardImageFile`, `WIZARD_LARGE_SIZES`, 202 by
  386 to 534 by 1022, Inno's 164:314), as `wizard-large-202x386.png` and on,
  the icon 60% of its width, in its middle across, with its middle 42% of
  the way down, beside the page's text (`draw_large`, `LARGE_ICON_WIDTH`,
  `LARGE_ICON_MIDDLE`). Its tests read the ICO and the PNGs back and fail
  while they aren't what the SVG draws, or while `setup` holds other
  pictures. It builds and tests in WSL, where it draws the same bytes as on
  Windows.
- `tools/fill-compare` (package `fill-compare`): a developer tool that
  compares the app's two fills, the built-in one and LaMa as core runs it
  (`retouch::fill::Lama` over `LamaModel`, timed by `TimedLama`), with the
  MI-GAN inpainting model, run by ONNX Runtime through `ort`, on the holes
  the core's sample-photo test fills and the masks in `samples/masks/`
  (`<photo>-<name>.png`, white where the hole is, or `.json`, an `Area`), and
  runs each model in tract and rten, the runtimes in Rust alone, against ONNX
  Runtime (step 10 of the plan "Retouch tools in edit mode"). It has a
  workspace of its own, excluded from the repository's, so the app and `cargo
  test --workspace` never build ONNX Runtime, and its README says where the
  models come from: `models/` at the root, which git ignores. MI-GAN is given
  the square its pipeline crops around a hole (`model_crop`), and a hole more
  than four times as long as it's wide in pieces (`pieces`). Its `trial`
  commands (`trial.rs`, step 11) run its own copy of LaMa's square, which
  core's took after (`RtenLama`, `lama_with` and its `LamaOptions`): the fp16
  file against the fp32 one, on any number of threads, with a square the
  photo's edges cut padded by reflection, and the variants Fill again picks.
- `installer/imangoe.iss`: the installer, an Inno Setup 7 script, which
  ISCC compiles from the release build, `target/release/imangoe.exe`, into
  `target/installer/imangoe-setup.exe`. It reads the exe's version
  (`GetStringFileInfo`), with the commit after a `+` when ISCC is given
  `/DAppBuild=`, and stops if the exe isn't there, or LaMa's model isn't in
  `models` (`LamaModel`), which it installs, compressed, as the weights
  shrink by 13%, with its licence, `installer/lama-license.txt`, into
  `{app}\models`, where the app looks for it. It installs for the user
  alone (`PrivilegesRequired=lowest`), into `%LOCALAPPDATA%\Programs\imangoe`,
  with no prompt for an administrator. Its `AppId` never changes, so an
  install over an earlier one updates it, asking for the folder the first
  time only and keeping the options as they were ticked
  (`UsePreviousTasks`). The exe always replaces the one there
  (`ignoreversion`): every build of a version has its version numbers, so
  Setup would take it for the file there and skip it. It makes a Start menu
  shortcut, which starts in the profile folder, as a relative path typed in
  the path bar is from there, and when ticked a desktop one; `App Paths` for
  Win+R; Explorer's Open with (`openwith`: `Applications\imangoe.exe` with
  its `SupportedTypes`, a ProgID for each format, `imangoe.arw`,
  `imangoe.heif`, `imangoe.jpeg` and `imangoe.png`, an entry in each
  extension's `OpenWithProgids`, and `Capabilities` with
  `RegisteredApplications` for Settings > Default apps, never `UserChoice`,
  which is the user's); and Browse with imangoe on folders, their empty space
  (`%V`) and drives (`browsewith`). Every verb opens one item
  (`MultiSelectModel=Single`). The shortcuts and the file types carry the
  AppUserModelID release builds give themselves, `Spoorn.Imangoe`, which
  pinning needs. An option unticked in an install over one that had it
  removes what that one added (`Tasks: not ...`, with `deletekey` and
  `deletevalue`), as Inno Setup leaves it; the desktop shortcut only if that
  install made it, by its options as Inno kept them (`HadDesktopIcon`), so
  one of that name the user made stays. Uninstalling removes what it added
  alone: its own keys whole, its value in each extension's list, and that
  extension's key only if that leaves it empty; and the thumbnails and the
  JPEGs Copy as JPEG left, not the settings: those in `imangoe\clipboard` of
  the temporary folder the app finds, which `GetTempDir` finds as it does
  (`TMP` before `TEMP`), and `imangoe` there only if that leaves it empty
  (`CurUninstallStepChanged`). The last page launches the app
  through Explorer (`explorer.exe` with the Start menu shortcut), which hands
  the shortcut to a process of Explorer's own that COM starts
  (`explorer.exe /factory,{75dff2b7-...} -Embedding`), so that starts the
  app, not Setup: Setup's `RedirectionGuard` would keep the app from folders
  reached through links, and for a setup opened from WSL, WSL's job would end
  it as WSL shuts down. A program launched so from WSL was checked to run
  outside WSL's job (`IsProcessInJob`).
  `AllowSetForegroundWindow` lets it come to the front. Its other tick, Pin
  imangoe to the taskbar, shows only where Windows takes a desktop app's
  request to pin (`WindowsTakesPinRequests`: a build from 26100 on, and the
  limited access feature's value the app reads too), and is ticked for a
  first install alone (`PrevAppDir`). Windows takes the request from the app
  alone, so the tick leaves the app its note (`LeavePinNote`), before the
  launch when both are ticked (`BeforeLaunch`), as the ticks run in turn. A
  tick there has to run something: hidden `cmd.exe`, which does nothing.
  Uninstalling removes a note the app never took. The wizard is light
  or dark as Windows is (`WizardStyle=modern dynamic`), with the icon in its
  corner (`setup/wizard-small-*.png`) and down the left of its last page
  (`setup/wizard-large-*.png`), on the wizard's own color, the dark wizard's
  too (`WizardSmallImageFileDynamicDark`, `WizardImageFileDynamicDark`),
  which would otherwise show Inno's own.
- `.cargo/config.toml`: links Microsoft's C runtime into Windows builds
  (`+crt-static`), so the installed app needs no Visual C++ Redistributable.
- `installer/local-deploy.ps1`: makes the setup, for `just installer` and,
  with `-Open`, `just local-deploy`, in Windows PowerShell 5.1, the one every
  Windows has, so it's ASCII: 5.1 reads a UTF-8 file without a byte order
  mark in the ANSI code page. It finds `ISCC.exe` through `ISCC`, the PATH,
  Inno Setup's key under Installed apps, for the user or everyone, or Program
  Files, and passes the commit (`-Build`) as `--define=AppBuild=`, a commit's
  hex hash alone, with `-dirty` or not, or it stops. It stops too where
  LaMa's model isn't in `models` as `models.ps1 -Check` finds it. With
  `-Open`, it stops first if the installed imangoe is open, found by its exe's
  path under the setup's key (`InstallLocation`), so `just dev` and `just
  release` don't count; makes the setup uncompressed (`--no-compression`);
  opens it with its log in `target\installer\imangoe-setup.log`; waits for it
  alone (`WaitForExit`: `Start-Process -Wait` would wait for the app its last
  page launches too); and says how it went by its exit code, 2 and 5 being a
  cancel, which ends the script with 0, as just reports anything else as a
  failed recipe. It sets no `$ErrorActionPreference = 'Stop'`: run with its output
  redirected, as from WSL, 5.1 takes each line a program writes to stderr for
  an error.
- `installer/models.ps1`: `just models`, in Windows PowerShell 5.1 and ASCII
  as `local-deploy.ps1` is. It downloads LaMa's model, `lama_fp16.onnx`
  (106 MB), from ipsilondev/lama-onnx on Hugging Face at a revision of its
  own, to a `.part` file beside it, checks its SHA-256, and only then moves
  it into `models` at the repository's root, which git ignores; one there
  already, with that SHA-256, is kept. With `-Check` it downloads nothing
  and says what's wrong with the one there, as `local-deploy.ps1` runs it.
- `installer/lama-license.txt`: LaMa's licence, as its repository has it
  (Apache-2.0, Copyright 2021 Samsung Research, which has no NOTICE file),
  under a header naming where the file shipped comes from: LaMa's big-lama,
  Carve's ONNX export and ipsilondev's fp16 weights at their revision.
- `docs/plans/`: finished plans, one file each, named after its title, as
  each stood once its last step was done: its decisions, the facts it relied
  on and what each step did. A plan in progress lives in OpenChamber's
  Project knowledge, outside the repository, and moves here with its last
  step. Where the work differs from its plan, this file and the README say
  what was built.

Nothing UI-specific goes into `core`. Replacing the UI framework should only
mean rewriting `crates/app`.

## UI: GPUI through GPUI Kit

- Depend on `gpui-kit` alone. It pins its own GPUI build and re-exports it;
  adding `gpui` directly brings in a second, incompatible copy.
- Pin exact versions (`gpui-kit = "=0.11.0"` in the root `Cargo.toml`) and
  upgrade in a change of its own.
- These APIs change between releases and likely differ from what you
  remember. Before using one, check it in the pinned source (`cargo fetch`,
  then look under `~/.cargo/registry/src/`) or the docs for that exact version
  (gpui-kit.com, docs.rs). Don't guess signatures.
- Use GPUI Kit's components (virtual list, tree, menus, dialogs) before
  writing your own.
- Keep the UI thread free. Folder scans, decoding, thumbnails and file
  operations run in the background; the UI only receives results.
- Icons: `gpui_kit::assets::Assets` is the default bundle of about 100
  Lucide icons, listed in `default-icons.txt` of the pinned
  `gpui-kit-assets`. The app registers `AppAssets` from `assets.rs`, which
  adds the icons in its `icon_assets!` list; add any other icon there. Use
  `gpui_kit::assets::IconName` for the full Lucide catalog.
- The app's own icon is the executable's icon resource 1, which GPUI loads
  for its window class as it starts (`load_icon` in `gpui-pre-windows`'
  `platform.rs`, at the system's icon size, `LR_SHARED`): the title bar,
  the taskbar and Alt+Tab take it, and Explorer shows it for the executable.
  Without one, the load fails without a word and Windows draws its generic
  icon. `build.rs` puts `resources/imangoe.ico` there. GPUI's own build adds
  its manifest, resource 1 of another type (`gpui-pre`'s
  `windows-manifest`), so the app adds no manifest. Explorer keeps an
  executable's icon in a cache, so after a change it may show the old one
  until `ie4uinit.exe -show`.
- A release build has an AppUserModelID, `Spoorn.Imangoe` (`APP_ID` in
  `main.rs`), set through GPUI's `App::set_app_identity` before any window
  opens: Windows groups the app's windows on the taskbar by it, pins the app
  by it, and takes a request to pin it only from an app whose ID a Start menu
  entry has. So the installer gives its Start menu shortcut and its file
  types the same ID. A debug build keeps the ID Windows makes up from its
  path: on the taskbar it's an app of its own, apart from the installed one,
  which can't ask to be pinned. A release build run from `target\release`
  shares the installed app's.
- Themes: GPUI Kit keeps a theme for each mode (`Theme::light_theme`,
  `dark_theme`), and `Theme::change` loads the mode's, the mode it's in too.
  A theme given in the same `Theme::update` as a change of mode is taken as
  loaded already, so `apply_theme` gives it in an update of its own first. A
  theme file sets only what it names: the corner radius, the fonts and the
  code colors (`highlight`) stay as the last theme left them, so the app's
  themes are colors alone. A color left out takes a fallback worked out from
  the theme's others, but `background`, `foreground`, `border`,
  `muted.background`, `primary.background`, `secondary.background`, `overlay`
  and the `base.*` colors take the default theme's of the mode. The keys are
  `ThemeConfigColors`' in the pinned `theme/schema.rs`; one it doesn't know,
  as `slider.bar.background` in GPUI Kit's own default theme, and a color it
  can't read, are dropped without a word, which `themes.rs`'s test catches.
  `list.active.background` and `table.active.background` are capped at 20%
  opacity, `selection.background` at 30%. `scrollbar.background` is drawn
  over what scrolls, so it has to be transparent. GPUI Kit's `Button` draws a
  ghost button's text in `secondary.foreground`. Whenever `ThemeRegistry`
  changes, its observer puts its own themes, by name, in `Theme`'s light and
  dark slots and loads the mode's: a theme the app makes up, as One Dark Pro
  in an accent, stays out of the registry.
- The title bar is Windows', which GPUI makes light or dark as Windows is,
  as the window opens and, after a switch, once the app's
  `observe_window_appearance` listeners have run: the browser colors it as
  the theme is (`core::title_bar`) from a task, which runs after that and
  outside any update. GPUI shows the window before the browser is made, so
  it may show Windows' own colors for a moment first.
- `uniform_list` calls its row callback for row 0 to measure the row height,
  besides the rows in view, so that callback can't tell which rows are in
  view. A `UniformListDecoration` gets the drawn range after layout and any
  pending scroll; the thumbnail grid uses one to load thumbnails.
- `scroll_to_item` with `ScrollStrategy::Top` does nothing when the row is
  already partly in view; use `scroll_to_item_strict` to put a row at the
  top. `TableState::scroll_to_row` is the non-strict kind.
- A layout that depends on the pane's width, like the grid's column count,
  learns it from a `canvas` measured while drawing, so it lags one frame
  behind a resize and redraws.
- Pictures: `img(Arc<RenderImage>)`, built from `image::Frame`s of BGRA
  pixels with straight alpha. GPUI keeps a copy on the GPU from the first
  time one is drawn until `drop_image`. The grid frees the copies of
  thumbnails that leave the view, and the store frees what it evicts.
  `App::drop_image(image, None)` misses the window being drawn; during a
  draw, call `Window::drop_image`.
- The pointer's shape: `Window::set_cursor_style(style, &hitbox)`, called
  as a frame paints, gives it the shape while its hitbox is under the
  pointer; of several, the one set last wins, as children paint after their
  parent's own `cursor`, and `set_window_cursor_style` wins over all, as
  while the crop is dragged. The crop tool inserts its hitboxes from its
  canvas's prepaint closure, `HitboxBehavior::Normal`, which takes nothing
  from the elements under them. A div with `occlude()` over a part of the
  window keeps the pointer from what's under it, as the edit panel's and the
  looks strip's are while the crop is chosen.
- Keys: GPUI on Windows reads a key by the character it types without its
  modifiers (`MapVirtualKeyW`), so Ctrl+[ is `ctrl-[` on a US keyboard, as
  Rotate Left binds it.
- Keys: GPUI on Windows turns Shift with a digit into the character it types,
  such as `@`, so a binding like `ctrl-shift-2` never fires. Pick keys
  without Shift and a digit.
- A key bound to an action never reaches `on_key_down` listeners: GPUI runs
  the bindings first, and the key listeners only for keys nothing handled. So
  an action can't tell a held key's repeats (`KeyDownEvent::is_held`) from
  presses; the viewer goes by the time between steps.
- `DataTable`: its own row selection is off (`row_selectable(false)`), which
  also makes it ignore row clicks. `render_tr` paints the browser's selection
  as overlays, so the table's hover color can't hide it, and handles each
  row's clicks, double-clicks included. Its default `render_empty` draws an
  inbox icon, which showed under the browser's notices; the delegate draws
  nothing there. A header sorts from a click on its arrow, not its label.
- The table binds the arrow, Home, End and page keys in the `DataTable` key
  context. The browser binds its own in `Browser > DataTable`, after
  `gpui_kit::init`; at equal depth the later binding wins. The thumbnail
  grid's context is `Browser > ThumbnailGrid`. Whichever view is on keeps the
  keyboard focus, so it is always drawn, with notices on top of it.
- Don't call `TableState::refresh` for new data, since it resets column
  widths. Notify the table instead; it reads `rows_count` on every render.
- The menu bar is GPUI Kit's `AppMenuBar`, fed through
  `GlobalState::set_app_menus` and drawn as a row under the Windows title
  bar. It shows each item's key from the key bindings and dispatches the same
  action the key does. Rebuilding it closes an open menu, so the browser
  rebuilds it only when what's available changes. It can't be opened with
  Alt.
- `AppMenuBar` makes a menu of more than 20 entries scroll, separators and
  submenus counting one each (`PopupMenu::with_menu_items`), no higher than
  half the window and 450 pixels, its scrollbar hidden until it scrolls
  unless Windows always shows scrollbars, and it has no way to set another
  height. So no menu has more, as `every_menu_shows_whole_without_scrolling`
  in `commands.rs` checks: a group goes into a submenu (`in_submenu`), as
  Move by Format and the Edit menu's Mouse and Keys do. A submenu opens as
  the pointer comes onto it, and is drawn enabled whatever its `disabled`
  says.
- Key contexts: the window's root is `Imangoe`, with Settings, Keyboard
  Shortcuts and Exit. Inside it, side by side and never one inside the
  other, are `Browser` and `Viewer`, each with its own keys and action
  handlers, so Backspace goes up a folder in the browser and does nothing in
  the viewer. The menu bar dispatches an item's action from the focus it
  interrupted, and shows the keys bound for that focus: while browsing, the
  greyed-out photo commands show no key, and the other way round.
- A key context can hold several names: the viewer's element is `Viewer
  Editing` while editing, and bindings for `Editing` match it as well as
  those for `Viewer`; with a tool open it's `Viewer Editing Cropping` or
  `Viewer Editing Retouching`. At the same depth the binding added last wins
  (`Keymap::bindings_for_input` sorts by depth, then by place), and the menu
  shows a key only where it isn't shadowed, so Close Photo shows no Esc while
  editing, and Drop Selection takes Esc from Done Editing while a retouch
  tool is open.
- An action handler that calls `cx.propagate()` lets the key go on: to the
  next binding, then to the `on_key_down` listeners, as a focused `Slider`'s,
  which moves it a step. The viewer's stepping does that while editing.
- A `Slider` (GPUI Kit's, over `gpui_base::slider`) takes the keyboard on a
  press. Its thumb stops the press's propagation, so a listener around it
  hears a double-click only in the capture phase (`capture_any_mouse_down`).
  A press on its track sets the value at once and emits `Change`, which is
  delivered after the listeners have run; `Release` comes with the button's
  release, with the value then. `SliderState::set_value` emits nothing.
  `Slider::bg` colors its bar: transparent, it shows what's drawn behind, as
  the edit panel's hue strip, at the track's middle, 9 pixels down. A
  disabled slider is no tab stop and takes no keys, even one that had the
  keyboard, as the edit panel's are while the crop is chosen.
- Tab, which GPUI Kit's root binds for the whole window, goes through every
  tab stop in it, the menu bar's titles too, after the viewer's: a key
  pressed there doesn't reach the viewer, so a test that tabs around gives
  the keyboard back to it (`FocusHandle::focus`) before pressing its keys.
- `overflow_y_scrollbar` (`ScrollableElement`) lays its scrollbar over the
  content's right 16 pixels, taking presses there, once the content
  overflows: pad the content clear of it, as the edit panel does.
- GPUI Kit's `ColorPicker` draws a swatch button that opens a popover of
  swatches, HSLA sliders and a hex field, its `ColorPickerState` emitting
  `ColorPickerEvent::Change` for each: a swatch picked closes it first, as
  Enter in the hex field does (`select_color`, `commit_hex`), the sliders
  keep it open (`update_color`), a change at each move. `set_value` emits
  nothing. `anchor(Anchor::TopRight)` opens it to the left, for a panel at
  the window's right. `ColorSelect` is the same picker drawn as a framed
  field with the hex, as a `Select` is; neither can be turned off.
  `featured_colors` is the popover's first row of swatches, which doesn't
  wrap and holds 11.
- The setting components: `SettingField::render` draws a field of the app's
  own, told by `RenderOptions::is_disabled` whether its `SettingItem` is
  `disabled`, which greys the row out but leaves the field's clicks to it.
  `SettingItem::layout(Axis::Vertical)` puts the title and description above
  the field. The Settings dialog's builder runs on every frame, so what it
  reads of the settings follows them.
- A canvas paints lines and shapes with `PathBuilder` (`stroke` or `fill`,
  `move_to`, `line_to`, `add_polygon`), then `Window::paint_path`, and boxes
  with `quad` and `fill`. A hitbox's `Bounds::contains` leaves out its right
  and bottom edges, so the curve editor's hitbox is a point's reach wider
  than itself, for the points drawn on its edges.
- Dialogs open with `window.open_dialog`. Their builder can run again, so
  create any entities before opening. A dialog binds Enter to its OK handler
  and Esc to Cancel; a checkbox in it toggles on Space, and Enter still runs
  OK. An OK handler that returns true closes the dialog deferred, and the
  keyboard only goes back to what had it 250 ms later, after the exit
  animation, so keys pressed in between are lost. The Delete, name and Photo
  Details dialogs close themselves with `window.close_dialog` in their
  handlers and return false. A
  dialog with an exit animation keeps drawing its content until the
  animation ends, which in a test needs the clock advanced, so a second
  dialog would put each id in the window twice. The Delete dialog has
  `DialogEntrance::None`, which comes and goes at once.
- The dialog layer runs a dialog's builder on every frame, so what the
  builder sets can follow the dialog's state: Move by Format turns off
  `keyboard`, which takes Esc and Enter, and `overlay_closable` while photos
  move, so only its own Cancel stops them.
- Enter in a single-line `Input` emits `InputEvent::PressEnter` and goes on
  to the dialog it's in, whose OK handler runs: Enter in a destination
  starts the move. `InputState::set_value` emits no `InputEvent::Change`, so
  whoever sets it updates what depends on it too.
- The folder picker is `cx.prompt_for_paths(PathPromptOptions { directories:
  true, .. })`. On Windows it can't be told which folder to start in. A test
  answers it with `cx.simulate_path_prompt_response`.
- `RadioGroup` gives its radios their place in it as their ids: a test clicks
  one with `window.within(group_id).click(index)`.
- A `Button` doesn't keep a press from the elements under it. The delete
  button over a cell of the viewer sits in a div that stops the mouse down,
  or the pane would start a drag, or for a second press, zoom.
- `window.push_notification` shows a notification over everything, full
  screen too. Its title and message have no ids for the test helpers, so the
  delete failure's text goes in `.content(..)`, in a `.test_support()`
  element, as the file commands' does (`file-notice`).
- Right-click menus: `.context_menu(builder)` (`ContextMenuExt`) opens a
  `PopupMenu` on a right press in the element, built in a deferred callback,
  so the press's own handlers, on the entries under it, have run by then:
  they apply the right-click rule first. An item with an action dispatches
  it from the menu, which is drawn inside the element, so the views'
  `on_action` handlers get it; an item with an `on_click` runs that instead,
  keeping the action only to show its key, as the viewer's do. The keys
  shown resolve from where the menu's element is, outside the key context of
  the element it wraps: the grid's menu wraps a child of the grid's div, so
  the keys bound in `Browser > ThumbnailGrid` show. The menu keeps whether
  it's open under an id made from the element's, or without one from the
  line of code that made it, which many menus made in a loop would share:
  give each element its own id, as the edit panel does My looks' tiles.
- A menu's builder runs inside an update of the menu, the table's inside one
  of its `TableState` too, and reading an entity being updated panics: the
  viewer reads the browser's availability, which reads the viewer, before it
  updates the viewer to build its menu.
- `DataTable` opens a menu of its own over its rows and stops the press, so a
  menu around the table never opens. It asks its delegate's `context_menu`
  for items only once a press on a row has set `right_clicked_row`, and marks
  that row until a press outside the table. So the browser's wrapper sets it
  to `NO_ROW` in the capture phase, before the rows see the press, and a
  press below them opens the folder's menu; the delegate clears it again
  (`defer_in`), the selection showing which row the menu is for.
- A click listener that calls `cx.stop_propagation()` keeps the click from
  the elements around it: a tile's does, so the grid's own, between the
  tiles, selects nothing. The table's header doesn't, so Details has no such
  click; a right-click below its rows clears the selection.
- Text goes on the clipboard with `cx.write_to_clipboard`, and a test reads
  it back with `cx.read_from_clipboard`. Pictures and files don't: GPUI
  writes neither a DIB nor `CF_HDROP`, and reads files without whether they
  were cut. See `core::clipboard`.
- `cx.observe_window_activation` tells when the window gets the keyboard
  back, or loses it, with `window.is_window_active()` saying which: the
  browser looks at the clipboard's sequence number then.
- Resizable panes: pass a `ResizableState` with `h_resizable(..)
  .with_state(..)`. A panel's `.size()` is only its starting size. The state
  emits `ResizablePanelEvent::Resized` when a drag ends; read the widths from
  `sizes()`. As the group is resized, as with the window, each panel keeps
  its share of it, unless it's `.fixed()`: that one keeps its width, and the
  others share what changed. A fixed panel never shrinks to make room for
  the others; only its `size_range` narrows it. So the folder tree's range
  ends where it leaves the folder `MIN_FOLDER_WIDTH` (`tree_widths`, from
  `Window::viewport_size`: the panes are as wide as the window). Narrowed so,
  the tree is drawn narrower than its size in `sizes()`, which keeps the
  width it had for when there's room again; a drag goes from the widths
  drawn.
- An edge no `ResizablePanelGroup` owns, as the edit panel's, takes
  `resize_handle(id, Axis::Horizontal)` (`gpui_kit::component`): a band 9
  pixels wide straddling its container's left edge, or inside it with
  `.inside(HandleEdge::..)`, that occludes, sets the cursor and tells its
  appearance how far the pointer has gone (`ResizeHandleState`: Idle,
  Hovered, Pressed, Dragging); `with_appearance` draws something of one's
  own, and draws nothing at rest by default. Its `on_drag(payload, ..)`
  starts GPUI's drag, whose view should draw `Empty`; what the drag resizes
  is the caller's, from `Window::on_mouse_event` listeners for the moves and
  the release registered in a `canvas`'s paint closure, as GPUI Kit's own
  dock does. A move with the button up means it was let go outside the
  window. `Window::set_window_cursor_style` in paint keeps the cursor while
  the pointer is off the band. `on_double_click` comes from
  `InteractiveElementExt`, and a tooltip goes on it as on any element.
- An `overflow_x_scroll` element that doesn't scroll up and down takes the
  mouse wheel's turns as scrolls sideways: the looks strip needs nothing of
  its own for the wheel. A `ScrollHandle` it `track_scroll`s has
  `scroll_to_item(index)`, which brings a child into view along either axis,
  and `set_offset`.
- `on_hover` (an element with an id) is called as the pointer comes onto the
  element and goes off it, and when the layout moves under a pointer that
  stays still. Going from one element to the next, the two calls come in
  either order within the move: the looks strip waits (`App::defer`) before
  taking the pointer as off them all. `Context::defer` takes
  `FnOnce(&mut App)`: update the entity through `cx.weak_entity()` there.
- `AccordionItem::title` takes any element. A left click anywhere in the
  item's header toggles it; a button inside the header calls
  `cx.stop_propagation()` in its click, which also keeps the click from the
  `Accordion`'s `on_toggle_click`. That runs for any click in the accordion,
  its content's included, with the items open after it, so look for one
  that changed; `Window::modifiers` says whether Alt was held. An item opens
  with a spring: a test steps the clock a frame at a time before it looks at
  what an item opened shows (`let_motion_rest`). Closing removes what the
  panel draws only when `.when(open, ..)` adds it.
- `on_click` is for the primary button alone; a right click is `on_aux_click`
  and leaves a header or a tile as it is. A `Button` doesn't stop a click
  from going on to the elements around it.
- `cx.spawn` from a render runs after the frame is drawn. The Details table
  uses this to read the details of every row a frame asked for in one
  background batch.
- Timers: `cx.background_executor().timer(duration)`. In tests a timer only
  fires when the test advances the clock, so delayed notices and the drive
  check stay idle there.
- The viewer draws its picture with `Window::paint_image(image_bounds,
  image_bounds, ..)` from a `canvas` in a div with `overflow_hidden`, whose
  content mask hides what's outside the pane. Given the pane as its first
  argument instead, `paint_image` cuts the visible part out of the texture at
  whole texels, so a zoomed-in picture moves a photo pixel at a time: 16
  screen pixels at 1600%. GPUI rounds each edge of a picture to a screen
  pixel, so the viewer puts its corner on a whole one (`placed`): half a
  pixel off, a picture drawn at its own size would be stretched by a pixel.
  The canvas measures the pane in the same frame, so the picture follows a
  resize at once. Side by side, each picture is painted inside its cell's
  content mask (`Window::with_content_mask`), within the pane's. The first
  frame that draws a picture copies it to the GPU on the UI thread, 25 to
  45 ms for a full-size a6700 picture. The viewer notes the pictures each
  frame draws and drops from the GPU those the last frame drew that this one
  doesn't, so only the pictures on screen have a GPU copy.
- GPUI samples pictures bilinearly without mipmaps (`MIN_MAG_MIP_LINEAR`
  with one level): enlarged, a picture is smooth rather than blocky, and
  drawn at less than half its size it aliases.
- A drag follows the pointer outside the element it started on through
  `Window::on_mouse_event`, registered in a `canvas`'s paint closure every
  frame. A div's own `on_mouse_move` only fires while it's hovered.
- `.hover(..)` only follows the pointer on an element with an `.id(..)`:
  GPUI redraws for a change of hover from state it keeps for each element
  with an id. Without one, the hover color stays where the last frame drew
  it until something else redraws the view. A test's `window.hover` draws
  the window again after moving the pointer, which hides this, so the
  thumbnail grid's test sends the `MouseMoveEvent` itself and checks that
  the grid asked to be drawn.
- Input events: the mouse wheel arrives as `ScrollEvent` with
  `ScrollDelta::Lines`, a precision touchpad's two-finger scroll with
  `ScrollDelta::Pixels`, and a pinch as `PinchEvent` (`on_pinch`). A notch
  is as many lines as Windows' wheel setting says, three by default
  (`LINES_PER_NOTCH`); set to scroll a screen at a time, it's billions. With
  Ctrl or Shift held the wheel comes the same way, its `modifiers` set; with
  Shift, its lines are in `x`. `on_scroll_wheel` is the deprecated name of
  `on_scroll`. On Windows the `=`/`+` key reads as `=`, or `+` with Shift;
  the numeric keypad's as `+` and `-`. The mouse's back and forward buttons
  arrive as `MouseButton::Navigate(NavigationDirection::Back)` and
  `Forward`.
- Taking the wheel from a list, as the thumbnail grid does with Ctrl held:
  `on_scroll` listeners run as the event bubbles up, the innermost first, so
  the list has scrolled by the time a listener around it hears the event,
  and no scroll listener stops it. Listen from a `canvas` the size of the
  list instead, through `Window::on_mouse_event` in its paint closure, in
  `DispatchPhase::Capture`, which runs before any bubbling, and call
  `cx.stop_propagation()`. The canvas inserts a hitbox of its own in its
  prepaint closure (`Window::insert_hitbox`, `HitboxBehavior::Normal`),
  which counts even drawn behind the list, as the grid draws it: the
  pointer is over the list while `should_handle_scroll` says so, which an
  open dialog's layer, in front with `occlude`, turns off. Not
  `is_hovered`, which is false after a key press until the mouse moves.
- Full screen: `Window::toggle_fullscreen` and `is_fullscreen`. On Windows
  the toggle happens a moment later, on the executor: the window is restyled
  to cover its monitor, without being activated. So read `is_fullscreen` while
  drawing. Test windows toggle at once.
- A plain div is only found by the test helpers (`find`, `click`) once
  marked `.test_support()`; buttons are found by their ids. `find` panics
  when an id is in the window more than once, as each cell side by side has
  its own `notice`: scope it with `window.within(("viewer-cell", n))`.
- Test windows have a display scale of 2.0, so a test's 1000x700 window is
  2000x1400 screen pixels.
- A test resizes its window with `cx.simulate_window_resize`. A test window
  is drawn whenever it's marked changed, once the effects of the update that
  marked it are done, and drawn again for a notify raised while it's drawn
  (`App::flush_effects`). So a resize's first frame, and the one the
  resizable panes settle in, are drawn before the test can look: it sees the
  resize settled.
- Drag and drop on Windows: GPUI's own drop target (`gpui-pre-windows`'
  `window.rs`) answers every drag with `DROPEFFECT_COPY`, ignores the keys
  and can't refuse one, and GPUI drags nothing out of a window on Windows
  (`external_drag_payload` works only on Wayland). So the app puts its own
  drop target on the window (`core::dragdrop`), and GPUI removes it with the
  window (`RevokeDragDrop` on close). Its `FileDropEvent`s are still the way
  to tell GPUI of a drag: `Entered` sets an `ExternalPaths` drag, which turns
  hover styles off, `Pending` moves the pointer, and `Exited` ends it. Never
  `Submit`, which calls `cx.activate(true)` and brings the window to the
  front, as Explorer's drops don't.
- Calling into GPUI from outside its handlers, as a drop target does: an
  `AsyncWindowContext::update` returns an error, rather than panicking, if
  the app is borrowed already, as it is inside a handler. GPUI's own input
  callback is that call with `Window::dispatch_event`. A modal loop, as
  `DoDragDrop`'s, run inside a handler would have GPUI's messages come in
  while it's borrowed: run it from a message of a window of its own.
- GPUI's `on_drag` starts after 2 pixels, and its constructor runs inside the
  mouse move's dispatch: anything that takes the mouse waits for a posted
  message. GPUI fires a click on any release that follows a pending press,
  even while it drags, and a right press doesn't replace a left one, so a
  press that became a drag Windows took would make the next right-click a
  click. A release outside every element (`MouseUpEvent` far off the window,
  dispatched once the handler has returned, through `Window::defer`) has GPUI
  forget its pending presses without a click.
- `Hitbox::is_hovered_at(position, window)` hit-tests the frame last drawn at
  any point, whatever the last input was, as an element in front with
  `occlude` allows; the drop zones go by it. `Window::on_next_frame`'s
  callbacks run before the next frame is drawn, not after.
- `Window::window_handle` is GPUI's own (`AnyWindowHandle`), and shadows
  `raw_window_handle::HasWindowHandle::window_handle`, which gives the HWND:
  call the trait's by its path.

## Browsing and viewing

- Themes: Settings' Theme is Same as Windows (the default), Light or Dark,
  and its Dark theme the colors while it's dark: One Dark Pro (the default),
  Atom's blue-grey with blue for what's selected, or Black, GPUI Kit's own,
  near black with white buttons. Either applies at once, and the title bar
  follows: on Windows 11 in the theme's colors, on Windows 10 light or dark.
  The viewer shows photos on the theme's background, and on black full
  screen. Accent sets One Dark Pro's color of what's selected, buttons,
  sliders, checkboxes, progress bars, focus rings and the text cursor: a
  click on one of 16 swatches, One Dark's colors (blue, purple, red, orange,
  yellow, green, cyan) and lavenders, pinks and salmons, or any color in the
  color picker beside them, its sliders followed as they move, Enter in its
  hex field taking a color typed. A button's text is light or dark,
  whichever reads better on it. Greyed out while Black is the dark theme,
  which keeps its white.
- Browser: folder tree, path bar, and the folder as a virtualized thumbnail
  grid or a Details table, switched with Ctrl+1 and Ctrl+2, the View menu or
  the toolbar. Thumbnails mode is the default; a toolbar slider sets the
  thumbnail size, as Ctrl and the wheel do, and the View menu the tiles'
  shape. Both modes show the same entries and selection, and switching keeps
  the same ones in view. The tree's roots are the drives, including
  removable ones such as the camera's SD card. Under each folder it lists
  its folders, then every file, photos with a picture icon, each by name;
  hidden ones only with the hidden files setting. A folder always has an
  arrow, which expands or collapses it without opening it; expanded with
  nothing in it, it shows nothing under it. Sort by name, date, size or
  type; multi-select with mouse and keyboard. The browser opens with the
  view, sort order, thumbnail size and shape and tree width it was left
  with. The tree keeps its width as the window is resized, as Explorer's
  does: maximized or restored, the window's width changes the folder's alone.
  A window too narrow for the tree beside 100 pixels of the folder narrows
  the tree, which is as wide as before once there's room again.
- Command line: a photo, folder or drive named after `imangoe.exe`, as
  Explorer's Open with gives one, or typed in a terminal, from the folder
  it's typed in, opens as the app starts: a folder or drive in the browser,
  and a photo in the viewer, with its folder behind it and selected there.
  The photo's name may be in any case, and of several, the first opens. What
  it can't open, a file that isn't a photo or a path with nothing there or no
  drive, leaves the app opening where it would have with nothing named, and
  a notification says why, as `Couldn't open notes.txt: It isn't an ARW,
  HEIF, JPEG or PNG photo` or `Couldn't open DSC00001.ARW: E:\ isn't there`.
  A path it can't look at, as on a card in a reader that isn't ready, is
  opened all the same, so the browser says why it can't list it, with Try
  again.
- Pin to Taskbar: Help > Pin to Taskbar, in the browser and the viewer, has
  Windows ask the user whether to pin the app, and a notification says how it
  went: `Pinned imangoe to the taskbar`, `imangoe wasn't pinned to the
  taskbar` when the user says no, or why Windows couldn't ask. It's greyed
  out where Windows takes no request: on a build of Windows before 26100.7705
  and 26200.7705, for an app run from where no installer put it, as `just
  dev`, which has no Start menu entry, and while the taskbar takes no pins.
  It's greyed out too once the app is pinned, and while Windows asks, as it
  takes one request at a time. The browser asks the taskbar at start, once a
  request is answered, and as the window comes back to the front
  (`taskbar_may_have_changed`, in `browser/taskbar.rs`), as the user may
  have pinned or unpinned the app on the taskbar meanwhile. The installer's
  last page has a tick for the same, Pin imangoe to the taskbar, ticked for a
  first install: the app, launched then or the next time, asks Windows by
  itself, once its window is in front and Windows takes the request
  (`pin_as_installer_asked`). Windows may take none for a few seconds, until
  it knows of the Start menu entry just made, so the app looks every 2
  seconds (`PIN_LOOK_EVERY`), 15 times (`PIN_LOOKS`) with its window in
  front, then says it couldn't ask and how to pin it by hand; with the user
  away, it waits for the window to come back to the front, as a request needs
  it there anyway. Pinned already, it doesn't ask, and any
  request, as through the Help menu, does for the tick.
- Tree clicks: a click on a row highlights it, and if the open folder shows
  its entry, as a photo or folder in it, selects that alone there too and
  scrolls to it; it opens and expands nothing. The keyboard goes to the
  folder either way. A double-click opens: a drive or folder opens in the
  browser and expands, staying expanded if it was; a photo opens in the
  viewer, its folder first if another is open, a step in the history, and
  once that's listed if it's being listed; another file opens in the app
  Windows has for its kind, as a double-click in Explorer does, once a dialog
  has asked: "Open edit.psd in Adobe Photoshop?", or for a program, "setup.exe
  is a program. Opening it runs it.", or for a kind with no app, "Windows
  will ask which app to open notes.xyz with." Enter or Open opens it, Esc or
  Cancel doesn't. The tree takes no keys.
- Tree highlight: it follows the entry selected in the open folder, the
  focused one of several, wherever the tree shows it, scrolling it into view,
  in either view and as the viewer steps. Where the tree doesn't show it, as
  in a collapsed folder, or with nothing selected, the open folder is
  highlighted. A row clicked that the folder doesn't show, such as a
  `.psd`, keeps the highlight until the folder or what's selected in it
  changes.
- Tree listings: a folder is listed when it's first expanded, and listed
  again whenever the browser lists it as the open folder, as on F5, opening
  it, or after a paste into it, and after a rename in it or a move or copy
  into it. Deleted photos, and those moved away, leave it at once. Files
  added or removed outside the app show once their folder is listed again
  (`TODO.md`).
- Drives are checked every 2 seconds, asking only the removable ones, so a
  card put in or taken out shows up in the tree. When it's the open folder's
  drive, the folder is listed again: a card taken out shows the error.
- Details columns: Name, Type, Size and Date modified, which sort, then
  Dimensions and Date taken, which are read from each image's header in the
  background for the rows drawn. They fill in after the listing and don't
  sort. The date taken is EXIF `DateTimeOriginal`, the camera's clock, shown
  as written, with no time zone.
- Notices: "Loading…" shows once a folder has taken 300 ms to list, so a
  quick one doesn't flash it. A folder that can't be opened shows the reason
  and a Try again button, which refreshes as F5 does.
- Thumbnail tiles: a placeholder while loading, a broken-image icon with the
  reason in a tooltip for a file that can't be shown, and a folder icon for
  folders. The status bar counts the thumbnails left to make. F5 retries the
  files that failed.
- Tile shape: a tile fits its thumbnail into a space as wide as the
  thumbnail size, shrunk to fit but never enlarged, and at the bottom of the
  space, so its name is right under it. The space is 3:2 by default (View >
  3:2 Thumbnails), the camera's shape, which its landscapes fill and its
  portraits are as high as: two thirds of the size high, to the nearest
  pixel. View > Square Thumbnails makes it square, as in Explorer: a
  portrait is as large as a landscape, which has room above it. Switching
  keeps the same entries in view; Details greys both items out.
- Tile size: the toolbar's slider sets it, from 96 to 320 pixels in steps
  of 8. Over the grid, the mouse wheel turned with Ctrl held makes the tiles
  larger a notch up and smaller a notch down, by two steps of the slider, so
  14 notches go from one end to the other; the slider follows. While Ctrl is
  held the grid never scrolls, at either end too. A touchpad's two-finger
  scroll with Ctrl does the same, the three lines it would have scrolled
  making a notch. The same entries stay in view. The size is kept once the
  wheel has stopped for 500 ms, or as the window closes. In Details, and in
  the viewer, which zooms with the wheel, Ctrl changes nothing.
- Sorting keeps folders first in either direction. Names compare naturally
  (`DSC2` before `DSC10`) and ignore case. View > Sort by sorts by the same
  four, either way, as a click on a header's arrow does, in either mode.
- Selection works as in Explorer. Ctrl+click toggles an entry and
  Shift+click selects a range from the anchor. The arrows, Page Up and Down,
  Home and End move it, extending it with Shift, and Ctrl+A selects all. In
  the grid, Left and Right go to the entry before and after, and Up and Down
  stay in the column; Down onto a shorter last row goes to its last entry. It
  is kept by path, so it survives re-sorting and refreshing. A click between
  the tiles selects nothing.
- Right-click menus: on an entry, it's selected alone unless it's selected
  already, and the menu is for the selection: Open, Cut, Copy, Copy as JPEG,
  Copy Path, Rename…, Move to…, Copy to…, Move by Format…, Delete…, Show in
  Explorer, Properties, Photo Details…. Between the tiles or below the rows,
  nothing is selected, and the menu is for the folder: Thumbnails, Details,
  Select All, Refresh, Paste, New Folder…, Move All Photos by Format…,
  Delete All Photos…, Show in Explorer, Properties, Copy Path. Commands that
  can't run are greyed out, with the key each has. The menu can't be opened
  from the keyboard yet (`TODO.md`).
- File commands, in the File and Edit menus too: Copy (Ctrl+C) and Cut
  (Ctrl+X) put the entries selected, folders too, on the clipboard as files,
  as Explorer does, Cut marked to move; those cut show faded, their picture
  or icon, until they're pasted, another copy or cut, or the clipboard
  changes, which the browser looks at when its window gets the keyboard
  back. Paste (Ctrl+V) takes what's on the clipboard, from the app or
  Explorer, into the folder open, through the transfer dialog, at once: files
  of every kind and folders with everything in them, copied, or moved once
  cut, merging with what's there (see Paste and drops). It closes when all
  went well, and says so, as `Pasted 3 photos and 1 folder here`; otherwise
  its report stays. A cut pasted back into its own folder does nothing, and
  once a cut is pasted the clipboard is emptied, as Explorer does. One photo
  copied alone goes with its picture, promised and made only once a program
  such as Paint asks for it; several, or a folder, go as files alone. Copying
  an ARW, the notification says that Copy as JPEG is the one for a chat,
  which takes the 30 MB raw as it is and can't show it. Copy as JPEG
  (Ctrl+Shift+C) puts a JPEG of each photo selected on the clipboard as
  files, for sharing, at quality 95: one made of a HIF; for an ARW, the one
  made of the HIF of its shot when that's beside it, which holds far more of
  the camera's picture, and otherwise the camera's own JPEG; a JPEG or PNG as
  it is. The formats of a shot share one JPEG, which goes once. It's a job,
  and a notification names any that couldn't be made, says when an ARW's JPEG
  was made of its HIF that wasn't copied too, as `Copied DSC00273.JPG: made
  from its HIF, ready to paste`, and warns when its HIF couldn't be read.
  Copy Path (Alt+Shift+C) puts each path selected in quotes on a line, or
  the folder's. Rename… (F2) asks for a name, keeping the extension, and
  renames the other formats of the shot with it unless they're unticked; a
  name the folder shows already, or one Windows doesn't take, is refused
  before anything is renamed. Move to… and Copy to… open the Move by Format
  dialog with one row for all the photos selected, and the folder they last
  went to. Delete… (Del) asks before deleting the photos selected; many are
  summed up, and the folders selected stay. The delete is a job. After a
  delete the entry that took the place of the one focused is selected, so
  Del, Enter, Del culls. Show in Explorer opens Explorer with the selection
  selected, or on the folder; Properties (Alt+Enter) opens Windows' own;
  Photo Details… (Ctrl+I) shows the photo's file, picture and camera
  details. New Folder… (Ctrl+Shift+N) asks for a name and selects the folder
  made. Delete All Photos… asks before deleting every photo the folder
  lists. The keys work in either view of the folder and in the viewer, not
  in the folder tree or the path bar. What became of a command shows in a
  notification.
- Paste and drops: a paste, or files dropped on the window, move into a
  folder, or are copied there, as Explorer does: files of every kind, and
  folders with all that's in them. It merges and never replaces: the same
  file there already, by its size and a modified time two seconds apart at
  most, stays as it is, and so does the original, moved or not; a different
  file of the name stays, and the new one takes a number, as
  `DSC00001 (2).ARW`, unless a numbered one is the same; a folder of the
  name takes in what the new one holds; a file in the way of a folder gives
  it a number, as `Trip (2)`. A copy into the folder it's in always makes a
  numbered copy, of a folder too. Pasting a card's folder again copies only
  the new photos. A folder moved on the same drive to a name that's free
  moves in one rename, all or nothing, as when a file in it is open;
  otherwise its folders are made, its files moved or copied one by one, and
  the folders a move emptied removed, those with something left staying,
  named in the report, as are those whose folder where they went couldn't be
  made. Links and junctions, and whole drives, are left out
  and named; what's moved into the folder it's in already is skipped. The
  dialog counts the files first ("Counting files…"), which Cancel stops too,
  then shows its progress by bytes, with Cancel between files, or at once
  during a copy; the report
  says what went, what was there already and what took a number, and what
  didn't go as asked. If the open folder, or one above it, moved, the browser
  goes with it.
- Drag and drop: a press on a tile or row that moves drags out the selection,
  folders too, or the entry pressed alone, selected first, if it isn't
  selected. The pointer carries the thumbnail of the photo pressed on, if
  the grid has it, with the number of items in a blue badge for several;
  without one, Windows draws its own. Nothing drags out while a job runs,
  and a notification says it waits. The program it's dropped on decides:
  Explorer moves on the same drive and copies to another, the keys choosing.
  The app removes nothing for a drag: a program that copies and asks for the
  originals to go is told no, and a notification says they stayed. Once the
  drop is done, in the background too for Explorer, the folder is listed
  again. Files dragged over the window, from Explorer, another program or
  the app itself, go where they're dropped: a folder's tile or row, a drive
  or folder in the tree, highlighted while the drag is over it, or anywhere
  else in the folder's pane, into the open folder once it's listed. A file
  in the tree, the toolbars, the status bar, the viewer and a dialog take
  nothing, and nothing is taken while a job runs. With no keys files on the
  folder's drive move and others are copied; Ctrl copies and Shift moves;
  Alt and Ctrl+Shift, which make shortcuts in Explorer, do nothing. The
  pointer says it, as `Move to Selects`, or `A folder can't go into itself`.
  A drag within 28 pixels of the top or bottom of the grid, the table or the
  tree scrolls it, faster nearer the edge, and one that stays a second over a
  collapsed folder in the tree expands it. A drop runs as a paste does.
- Jobs: Copy as JPEG, Delete, and edit mode's Save as JPEG and Copy run in
  the background, one job at a time and a photo at a time, as `Saving DSC00273
  edit.jpg`. The status bar shows the job in place of the folder's
  counts, as `Making JPEGs: 3 of 12 · DSC00274.HIF` or `Deleting: 1 of 150 ·
  DSC00001.ARW`, with a progress bar and Cancel, and the viewer's in place of
  the names; full screen has no bars, so a job started there only shows its
  notification at the end. Cancel stops once the photo being worked on is
  done, reading "Cancelling…" until then. Cancelled, Copy as JPEG puts
  nothing on the clipboard, and the JPEGs made stay in the temp folder until
  they're a day old; a delete says how many went, and offers none Windows
  wouldn't recycle for deleting for good. Meanwhile Cut, Copy, Copy as JPEG,
  Paste, Copy Path, Rename…, the moves and copies, Move by Format, Delete…,
  New Folder…, Undo and Redo are greyed out, their keys too, and nothing
  drags out; browsing, selecting and viewing photos go on.
- Undo and Redo: Undo (Ctrl+Z) takes back the last action of the commands
  that change files, and Redo (Ctrl+Y or Ctrl+Shift+Z) does it again: Rename…,
  New Folder…, Delete… to the Recycle Bin, Move by Format, Move to…, Copy
  to…, a paste, a drop and Save as JPEG, the last 100, in whichever folder
  they were done; while editing, they're the edit's own instead.
  The Edit menu names it, as `Undo Move`, and the folder's right-click menu
  has both, after Paste; the keys work in either view of the folder and in
  the viewer, not in the tree or the path bar. A photo deleted comes back
  from the Recycle Bin, one moved goes back under its old name, a folder the
  action made goes once it's empty again, one a move emptied and removed
  comes back, a folder moved whole moves back whole, and a copy, or a JPEG
  Save as JPEG made, goes to the Recycle Bin, as `Removed DSC00273 edit.jpg`.
  It runs as a job, `Undoing Move: 3 of 12 · DSC00274.HIF`, the
  last change first; Cancel leaves what it hadn't got to for the next Ctrl+Z.
  Nothing is undone over anything: a name taken now, a copy, or a photo moved
  or renamed, changed since (by its size and modified time) or another file
  in its place, a folder with something in it, or a photo no longer in the
  Recycle Bin stays as it is, is named in the notification
  with why, and leaves the history, so it never holds back older actions;
  the rest goes. The browser stays in its folder: what came back there is
  selected, what went leaves it, and the notification says where, as `Moved
  12 photos back: to E:\DCIM\100MSDCF`; the open folder moves with a folder
  moved back, and if it went, as a new folder undone, the browser goes up. In
  the viewer, a photo that came back shows, so Del then Ctrl+Z brings back
  the one just deleted. On a drive without a Recycle Bin, as a card, undoing
  a copy asks first, with the Delete dialog, all or none, then deletes the
  copies for good, or with Cancel keeps it to undo; copies Windows won't
  recycle on a drive with one are asked about the same way, wherever their
  originals are. Only copies whose originals are where they were, as they
  were, are deleted for good, and never one its original's name leads to, as
  through a link: one whose original has gone or changed is the last of it,
  so it stays, the dialog says how many do, and the notification names them.
  Undoing a Save as JPEG there deletes the JPEG for good the same way, saying
  the photo stays, and says it's removed. A folder made for copies or JPEGs
  deleted for good goes with them, and Redo doesn't make it again empty.
  With a drive the action is on gone,
  as a card taken out, nothing runs and the notification asks for it back, as
  `Undo Move needs E:\`; with another card or drive in its place, told by
  its serial number, it asks for the one the files were on, as `Undo Move
  needs the card or drive that was E:\`. It looks again as the job starts,
  and, deleting copies for good, before each change, so a card changed while
  the dialog asked stops it, what's left kept for when the card's back. A
  photo deleted again by Redo goes only as it was put back: another file
  that has its name since stays. A new
  action, or a delete for
  good, ends what can be redone. Cut, Copy, Copy as JPEG and Copy Path change
  no files and aren't in the history, nor is a drag out, which the program
  dropped on does. The history lasts until the app closes.
- Enter or a double-click opens the focused folder, or photo. Backspace or
  Alt+Up goes up, Alt+Left and Alt+Right go back and forward, and F5
  refreshes. Going up or back to a parent selects the folder the user came
  from.
- Listings leave out names starting with a dot, which includes the `._` files
  macOS writes on camera cards, and on Windows anything with the hidden or
  system attribute. The "Show hidden files and folders" setting brings back
  the dot names and hidden entries; system ones such as `$Recycle.Bin` stay
  out, as in Explorer. Links and junctions show as what they point to.
- The menus list every command with its key. The keys that move the
  selection are only described there, in the Edit menu's Mouse and Keys
  submenu and the Keyboard Shortcuts dialog, rather than listed one by one.
  Every menu shows whole, with no scrolling: none has more than 20 entries.
- Viewer: a photo opens in place of the browser, under the same menu bar,
  with a toolbar (Close, Previous, Next, Delete, Edit Photo, the ways of
  stepping, Photo, Shot and Side by side, and stepping by shot alone, the
  format shown; Zoom Out, the zoom, Zoom In, Fit, 100%, Full Screen) and a
  status bar (name, dimensions, zoom, place such as `2 / 4`, or stepping by
  shot, `2 / 4 shots`). It's fitted to the pane, never
  enlarged past its own size. Left or Page Up and Right or Page Down, and
  the mouse's back and forward buttons, step through the folder's photos in
  the browser's order, skipping folders, and Home and End go to the first
  and last; stepping stops at the ends. Each step selects the photo in the
  browser, so Esc goes back to the folder as it was, with the last photo
  seen selected and in view. Opening and closing without a step keeps the
  selection as it was.
- Full screen: F11, the View menu or the toolbar shows the photo alone on
  black, filling the screen, without the menu bar, toolbar and status bar;
  the keys and the mouse work as before. F11 puts it back in the window, and
  Esc closes the photo and leaves full screen with it.
- Ways of stepping: the toolbar has three buttons in one, Photo, Shot and Side
  by side, the one on filled with the accent, each a click from the others,
  or Tab and Enter or Space; a click on the one on does nothing, and each
  gives the keyboard back to the photo. The View menu has them too, as Step by
  Photo, Step by Shot and Formats Side by Side, the one on checked. All wait
  while editing, which doesn't step. In a window narrower than 860 pixels the
  buttons show their icons alone, so the toolbar fits one 640 wide.
- Formats Side by Side: S, the View menu or the toolbar shows the photo with
  the folder's other photos of the same name, whatever the case of their
  letters, such as `DSC01234.ARW` with `DSC01234.HIF`. Each has a cell of
  its own, in the browser's order, with its file name in a corner, full
  screen too: two side by side, three or four in two rows, five or six in
  three columns, seven in three rows, and the other way round in a pane
  taller than wide. A photo with no other of its name is shown alone, as
  before. The cells show the same part of the shot: the zoom and pan are the
  open photo's, and another photo is drawn in its rectangle, as large as it
  fits there, so only the open photo's zoom is exact. Zooming and dragging in
  any cell move them all. Stepping goes from name to name, opening each
  name's photo in the format open, as Step by Shot does (below), and the
  place counts names; the status bar lists the photos
  shown. A photo of the name that can't be shown says why in its cell, and
  if it's the open one, the zoom follows the next photo with a size. A photo
  that joins the name while it's shown, as a JPEG made of it, gets a cell,
  and if the open photo goes, another of its name takes its place. Switching
  keeps the photo, its zoom and the part in view, and the viewer opens the
  way it was left. S again, or Photo or Shot in the toolbar, shows the photo
  alone: S goes back to how it stepped before, by shot or photo by photo,
  which side by side keeps.
- Step by Shot: Shift+S, the View menu or the toolbar steps from name to name
  as side by side does, with the photo shown alone in the whole pane, and the
  place counts shots, as `1 / 3 shots`. Shift+S goes there from side by side
  too, and from it back to photo by photo, as Step by Photo does. A step opens
  the next name's photo in the format open: a HIF after a HIF, or for a name
  without one, its first photo, and a HIF again after that, as the format is
  that of the photo opened, stepped to photo by photo, made the one open from
  a cell side by side, or switched to. Meanwhile the photo has its file name
  in the pane's top left, full screen too, and while the last picture stays
  on screen through a step, that picture's name, and none while editing.
  The toolbar names the format shown by its extension, as `HIF`, and for a
  name with no photo in the format kept, says so beside it, as `no HIF`: its
  menu lists the name's photos, the one shown checked, greyed out for a name
  of one photo. One picked, or Down (Next Format) and Up (Previous Format),
  which go round them in the browser's order, shows in the photo's place,
  selected in the browser, and steps open its format from then on. At Fit,
  it was made ahead and shows at once; zoomed in, it's drawn where the photo
  was, as large as it fits there, with the same point of the shot in the
  middle, and the photo stays on screen until the new one has the picture
  the zoom needs, its full picture, or below 50% that shrunk to the zoom, to
  compare the two. A run of switches draws each format in the same
  rectangle, until the zoom or the pan changes, so formats of other shapes
  come back as they were, and a switch again before the last one's size is
  read keeps it too. The Go
  menu has Previous Format and Next Format after Last Photo, greyed out but
  stepping by shot alone with other formats, not editing; Up and Down
  otherwise go on, as to a slider while editing. Stepping by shot, alone or
  side by side, the Go menu's and the toolbar's Previous and Next say Shot,
  as `Next Shot`. Delete…, Move to…, Copy to…, Copy Path and Show in Explorer
  take every photo of the name, shown or not, as side by side; Copy, Copy as
  JPEG, Properties and Photo Details… the photo shown. A format kept in the
  Delete dialog takes the place of the one deleted, the last picture staying
  on screen until it has one. The viewer opens the way it was left.
- Edit mode: E, Edit > Edit Photo, the toolbar or the right-click menu opens
  the edit panel to the right of the photo, which shows alone and in the
  window, and the looks strip under the photo: Edit leaves full screen, and
  side by side comes back once editing ends, though the setting stays as it
  was. The strip has the groups of looks as buttons, then a row of tiles,
  None, Previous (the last edit left this session, whole) and the group's
  looks, each a thumbnail of the photo with that look alone and its words in
  a tooltip, the user's own in the last group, My looks (below). The row
  scrolls sideways, with the mouse wheel too. While the pointer rests on a
  tile, the photo shows what it would give, as `Previewing Mono · click to
  apply` says at its top, and the edit stays as it is; a click picks it,
  setting Amount to 100%, from 0 to 150%. L, Edit > Show Looks or the
  strip's arrow folds it to its bar, which names the look picked, giving the
  photo the room; Browse in the panel, or a click on the look's thumbnail
  there, shows it again at that look's group, as it's left for the next time.
  The panel starts with the look picked, its name, group and Amount. Then
  Light (Exposure −3 to +3, Contrast, Highlights, Shadows, Fade) and Color
  (Temperature, Tint, Vibrance, Saturation), which apply on top of the look,
  so switching looks keeps them. The panel's left edge has a grip: dragged,
  it makes the panel 300 to 640 pixels wide, keeping the photo 320, the
  sliders and the curve editor growing with it; a double-click gives it its
  340, and the width is kept for the next time. From 316 wide a slider is on
  one line with its name and value, narrower under them. The photo follows a
  slider as it moves, at Fit through the edit's table, and zoomed in past
  Fit, the sharper picture is graded once the edit has kept still for 150 ms;
  the last graded picture stays on screen meanwhile. A double-click on a
  slider or its name puts it back. Backslash, or the eye in the panel's
  header, shows the original: its own colors, cropped and turned as the edit
  is, at the same zoom, the edit coming back at once; and
  Reset Edit (the arrow beside it) clears everything. Ctrl+Z and Ctrl+Y, and
  the Edit menu's items, as `Undo Exposure`, go through the edit's own steps:
  one per slider let go, per look picked, Previous, Reset or a section's
  reset. While editing,
  stepping is off, the arrow keys move the slider that has the keyboard, and
  the ways of stepping, the format menu, Full Screen, Rename…, Move to…, Copy
  to… and Delete… are greyed out. Save as JPEG… (Ctrl+S, the panel or the
  File menu) asks for
  a name and a folder, Save in: the name `DSC01234 edit` first, numbered
  while the folder has the name taken, and the folder the last save went to,
  beside the photo the first time. The folder is typed, a full path or a
  folder's name or path from the photo's folder, `..` going up, or picked
  with Browse…, Windows' folder picker, which opens where Windows left it.
  The dialog opens at once and looks at the folder in the background, Save
  greyed out until it's done, saying it's looking once that takes 300 ms,
  as on a network drive that's asleep or gone. Under the fields it shows the
  full path of each JPEG, and that a folder isn't there yet, made as it
  saves; or in red why it can't save there: a name taken in that folder or
  one Windows doesn't take, a file in the folder's place or in its way, a
  drive that isn't there, or a path that names no folder, Save greyed out
  meanwhile. Until the name is typed, each folder looked at offers the name
  free there, all selected. A folder in the photo's folder is kept by its
  path from there, so the next photos' save starts in the folder of that
  name in theirs, made as it saves; any other is kept by its full path and
  starts the next save only while it's there, as a card may be taken out,
  else beside the photo. It saves the full-size photo graded, each pixel
  exactly from every bit it has, a HIF's 10 and a 16-bit PNG's 16, rounded
  once, as a JPEG of quality 95, with its EXIF, Orientation 1, without where
  the camera found the subject once the photo is turned or cropped, a JPEG's
  or PNG's colour profile and the photo's modified time, over white where a
  PNG is transparent, never over anything:
  a job, which Undo takes back after editing, the folders it made with it.
  A JPEG saved in the folder open, or a folder made there, joins it; folders
  made for JPEGs none of which were saved are removed again. Only
  once every JPEG is saved does the edit count as saved; one that fails or is
  cancelled leaves it open, still to save. Copy (Ctrl+C, Ctrl+Shift+C or the
  panel's Copy) puts a JPEG of the edit on the clipboard, as Copy as JPEG
  does, `DSC01234 edit.jpg` with its picture promised; with nothing changed,
  they copy the photo as outside edit mode. Esc, E or Done leaves; with an
  edit that changes the photo and isn't saved as it is for each photo it's
  of, as the whole shot edited after a save of one format, a dialog asks first:
  Save as JPEG… (Enter), which leaves once the JPEG is saved, Discard, or Keep
  Editing (Esc). Close Photo asks the same, then closes, once saved. An edit
  isn't kept with its photo: it lasts while edit
  mode is open, and Previous carries the last one to the next photo.
- Edit mode's other sections, closed at first, each staying open or closed
  for the session once clicked: the color mixer (a swatch for each of eight
  bands, red to magenta, and the band picked's Hue, Saturation and Luminance,
  −100 to 100); the palette (Add color, up to three, each a hue from 0 to
  360° on a slider over the colors of the wheel, the first at 30° and the
  others far from those there, with a button to take it away, then Pull, the
  first color starting it at 50, and Mute); color grading (a hue and a
  strength, 0 to 100, for each of shadows, midtones and highlights, under a
  swatch of the tint, and Balance); the gradient map (its colors, two to
  four, evenly spaced from dark to light, as a strip and a color picker each,
  starting from deep blue and cream, Add color before the lightest, Amount,
  0 to 100, and Keep the photo's light); curves (RGB, Red, Green or
  Blue, each a curve of its own over the photo's histogram as edited, luma
  for RGB: a press adds a point there and drags it, a point dragged stays
  between its neighbors and the ends move only up and down, a point dragged
  off the editor or double-clicked goes, and Reset makes the curve straight);
  and effects (the vignette's Amount, −100 to 100, darker corners or lighter,
  and its Size and Feather, 0 to 100 from 50, how far in it reaches and how
  gently it comes in, which shape a look's vignette too; and the grain's
  Amount and Size, 0 to 100, from grains of about a pixel of the photo to
  eight). Grain shows at Fit as the saved JPEG will, shrunk: grains larger
  than a pixel on screen are the full size's own, and smaller ones fainter.
  The settings of a section make one step of the edit's history together, as
  `Undo Color Mixer` or `Undo Vignette`; adding or taking away a color, a
  color picked, and Keep the photo's light are steps of their own. A
  double-click on a hue leaves it. Raising the gradient map's Amount starts
  it from its two colors; a color picked first starts it at 100%.
- A section's header, Light and Color's too, has a dot while its settings
  change the photo; closed, it says what they change under its name, as
  `Exposure +0.40 · Contrast +12`, `● Orange · ● Blue` for the bands moved,
  or `Vignette −20 · Grain 25`. While its settings aren't where they start,
  a round arrow puts them back, the section staying open or closed: a step
  of its own, `Undo Reset Light`. A right-click on the header offers Open
  Only This, Collapse All, Expand All and Reset; Alt with a click opens it
  alone.
- My looks: Save as Look… (the File menu, or the tile at the start of the My
  looks group, after the built-in looks' groups) asks for a name, `My look`
  first, numbered while taken, and keeps the edit as a look of the user's own
  in the
  settings: the look it started from at its Amount, and the panel's settings,
  in turn, so at 100% it does what the edit did. A name a built-in look or
  another of My looks has, by any case, is refused. The group shows My looks
  newest first, each a thumbnail of the photo, picked as a built-in look is,
  at 100% with the sliders kept; a right-click on one offers Rename… and
  Delete…, which asks first and can't be undone. A look renamed or deleted
  changes no edit made with it, nor Previous, nor the edit's history.
- Crop: C, Tools > Crop, the crop button on the rail of tools on the photo's
  left while editing, or Crop in the viewer's right-click menu opens the crop
  tool, from the viewer opening edit mode first. The photo shows whole,
  turned as the edit says, at Fit inside a margin, without the vignette, which
  is measured from the crop, and with what's outside the crop dimmed, its
  border, and a handle at each corner and on each side. A handle dragged moves
  its sides, the opposite ones staying, or with Alt the middle; the crop
  dragged moves, keeping its size; a drag outside it draws a new one, from
  the margin beside the photo too. It keeps the aspect ratio
  picked under the panel's header, Free (the default), Original, 1:1, 5:4,
  7:5, 3:2, 4:3 or 16:9, kept in the settings, or with Shift its own, its
  orientation following the crop's (X or the panel's buttons swap it), a
  corner following the side dragged further, in or out; a photo not cropped
  yet starts at the ratio kept, as large as it can be, in the middle. It's
  never smaller than 24 pixels on screen, stays inside the photo, and comes
  out on whole pixels, a ratio exactly where the photo has room for its
  steps. The panel also turns the photo a quarter either way (Ctrl+[ and
  Ctrl+]) and mirrors it, the crop going with what it covers, and says the
  crop's size in pixels; the status bar says it too, as `4128 × 2752 of 6192
  × 4128`. Meanwhile the rest of the panel and the looks strip are dimmed and
  take no input, their sliders no keys either, zooming, the wheel, Fit to
  Window, 100%, Show Original and Reset Edit wait, and Ctrl+Z takes back what
  the tool did so far. Enter, C, the panel's Done or a double-click inside
  the crop applies it, as one step of the edit's history, `Undo Crop`, `Undo
  Rotate` or `Undo Flip`; Esc or Cancel takes back everything done in it,
  the edit's Undo and Redo as they were too. Leaving edit mode, saving,
  copying and switching to or from the whole shot apply it first, but for a
  save or copy refused while a job runs. Applied, the photo shows cropped and
  turned, its last
  picture staying on screen until one of the new frame is made; the zoom,
  the status bar, the looks' thumbnails and the histogram of Curves go by the
  crop. Rotate and Flip work outside the tool too, a step each, and Reset
  Crop puts the photo back upright and uncropped. Full photo, in the panel
  (`crop-full`) or the Tools menu, uncrops it, keeping how it's turned and
  mirrored: in the tool part of its step, which Cancel takes back, and
  outside it a step of its own, `Undo Full Photo`; an aspect ratio kept that
  the whole photo isn't of, as 16:9 for a 3:2 photo, gives way to Original,
  kept for next time. A crop or a turn alone is
  an edit to save, but no look: Save as Look… waits for colors, and Previous
  carries the colors alone. Editing the whole shot, every format is cropped
  alike, by the same parts of it.
- Retouch tools: Q, B, W and J, the rail's buttons after Crop, or Tools >
  Lasso, Brush, Wand and Heal open the Lasso, the Brush, the Wand and Heal,
  from the viewer opening edit mode first, applying a crop being chosen and
  dropping a selection made with another tool; the tool's key or button again
  closes it. The photo shows as edited, turned and cropped, and unlike with
  the crop, the rest of the panel, the looks strip, zooming and Show Original
  stay in use. Under the panel's header are the tool's name and what it does,
  the brush's Size for the Brush and Heal (1 to 100 from 20, a radius by its
  square up to 10% of the photo's long side, `[` and `]` a step of 15%), the
  Wand's Tolerance (0 to 100 from 20, colors up to 0.5 apart in OKLab at 100)
  and Contiguous (ticked), Fill with, what the tool's Remove fills with, LaMa
  for the Lasso, the Brush and the Wand and the built-in fill for Heal at
  first, kept in the settings tool by tool and on the Settings dialog's
  Editing page too, and Feather (0 to 100 from 10, a σ up to 1% of the
  long side), for the next retouch. Over the photo the pointer is a
  crosshair. A press with the Lasso draws round what to select, a click or a
  lasso less than 4 pixels either way selecting nothing; the Brush paints, its
  circle following the pointer, a click a dot; the Wand selects the pixels like
  the one clicked, those reached from it across their sides, or with
  Contiguous unticked, every one in the photo, from a picture of the photo
  2048 pixels long with the retouches before it, made ahead as the Wand
  opens, a click beside the photo selecting nothing; Heal paints a stroke, or
  with a click a round spot, taken out at once as it's let go. With the Lasso
  and the Wand, what a lasso or a click does with no key held is the tool's
  Selection, New, Add or Subtract, in its settings and kept in the settings
  tool by tool, New at first; Shift adds to the selection and Alt takes away
  from it whatever the Selection, and both make a new one; the Brush always
  adds, and takes away with Alt. With Space held, or with the middle button, a
  drag pans; a
  double-click with the Lasso and nothing selected zooms, as with no tool,
  and the other tools take every click.
- The selection, filled with the accent and its lassos outlined, has a bar
  beside it, under it or over it, inside the pane: Remove (Enter), Blur,
  Pixelate, Adjust and ✕, which make a retouch of it with the Feather, a step
  of the edit's own, as `Undo Remove`, picked in the panel's list, or drop
  it. Remove fills it from the pixels around it, widened a little to take its
  soft edge, by the tool's Fill with. LaMa, an AI model run by rten on the
  CPU, makes out what's behind what's taken out, in about 1.2 s on Windows
  for each square of up to 512 pixels it fills, softer on a large hole, as
  it's enlarged from 512: the area shimmers until its fill lands whole. The
  content-aware fill built in copies from around it, keeping the grain: the
  area shimmers until a fill as sharp as Fit draws lands, then the full
  size's takes its place. Parts of a Remove far enough apart that neither's
  fill would take from the other, as spots selected with Shift, are filled
  each on its own, one after the other, as each would be removed alone, and
  each shows as it lands, the area shimmering until every part shows; up to
  12, the nearest filled together past that. Without LaMa's model, every menu
  says "LaMa (not installed)", Removes fill with the built-in fill, and a
  notification says so, with why, once while the app is open. A Remove a part
  of which covers more than 15% of the photo is made, and a notification says
  it fills better in parts. Blur's Amount, from 40, reaches a σ up to 2% of
  the long side; Pixelate's Size, from 20, makes blocks from 0.5% to 5% of
  it, on a grid from the photo's top left; Adjust is a local adjustment,
  Light & Color of its own, starting where they change nothing, after the
  edit's grades,
  mixed in by its area. Esc lets go of a lasso being drawn, else drops the
  selection and the wand's clicks waiting, else closes the tool, then leaves
  edit mode. Retouches go into layers, which the panel's Layers section lists
  while there are any or a tool is open, the top one first, each as `Layer 1`
  or a name given it, with what it holds, as `2 removes · 1 blur`, an eye
  that hides all its retouches from the photo, their fills and the JPEG,
  keeping them in the edit (`Undo Hide Layer`), a picture of its retouches'
  areas, white, in the photo's frame as the edit shows it, and a menu, from
  its button or a right-click: Rename…, any name, Duplicate, the copy just
  above it, Merge Down, its retouches going into the layer under it after
  that one's, so made as before, while neither is hidden, Select Area, Move
  Up, Move Down, and Delete, its retouches with it. Each retouch goes into
  the active layer, marked, which a click on a layer makes it; the first
  retouch makes Layer 1, and the header's button makes a new layer, empty, on
  top and active (`Undo New Layer`). A retouch made in a hidden layer shows
  it again, in the same step. An empty layer changes nothing, so on its own
  it's no edit to save; a layer stays when its last retouch is deleted. The
  active layer's retouches are listed under it, the newest first, as
  `Remove`, `Blur 40`, `Pixelate 20` or `Adjust`, numbered in the layer from
  1 as their pins are. The layer or the retouch the pointer is on, and the
  retouch picked while a tool is open, show their areas over the photo in
  white. A click on a retouch picks it, or lets it go, and the one picked
  shows its settings under its row, as `2 · Blur`: Change to, a Remove taking
  the tool open's Fill with or LaMa, a Blur's Amount, a Pixelate's Size, a
  Remove's Fill with, which fills it again as a step of its own, `Undo Fill
  with Built-in`, and Fill again, from another seed, for LaMa the next of its
  four ways of being given the hole, or an adjustment's Light & Color, its own
  Feather, each a step once let go, as `Undo Blur Amount` or `Undo Adjust
  Exposure`, Select Area, Duplicate, the copy just after it, and Delete.
  Closed, the section's header says how many layers there are, as `3 layers
  · 1 hidden`; its round arrow deletes them all (`Undo Reset Layers`).
- Retouches are part of the edit, made on the whole photo, upright, before
  it's turned, cropped and graded: they show at any zoom, while the crop is
  chosen too, and in any crop and turn, which never makes them again, and in
  the JPEG saved and the edit's Copy, at full size, a fill not landed yet
  made then. Editing the whole shot, every format has the same areas, each
  filled from its own pixels with the same seed. Show Original hides them,
  and Reset Edit clears them; Previous and Save as Look… leave them out, and
  a look picked or tried keeps them. Leaving edit mode, or deleting a Remove,
  stops its fill, a LaMa fill between the squares it fills, and leaving edit
  mode lets go of LaMa's model, about 220 MB, which the next LaMa fill loads
  again in 0.15 s. The looks' thumbnails don't show them.
- The formats of a shot in edit mode: Edit Photo edits one photo alone, the
  one open, or from a cell's right-click menu, side by side, the one in that
  cell, which becomes the photo open and is selected in the folder; the
  panel's header names it, as `Edit DSC00001.HIF`. Edit Whole Shot
  (Shift+E, Edit menu, right-click menu, or the panel's Whole shot button),
  offered where the folder has other photos of the name, edits every format
  side by side with one edit, side by side on for it even where it was off,
  each cell graded alike; the header says `DSC00001 · ARW, HIF`. The checked
  one of the two leaves edit mode, and the other switches, keeping the edit
  and its history. Save as JPEG… then asks for one name, `DSC00001 edit`, and
  one folder, and saves a JPEG of each format there, named with it, as
  `DSC00001 edit ARW.jpg` and `DSC00001 edit HIF.jpg`, numbered while the
  folder has either taken; the
  other formats are ticked, as in Rename…, and a format that can't be shown
  isn't offered. They're saved one at a time as one job, `Saving JPEGs: 1 of
  2 · DSC00001 edit ARW.jpg`, and one Ctrl+Z takes them all back. Copy copies
  the photo open's edit alone, or from a cell's right-click menu, the edit of
  the photo in that cell. Side by side is as it was once editing ends.
- Delete: Del, File > Delete… or the toolbar's trash button asks before
  deleting the photo shown, or side by side or stepping by shot, the photos
  of its name, listed with a tick each, all ticked; the trash button by a
  cell's name asks about that photo alone. Enter deletes, Esc keeps them, in
  full screen too. On a
  drive with a Recycle Bin they go there. On one without, such as a card in
  a reader or a network drive, the dialog says they'll be deleted
  permanently, and its button reads Delete Permanently. A photo Windows
  won't take into the Recycle Bin, as when it's turned off for the drive,
  stays, and a second dialog offers to delete it permanently. A deleted photo
  leaves the folder without it being listed again: the next photo shows, or
  the previous one past the last, and the viewer closes when no photo is
  left. Side by side or stepping by shot, the name stays with the formats
  kept, and if the open photo went, another of its name takes its place. A
  photo that can't be
  deleted stays, and a notification says why: one another program has open,
  or for good, a read-only one, as photos protected in the camera are.
  Shift+Delete does nothing; in the browser, Delete… deletes the selection.
- Move by Format: File > Move by Format > Selected Photos… (Ctrl+M) moves the
  photos selected, and All Photos… (Ctrl+Shift+M) every photo the folder
  lists; folders selected stay. The dialog has a row for each
  format among them, ARW, HEIF, JPEG and PNG, labelled by their extensions,
  with a tick to leave a format out, the folder it goes to, and Browse… for
  Windows' folder picker. A name alone, or a path that starts with one, is a
  folder in the open one; a full path is that folder. The first time, each
  goes to a folder named after its extension, such as `ARW`; after that,
  where it went last. A folder picked inside the open one is kept as its name
  from there. Under each row is the folder in full, and whether it's new, or
  why it can't be: an empty or partial path, a character Windows doesn't take
  in names, the open folder itself, a file of that name, a drive that isn't
  there; any of these keeps the move from starting. A file of the same name
  is skipped, by default, kept beside it with a number (`DSC00001 (2).ARW`),
  or replaced, going to the Recycle Bin; on a drive without one, such as a
  card, nothing is replaced, and the row says so beforehand. The choice and
  the folders are kept for next time. Move, or Enter, moves the photos in the
  background, a folder at a time, with a progress bar by bytes; meanwhile Esc
  and clicks outside do nothing, and Cancel stops after the photo being
  moved, or at once during a copy to another drive, the photo staying where
  it was. The report says how many moved, where each format went, with Open
  to go there, and what didn't go as asked: skipped, not replaced, copied but
  with the original left (a read-only one), gone from the folder, or not
  moved and why. The folder is listed again: the photos moved leave it, the
  folders made join it and the tree, and those selected that stayed stay
  selected. An ARW and the HIF of its name are moved as any two photos: each
  goes with its format.
- Zoom: from Fit to 1600%. The mouse wheel zooms around the pointer, by a
  quarter a notch, coming to rest on 100% on the way; a touchpad's pinch
  zooms around the pointer too. A double-click switches between Fit and
  100% at its point. Zoom In and Zoom Out (Ctrl+= or +, Ctrl+- or -) step
  through 6.25%, 8.3%, 12.5%, 16.7%, 25%, 33%, 50%, 67%, 100%, 150%, 200%,
  300%, 400%, 600%, 800%, 1200% and 1600% around the pane's middle, Zoom
  Out ending at Fit. Ctrl+0 fits and Ctrl+Alt+0 shows 100%; the View menu
  checks whichever is on. Dragging pans a photo larger than the pane, as
  two fingers on a touchpad do, as far as its edges; an axis that fits
  stays centered. A new photo starts at Fit.
- Viewer pictures: a photo shows first as its quick picture, then as one the
  size it's drawn at, if the quick one is more than 2% short or would be
  drawn at less than half its size. Zoomed in past Fit, the full picture is
  decoded and drawn as it is from 50% up; below 50%, once the zoom has kept
  still for 150 ms, a copy of it shrunk to the zoom is drawn instead, as
  GPUI draws without mipmaps and a picture drawn smaller than half its size
  would shimmer. Until then the sharpest picture that doesn't shimmer
  stands in. Back at Fit, the full picture and its copy go. The last photo
  stays on screen until the next has a picture, or until "Loading…" shows
  after 300 ms. A file that can't be shown says why, and a photo that goes
  from the folder while open, as when its card is taken out, says so;
  stepping goes on either way. After a resize, a new picture is made once
  the size has settled for 150 ms. Only the pictures drawn last have a copy
  on the GPU, and they go when the viewer closes. Side by side, each photo
  gets its pictures this way, all at once, and the last photos stay on
  screen until every cell has a picture or says why it can't.
- Stepping: while a photo shows, the photos before and after it get their
  size and the picture Fit draws made ahead, the one in the direction of
  travel first. They're made one at a time, only while nothing else is
  being made, so a step usually shows the next photo at once. The photo
  stepped away from is kept for a step back, and what's further away is let
  go. A held arrow key passes photos by without decoding them: a step within
  100 ms of the last starts nothing new, though a photo made ahead still
  shows at once, and the photo stepping stops on is decoded once it has
  stopped for 100 ms. Meanwhile the last photo shown stays on screen. Going
  by whether the photo left had shown doesn't work: the previews decode in
  25 to 55 ms, about as fast as a key repeats, so nearly every photo would
  be decoded. A decode that has started runs to the end, its result
  dropped, and holds back the pictures made ahead until it's done. Side by
  side, every photo of the names before and after is made ahead, fitted to a
  cell of the pane split for its name, the one a step opens first; stepping
  by shot, only the photo a step to each of those names opens, and after the
  one ahead, the other formats of the name shown, fitted to the pane, so a
  switch to one at Fit shows it at once. A format switched to is a step of
  its own: switches within 100 ms pass formats by, as steps do.
- Actions apply to the selection in both views, from a context menu and a
  shortcut. Register each in one place, `commands.rs` (label, keys, menus,
  right-click menus, when it can run), so adding one is cheap.
- In the viewer, the file commands' keys act on the photo open (Copy, Copy
  as JPEG, Rename…, Properties, Photo Details…) or on the photos shown, or
  stepping by shot, every photo of the name (the others), and its right-click
  menu has them with Fit to Window, 100%, Formats Side by Side, Full Screen
  and Close Photo: those for the photo open act on the photo under the
  pointer, the others as their keys do. Ctrl+C copies the photo open there,
  with its picture. A photo renamed stays on screen under its new name; one
  moved away goes, as a deleted one does.
- The camera writes RAW+HEIF pairs with the same base name (`DSC01234.ARW`,
  `DSC01234.HIF`). Keep it possible to treat a pair as one item later, by
  `shot_key` in `core`, as the viewer's Formats Side by Side, Step by Shot
  and Rename… do.

## Image pipeline

- Pick the decoder from the file's magic bytes; extensions only decide what
  the browser lists.
- ARW: show the full-size embedded JPEG. Thumbnails use the smallest embedded
  preview that covers the cell and has the full image's shape; Sony's 160x120
  thumbnail is a letterboxed 4:3 and is skipped.
- HEIF: pure Rust, so the app stays one `.exe` without C libraries. Our own
  container reader (`heif.rs`) finds the pictures; `hpvcd` decodes the HEVC.
  It's pinned exactly (`=0.3.6`); upgrade it in a change of its own and rerun
  the real-photo tests, including the ignored one. Before choosing it, its
  output was compared with `oxideav-h265`, another pure-Rust decoder, on a
  4:2:2 sample: identical sample for sample on every picture, with `hpvcd`
  three times faster. `rust_h265` and `rusty_h265` refuse 4:2:2, and the
  `heic` crate is AGPL.
- a6700 HIF is 10-bit HEVC in 4:2:0 or 4:2:2. With HLG Still Image on, it is
  BT.2020 with an HLG curve and needs tone mapping. Not done: HLG files are
  converted as if they were SDR, and as the user doesn't shoot HLG, it isn't
  planned.
- Inside an a6700 HIF (read from a 4:2:2 sample's boxes): the 6192x4128 image
  is a 2x2 grid of 4:2:2 HEVC tiles, about 5 MB, next to a 1616x1080 4:2:2
  preview (160 KB), a 320x212 4:2:0 thumbnail (16 KB) and a 160x120 JPEG.
  The previews are coded padded to whole coding blocks (320x256, 1664x1088)
  and cropped to their declared size. Colour is in the container's `nclx`
  (BT.601 matrix, full range), which overrides the stream's own; without
  either, HEIF's default applies. The YCbCr becomes RGB in `heif/convert.rs`,
  not in `hpvcd`: a 4:2:2 picture's colour sample sits over the first of its
  two pixels, which takes it, and the next takes the mean of the samples
  either side; a 4:2:0 picture's sample rows lie between pixel rows, each
  pixel row taking three quarters of the nearer and a quarter of the farther.
  Every level is rounded once, to 8 bits to show or 16 for an edit saved.
  Thumbnails use the smallest built-in picture that covers them and take the
  main picture's exact shape. For a grid, one thread reads the compressed
  tiles. Decoding uses at most four threads including that one, within the
  CPU and tile-pixel limits; each tile's colours then go straight into the
  picture, made on the cores the tiles decoding beside it leave, seven each
  on 28, where one thread took 40 to 50 ms a tile and copying the tiles into
  place 36 ms more. The thumbnail grid uses one thread per file, colours and
  all, because it already decodes multiple files at once. Each tile gets a decoder
  of one thread (`VideoDecoder::with_threads`), and a picture alone, as a
  preview, one of as many threads as the caller allows: `hpvcd::decode_hevc`
  starts a thread for each CPU for every picture, which on 28 made the
  thumbnail grid's HIF thumbnails three times slower on Windows. The pixels
  are the same whatever the number of threads. A full-size a6700 HIF decodes
  in about 220 ms in 8 bits or 16 in WSL, and 250 ms on Windows, as the
  real-photo test and repeated runs time it: most of that is the slowest
  tile's HEVC, 150 to 200 ms.
- JPEG: `jpeg-decoder`, which can decode at 1/2, 1/4 or 1/8 size, so a
  thumbnail of a 24 MP JPEG needs about 1 MB of pixels instead of 76 MB. Its
  `scale` stops when either axis covers its target, so pass the desired long
  side for both axes. Lossless JPEG has no scaled decode; its samples of
  more than 8 bits come in the machine's byte order, each of as many bits as
  the frame header says (`jpeg::frame_at`), which the decoder doesn't, and
  are scaled to 8 by them. The decoder's `rayon` feature is off, since
  thumbnails already run in parallel.
- PNG, and resizing: the `image` crate.
- JPEGs made: `core::jpeg::encode`, through `jpeg-encoder`, at quality 95
  (`jpeg::QUALITY`), 4:4:4, baseline with one interleaved scan, for Copy as
  JPEG of a HIF, Save as JPEG and the edit's Copy. The thumbnail cache keeps
  its own JPEGs at 90 with `image`'s encoder. An ARW's JPEG for sharing is
  its HIF's when the camera wrote one beside it: the camera's JPEG in an
  a6700 ARW is 3 MB, its brightness steps 4 4 4 8 8 16 20 28 along the first
  row of its quantization table where quality 95's are 2 1 1 2 2 4 5 6, while
  the HIF holds about 5 MB of 10-bit 4:2:2 HEVC. A JPEG made of the HIF comes
  to about 7.6 MB.
- Color: display as 8-bit sRGB, converting from the file's color information
  (ICC profile, HEIF color profile, EXIF color space). The a6700 can also
  record Adobe RGB. Not done yet: thumbnails ignore color profiles. An edit
  saved keeps a JPEG's or PNG's ICC profile, so its colours mean what they
  did; a HEIF's `colr` profile (`prof`) isn't read (`TODO.md`).
- Orientation: apply EXIF orientation to JPEG and ARW (the embedded JPEG is
  stored unrotated). HEIF applies its own `irot` (quarter turns anticlockwise)
  and `imir` (axis 0 swaps top and bottom, as libheif reads it) and ignores
  EXIF orientation, as the format says, so nothing turns twice. A portrait
  HIF from the a6700 shows upright in the app, as checked by hand.
- Retouches: each pixel of an edit goes from the photo, whole and upright,
  through the retouches that change pixels in turn (Remove, Blur, Pixelate),
  then the geometry's turn, mirror and crop, then the look and the panel's
  grades, local adjustments mixed in by their areas, then the vignette and
  grain, measured from the frame. So a fill takes from the photo as shot,
  outside the crop too, grading after it leaves no seam, a slider, a crop or a
  turn never fills again, and grain covers fills and blurs as it does the
  rest. Areas are kept in the whole upright photo's coordinates, 0 to 1 across
  and down, before the geometry, and a brush's radius and a feather as parts
  of its long side, so an area is the same part of the photo at any size, in
  any crop, and of every format of a shot. A Remove's patch is made once and
  kept in `Patches` (256 MB), by the photo's file and what the retouches up to
  it make of it, its fill among it, never by the geometry. Each fill comes out
  the same, byte for byte, on any number of threads and every time (the fill
  built in's random numbers from its seed, its sweeps in bands of rows of a
  fixed height; LaMa, rten and the square's sums as fixed), so a patch let go
  of is made again the same, and a save makes a patch the screen hasn't yet
  as the screen would have. LaMa works on the picture at the photo's
  precision, a HIF's 16 bits too, in `f32`, and its patch goes back at that
  precision. On screen, retouches are made on a picture of the
  whole photo at its size (`apply_scaled`), a Blur and a Pixelate as at the
  full size, scaled, so the screen shows what's saved.
- Thumbnails: prefer embedded previews to full decodes. Load visible cells
  first and cancel work for cells that scroll away.
  `core::thumbnail::thumbnail(path, max_side)` gives RGBA pixels, the right
  way up, plus the full image's size; `ThumbnailQueue` orders the work,
  without threads of its own.
- Viewer: `core::thumbnail::preview(path, max_side)` returns the largest
  smaller ARW or HEIF preview of the full picture's shape, or a JPEG at
  1/8 scale, capped to `max_side`. PNG, lossless JPEG and files with no
  suitable embedded preview give `Ok(None)`. For an exact fit or the full
  picture, use `thumbnail`; `u32::MAX` requests full resolution.
- `ViewerState::picture_size` gives the decoder's target long side. A preview
  up to 2% short covers a fit, unless it would be drawn at less than half
  its size. Zooming past fit requests full detail, capped at the renderer's
  16384-pixel texture limit. Copies below 50% are shrunk from the full
  picture's BGRA pixels with `imageops::thumbnail`, not decoded again.
  `fit_side` gives the long side another photo would take at Fit, for the
  pictures made ahead, which follow the same rules.
- The disk cache, `ThumbnailCache`, is in `%LOCALAPPDATA%\imangoe\thumbnails`
  and takes up to 1 GB. Each file and thumbnail size has one entry, a header
  and the thumbnail as a JPEG at quality 90 (a PNG if it has transparency):
  about 17 KB for an a6700 photo at 256 pixels. The entry is named after an
  FNV-1a hash of the path and holds the full key (path, size, modified time,
  thumbnail size), so a changed file misses and its new thumbnail replaces
  the entry. Damaged entries are misses. Files without a known size or
  modified time, and thumbnails that couldn't be made, aren't kept.
- Past the limit, the cache deletes the entries used least recently, by
  their modified time, down to 90%. Using an entry moves its modified time
  forward, at most once a day. Bump `VERSION` in `thumbnail/cache.rs` when
  the entries or the thumbnails change, such as with color management, so
  old ones are made again. Version 3 came with the HEIF colour conversion.
- The grid makes thumbnails at 256 pixels on the longer side, or 512 when the
  tile times the display scale is larger, with one job per core but one,
  from 2 to 16: on 28 cores, Windows made a folder's first ARW and HIF
  thumbnails 1.5 to 1.7 times as fast with sixteen as with eight. A job that
  decodes a photo whole, as for a PNG, holds up to about 180 MB for one the
  a6700's size, so sixteen at once may take nearly 3 GB, reckoned rather
  than measured. It asks for the rows in view, then a screenful below and
  above, as far as half the memory budget. In memory they take up to 256 MB
  of pixels; only those in view also have a GPU copy.
- Memory: a decoded 6192x4128 RGBA frame is about 100 MB. The viewer keeps
  the current photo's pictures, the full one only while zoomed in past Fit,
  and the fitted pictures of the photos before and after it, a few MB each
  at 1080p. Only the one drawn has a GPU copy. Side by side, each photo shown
  has its own, so zoomed in past Fit an a6700 pair holds two full pictures,
  about 200 MB of RAM and as much on the GPU, and four photos twice that.
  This is reckoned from one photo's figures, not measured.
  GPUI gives a picture over 1024 pixels a texture of its own, freed once
  the picture is dropped, but the D3D driver keeps the memory of a large
  upload while the viewer is open: once a full-size picture has been drawn,
  about 100 MB of GPU memory and 200 MB of RAM stay with the process, back
  at Fit or on the next photo, and the next full picture reuses them. When
  the viewer closes they go, and the browser is back at its 32 MB of GPU
  memory. Once, in step 4's check, they stayed after closing too; five
  tries in step 5's didn't repeat that.

## File operations

These are original photos. Every action follows these rules:

- Never modify a source file unless that is the action's purpose. Conversions
  write new files.
- Never overwrite an existing file without an explicit choice: skip, rename or
  replace.
- Delete sends files to the Recycle Bin through the shell's `IFileOperation`,
  with a progress sink that stops the shell from deleting a file outright
  (`core/src/delete/windows.rs`), as Electron's `shell.trashItem` does. The
  `trash` crate has no such guard: with the shell's prompts off, as they have
  to be in the background, a file on a drive without a Recycle Bin, such as a
  card, would be deleted for good without a word. Permanent deletion happens
  only on explicit request, in a dialog that says so, and never to a
  read-only file.
- Write to a temp file in the destination folder and rename it into place
  with the rename that never replaces, as `fileops::write_new` does for Copy
  as JPEG, `export_embedded_jpeg` and Save as JPEG. A move across
  volumes copies, verifies, then removes the source: `core::fileops` copies
  to a temp file named with a dot, with the source's named streams, reads it
  back against the CRC-32 taken while copying, gives it the source's
  modified and created times, renames it into place with the rename that
  never replaces, and then removes the source. From the copy to the removal
  the source is held open, for reading alone, its named streams too, so
  nothing can write to them or put another file in its place, and it's
  removed through that handle: what goes is what was copied. A stream added
  to it meanwhile keeps it, and so does a listing of its streams that fails,
  as one can on a network share, unless the failure says it has none. A
  source another program has open to write to isn't moved, nor is a file
  that's a link, to another drive: it moves only as itself, in a rename on
  its drive. A read-only source, as a photo protected in the camera, isn't
  removed, on any system, so WSL's tests try that too, nor is one whose
  streams of its own the destination can't keep, as a card's FAT can't. The
  read-back may come from Windows' cache rather than the disk.
- Replacing a file goes through `delete::recycle`, never `trash` or a plain
  delete: where there's no Recycle Bin, as on a card, the file stays and
  nothing is replaced. Across volumes, the file being replaced goes only once
  the copy is in its folder, ready to take the name; on one volume, just
  before the rename. A folder of the same name is never replaced.
- Copy to… copies as a move to another drive does, checked against its
  CRC-32 before it takes its name, on any drive; a read-only original makes a
  read-only copy.
- A rename never replaces anything either, through the same rename. A shot's
  formats are renamed all or none: every new name is looked at first, and if
  a rename fails even so, those done get their old names back. New Folder
  makes the folder with `create_dir`, which fails on a name that's taken.
- Paste, and a drop, copy as Copy to… does, or move as Move to… does, and
  never replace: they merge (`OnConflict::Merge`). The same file there, by
  size and modified time, is left, and so is the original, even moving, as
  the two can't be told apart byte for byte without reading them; a
  different file of the name takes a number. Copy and Cut only put paths on
  the clipboard; they change no file.
- Folders move and copy through `fileops::folders`. A move never deletes a
  folder with anything in it: each folder it emptied is removed with
  `remove_dir`, which fails on one that isn't empty, and only once the
  folder it went to is there; there's no recursive delete. Links and
  junctions are never followed, neither copied nor moved
  file by file; a folder moved whole by a rename takes them along as they
  are. A folder never goes into itself or a folder in it.
- A drag out never removes the files: whatever they're dropped on moves or
  copies them. A program that copies and asks the source to remove the
  originals is told no, and they stay.
- Undo and Redo replace nothing either (`core::undo`). A photo moves back,
  or again, with `fileops::move_to`, which never goes over a file there and
  copies and checks across drives. A photo comes back from the Recycle Bin
  through `delete::restore`, only to the place its `$I` file names, with the
  rename that never replaces. A copy is removed only if its size and
  modified time are as they were when it was made, and to the Recycle Bin;
  for good only once a dialog has said so, only while its original is there
  as it was, so it's never the last one, and never a read-only one. A photo
  deleted again by a redo goes only if it's as the undo put it back. A
  folder is removed only if the action made it and nothing is in it
  (`remove_dir`), and isn't made again by a redo once the files the action
  made in it were deleted for good. A file a move replaced comes back once
  the photo has gone back; a redo replaces it again, to the Recycle Bin,
  only if it's as the
  undo left it. A JPEG Save as JPEG made goes as a copy does, and comes back
  from the Recycle Bin on a redo.
- An edit never changes the photo: its retouches are made on a picture of it
  in memory, and Save as JPEG writes a new JPEG in the
  folder chosen, beside the photo at first (`grade::save_jpeg`), at a name
  nothing has, and fails rather than go over a file made meanwhile. A folder
  it makes for it (`fileops::make_folders`, each in turn, counting only those
  it made) is undone with it, and removed again, only while empty, if
  nothing was saved in it, or if a folder on the way can't be made.
- Copies and conversions keep the source's modified time.
- Actions run in the background with progress and cancel. A failing file is
  reported and the rest of the batch continues. Delete, Copy as JPEG, Undo
  and Redo are jobs, with both in the status bar: a photo at a time, Cancel
  checked between photos, and the commands that change files or the
  clipboard greyed out until they're done. Move by Format, Move to…, Copy
  to…, Paste and drops have both in their dialog.
- ARW → JPEG stays lossless: the embedded JPEG byte-for-byte plus standard
  EXIF, GPS included, with an option to strip metadata. Re-encoding
  conversions copy EXIF too, and reset orientation if they rotate pixels.
- A JPEG made of a picture is made at `jpeg::QUALITY`, 95, with every colour
  sample, from the most precise picture the file gives, rounded to 8 bits
  once, at the end. Copy as JPEG gives an ARW the JPEG of the HIF of its shot
  where the camera wrote one, as it holds more of the picture than the
  camera's JPEG in the ARW.

## Code conventions

- `cargo fmt` (`max_width = 100`) and clippy with `-D warnings` must pass.
- Errors use `anyhow` with context that names the file. Outside tests, no
  `unwrap` or `expect` on data read from files.
- Parsers never panic on malformed or truncated files. Bounds-check every
  offset (see `Tiff::read_at` in `arw.rs`) and return an error.
- `unsafe` is only for Win32 calls, through `windows-sys`, and COM and OLE,
  through `windows` for the shell's file operations and windows and for drag
  and drop, kept in platform modules such as `core/src/browse/windows.rs`,
  `core/src/delete/windows.rs`, `core/src/fileops/windows.rs`,
  `core/src/clipboard/windows.rs`, `core/src/shell/windows.rs`,
  `core/src/dragdrop/windows.rs`, `core/src/title_bar/windows.rs`,
  `core/src/taskbar/windows.rs` and `core/src/retouch/fill/lama/windows.rs`,
  each with a `// SAFETY:` comment.

## Build and test

The checkout is on the Windows drive (`C:\workspace\rawexporter`); from WSL
(Ubuntu 24.04) it is `/mnt/c/workspace/rawexporter`. The app targets Windows
(`x86_64-pc-windows-msvc`).

`core` and the icon tool build and test in WSL. Use a separate target dir: it
keeps WSL builds out of the Windows `target/` and off the slow `/mnt/c`
filesystem.

```bash
export CARGO_TARGET_DIR=~/.cache/cargo-target/imangoe
cargo fmt --all --check
cargo clippy -p imangoe-core -p imangoe-icon --all-targets -- -D warnings
cargo test -p imangoe-core -p imangoe-icon
```

The app builds on Windows. From a Windows shell, run `cargo` directly. From
WSL, where Windows `cargo` isn't on the PATH, call it through `cmd.exe` from
the repo root:

```bash
/mnt/c/Windows/System32/cmd.exe /d /c "cargo clippy --workspace --all-targets -- -D warnings"
/mnt/c/Windows/System32/cmd.exe /d /c "cargo test --workspace"
/mnt/c/Windows/System32/cmd.exe /d /c "cargo build -p imangoe --release"
```

Plain `cargo build` or `cargo test` at the root builds every member, the app
included, and the app is only built on Windows. In WSL, always pass
`-p imangoe-core` or `-p imangoe-icon`. Code in `core` behind
`cfg(windows)`, such as the drive list, the Recycle Bin and the rename that
never replaces, only compiles in the Windows commands; the WSL checks never
see it, so run the Windows ones too when changing it. From a Windows terminal,
`cargo run -p imangoe` builds and opens the app. The `justfile` does the same
from a Windows terminal or WSL: `just dev` runs the debug build and
`just release` the release build, always on Windows, through `cmd.exe` from
WSL, and `just clean` runs Windows' `cargo clean`, which deletes `target/`
but not the WSL target dir. `dev` and `release` are for the user: they take
focus, so an agent's visual check uses the launch below instead. After a
change to the icon's SVG, `just icon` draws `imangoe.ico` and the installer's
pictures again, through Windows' cargo too; `cargo run -p imangoe-icon` in
WSL draws the same bytes.

Every dependency is Rust, HEIF included, so nothing needs installing besides
the toolchains. Rust's standard library stands on Microsoft's C runtime all
the same, which a build for Windows would load from `VCRUNTIME140.dll`, part
of the Visual C++ Redistributable rather than of Windows: Windows builds link
it into the executable instead (`.cargo/config.toml`, `+crt-static`), so the
installed app needs nothing but Windows, and its exe imports no
`VCRUNTIME140.dll` or `api-ms-win-crt-*` DLL. Debug builds and tests optimize the code that makes pictures
(`[profile.dev.package]` in the root `Cargo.toml`): `hpvcd`, `jpeg-decoder`,
`jpeg-encoder`, `image`, `imangoe-core` and rten's crates, which run LaMa: a
debug build runs it in 2.9 s, as against 2.1 s in release, in WSL. Core is
among them because
`image`'s resizing and encoding are generic, built in the crate that calls
them, and it converts the pixels itself. Unoptimized, a 24 MP photo's fit or Copy as JPEG took 1 to
7 s, and optimized 0.1 to 1.2 s; core takes a few seconds more to build
after a change. The app's own code stays unoptimized, so a loop over a
picture's pixels goes in core: the app's own swap of red and blue took a
second for a full-size photo in a debug build, where core's
`swap_red_and_blue` takes 6 ms.

GPUI needed no extra setup on this machine: the MSVC toolchain and the Windows
SDK (10.0.22621) were enough. Release builds compile GPUI's shaders with the
SDK's `fxc.exe`, which is found automatically (`GPUI_FXC_PATH` overrides it).
The app's build script compiles its icon and name with the SDK's `rc.exe`,
which `winresource` finds through the registry (`RC_PATH` overrides it).
From clean, the app's debug build takes about 2 minutes and its release build
about 6 to 10 (the release profile uses full LTO).

LaMa's model, which a Remove can fill with, isn't in the repository: `just
models` downloads it into `models/`, which git ignores, checking its SHA-256
(`installer/models.ps1`), from a Windows terminal or WSL. Builds run from
`target` take it from there, and the setup carries it. Without it, Removes
fill with the built-in fill, and tests don't need it: they give the app a
fake model (`TestLama`).

The installer takes Inno Setup 7, which `winget install --id
JRSoftware.InnoSetup.7 --exact` installs for the user, in
`%LOCALAPPDATA%\Programs\Inno Setup 7`. Its compiler, `ISCC.exe`, makes
`target\installer\imangoe-setup.exe` from `installer\imangoe.iss` once the
release build and LaMa's model are there: `ISCC installer\imangoe.iss`, about
21 seconds for a setup of 104 MB, most of it the model, or with `-nc`,
uncompressed, about 4 seconds for one of 153 MB, and `/DAppBuild=...` for the
commit. `just installer` builds the release build
in `target`, whatever `CARGO_TARGET_DIR` says (`--target-dir target`), as the
setup takes it from there, and makes the compressed setup through
`installer/local-deploy.ps1`, with the commit: `git rev-parse --short HEAD`,
hex alone, and `-dirty` where `git status` shows changes not committed. Not
`git describe`, which gives a tag's name, and a tag's name can hold what the
shell runs. `just local-deploy` makes it uncompressed and opens it.
Compiling touches nothing outside
`target\installer`, so an agent may run `just installer`; running the setup
installs the app, which is the user's to do, as it opens a wizard and changes
their Start menu and Explorer, so `just local-deploy` is the user's.

Running the app opens a window. Check UI behavior with GPUI Kit's headless
test windows, and ask before launching the app for a visual check. For such a
launch, set `IMANGOE_NO_FOCUS=1`: the window then opens without taking
keyboard focus, though it may still appear on top of other windows. From WSL,
pass the variable through `WSLENV`. The launch command below runs the debug
build, so build it first with `cargo build -p imangoe`. It waits until the
app exits, so run it in the background. The app quits when its window closes, so
close it from a script by sending the close request the close button sends:

```bash
IMANGOE_NO_FOCUS=1 WSLENV=IMANGOE_NO_FOCUS /mnt/c/Windows/System32/cmd.exe /d /c "target\debug\imangoe.exe"
/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe -NoProfile -Command "(Get-Process imangoe).CloseMainWindow()"
```

Debug builds are console programs, so logs and panics print to the terminal
that started them. Release builds have no console.

A launched app keeps the thumbnails it makes in the real cache,
`%LOCALAPPDATA%\imangoe\thumbnails`. After a check on a temp folder, those
entries stay until trimmed; say so, or clean up only what the check added.

## Tests

- Unit tests sit next to the code and use synthetic bytes, like `fake_arw` and
  `fake_jpeg` in `arw.rs`, which other modules' tests reuse through
  `crate::arw::tests`. Tests that need files use `tempfile` temp folders.
  The thumbnail tests encode their own small JPEG, PNG and ARW files.
- UI tests use `#[gpui_kit::test]`: open the view with `gpui_kit::open_window`,
  let background work finish with `cx.run_until_parked()`, and read what's
  shown through elements marked `.test_support()` with an `aria_label`, as the
  status bars and notices do. The tests in `browser.rs` are the examples,
  the viewer's included. `.test_support()` wraps an element in `Observed<_>`,
  so a helper returning one returns `impl IntoElement + Styled`.
- Tests against real camera files are in `crates/core/tests/real_photos.rs`.
  Its fixtures, in `crates/core/tests/fixtures/`, are cut-down camera files
  small enough to commit, so those tests run on every `cargo test`. The
  README there says how each was made and what to remove before adding one:
  GPS positions, names, serial numbers, and a Sony file's MakerNote or a
  HEIF file's Exif item.
- The ARW and HIF fixtures are one RAW+HEIF pair, so their thumbnails have to
  match: compared as PSNR, about 32 dB at 256 pixels, while a misread picture
  comes out far below the 28 dB the tests ask for. Rotation is checked the
  same way, a HIF turned by `irot` against the ARW turned by EXIF orientation.
- Never commit full photos. They go in the git-ignored `samples/` folder at
  the repo root, which only the `#[ignore]` test in `real_photos.rs` reads:
  `cargo test -p imangoe-core --test real_photos -- --ignored`. That test
  fails if the folder is missing or has no ARW; it never passes silently. It
  thumbnails every photo there, and each ARW's full-size JPEG, exported to a
  temp folder. A HIF with an ARW of the same name has to match it, in
  thumbnails and in the full-size picture decoded from its grid of tiles. A
  file with "portrait" in its name has to come out taller than wide. A bare
  `-- --ignored` also runs the ignored tests of the Recycle Bin and of
  moving, below.
- To time viewer loading, run `cargo test -p imangoe-core --release --test
  real_photos -- --ignored --nocapture`. It times the quick preview, fit at
  1920x1080 and 2560x1440, and full resolution. It also compares serial and
  parallel HEIF pixels exactly, and times the exported JPEG and a temporary
  PNG made from it, and Copy as JPEG of each ARW and HIF, saying what each
  JPEG is made of: an ARW with its HIF beside it has to give the HIF's. For
  each ARW and HIF it times grading too: a table, a picture fitted to
  2560x1440 and the full one through it, the full picture at its precision
  (`full_picture`), graded exactly through `Pipeline::render`, as it is and
  turned a quarter and cropped, with the vignette and fine grain and with
  coarse, and Save as JPEG; a JPEG saved
  unedited has to look like the photo. Without
  `--release` it times debug builds, as `just dev` runs.
- Retouching: `retouch.rs` tests the JSON (a Remove that says no fill reads
  as the fill built in), `chain` (each fill's patches kept apart, a Remove's
  number kept when a change lies wholly outside what it reads and changed
  when one reaches it, through one in between too, and what `reaches` gives
  holding what each kind of retouch changes and reads, on areas of every
  kind and three sizes), and
  `apply` and `apply_scaled` with a Remove (a square taken out of grey leaves
  grey, the same bytes from a patch kept and filled again, by LaMa through a
  fake model too, and on screen the patch on the way, then the full size's,
  and a Remove changed showing its last patch until its own lands, under the
  parts not filled yet), a Remove of squares far apart filling each as it
  would alone, told of the first filled, and LaMa a square for each through a
  fake model; `fill.rs` how `parts` splits a hole (one of a piece itself,
  squares far apart, near, joined through one between them, touching at a
  corner, and specks, tens and thousands, put together into at most
  `MOST_PARTS`, each pixel in one part and none reading another);
  `engines.rs` LaMa's model loaded once and let go of, and without it the
  fill built in and why; `mask.rs` the coverage (a square's edges in
  part, a star's middle and a bow tie's loops, a shape taken away, a group
  added or taken away whole with what it takes away of itself, a feather
  even both ways, a hole widened round); `blur.rs` the boxes, a flat color
  staying flat, nothing outside the area changing, and a quarter's blur
  against the full size's shrunk, as PSNR; `pixelate.rs` the blocks' means and
  the grid at a quarter; `pixels.rs` precision and channel order; and
  `patches.rs` what's shown and what goes past the budget.
  `grade::save` saves a JPEG with a square removed, turned and cropped too,
  and `geometry` checks `upright_point` against the frame's `mapping` for
  every turn, cropped and not.
- The content-aware fill: `retouch/fill.rs` tests it on synthetic pictures
  (a flat color comes out exactly, stripes carry on, a gradient has no seam,
  a hole at the edge fills, the same bytes on 1 and 16 threads and every
  time, Cancel stops it, the sizes come from the smallest), and on a stage
  made with the places each pixel copies from given (`stage_of`), that two
  places meeting blend there and are copied exactly further off, and that a
  step where they meet moves to where they're alike; `fill/blend.rs` tests
  the blend and its multigrid. The ignored
  `fills_holes_in_the_sample_photos` in `real_photos.rs` fills holes in each
  photo in `samples/`: an ellipse in the middle, one about 1% of the photo a
  third of the way in, a large one 20% of the long side across, a wire across
  it, and the masks PNGs draw (white is the hole, named after the photo, as
  `DSC00273-person.png`) in `samples/masks/` or the folder
  `IMANGOE_FILL_MASKS` names. It times the size a 2560x1440 screen shows
  first, its picture made, and the full size, on every core and on 8 threads,
  which have to give the same fill, and keeps crops to look at in a folder it
  prints: 100% before, with the hole tinted, after, what the screen shows
  first, the whole photo after shrunk to 2560 pixels, and each size on the
  way. It then retouches each photo as an edit would, a Blur, a Pixelate and
  a Remove, each alone, at the full size (`retouch::apply`) and on a picture
  2560 pixels long (`apply_scaled`, the Remove from the patch the full size
  kept), timing both and keeping a crop of each: `cargo test -p imangoe-core
  --release --test real_photos fills_holes -- --ignored --nocapture`. The
  ignored `picks_parts_of_the_sample_photos_with_the_wand` picks with the
  wand from each photo's picture `WAND_MOST` long, as the viewer does,
  clicked in the middle, a third of the way in and near the top, at
  Tolerances of 10 and 30, and 30 not contiguous, timing the picture, each
  pick (10 to 15 ms in WSL for the a6700 pair), and drawing it at the full
  size (up to 45 ms) and 2560 long (up to 8 ms), and keeps the picture with
  what each picked tinted red in a folder it prints: `--test real_photos
  picks_parts -- --ignored --nocapture`.
- LaMa: `retouch/fill/lama.rs` tests its square through fake models, which
  remember what they're given or fill with where each pixel is (`Painting`,
  `Places`, `Failing`): the square's size and place, the picture shrunk
  leaving out what's in the hole and the hole wherever any of it is, a square
  the picture's edges cut made up by reflection and its fill put back where
  it was given from, mirrored, the seeds' ways in turn, a long hole in pieces
  each seeing those before and meeting with nothing of what was taken out,
  alpha and a failing model taking the fill built in, and Cancel. The ignored
  `lama_fills_its_example_as_its_card_does` runs the real model,
  `models/lama_fp16.onnx`, on LaMa's example in `models/lama-example/`: 40 dB
  or more from the card's fill (42.5), the same bytes twice, and how long it
  loads and runs (0.15 s and 1.3 s on Windows in release): `cargo test -p
  imangoe-core --release --lib lama -- --ignored --nocapture`.
- Color grading: `tests/fixtures/grade-reference.txt` holds what each
  built-in look makes of 150 colors, at 100% and 150%, as the JavaScript
  prototype made them; the engine has to match within half a level, which is
  the fixture's rounding. After a change meant to change what the looks make,
  write it again from the engine: `IMANGOE_WRITE_GRADE_REFERENCE=1 cargo test
  -p imangoe-core reference`. The table (`Lut`) is checked against grading
  each color exactly: random colors are far more saturated than a photo's,
  and where a palette pull splits between two colors a few of them come out
  up to 40 levels off through it, at any size of table worth making. The
  vignette and grain are checked on grey pictures (`effects.rs`): grain
  larger than a pixel at half size against the full size's, shrunk, by
  correlation.
- Settings from several windows: `settings.rs` tests the merge (`merged`)
  on the file's JSON, a window's settings as it read them and as it has them,
  and `my_looks.rs` two windows on one temp file: a `#[gpui_kit::test]` given
  two `TestAppContext`s runs two apps.
- Themes: `themes.rs` checks that One Dark Pro is a dark theme of colors
  alone and that GPUI Kit reads every key and color it has, by reading the
  file as GPUI Kit does and writing it back; that an accent, the 16 offered
  and others as far apart as white, near black and one translucent, sets its
  twelve colors and no others, blue giving the file as it is; and that a
  button's text is the one that stands out more. The browser's test picks
  themes as the Settings dialog does (`pick_theme`) and reads the theme's
  name, its background and the title bar it gives; the title bar itself is
  only colored on Windows, outside the tests, and is checked by hand. The
  Settings dialog's test clicks the swatches (`swatch`) and drives the
  picker `open_settings` gives through its state, as its sliders and
  swatches do, checking when the settings wait to be written
  (`AppSettings::is_unsaved`), the last as the dialog closes.
- The icon: `tools/icon`'s test reads the committed ICO by the format's
  rules, checks it has `SIDES`, and compares each picture with the SVG drawn
  at its size, each premultiplied channel within two levels: one for the
  alpha taken out and put back, and one in case the C library's sines and
  cosines round differently on another system. A change to the SVG fails it
  until `just icon` has run. Another compares the installer's pictures in
  `setup` with the SVG the same way, and checks the folder holds those of
  `WIZARD_SMALL_SIDES` and `WIZARD_LARGE_SIZES` alone. Another checks a
  bitmap's bytes: its rows
  bottom up, in BGRA, and the mask. That Windows reads the ICO, and the
  executable's icon resource 1 at each size, its manifest and its version
  information, is checked by hand, as with `LoadImageW` and `FindResourceW`
  from PowerShell.
- Edit mode: `viewer/edit.rs` tests the edit's model, its history and labels
  included. The browser's UI tests open a PNG of one color (`to_edit`) and
  press E; `open_to_edit` opens it in a window of `EDITING_WINDOW`, 1500
  high, so the panel's Light and Color show without scrolling. `pick_look`
  clicks a look's group and tile in the looks strip, which is open in the
  test's settings: in a window 1040 wide, the strip beside the rail of tools
  and a panel 340 wide shows a group's first four looks whole and every
  group's button but the last's right edge.
  `click_at`
  presses and lets go at a point with a click count, as a double-click's
  second press has, and `on_slider` gives a point near either end of a
  slider's track (`("edit-slider-bar", index)`), which is beside its name or
  under it. The panel's edge is dragged with `window.drag`, whose eight steps
  start GPUI's drag and then move it, and `panel_width` reads how wide it was
  drawn. The pointer rests on a tile with `window.hover`; a section opened
  by a click springs open, which `let_motion_rest` lets finish, while closing
  one removes its sliders at once. `drawn` is the picture the viewer draws,
  graded while editing, `middle` its middle pixel, and `adjustments` the edit
  the panel has. Save as JPEG writes a real JPEG into the test's folder, or a
  folder in it or another temp folder: `retype` types over the save
  dialog's name or folder (`save-name`, `save-folder`), `says("save-where")`
  reads the lines under them, one a line, and Browse… is answered with
  `simulate_path_prompt_response`; the folder kept is the test's settings'
  `save_jpeg_folder`, nothing at first. Pressing Ctrl+S in an
  `update_window` of its own shows the dialog before the folder it starts in
  has been looked at, as on a slow drive. "Looking at the folder…" only
  shows in the model's tests: advancing the clock to its 300 ms runs the
  look too. The
  edit's Copy goes to `TestClipboard`, which records it (`edited`). A shot of
  two formats is a JPEG and a PNG of one name (`two_formats`), so nothing
  decodes a full-size photo; `drawn_shown` gives each photo shown's picture.
  `open_editing` opens only the sections a test names (`open_sections`, which
  sets the panel's layout for the session). The curve editor is driven by
  mouse events: `on_curve` gives the point at levels, and `drag_between`
  presses, moves with the button held, and lets go. A gradient map's color is
  picked through its picker's state (`gradient_picker`, `select_color`), as
  a swatch of the popover does. `pixel_at` reads a pixel of the picture
  drawn, as a corner the vignette darkens. My looks are saved into the test's
  settings, which are in memory, and read back through `AppSettings::get`.
  The crop tool is driven with the keys, the rail's button (`edit-tool-crop`)
  and the crop box's, and dragged with `drag_between` from the crop as the
  last frame drew it (`crops_on_screen`, one for each photo shown);
  `geometry` reads the edit's, and `size_of` the size of a picture drawn. A
  PNG of a red half and a blue half (`halves`, `is_red`, `is_blue`) tells a
  turn and a mirror apart, on screen and in the JPEG saved. `crop.rs` and
  `state.rs` test the crop's rules and the frame's fit and pictures without
  a window, and `core::geometry` and `Pipeline::render` the turns and crops
  against the `image` crate's own. Retouches are made through the panel's
  state, as the retouch tools will make them (`Viewer::change_edit`, which
  `add_remove` calls with a Remove), on a grey picture with a red square in
  its middle third (`grey_with_red`, a PNG or a JPEG by its extension), a
  lasso round it (`around_the_square`); `has_red` says whether a picture
  drawn has any red left, and `is_the_grey` whether a color is the grey. A
  fill starts as its Remove is added and runs only once the test lets it,
  so a test adding one in an `update_window` of its own sees it under way
  (`fills_under_way`), and can leave edit mode before it runs; the browser's
  `change_edit` changes the edit so. A fill waits too while a retouch's
  slider is held, as a change left uncommitted, `set_retouch`, plays, so a
  test sees what the screen shows before the fill lands: on a photo 1600 by
  300 with a square at each end (`grey_with_two_squares`), what either
  Remove reads lies far from the other, so a change to one fills that one
  again alone.
  `viewer/fills.rs` tests the fill itself on a PNG in a temp folder, a LaMa
  fill landing whole through a fake model, a Remove of squares far apart
  landing part by part, and which Remove comes first; the browser's
  `parts_selected_far_apart_are_removed_each_on_its_own` selects two squares
  with Shift and removes them at once, LaMa asked once for each.
  The fills in the browser's tests are LaMa's through `TestLama`, which the
  test's system gives (`Doubles::lama`, counting its fills), or the fill
  built in, as `add_remove` asks for; a system given
  `Engines::with_lama_file` of a file that isn't there plays LaMa not
  installed. A tool's Fill with is read from `retouch-fill`, and a Remove's
  from `("card-fill", id)`, their menus through `popup` and `choose`;
  `retouch_kind` gives a retouch's kind, and `remove_with` a Remove's with a
  fill. A notification cleared (`clear_notifications`) goes once the clock
  has moved past its fade. The Lasso is drawn with mouse events
  (`draw_lasso`, pressed, moved and let go with keys held, through points
  `round` gives round a part of the photo as `photo_on_screen` says it's
  drawn); `has_selection` says whether anything's selected, and
  `hold_space` holds Space down, or lets it go, with a key event of its own,
  as a key pressed in a test goes up at once. A brush's strokes go through
  `draw_lasso` too, and a Heal through `click_at`, on a grey picture with a
  red dot in its middle (`grey_with_dot`); `press_times` presses `[` or `]`
  over and over. The Wand is clicked with `click_at`, or with keys held
  through `draw_lasso` at one point, on `grey_with_red` and on a picture of
  two red squares (`grey_with_two_squares`); a tool's Selection is set with
  its buttons (`select-add`) and read from `retouch-selecting`, and the
  settings' `selecting` keeps it; `selected_shapes` reads what's
  selected and `runs_of` a bitmap's runs, which a PNG smaller than
  `WAND_MOST` gives at its own size, pixel for pixel. `viewer/selection.rs`
  tests the selection without a window, and core's `mask.rs` a stroke's
  capsules, dot and cut, and a bitmap drawn at its size, larger and smaller,
  and `wand.rs` the wand on synthetic pictures: a square picked exactly, a
  gradient reached further as the Tolerance rises, Contiguous, corners and
  opacity. A local adjustment's
  slider is clicked near its end (`("adjust-slider-bar", index)`), and core's
  `pipeline.rs` tests one inside and outside its area, its feather between,
  the screen's tables within a level of `render`, and with the photo turned
  and cropped. The layers' tests make retouches through the action bar and
  layers through the Layers header's button (`edit-layers-new`); on a photo
  of 600 by 400, drawn 300 by 200, the pins, 20 wide, leave room for the
  lassos that follow, which mustn't begin on one. `retouch_pin` reads a pin's
  words and where it's drawn, within the photo open's box of pins
  (`("viewer-pins", 0)`), `tinted` the retouches whose areas are tinted,
  `active_layer` the active layer, `layer_ids` the layers in turn and
  `retouch_ids` their retouches, and a layer's row is dragged onto another's
  with `drag_to`. `viewer/edit.rs` tests the layers without a window: the
  first retouch making Layer 1, a new layer taking the next, the active one
  taken away by an undo and back with the redo, a hidden layer shown by a
  retouch made in it, an empty layer no edit to save, Merge Down, and a
  layer's area. Core's `mask.rs` tests `Coverage::outlined`, and
  `retouch.rs` `Area::extent`.
- Stepping: the viewer's tests click the ways of stepping by their ids
  (`viewer-step-by-photo`, `viewer-step-by-shot`, `viewer-side-by-side`), or
  press Tab until one has the keyboard (`tab_to`, by the snapshot's
  `focused`) and then Enter or Space, and `pressed` says which is on, from the
  snapshot's `checked`, which `ButtonGroup` sets from `selected`; the format
  menu opens from `viewer-format-menu`, read with `popup` and picked with
  `choose`, and `says("viewer-format")` and `says("viewer-shot-name")` read
  what the toolbar and the photo say. A test's clock only moves when the test
  moves it, so steps and switches come within 100 ms of each other and pass
  photos by, as a held key does, making nothing: a test that looks at
  pictures after more than one moves the clock on between them
  (`advance_clock`), as a user pausing would. `forget_made_ahead` drops what
  was made ahead, for a test of what shows before it's made, and `take_drawn`
  gives the pictures the frames drew since it was last asked, as
  `Viewer::take_drawn` logs them in tests, for one of what showed on the way.
  `state.rs` tests the ways of stepping and a format switched to without a
  window: its zoom kept once its size is read, for one of another size or
  shape, and none for one that can't be read or a step; switched again before
  then, and round between shapes; `settings.rs`, the two keys of how the
  viewer steps merged as one.
- Jobs: a test sees a job under way, and presses its Cancel (`job-cancel`),
  by starting it in an `update_window` of its own, without `act`: the job's
  task only runs once the test lets it, and `says` draws a frame without
  running it, as the move dialog's test presses its Cancel.
- Still missing from `samples/` for HEIF: a 4:2:0 HIF (the 320x212 thumbnail
  covers 4:2:0 decoding, not a 4:2:0 file) and a portrait shot, which a
  portrait HIF seen upright in the app by hand stands in for. No HLG one is
  needed, as HLG isn't shot.
- Deleting: UI tests delete into `TestBin` (`crate::delete::tests`), a temp
  folder that also plays a drive without a Recycle Bin
  (`without_recycle_bin`), a photo Windows won't take (`refuse`) and one
  that can't be deleted (`fail`), and that restores what it took. Two
  `#[ignore]` tests in `core/src/delete.rs` try the real Recycle Bin on
  Windows: `cargo test -p imangoe-core --lib delete -- --ignored`. One
  recycles a temp file, checks that the shell said where it went and the
  `$I` file there names it, and restores it, leaving the Recycle Bin as it
  was. The other needs a card in a reader, with `IMANGOE_CARD_FOLDER` naming
  an empty folder of its own on it: it writes a small file there, checks
  that recycling leaves it in place, and deletes it. It fails without the
  variable, or if the folder holds anything. WSL's tests restore from a
  Recycle Bin folder of their own, with `$I` files they write.
- Undo and Redo: `core/src/undo.rs` tests each kind of change both ways on
  temp folders, with a Recycle Bin of the test's, and what keeps a change
  from being undone. The browser's tests undo with the keys, or with
  `take_back` once a dialog has gone, and start an undo without letting it
  run (`run_history`) to see it in the status bar and cancel it.
- Moving: `core/src/fileops.rs` tests the move to another drive with a rename
  that says every folder is on a drive of its own (`across_drives`), and
  replacing with a recycle step that moves into a temp folder. Its
  `#[ignore]` test needs a card, with `IMANGOE_CARD_FOLDER` set as above: it
  moves a temp file to the card and back, checks that replacing it there
  leaves both files, and leaves the folder empty:
  `cargo test -p imangoe-core --lib fileops -- --ignored`. The dialog's UI
  tests in `browser.rs` move `shoot()`'s files, which hold their own names,
  and replace into `TestBin`. A tempfile folder is named with a dot and lies
  in `AppData`, which Windows hides, so the folder tree only shows it with
  hidden files on, as `the_folder_tree_shows_the_folders_made` sets.
- Right-click menus: a test right-clicks an element with `window.right_click`,
  or a spot no id names, between the tiles or below the rows, with
  `right_click_at`, which sends the mouse events itself. The menu's items
  have their place in it as ids and their labels for assistive technology,
  in `popup-menu`: `popup` reads them, `---` for a line, and `choose` clicks
  one. Copy and Cut put files on `TestClipboard` (`held`), with the photo
  whose picture is promised (`picture`), Copy as JPEG asks it for JPEGs
  (`as_jpeg`), which it gives as the photos themselves, or as a test says
  (`share_as`, as an ARW's made of its HIF, with what it's made of), and
  Explorer's
  windows open in `TestShell` (`crate::system::tests`), through
  `open_doubled`, as do files opened in their apps (`Shown::Opened`); copied
  text is read back from the test clipboard. A test
  puts files on `TestClipboard` as Explorer would
  (`put_from_elsewhere`) for Paste, then has the browser look again
  (`clipboard_may_have_changed`) as when its window gets the keyboard back.
- The folder tree: `open_with_card` puts the test's folder in the tree as a
  card in place of the drives, so tests click its rows without listing the
  real drives. The tree's rows and arrows are `("folder-tree-row", id)` and
  `("folder-tree-chevron", id)`, the id a row's node, which `row_named`
  finds by name; `click_row` and `click_arrow` click them.
- The wheel: `scroll_at` turns it, or scrolls with two fingers, at a point,
  and `scroll_holding` with keys held, such as Ctrl
  (`Modifiers::secondary_key`). Both move the pointer there first, which
  counts as using the mouse; to turn the wheel right after a key, dispatch
  the `ScrollEvent` alone. A grid at its top doesn't move for a turn up, and
  scrolls back to the entries in view as its tile size changes, so a test
  that checks Ctrl kept it from scrolling turns down at the smallest size,
  as `ctrl_and_the_wheel_make_the_thumbnails_larger_or_smaller` does.
- Drag and drop: a test starts a drag out with `press_and_move`, which
  presses on a point and moves 12 pixels, with no release, as Windows takes
  the mouse; `TestDrag` (`Doubles::drag`) keeps what it was given
  (`started`) until the test ends it (`end`), as the program the files went
  to would. A drop is `drag_to`, which calls `drag_drop::over_window`, and
  with `drop`, `dropped_on_window`, as the drop target does, at a point in
  logical pixels, with the keys held, and returns the browser's `Answer`;
  `drop_target` reads the folder highlighted. Timers that repeat, as the
  scroll for a drag, fire once per `advance_clock`, so a test steps the clock
  a tick at a time. In core, `dragdrop/windows.rs`'s tests make the data
  object a drag offers and call the drop target as OLE does, with OLE set up
  on the test's thread and no window, so they run with every
  `cargo test`; a real drag needs the mouse, and is checked by hand.
- The clipboard and Explorer: `#[ignore]` tests in
  `core/src/clipboard/windows.rs` and `core/src/shell/windows.rs` try the
  real ones on Windows. The first replace what's on the clipboard, files
  copied and cut and a picture with its file; the others open windows on
  the desktop, which take the focus. Run them only when the user agrees:
  `cargo test -p imangoe-core --lib clipboard -- --ignored` and
  `cargo test -p imangoe-core --lib shell:: -- --ignored`. The tests of
  `opener` aren't ignored: they read the machine's file types, and open
  nothing. Nothing tests `open` on a file that's there, which would start an
  app.
- The taskbar: `core::taskbar`'s test asks the real taskbar on Windows, and
  only asks: the tests have no Start menu entry, so they can't ask to be
  pinned. The request itself, which shows Windows' question, is checked by
  hand, from the installed app. The browser's test drives `TestTaskbar`
  through Help > Pin to Taskbar, and has the window come back to the front as
  Windows would (`come_back_to_front`: `VisualTestContext::deactivate_window`,
  then `Window::activate_window`), which runs the browser's
  `observe_window_activation`. A test's window isn't in front until then.
  Others open the browser as the installer's note has it
  (`open_asked_to_pin`), stepping the clock `PIN_LOOK_EVERY` at a time while
  Windows takes no request. The installer's tick is checked by hand.
- Tests, scripts and manual checks only touch temp directories, never real
  photo folders. The card test's folder is the one exception, and it has to
  be empty.

## Docs

Update this file when the layout, commands or conventions change, and
`README.md` when user-facing behavior changes. `TODO.md` lists work that's
planned but not in a milestone yet; add to it, and take an entry out once
it's done.
