# rawexporter

A Windows desktop photo browser and viewer, written in Rust on GPUI, built
around a Sony a6700 workflow. It shows ARW raws and HIF files next to JPEG and
PNG in one place, like FastStone Image Viewer or XnView MP.

The app is in early development: so far it opens an empty window, and the
folder browser comes next. `AGENTS.md` describes the goal, the layout and the
conventions.

## Build and run

On Windows, with the Rust MSVC toolchain and the Windows SDK installed:

```powershell
cargo run -p rawexporter
```

For an optimized build, run `cargo build -p rawexporter --release`. The
executable is `target\release\rawexporter.exe`.

## Layout

- `crates/core` (`rawexporter-core`): everything that isn't UI, such as image
  formats, metadata and file operations. It builds and tests in WSL as well as
  on Windows.
- `crates/app` (`rawexporter`): the desktop app, built on GPUI Kit.

## The former command-line tool

This repository started as a command-line tool that extracted the camera's own
full-size JPEG from ARW files, without RAW development or recompression. The
tool has been removed. Its extraction code is in `crates/core/src/export.rs`
and will return as an action in the app. Commit `5d779f1` is the last one that
includes the tool.
