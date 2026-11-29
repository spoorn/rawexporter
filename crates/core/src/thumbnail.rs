//! Thumbnails: small pictures of image files, made as cheaply as each format allows, the queue
//! that decides which to make next, and the cache that keeps them on disk.

mod cache;
mod decode;
mod queue;

pub use cache::{ThumbnailCache, Trimmed};
pub use decode::{Thumbnail, can_thumbnail, thumbnail};
pub use queue::{Job, ThumbnailQueue, ThumbnailRequest};
