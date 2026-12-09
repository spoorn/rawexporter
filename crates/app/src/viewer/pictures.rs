//! The viewer's pictures of a photo and how they're made, in the background. A photo shows first
//! as the quick picture built into it, if it has one, then as one fitted to its cell. Zoomed in
//! past Fit, it's decoded at its full size, and below 50% it's drawn from a copy of that shrunk
//! to the zoom: GPUI draws without mipmaps, so a picture drawn at less than half its size would
//! shimmer. [`wanted`] works out what's needed next for each photo shown, [`wanted_ahead`] what
//! to make ahead for the photos next to them, and [`best`] which picture to draw.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;
use std::slice;
use std::sync::{Arc, OnceLock};

use gpui_kit::{RenderImage, SharedString};
use image::{Frame, ImageBuffer, Rgba, RgbaImage, imageops};
use imangoe_core::geometry::{Geometry, gather};
use imangoe_core::grade::{ChannelOrder, Edit, Histogram, Lut, Pipeline, looks};
use imangoe_core::info::image_info;
use imangoe_core::retouch::{self, Patches, PhotoKey, Retouch};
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

/// What to make for the photo shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    /// Its size, and its quick picture.
    First,
    /// A picture fitted to the pane, this many pixels on its longer side.
    Fitted(u32),
    /// The photo at its full size, or this many pixels on its longer side if that's smaller.
    Full(u32),
    /// The full picture shrunk to this many pixels on its longer side: the size it's drawn at.
    Scaled(u32),
}

/// The longer sides of the pictures the viewer has of the photo shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Have {
    pub fitted: Option<u32>,
    pub full: Option<u32>,
    pub scaled: Option<u32>,
}

/// What to make next for the photo at `path`, one of those `state` shows, when it `has` these
/// pictures: nothing, until the photo is listed, the pane measured and the size of the photo the
/// zoom follows read, or while what it has will do.
///
/// - At Fit, a picture fitted to its cell. One at most 2% short will do, and one at most twice
///   the size, as the camera's 1616-pixel preview does on a 1080p screen.
/// - Zoomed in past Fit, the full picture, which is drawn as it is from 50% up.
/// - Below 50%, a copy of the full picture the size it's drawn at.
pub fn wanted(state: &ViewerState, path: &Path, has: Have) -> Option<Wanted> {
    if !state.shot().contains(&path) {
        return None;
    }
    if state.size_of(path).is_none() {
        return Some(Wanted::First);
    }
    match state.picture_size_of(path)? {
        PictureSize::Fitted(side) => fitted_wanted(side, has.fitted),
        PictureSize::Full(side) => {
            // A photo no larger than its cell has its full picture fitted already.
            let Some(full) = has.full.or(has.fitted.filter(|&fitted| fitted >= side)) else {
                return Some(Wanted::Full(side));
            };
            let drawn = state.drawn_side_of(path)?;
            if clean(full, drawn) {
                return None;
            }
            let enough = has
                .scaled
                .is_some_and(|scaled| sharp(scaled, drawn) && clean(scaled, drawn));
            (!enough).then_some(Wanted::Scaled(drawn))
        }
    }
}

/// What to make next for a photo next to the ones `state` shows, so that a step to it shows at
/// once what Fit draws of it in the same pane: its size and quick picture, then, if that won't do,
/// a picture fitted to its cell, the pane split for the `photos` photos of its shot. It has
/// `dimensions`, once read, and a fitted picture `fitted` pixels long.
pub fn wanted_ahead(
    state: &ViewerState,
    photos: usize,
    dimensions: Option<(u32, u32)>,
    fitted: Option<u32>,
) -> Option<Wanted> {
    let Some(dimensions) = dimensions else {
        return Some(Wanted::First);
    };
    fitted_wanted(state.fit_side(dimensions, photos)?, fitted)
}

/// What Fit needs to draw a photo `side` pixels long, with a picture `fitted` pixels long: nothing
/// if that's at most 2% short and drawn at half its size or more, else a picture fitted to the
/// pane.
fn fitted_wanted(side: u32, fitted: Option<u32>) -> Option<Wanted> {
    let size = PictureSize::Fitted(side);
    let enough = fitted.is_some_and(|fitted| size.covered_by(fitted) && clean(fitted, side));
    (!enough).then_some(Wanted::Fitted(side))
}

/// Which of the pictures with these longer sides to draw `drawn` pixels long: the sharpest of
/// those drawn at half their size or more, the smaller of two as sharp; if each would be drawn
/// smaller than that, the smallest.
pub fn best(drawn: u32, sides: &[Option<u32>]) -> Option<usize> {
    let pictures = sides
        .iter()
        .enumerate()
        .filter_map(|(index, side)| side.map(|side| (index, side)));
    pictures
        .clone()
        .filter(|&(_, side)| clean(side, drawn))
        .max_by_key(|&(_, side)| (side.min(drawn), Reverse(side)))
        .or_else(|| pictures.min_by_key(|&(_, side)| side))
        .map(|(index, _)| index)
}

/// Whether a picture `side` pixels long looks sharp drawn `drawn` long: at most 2% short.
fn sharp(side: u32, drawn: u32) -> bool {
    u64::from(side) * 100 >= u64::from(drawn) * 98
}

/// Whether a picture `side` pixels long is drawn at half its size or more, so it doesn't shimmer.
fn clean(side: u32, drawn: u32) -> bool {
    u64::from(side) <= u64::from(drawn) * 2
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

/// A copy of `source` `side` pixels on its longer side, never larger, made from the pixels it has
/// rather than from the file. Its pixels are BGRA, which shrinking doesn't mind.
pub fn shrink(source: &Picture, side: u32) -> Option<Picture> {
    let size = source.image.size(0);
    let width = u32::try_from(size.width.0).ok()?;
    let height = u32::try_from(size.height.0).ok()?;
    let pixels =
        ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(width, height, source.image.as_bytes(0)?)?;
    let (target_width, target_height) = fit(width, height, side);
    let shrunk = imageops::thumbnail(&pixels, target_width, target_height);
    Some(Picture {
        side: target_width.max(target_height),
        image: Arc::new(RenderImage::new([Frame::new(shrunk)])),
    })
}

/// A copy of `source` as `pipeline` grades it, through its `table`, for the screen: its vignette
/// and grain as they look on a picture `scale` of the photo's full size. Its pixels are BGRA, as
/// the source's are. Comes with how many of its pixels have each level, before the vignette and
/// grain. About 5 ms through the table for a picture fitted to a 1440p screen, on 28 cores.
pub fn graded(
    source: &Picture,
    pipeline: &Pipeline,
    table: &Lut,
    scale: f64,
) -> Option<(Picture, Histogram)> {
    edited(
        source,
        &Geometry::default(),
        Some((pipeline, table, &[])),
        true,
        scale,
    )
}

/// A copy of `source`, a picture of the whole photo, upright, `full` at the photo's full size,
/// with `retouches` made of it as they'd be at the full size, scaled: a Remove's patch as
/// `patches` keeps it for `photo`, the photo's file, or until one's made, the one it had last,
/// as `landed` names it, or else nothing. Its pixels are BGRA, as the source's are.
pub fn retouched(
    source: &Picture,
    full: (u32, u32),
    retouches: &[Retouch],
    patches: &Patches,
    photo: &PhotoKey,
    landed: &HashMap<u64, u64>,
) -> Option<Picture> {
    let size = source.image.size(0);
    let width = u32::try_from(size.width.0).ok()?;
    let height = u32::try_from(size.height.0).ok()?;
    let mut pixels = source.image.as_bytes(0)?.to_vec();
    let order = ChannelOrder::Bgra;
    retouch::apply_scaled(
        &mut pixels,
        (width, height),
        order,
        full,
        retouches,
        patches,
        photo,
        landed,
    );
    let retouched = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, pixels)?;
    Some(Picture {
        side: width.max(height),
        image: Arc::new(RenderImage::new([Frame::new(retouched)])),
    })
}

/// An edit's colors worked out for the screen: its pipeline, its table, and the tables of its
/// local adjustments, in turn.
pub struct Grading {
    pub pipeline: Pipeline,
    pub table: Lut,
    pub locals: Vec<Lut>,
}

impl Grading {
    /// `edit`'s, a few milliseconds' work for each table.
    pub fn of(edit: &Edit) -> Self {
        let pipeline = Pipeline::new(edit);
        let table = pipeline.lut();
        let locals = pipeline.local_luts();
        Self {
            pipeline,
            table,
            locals,
        }
    }
}

/// A copy of `source`, a picture of the whole photo, as an edit shows it, for the screen: the
/// part `geometry` keeps, turned as it says, then, with `grading`, a pipeline with its table and
/// its local adjustments', graded through its table, each local adjustment's mixed in as far as
/// its area covers each pixel, with the grain, and the vignette with `vignette`, as they look on
/// a picture `scale` of the photo's full size, measured from that frame. Its pixels are BGRA, as
/// the source's are. Comes with how many of its pixels have each level, before the vignette and
/// grain.
pub fn edited(
    source: &Picture,
    geometry: &Geometry,
    grading: Option<(&Pipeline, &Lut, &[Lut])>,
    vignette: bool,
    scale: f64,
) -> Option<(Picture, Histogram)> {
    let (mut pixels, width, height) = framed_pixels(source, geometry)?;
    let histogram = match grading {
        Some((pipeline, table, locals)) => {
            let histogram = if pipeline.has_locals() {
                let size = source.image.size(0);
                let size = (
                    u32::try_from(size.width.0).ok()?,
                    u32::try_from(size.height.0).ok()?,
                );
                let masks = pipeline.local_masks(size, &geometry.mapping(size));
                let mixed: Vec<(&Lut, &[f32])> = locals
                    .iter()
                    .zip(&masks)
                    .filter_map(|(table, mask)| Some((table, mask.as_deref()?)))
                    .collect();
                table.apply_mixed(&mut pixels, ChannelOrder::Bgra, &mixed)
            } else {
                table.apply(&mut pixels, ChannelOrder::Bgra)
            };
            let (across, down) = (width as usize, height as usize);
            if vignette {
                pipeline.add_effects(&mut pixels, across, down, ChannelOrder::Bgra, scale);
            } else {
                pipeline.add_grain(&mut pixels, across, down, ChannelOrder::Bgra, scale);
            }
            histogram
        }
        None => Histogram::of(&pixels, ChannelOrder::Bgra),
    };
    let edited = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, pixels)?;
    let picture = Picture {
        side: width.max(height),
        image: Arc::new(RenderImage::new([Frame::new(edited)])),
    };
    Some((picture, histogram))
}

/// A copy of the part of `source` that `geometry` keeps, turned as it says, as it is otherwise.
pub fn framed(source: &Picture, geometry: &Geometry) -> Option<Picture> {
    if geometry.is_identity() {
        return Some(source.clone());
    }
    let (pixels, width, height) = framed_pixels(source, geometry)?;
    let framed = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, pixels)?;
    Some(Picture {
        side: width.max(height),
        image: Arc::new(RenderImage::new([Frame::new(framed)])),
    })
}

/// The pixels of the part of `source` that `geometry` keeps, turned as it says, with their width
/// and height.
fn framed_pixels(source: &Picture, geometry: &Geometry) -> Option<(Vec<u8>, u32, u32)> {
    let size = source.image.size(0);
    let width = u32::try_from(size.width.0).ok()?;
    let height = u32::try_from(size.height.0).ok()?;
    let bytes = source.image.as_bytes(0)?;
    if geometry.is_identity() {
        return Some((bytes.to_vec(), width, height));
    }
    let mapping = geometry.mapping((width, height));
    let (framed_width, framed_height) = mapping.size();
    Some((gather(bytes, 4, &mapping), framed_width, framed_height))
}

/// How many of `picture`'s pixels have each level, as it is.
pub fn histogram(picture: &Picture) -> Option<Histogram> {
    Some(Histogram::of(
        picture.image.as_bytes(0)?,
        ChannelOrder::Bgra,
    ))
}

/// Each built-in look worked out, with its table, in the order of [`looks`]. They're the same for
/// every photo, so they're made once, the first time they're asked for: a few milliseconds each,
/// so ask off the UI thread.
pub fn look_grades() -> &'static [(Pipeline, Lut)] {
    static GRADES: OnceLock<Vec<(Pipeline, Lut)>> = OnceLock::new();
    GRADES.get_or_init(|| {
        looks()
            .iter()
            .map(|look| {
                let pipeline = Pipeline::of(slice::from_ref(&look.grade));
                let table = pipeline.lut();
                (pipeline, table)
            })
            .collect()
    })
}

/// The size with `width` by `height`'s shape whose longer side is `side`, or theirs if smaller.
fn fit(width: u32, height: u32, side: u32) -> (u32, u32) {
    let longer = width.max(height);
    if longer <= side {
        return (width.max(1), height.max(1));
    }
    let scale = f64::from(side) / f64::from(longer);
    let length = |pixels: u32| ((f64::from(pixels) * scale).round() as u32).clamp(1, side);
    (length(width), length(height))
}

/// Why a photo can't be shown, in the words its tile uses.
fn reason(error: anyhow::Error) -> SharedString {
    error.root_cause().to_string().into()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use imangoe_core::browse::{Entry, EntryKind};
    use imangoe_core::format::ImageFormat;

    use super::*;

    /// The photo the tests view.
    fn photo() -> &'static Path {
        Path::new("photo.jpg")
    }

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
        (ViewerState::open(&[entry], &path, false).unwrap(), path)
    }

    /// The viewer on a photo of `width` by `height`, in a 900 by 600 pane at `scale`.
    fn viewing(width: u32, height: u32, scale: f32) -> ViewerState {
        let (mut state, path) = opened();
        state.resize(900.0, 600.0, scale);
        state.set_dimensions(&path, width, height);
        state
    }

    fn fitted(side: u32) -> Have {
        Have {
            fitted: Some(side),
            ..Have::default()
        }
    }

    #[test]
    fn asks_for_the_size_first_then_a_picture_the_size_the_photo_is_drawn_at() {
        let (mut state, path) = opened();
        assert_eq!(
            wanted(&state, photo(), Have::default()),
            Some(Wanted::First)
        );

        // The size alone isn't enough: the pane has to be measured too.
        state.set_dimensions(&path, 6192, 4128);
        assert_eq!(wanted(&state, photo(), Have::default()), None);

        state.resize(900.0, 600.0, 1.0);
        assert_eq!(
            wanted(&state, photo(), Have::default()),
            Some(Wanted::Fitted(900))
        );
    }

    #[test]
    fn a_quick_picture_will_do_when_it_is_nearly_the_size_the_photo_is_drawn_at() {
        // At 1.5x the 900 by 600 pane is 1350 by 900 screen pixels.
        let state = viewing(6192, 4128, 1.5);

        assert_eq!(wanted(&state, photo(), fitted(1323)), None);
        assert_eq!(
            wanted(&state, photo(), fitted(1322)),
            Some(Wanted::Fitted(1350))
        );
        // A JPEG's eighth-size picture is too small.
        assert_eq!(
            wanted(&state, photo(), fitted(774)),
            Some(Wanted::Fitted(1350))
        );
    }

    #[test]
    fn a_picture_shrunk_past_half_its_size_is_made_again_smaller() {
        let state = viewing(6192, 4128, 1.0);

        assert_eq!(wanted(&state, photo(), fitted(1800)), None);
        assert_eq!(
            wanted(&state, photo(), fitted(1801)),
            Some(Wanted::Fitted(900))
        );
    }

    #[test]
    fn a_small_image_shows_at_its_own_size() {
        let state = viewing(30, 20, 1.0);

        assert_eq!(
            wanted(&state, photo(), Have::default()),
            Some(Wanted::Fitted(30))
        );
        assert_eq!(wanted(&state, photo(), fitted(30)), None);
    }

    #[test]
    fn nothing_is_wanted_for_a_photo_no_longer_listed() {
        let mut state = viewing(6192, 4128, 1.0);

        state.update_entries(&[]);

        assert_eq!(wanted(&state, photo(), Have::default()), None);
    }

    #[test]
    fn zoomed_in_it_wants_the_full_picture_and_below_half_a_copy_of_it() {
        // Fit is 900 pixels long, 14.5%.
        let mut state = viewing(6192, 4128, 1.0);
        state.zoom_to(0.25, None);
        let drawn = state.drawn_side().unwrap();
        assert_eq!(drawn, 1548);

        assert_eq!(
            wanted(&state, photo(), fitted(900)),
            Some(Wanted::Full(6192))
        );
        let full = Have {
            full: Some(6192),
            ..fitted(900)
        };
        assert_eq!(wanted(&state, photo(), full), Some(Wanted::Scaled(1548)));
        let scaled = Have {
            scaled: Some(1548),
            ..full
        };
        assert_eq!(wanted(&state, photo(), scaled), None);
        // A copy made at a lower zoom is too soft now: another is made.
        assert_eq!(
            wanted(
                &state,
                photo(),
                Have {
                    scaled: Some(1200),
                    ..full
                }
            ),
            Some(Wanted::Scaled(1548))
        );

        // From 50% up, the full picture is drawn as it is.
        state.zoom_to(0.5, None);
        assert_eq!(wanted(&state, photo(), full), None);
        state.zoom_to(4.0, None);
        assert_eq!(wanted(&state, photo(), full), None);
        // Back at Fit, the fitted picture will do again.
        state.zoom_to(0.1, None);
        assert_eq!(wanted(&state, photo(), fitted(900)), None);
    }

    #[test]
    fn a_small_photo_zoomed_in_needs_no_other_picture() {
        let mut state = viewing(30, 20, 1.0);

        state.zoom_to(4.0, None);

        assert_eq!(wanted(&state, photo(), fitted(30)), None);
    }

    #[test]
    fn asks_ahead_for_what_fit_would_draw_of_the_photos_next_to_it() {
        // The pane is 1350 by 900 screen pixels.
        let mut state = viewing(6192, 4128, 1.5);

        // First the size and quick picture, as for the photo shown.
        assert_eq!(wanted_ahead(&state, 1, None, None), Some(Wanted::First));
        // The camera's preview will do; an eighth of a JPEG won't.
        assert_eq!(
            wanted_ahead(&state, 1, Some((6192, 4128)), Some(1323)),
            None
        );
        assert_eq!(
            wanted_ahead(&state, 1, Some((6192, 4128)), Some(774)),
            Some(Wanted::Fitted(1350))
        );
        // A photo turned on its side fits by its height.
        assert_eq!(
            wanted_ahead(&state, 1, Some((4128, 6192)), None),
            Some(Wanted::Fitted(900))
        );
        // A small one shows at its own size.
        assert_eq!(wanted_ahead(&state, 1, Some((30, 20)), Some(30)), None);

        // Zoomed in on the photo shown, the next is still asked for as Fit draws it.
        state.zoom_to(1.0, None);
        assert_eq!(
            wanted_ahead(&state, 1, Some((6192, 4128)), Some(1323)),
            None
        );
    }

    #[test]
    fn asks_ahead_for_nothing_sized_before_the_pane_is_measured() {
        let (state, _) = opened();

        assert_eq!(wanted_ahead(&state, 1, None, None), Some(Wanted::First));
        assert_eq!(wanted_ahead(&state, 1, Some((6192, 4128)), None), None);
    }

    fn entry(name: &str) -> Entry {
        let path = PathBuf::from(name);
        Entry {
            kind: EntryKind::Image(ImageFormat::from_path(&path).unwrap()),
            path,
            name: name.to_owned(),
            size: None,
            modified: None,
        }
    }

    /// The viewer on `photo.jpg` with `photo.png` side by side, in two cells of 500 by 602, before
    /// it knows anything about them.
    fn side_by_side() -> ViewerState {
        let entries = [entry("photo.jpg"), entry("photo.png")];
        let mut state = ViewerState::open(&entries, photo(), true).unwrap();
        state.resize(1002.0, 602.0, 1.0);
        state
    }

    #[test]
    fn asks_for_each_photo_side_by_side_at_the_size_it_is_drawn() {
        let png = Path::new("photo.png");
        let mut state = side_by_side();
        state.set_dimensions(photo(), 6000, 4000);
        state.set_dimensions(png, 3000, 2000);

        // The PNG, half the JPEG's size, takes the same rectangle, a cell wide.
        assert_eq!(
            wanted(&state, photo(), Have::default()),
            Some(Wanted::Fitted(500))
        );
        assert_eq!(
            wanted(&state, png, Have::default()),
            Some(Wanted::Fitted(500))
        );

        // At 100% of the JPEG, the PNG is at 200%: its full picture is drawn as it is.
        state.zoom_to(1.0, None);
        assert_eq!(wanted(&state, png, fitted(500)), Some(Wanted::Full(3000)));
        let full = Have {
            full: Some(3000),
            ..fitted(500)
        };
        assert_eq!(wanted(&state, png, full), None);
        // At 20%, the PNG is drawn 1200 pixels long, from a copy of its full picture.
        state.zoom_to(0.2, None);
        assert_eq!(wanted(&state, png, full), Some(Wanted::Scaled(1200)));

        // Nothing for a photo that isn't shown.
        let other = Path::new("other.png");
        assert_eq!(wanted(&state, other, Have::default()), None);
    }

    #[test]
    fn a_photo_side_by_side_waits_for_the_size_of_the_one_the_zoom_follows() {
        let png = Path::new("photo.png");
        let mut state = side_by_side();
        state.set_dimensions(png, 3000, 2000);

        // The PNG's size is read, but it can't be placed until the JPEG's is.
        assert_eq!(wanted(&state, png, Have::default()), None);
        assert_eq!(
            wanted(&state, photo(), Have::default()),
            Some(Wanted::First)
        );

        state.set_dimensions(photo(), 6000, 4000);
        assert_eq!(
            wanted(&state, png, Have::default()),
            Some(Wanted::Fitted(500))
        );
    }

    #[test]
    fn asks_ahead_for_a_cell_of_the_shot_ahead() {
        // The 900 by 600 pane holds two cells of 449 by 600.
        let state = viewing(6192, 4128, 1.0);

        assert_eq!(
            wanted_ahead(&state, 2, Some((6192, 4128)), None),
            Some(Wanted::Fitted(449))
        );
    }

    #[test]
    fn draws_the_sharpest_picture_that_does_not_shimmer() {
        // Scaled, full and fitted pictures, as the viewer passes them.
        let fit_and_full = [None, Some(6192), Some(1280)];
        // At Fit, the fitted one; the full one would shimmer.
        assert_eq!(best(1054, &fit_and_full), Some(2));
        // Zoomed in below 50%, still the fitted one, soft, until a copy is made...
        assert_eq!(best(1858, &fit_and_full), Some(2));
        // ...and then the copy.
        assert_eq!(best(1858, &[Some(1858), Some(6192), Some(1280)]), Some(0));
        // From 50%, the full one.
        assert_eq!(best(3096, &[Some(1858), Some(6192), Some(1280)]), Some(1));
        assert_eq!(best(6192, &fit_and_full), Some(1));
        // Of two as sharp, the smaller.
        assert_eq!(best(900, &[Some(1000), None, Some(1616)]), Some(0));
        // When each would shimmer, the one that shimmers least.
        assert_eq!(best(500, &[None, Some(6192), Some(1616)]), Some(2));
        assert_eq!(best(500, &[None, None, None]), None);
    }

    #[test]
    fn shrinks_a_picture_from_its_own_pixels() {
        // Left half red, right half blue.
        let pixels = RgbaImage::from_fn(40, 20, |x, _| {
            if x < 20 {
                Rgba([200, 60, 30, 255])
            } else {
                Rgba([30, 60, 200, 255])
            }
        });
        let source = Picture::new(pixels);

        let shrunk = shrink(&source, 10).unwrap();

        assert_eq!(shrunk.side, 10);
        let size = shrunk.image.size(0);
        assert_eq!((size.width.0, size.height.0), (10, 5));
        // Still BGRA, as GPUI draws it.
        let bytes = shrunk.image.as_bytes(0).unwrap();
        assert_eq!(bytes[..4], [30, 60, 200, 255]);
        assert_eq!(bytes[36..40], [200, 60, 30, 255]);
        // Never larger than it is.
        assert_eq!(shrink(&source, 100).unwrap().side, 40);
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
