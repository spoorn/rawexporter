//! The shape of an edit: the photo turned a quarter at a time and mirrored, then cropped.
//!
//! A [`Geometry`] says it for a photo of any size, and for every format of a shot alike: the crop
//! is kept as parts of the turned picture's width and height rather than as pixels, so it's the
//! same part of a fitted picture, of the full one, and of another format of the shot. A
//! [`Mapping`] works it out for a picture of a given size, saying which of its pixels each pixel
//! of the frame, the picture turned and cropped, is; [`gather`] makes the frame of a picture
//! with it.

use crate::parallel::{self, BYTES_PER_COPY, COPYING};

/// How finely a crop's edges are kept: on a grid of 2⁻³² of the picture's width and height. Whole
/// pixels of any picture round back from it exactly, and on it the turns and mirrors, `1 − x`,
/// are exact, so a crop turned and turned back is the crop it was.
const GRID: f64 = 4_294_967_296.0;

/// `part` on the grid crops are kept on.
fn on_grid(part: f64) -> f64 {
    (part * GRID).round() / GRID
}

/// How a picture is turned and mirrored: mirrored left to right first, if it's mirrored, then
/// turned clockwise a quarter at a time. Each of the eight ways a picture can lie is one of these.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Turn {
    /// Quarter turns clockwise, 0 to 3.
    quarters: u8,
    mirrored: bool,
}

impl Turn {
    /// Mirrored left to right with `mirrored`, then turned clockwise `quarters` quarter turns.
    pub fn new(quarters: u8, mirrored: bool) -> Self {
        Self {
            quarters: quarters % 4,
            mirrored,
        }
    }

    /// The quarter turns clockwise it turns the picture after mirroring it, 0 to 3.
    pub fn quarters(self) -> u8 {
        self.quarters
    }

    pub fn is_mirrored(self) -> bool {
        self.mirrored
    }

    /// Whether it leaves a picture as it is.
    pub fn is_none(self) -> bool {
        self == Self::default()
    }

    /// This turn, then the picture turned a quarter clockwise, with `clockwise`, or anticlockwise.
    pub fn rotated(self, clockwise: bool) -> Self {
        Self::new(self.quarters + if clockwise { 1 } else { 3 }, self.mirrored)
    }

    /// This turn, then the picture mirrored as it shows then: left to right, with `horizontally`,
    /// or top to bottom. Mirroring after a turn is mirroring the other way before it.
    pub fn flipped(self, horizontally: bool) -> Self {
        // Mirroring left to right turns the turns before it the other way round; mirroring top to
        // bottom is mirroring left to right and turning a half.
        let quarters = (if horizontally { 4 } else { 6 }) - self.quarters;
        Self::new(quarters, !self.mirrored)
    }

    /// Whether it swaps a picture's width and height.
    pub fn swaps(self) -> bool {
        self.quarters % 2 == 1
    }

    /// The size of a picture `(width, height)` once it's turned.
    pub fn size(self, (width, height): (u32, u32)) -> (u32, u32) {
        if self.swaps() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Where a point of the upright picture is in the turned one, each from 0 to 1 across and
    /// down.
    fn forward(self, (mut x, mut y): (f64, f64)) -> (f64, f64) {
        if self.mirrored {
            x = 1.0 - x;
        }
        for _ in 0..self.quarters {
            (x, y) = (1.0 - y, x);
        }
        (x, y)
    }

    /// Where a point of the turned picture is in the upright one, each from 0 to 1.
    fn back(self, (mut x, mut y): (f64, f64)) -> (f64, f64) {
        for _ in 0..self.quarters {
            (x, y) = (y, 1.0 - x);
        }
        if self.mirrored {
            x = 1.0 - x;
        }
        (x, y)
    }

    /// The pixel of an upright picture that's at `(x, y)` of it turned, which is `size` across
    /// and down: each a whole pixel, any number, as it's worked out by steps.
    fn back_pixel(self, (mut x, mut y): (i64, i64), size: (i64, i64)) -> (i64, i64) {
        let (mut width, mut height) = size;
        for _ in 0..self.quarters {
            // Before a quarter turn clockwise, the picture was `height` wide and `width` high.
            (x, y) = (y, width - 1 - x);
            (width, height) = (height, width);
        }
        if self.mirrored {
            x = width - 1 - x;
        }
        (x, y)
    }
}

/// The part of a picture kept: its edges as parts of the picture's width and height from its top
/// left, from 0 to 1, the left before the right and the top before the bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Default for Crop {
    fn default() -> Self {
        Self::WHOLE
    }
}

impl Crop {
    /// The whole picture.
    pub const WHOLE: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 1.0,
        bottom: 1.0,
    };

    pub fn is_whole(&self) -> bool {
        *self == Self::WHOLE
    }

    /// How much of the picture's width and height it keeps.
    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn height(&self) -> f64 {
        self.bottom - self.top
    }

    /// Its edges in a picture `(width, height)`, as whole pixels from its top left: left, top,
    /// right and bottom, at least a pixel apart each way, within the picture.
    pub fn pixels(&self, (width, height): (u32, u32)) -> [u32; 4] {
        let edges = |start: f64, end: f64, length: u32| {
            let at = |part: f64| {
                let part = if part.is_finite() { part } else { 0.0 };
                (part.clamp(0.0, 1.0) * f64::from(length)).round() as u32
            };
            let first = at(start).min(length.saturating_sub(1));
            (first, at(end).clamp((first + 1).min(length), length))
        };
        let (left, right) = edges(self.left, self.right, width);
        let (top, bottom) = edges(self.top, self.bottom, height);
        [left, top, right, bottom]
    }

    /// The crop of whole pixels `[left, top, right, bottom]` of a picture `(width, height)`, on
    /// the grid crops are kept on.
    pub fn of_pixels([left, top, right, bottom]: [u32; 4], (width, height): (u32, u32)) -> Self {
        let part = |at: u32, length: u32| on_grid(f64::from(at) / f64::from(length.max(1)));
        Self {
            left: part(left, width),
            top: part(top, height),
            right: part(right, width),
            bottom: part(bottom, height),
        }
    }

    /// The crop that keeps the same part of a picture turned as `turn` says, from one kept turned
    /// as `from` says, on the grid crops are kept on.
    fn carried(&self, from: Turn, turn: Turn) -> Self {
        let corners = [(self.left, self.top), (self.right, self.bottom)]
            .map(|corner| turn.forward(from.back(corner)));
        let [(x0, y0), (x1, y1)] = corners;
        Self {
            left: on_grid(x0.min(x1)),
            top: on_grid(y0.min(y1)),
            right: on_grid(x0.max(x1)),
            bottom: on_grid(y0.max(y1)),
        }
    }
}

/// How an edit shapes the photo: turned and mirrored as `turn` says, then cropped to `crop`, a
/// part of the picture as it's turned. Its default leaves the photo as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Geometry {
    pub turn: Turn,
    pub crop: Crop,
}

impl Geometry {
    /// Whether it leaves a photo as it is.
    pub fn is_identity(&self) -> bool {
        self.turn.is_none() && self.crop.is_whole()
    }

    /// The same turn, keeping the whole picture: what the crop tool shows the crop over.
    pub fn uncropped(&self) -> Self {
        Self {
            turn: self.turn,
            crop: Crop::WHOLE,
        }
    }

    /// The size of the frame of a picture `size`: the picture turned, then cropped.
    pub fn frame(&self, size: (u32, u32)) -> (u32, u32) {
        let mapping = self.mapping(size);
        (mapping.width, mapping.height)
    }

    /// The geometry with the picture turned as `turn` says, its crop keeping the same part of the
    /// picture.
    pub fn with_turn(&self, turn: Turn) -> Self {
        Self {
            turn,
            crop: self.crop.carried(self.turn, turn),
        }
    }

    /// The geometry with what it shows turned a quarter clockwise, with `clockwise`, or
    /// anticlockwise: the crop turns with it.
    pub fn rotated(&self, clockwise: bool) -> Self {
        self.with_turn(self.turn.rotated(clockwise))
    }

    /// The geometry with what it shows mirrored, left to right with `horizontally`, or top to
    /// bottom: the crop is mirrored with it.
    pub fn flipped(&self, horizontally: bool) -> Self {
        self.with_turn(self.turn.flipped(horizontally))
    }

    /// The part of the upright picture it keeps, as parts of its width and height.
    pub fn upright_crop(&self) -> Crop {
        self.crop.carried(self.turn, Turn::default())
    }

    /// Where the point `(x, y)` of the frame, as parts of its width and height from its top left,
    /// is in the upright picture, as parts of its width and height: in the turned picture by the
    /// crop, then turned back.
    pub fn upright_point(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let crop = self.crop;
        self.turn
            .back((crop.left + x * crop.width(), crop.top + y * crop.height()))
    }

    /// Where the point `(x, y)` of the upright picture, as parts of its width and height, is in
    /// the frame, as parts of its width and height, outside 0 to 1 where the crop leaves it out.
    pub fn frame_point(&self, point: (f64, f64)) -> (f64, f64) {
        let (x, y) = self.turn.forward(point);
        let crop = self.crop;
        (
            (x - crop.left) / crop.width(),
            (y - crop.top) / crop.height(),
        )
    }

    /// Which pixel of an upright picture `size` each pixel of its frame is.
    pub fn mapping(&self, size: (u32, u32)) -> Mapping {
        let [left, top, right, bottom] = self.upright_crop().pixels(size);
        let kept = (i64::from(right - left), i64::from(bottom - top));
        let (width, height) = self.turn.size((right - left, bottom - top));
        let framed = (i64::from(width), i64::from(height));
        let at = |x: i64, y: i64| self.turn.back_pixel((x, y), framed);
        let origin = at(0, 0);
        let (across, down) = (at(1, 0), at(0, 1));
        // Within the part kept, which a whole-pixel step through the frame stays in, unless the
        // picture is empty, which has no pixel to start from.
        let empty = kept.0 == 0 || kept.1 == 0;
        debug_assert!(
            empty || ((0..kept.0).contains(&origin.0) && (0..kept.1).contains(&origin.1))
        );
        Mapping {
            width,
            height,
            source_width: size.0,
            origin: (origin.0 + i64::from(left), origin.1 + i64::from(top)),
            across: (across.0 - origin.0, across.1 - origin.1),
            down: (down.0 - origin.0, down.1 - origin.1),
        }
    }
}

/// Which pixel of a picture each pixel of its frame is, for a picture of one size, as a
/// [`Geometry`] works it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mapping {
    /// The frame's size.
    width: u32,
    height: u32,
    /// The width of the picture it's of, which a pixel's place among its rows needs.
    source_width: u32,
    /// The picture's pixel at the frame's top left, and how far the picture's pixel moves for a
    /// step across the frame and one down it, across and down the picture.
    origin: (i64, i64),
    across: (i64, i64),
    down: (i64, i64),
}

impl Mapping {
    /// The frame's size.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The picture's pixel at `(x, y)` of the frame.
    pub fn source_of(&self, x: u32, y: u32) -> (u32, u32) {
        let (x, y) = (i64::from(x), i64::from(y));
        let source_x = self.origin.0 + x * self.across.0 + y * self.down.0;
        let source_y = self.origin.1 + x * self.across.1 + y * self.down.1;
        (source_x as u32, source_y as u32)
    }

    /// The place among the picture's pixels, row by row from its top left, of the first pixel of
    /// row `y` of the frame, when the row's pixels lie side by side there, left to right, as they
    /// do unless the picture is turned or mirrored: such a row is read as a run, which is
    /// quicker than pixel by pixel.
    pub fn run(&self, y: u32) -> Option<usize> {
        (self.across == (1, 0)).then(|| {
            let (x, row) = self.source_of(0, y);
            row as usize * self.source_width as usize + x as usize
        })
    }

    /// The place among the picture's pixels, row by row from its top left, of each pixel of row
    /// `y` of the frame, from its left.
    pub fn row(&self, y: u32) -> impl Iterator<Item = usize> + use<> {
        let width = i64::from(self.source_width);
        let (x, row) = self.source_of(0, y);
        let start = i64::from(row) * width + i64::from(x);
        let step = self.across.1 * width + self.across.0;
        (0..i64::from(self.width)).map(move |x| (start + x * step) as usize)
    }
}

/// The frame of `pixels`, a picture of `channels` samples a pixel row by row from its top left,
/// of the size `mapping` was worked out for: a new picture of the mapping's size. Shares the work
/// out among threads for a large one.
pub fn gather<T: Copy + Default + Send + Sync>(
    pixels: &[T],
    channels: usize,
    mapping: &Mapping,
) -> Vec<T> {
    let (width, height) = mapping.size();
    let row = width as usize * channels;
    let mut frame = vec![T::default(); row * height as usize];
    let bytes = frame.len() * size_of::<T>();
    let threads = parallel::threads(bytes, BYTES_PER_COPY, COPYING);
    parallel::in_parallel(&mut frame, row.max(1), threads, |first, rows| {
        for (y, line) in (first..).zip(rows.chunks_exact_mut(row.max(1))) {
            let y = y as u32;
            match mapping.run(y) {
                Some(start) => line.copy_from_slice(&pixels[start * channels..][..row]),
                None => {
                    for (to, from) in line.chunks_exact_mut(channels).zip(mapping.row(y)) {
                        to.copy_from_slice(&pixels[from * channels..][..channels]);
                    }
                }
            }
        }
    });
    frame
}

#[cfg(test)]
mod tests {
    use image::{GenericImageView as _, RgbaImage, imageops};

    use super::*;

    /// A picture whose every pixel is its own: its place in red and green, and a mark in blue.
    fn numbered(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([x as u8, y as u8, 7, 255])
        })
    }

    /// Every turn there is, each once.
    fn every_turn() -> Vec<Turn> {
        (0..4)
            .flat_map(|quarters| [false, true].map(|mirrored| Turn::new(quarters, mirrored)))
            .collect()
    }

    /// `picture` turned as `turn` says, by `image`'s own turns and mirrors.
    fn turned_by_image(picture: &RgbaImage, turn: Turn) -> RgbaImage {
        let mut picture = if turn.is_mirrored() {
            imageops::flip_horizontal(picture)
        } else {
            picture.clone()
        };
        for _ in 0..turn.quarters() {
            picture = imageops::rotate90(&picture);
        }
        picture
    }

    fn framed(picture: &RgbaImage, geometry: &Geometry) -> RgbaImage {
        let mapping = geometry.mapping(picture.dimensions());
        let (width, height) = mapping.size();
        RgbaImage::from_raw(width, height, gather(picture.as_raw(), 4, &mapping)).unwrap()
    }

    #[test]
    fn each_turn_turns_as_the_image_crate_does() {
        let picture = numbered(5, 3);
        for turn in every_turn() {
            let geometry = Geometry {
                turn,
                ..Geometry::default()
            };
            let frame = framed(&picture, &geometry);
            assert_eq!(frame, turned_by_image(&picture, turn), "{turn:?}");
            assert_eq!(geometry.frame((5, 3)), frame.dimensions());
        }
    }

    #[test]
    fn rotating_and_flipping_turn_what_shows() {
        let picture = numbered(4, 3);
        let shows = |turn: Turn| turned_by_image(&picture, turn);
        for turn in every_turn() {
            let now = shows(turn);
            assert_eq!(
                shows(turn.rotated(true)),
                imageops::rotate90(&now),
                "{turn:?}"
            );
            assert_eq!(
                shows(turn.rotated(false)),
                imageops::rotate270(&now),
                "{turn:?}"
            );
            assert_eq!(
                shows(turn.flipped(true)),
                imageops::flip_horizontal(&now),
                "{turn:?}"
            );
            assert_eq!(
                shows(turn.flipped(false)),
                imageops::flip_vertical(&now),
                "{turn:?}"
            );
            // Four quarter turns, or two flips, come back to where they started.
            let round = turn.rotated(true).rotated(true).rotated(true).rotated(true);
            assert_eq!(round, turn);
            assert_eq!(turn.flipped(true).flipped(true), turn);
            assert_eq!(turn.flipped(false).flipped(false), turn);
        }
    }

    #[test]
    fn a_crop_keeps_its_part_of_the_turned_picture() {
        let picture = numbered(8, 6);
        // The left half's top two thirds of the picture turned a quarter clockwise: 6 by 8.
        let geometry = Geometry {
            turn: Turn::new(1, false),
            crop: Crop {
                left: 0.0,
                top: 0.0,
                right: 0.5,
                bottom: 0.75,
            },
        };

        let frame = framed(&picture, &geometry);

        let whole = turned_by_image(&picture, geometry.turn);
        assert_eq!(frame.dimensions(), (3, 6));
        assert_eq!(frame, whole.view(0, 0, 3, 6).to_image());
        assert!(!geometry.is_identity());
        assert!(Geometry::default().is_identity());
    }

    #[test]
    fn a_crop_turns_and_mirrors_with_the_picture() {
        let picture = numbered(9, 6);
        let start = Geometry {
            turn: Turn::default(),
            crop: Crop::of_pixels([1, 2, 7, 5], (9, 6)),
        };
        let shown = framed(&picture, &start);
        for geometry in [
            start.rotated(true),
            start.rotated(false),
            start.flipped(true),
            start.flipped(false),
            start.rotated(true).flipped(true).rotated(true),
        ] {
            // The same pixels of the picture, turned as the frame is.
            let frame = framed(&picture, &geometry);
            let relative = geometry.turn;
            assert_eq!(frame, turned_by_image(&shown, relative), "{geometry:?}");
        }
    }

    #[test]
    fn whole_pixels_of_a_crop_stay_whole() {
        let size = (6192, 4128);
        let crop = Crop::of_pixels([413, 7, 5000, 4127], size);
        assert_eq!(crop.pixels(size), [413, 7, 5000, 4127]);
        let geometry = Geometry {
            turn: Turn::new(3, true),
            crop,
        };
        // Turned and back, through the upright picture, the pixels are the same.
        let upright = geometry.mapping((4128, 6192));
        assert_eq!(upright.size(), (4587, 4120));
        assert_eq!(geometry.frame((4128, 6192)), (4587, 4120));
        // A crop never keeps less than a pixel, nor more than the picture.
        let thin = Crop {
            left: 0.5,
            top: 0.2,
            right: 0.5,
            bottom: 9.0,
        };
        assert_eq!(thin.pixels((10, 10)), [5, 2, 6, 10]);
        let past = Crop {
            left: 1.0,
            top: f64::NAN,
            right: 1.0,
            bottom: 0.0,
        };
        assert_eq!(past.pixels((10, 4)), [9, 0, 10, 1]);
    }

    #[test]
    fn a_crop_turned_and_turned_back_is_the_crop_it_was() {
        // Edges a tenth of the way in, which floating point can't hold exactly.
        let start = Geometry {
            turn: Turn::default(),
            crop: Crop::of_pixels([619, 413, 5573, 3715], (6192, 4128)),
        };
        assert_eq!(start.rotated(true).rotated(false), start);
        assert_eq!(start.rotated(false).rotated(true), start);
        let mut turned = start;
        for _ in 0..4 {
            turned = turned.rotated(true);
        }
        assert_eq!(turned, start);
        assert_eq!(start.flipped(true).flipped(true), start);
        assert_eq!(
            start
                .flipped(false)
                .rotated(true)
                .flipped(false)
                .rotated(true),
            start
        );
        assert_eq!(start.crop.pixels((6192, 4128)), [619, 413, 5573, 3715]);
    }

    #[test]
    fn a_point_of_the_frame_is_in_the_pixel_the_frame_shows_there() {
        let size = (9, 6);
        let crops = [Crop::WHOLE, Crop::of_pixels([2, 1, 8, 5], size)];
        for turn in every_turn() {
            for crop in crops {
                // A crop of whole pixels of the upright picture, kept turned.
                let geometry = Geometry {
                    turn: Turn::default(),
                    crop,
                }
                .with_turn(turn);
                let mapping = geometry.mapping(size);
                let (width, height) = mapping.size();
                for y in 0..height {
                    for x in 0..width {
                        let middle = (
                            (f64::from(x) + 0.5) / f64::from(width),
                            (f64::from(y) + 0.5) / f64::from(height),
                        );
                        let (across, down) = geometry.upright_point(middle);
                        let pixel = (
                            (across * f64::from(size.0)).floor() as u32,
                            (down * f64::from(size.1)).floor() as u32,
                        );
                        assert_eq!(pixel, mapping.source_of(x, y), "{geometry:?} ({x}, {y})");
                        let (back_x, back_y) = geometry.frame_point((across, down));
                        assert!((back_x - middle.0).abs() < 1e-9, "{geometry:?}");
                        assert!((back_y - middle.1).abs() < 1e-9, "{geometry:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn an_empty_picture_has_an_empty_frame() {
        let turned = Geometry {
            turn: Turn::new(1, true),
            crop: Crop::of_pixels([1, 1, 3, 3], (4, 4)),
        };
        for size in [(0, 0), (0, 5), (5, 0)] {
            let mapping = turned.mapping(size);
            let (width, height) = mapping.size();
            assert!(width == 0 || height == 0, "{size:?}: {width} × {height}");
            assert!(gather::<u8>(&[], 4, &mapping).is_empty());
        }
    }

    #[test]
    fn a_row_of_the_frame_steps_through_the_picture() {
        let geometry = Geometry {
            turn: Turn::new(1, false),
            crop: Crop::WHOLE,
        };
        let mapping = geometry.mapping((3, 2));
        // Turned a quarter clockwise, the frame's top row is the picture's left column, from the
        // bottom up.
        assert_eq!(mapping.size(), (2, 3));
        assert_eq!(mapping.row(0).collect::<Vec<_>>(), [3, 0]);
        assert_eq!(mapping.row(2).collect::<Vec<_>>(), [5, 2]);
        assert_eq!(mapping.source_of(1, 2), (2, 0));
        assert_eq!(mapping.run(0), None, "turned, a row isn't a run");
        // Cropped alone, each row is a run of the picture's, from the crop's left.
        let cropped = Geometry {
            turn: Turn::default(),
            crop: Crop::of_pixels([1, 1, 3, 2], (3, 2)),
        };
        let mapping = cropped.mapping((3, 2));
        assert_eq!(mapping.run(0), Some(4));
        assert_eq!(mapping.row(0).collect::<Vec<_>>(), [4, 5]);
    }

    #[test]
    fn gathers_a_large_picture_on_threads_as_on_one() {
        // Over 20 MB of pixels: shared out among threads, where there are cores for them.
        let picture = numbered(3000, 2000);
        let geometry = Geometry {
            turn: Turn::new(3, true),
            crop: Crop::of_pixels([10, 20, 1990, 2900], (2000, 3000)),
        };
        let frame = framed(&picture, &geometry);
        let mapping = geometry.mapping(picture.dimensions());
        assert_eq!(frame.dimensions(), mapping.size());
        for (x, y, pixel) in frame.enumerate_pixels().step_by(997) {
            let (source_x, source_y) = mapping.source_of(x, y);
            assert_eq!(pixel, picture.get_pixel(source_x, source_y));
        }
    }
}
