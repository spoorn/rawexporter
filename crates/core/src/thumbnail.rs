//! Thumbnails: small pictures of image files, made as cheaply as each format allows, and the
//! queue that decides which to make next.

mod decode;
mod queue;

pub use decode::{Thumbnail, can_thumbnail, thumbnail};
pub use queue::{Job, ThumbnailQueue, ThumbnailRequest};
