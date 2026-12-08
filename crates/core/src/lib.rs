//! Everything in the imangoe photo browser that isn't UI: image formats, decoding, metadata
//! and file operations. It has no GUI dependencies, so it builds and tests in WSL.

mod arw;
pub mod browse;
pub mod clipboard;
pub mod delete;
pub mod details;
pub mod dragdrop;
pub mod export;
pub mod fileops;
pub mod format;
pub mod geometry;
pub mod grade;
mod heif;
pub mod info;
mod jpeg;
mod metadata;
mod parallel;
pub mod retouch;
pub mod shell;
pub mod taskbar;
pub mod thumbnail;
pub mod title_bar;
pub mod undo;
