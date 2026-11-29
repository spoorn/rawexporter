//! Thumbnails and viewer previews: pictures made as cheaply as each format allows, the queue
//! that decides which thumbnails to make next, and the cache that keeps thumbnails on disk.

mod cache;
mod decode;
mod queue;

pub use cache::{ThumbnailCache, Trimmed};
pub use decode::{Thumbnail, preview, thumbnail, thumbnail_with_tile_threads};
pub use queue::{Job, ThumbnailQueue, ThumbnailRequest};
