//! Retouching: changing part of a photo's pixels, before its colors are graded. So far there's
//! the content-aware fill ([`fill`]), which fills a hole in a picture from the pixels around it,
//! as removing something from a photo does.

pub mod fill;
