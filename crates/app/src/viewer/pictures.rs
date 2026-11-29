//! The viewer's pictures of a photo and how they're loaded, in the background: first the photo's
//! size and a quick picture, if it has one built in, then a picture the size the photo is drawn
//! at. [`wanted`] works out which comes next.

use std::path::Path;
use std::sync::Arc;

use gpui_kit::{RenderImage, SharedString};
use image::RgbaImage;
use imangoe_core::info::image_info;
use imangoe_core::thumbnail::{preview, thumbnail};

use super::state::{PictureSize, ViewerState};
use crate::thumbnails::render_image;

/// A picture of the photo, ready to draw.
#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    /// Its longer side, in pixels.
    pub side: u32,
}

impl Picture {
    fn new(pixels: RgbaImage) -> Self {
        let side = pixels.width().max(pixels.height());
        Self {
            image: render_image(pixels),
            side,
        }
    }
}

/// What the viewer learns about a photo first.
pub struct First {
    /// The photo's size, the right way up.
    pub size: (u32, u32),
    /// A picture made without decoding the whole photo, if there's one: an ARW's or HIF's built-in
    /// preview, or a JPEG decoded at an eighth of its size.
    pub picture: Option<Picture>,
}

/// What to load for the photo shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    /// Its size, and its quick picture.
    First,
    /// A picture this many pixels on its longer side, or the photo's full size if that's smaller.
    Side(u32),
}

/// What to load next for the photo `state` shows, when the picture it has is `have` pixels on
/// its longer side: nothing, until the photo is listed and the pane measured, or while the picture
/// will do. A fitted picture will do when it's at most 2% short, and shrinks to no less than half
/// its size, as GPUI draws without mipmaps and smaller would shimmer.
pub fn wanted(state: &ViewerState, have: Option<u32>) -> Option<Wanted> {
    state.position()?;
    if state.dimensions().is_none() {
        return Some(Wanted::First);
    }
    let size = state.picture_size()?;
    let enough = have.is_some_and(|have| match size {
        PictureSize::Fitted(_) => size.covered_by(have) && state.texture_side(have) == Some(have),
        PictureSize::Full(_) => size.covered_by(have),
    });
    let side = match size {
        PictureSize::Fitted(side) | PictureSize::Full(side) => side,
    };
    (!enough).then_some(Wanted::Side(side))
}

/// Reads the photo's size and its quick picture, at most `cap` pixels on its longer side. A photo
/// without one, such as a PNG, or whose one can't be read, has its size read from its headers.
pub fn load_first(path: &Path, cap: u32) -> Result<First, SharedString> {
    match preview(path, cap) {
        Ok(Some(made)) => Ok(First {
            size: (made.full_width, made.full_height),
            picture: Some(Picture::new(made.image)),
        }),
        Ok(None) | Err(_) => {
            let info = image_info(path).map_err(reason)?;
            Ok(First {
                size: (info.width, info.height),
                picture: None,
            })
        }
    }
}

/// Makes a picture of the photo `side` pixels on its longer side, from the smallest picture in
/// the file that covers it, or the photo's full size if that's smaller.
pub fn load_sized(path: &Path, side: u32) -> Result<Picture, SharedString> {
    thumbnail(path, side)
        .map(|made| Picture::new(made.image))
        .map_err(reason)
}

/// Why a photo can't be shown, in the words its tile uses.
fn reason(error: anyhow::Error) -> SharedString {
    error.root_cause().to_string().into()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use image::Rgba;
    use imangoe_core::browse::{Entry, EntryKind};
    use imangoe_core::format::ImageFormat;

    use super::*;

    /// The viewer open on the only photo of a folder, before it knows anything about it.
    fn opened() -> (ViewerState, PathBuf) {
        let path = PathBuf::from("photo.jpg");
        let entry = Entry {
            path: path.clone(),
            name: "photo.jpg".to_owned(),
            kind: EntryKind::Image(ImageFormat::Jpeg),
            size: None,
            modified: None,
        };
        (ViewerState::open(&[entry], &path).unwrap(), path)
    }

    /// The viewer on a photo of `width` by `height`, in a 900 by 600 pane at `scale`.
    fn viewing(width: u32, height: u32, scale: f32) -> ViewerState {
        let (mut state, path) = opened();
        state.resize(900.0, 600.0, scale);
        state.set_dimensions(&path, width, height);
        state
    }

    #[test]
    fn asks_for_the_size_first_then_a_picture_the_size_the_photo_is_drawn_at() {
        let (mut state, path) = opened();
        assert_eq!(wanted(&state, None), Some(Wanted::First));

        // The size alone isn't enough: the pane has to be measured too.
        state.set_dimensions(&path, 6192, 4128);
        assert_eq!(wanted(&state, None), None);

        state.resize(900.0, 600.0, 1.0);
        assert_eq!(wanted(&state, None), Some(Wanted::Side(900)));
    }

    #[test]
    fn a_quick_picture_will_do_when_it_is_nearly_the_size_the_photo_is_drawn_at() {
        // At 1.5x the 900 by 600 pane is 1350 by 900 screen pixels.
        let state = viewing(6192, 4128, 1.5);

        assert_eq!(wanted(&state, Some(1323)), None);
        assert_eq!(wanted(&state, Some(1322)), Some(Wanted::Side(1350)));
        // A JPEG's eighth-size picture is too small.
        assert_eq!(wanted(&state, Some(774)), Some(Wanted::Side(1350)));
    }

    #[test]
    fn a_picture_shrunk_past_half_its_size_is_made_again_smaller() {
        let state = viewing(6192, 4128, 1.0);

        assert_eq!(wanted(&state, Some(1800)), None);
        assert_eq!(wanted(&state, Some(1801)), Some(Wanted::Side(900)));
    }

    #[test]
    fn a_small_image_shows_at_its_own_size() {
        let state = viewing(30, 20, 1.0);

        assert_eq!(wanted(&state, None), Some(Wanted::Side(30)));
        assert_eq!(wanted(&state, Some(30)), None);
    }

    #[test]
    fn nothing_is_wanted_for_a_photo_no_longer_listed() {
        let mut state = viewing(6192, 4128, 1.0);

        state.update_entries(&[]);

        assert_eq!(wanted(&state, None), None);
    }

    #[test]
    fn loads_the_size_and_quick_picture_of_each_kind_of_file() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("a.png");
        RgbaImage::from_pixel(30, 20, Rgba([200, 60, 30, 255]))
            .save(&png)
            .unwrap();
        let hif = dir.path().join("c.hif");
        fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../core/tests/fixtures/a6700.hif"
            ),
            &hif,
        )
        .unwrap();
        let broken = dir.path().join("broken.jpg");
        fs::write(&broken, "not a photo").unwrap();

        // A PNG has no quick picture, only its size.
        let first = load_first(&png, 2000).unwrap();
        assert_eq!(first.size, (30, 20));
        assert!(first.picture.is_none());
        let picture = load_sized(&png, 30).unwrap();
        assert_eq!(picture.side, 30);
        assert_eq!(picture.image.size(0).width.0, 30);

        // The HIF's built-in 1616-pixel preview, no larger than asked for.
        let first = load_first(&hif, 1000).unwrap();
        assert_eq!(first.size, (6192, 4128));
        assert_eq!(first.picture.map(|picture| picture.side), Some(1000));

        let error = load_first(&broken, 1000).err().unwrap();
        assert_eq!(error.as_ref(), "not a JPEG, PNG, HEIF or ARW image");
    }
}
