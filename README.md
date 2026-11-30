# imangoe

A Windows desktop photo browser and viewer, written in Rust on GPUI, built
around a Sony a6700 workflow. It shows ARW raws and HIF files next to JPEG and
PNG in one place, like FastStone Image Viewer or XnView MP.

The app is in early development. It browses folders like a file explorer, with
a folder tree, thumbnails or a Details list, multi-selection and a menu bar.
Thumbnails show for all four formats, HIF included, and the Details list shows
each photo's dimensions and the date it was taken. A camera card shows up in
the folder tree when it's put in. Clicking a folder in the tree opens it and
shows the folders inside.

Double-click a photo, or press Enter, to open it in the viewer, fitted to the
window. It shows the camera's built-in preview at once, then a sharper picture
if the window needs one. Left and Right, or Page Up and Page Down, step through
the folder's photos, as do the mouse's back and forward buttons. Home and End
go to the first and last, and Esc goes back to the folder with the last photo
seen selected. The photos next to the one shown are prepared ahead, so a step
shows the next one at once, and holding an arrow key runs through the folder
without decoding the photos it passes. The mouse wheel zooms around the
pointer, a double-click switches between fitting the window and 100%, and
dragging moves a zoomed photo; Ctrl+0 fits, Ctrl+Alt+0 shows 100%, and + and -
zoom in and out. A touchpad's pinch and two-finger scroll zoom and pan too. F11
shows the photo alone on black, filling the screen, until F11 or Esc.

S, or Formats Side by Side in the View menu or the toolbar, shows the photo
with the folder's other photos of the same name, such as the HIF the camera
wrote with an ARW: two side by side, more in a grid, each with its file name in
a corner. They zoom and pan together, so each shows the same part of the shot,
and stepping goes from one name to the next. The viewer stays that way for the
photos opened later, until S switches it off.
`AGENTS.md` describes the goal, the layout and the conventions.

## Build and run

On Windows, with the Rust MSVC toolchain and the Windows SDK installed. Every
dependency is Rust, so there are no C libraries to install:

```powershell
cargo run -p imangoe
```

For an optimized build, run `cargo build -p imangoe --release`. The
executable is `target\release\imangoe.exe`.

With [just](https://just.systems) installed, `just dev` builds and runs the
debug build and `just release` the optimized one, from a Windows terminal or
from WSL. Either way the app is built and opens on Windows: from WSL, the
`justfile` calls Windows' cargo through `cmd.exe`. `just clean` deletes the
build artifacts, as `cargo clean` does.

Settings are kept in `%APPDATA%\imangoe\settings.json`, along with how the
browser was left: the view, the sort order, the thumbnail size and the folder
tree's width, so it opens the same way next time, and whether the viewer shows
formats side by side. Thumbnails are kept in
`%LOCALAPPDATA%\imangoe\thumbnails`, up to 1 GB, so folders shown before show
theirs at once; deleting that folder is safe. Help > Keyboard Shortcuts lists
the keys.

## Layout

- `crates/core` (`imangoe-core`): everything that isn't UI, such as image
  formats, metadata and file operations. It builds and tests in WSL as well as
  on Windows.
- `crates/app` (`imangoe`): the desktop app, built on GPUI Kit.

## The former command-line tool

This repository started as `rawexporter`, a command-line tool that extracted
the camera's own full-size JPEG from ARW files, without RAW development or
recompression. The tool has been removed. Its extraction code is in
`crates/core/src/export.rs` and will return as an action in the app. Commit
`5d779f1` is the last one that includes the tool.
