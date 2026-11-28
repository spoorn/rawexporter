//! Everything in the rawexporter photo browser that isn't UI: image formats, decoding, metadata
//! and file operations. It has no GUI dependencies, so it builds and tests in WSL.

mod arw;
pub mod export;
mod jpeg;
mod metadata;
