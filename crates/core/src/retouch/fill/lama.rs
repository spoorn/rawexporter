//! LaMa (Suvorov and others, 2022, "Resolution-robust Large Mask Inpainting with Fourier
//! Convolutions"), an AI model that fills holes, as a [`Fill`]: it makes out what's behind
//! something taken out of a photo, as a railing carried on behind a person, where the fill built
//! in copies whatever around the hole is most alike.
//!
//! LaMa fills a picture [`SIDE`] pixels square. It's given the square around the hole MI-GAN's
//! pipeline crops: as long as the hole's longer side and [`MARGIN`] each side of it, at least
//! [`SIDE`], centered on the hole and moved inside the picture. Where the picture is shorter than
//! the square, the part its edges cut is made up by reflection, the hole too, so the square keeps
//! its shape. The square is shrunk to [`SIDE`]: each pixel the mean of the pixels it covers that
//! aren't in the hole, as much as it covers them, and in the hole wherever any of the hole's pixels
//! is, so nothing of what's taken out is left for LaMa to make again. What LaMa fills is enlarged
//! back by Catmull-Rom's cubic and blended in through the hole's edge: its outermost pixels, which
//! the hole was widened by past what's taken out, keep some of the picture's own, as MI-GAN's
//! pipeline blends. A hole more than [`LONG`] times as long as it's wide, as a wire, is filled in
//! pieces about as long as it's wide, one after the other, each seeing those filled before it as
//! part of the picture; where two meet, neither keeps anything of what was taken out.
//!
//! LaMa has no randomness. The seed picks one of four ways of giving it the hole, in turn from 1,
//! a new Remove's seed, so filling again gives another fill: the square as it is, mirrored left to
//! right, [`WIDER`], taking in more around the hole, and both. Its work comes out the same, byte
//! for byte, on any number of threads: each pixel's sums are added in the same order whichever
//! thread adds them.

mod model;
#[cfg(windows)]
mod windows;

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Result, ensure};

pub use self::model::LamaModel;
use super::{Fill, Image, Level, Mask, PatchMatch, Rect, Region};
use crate::parallel;

/// How many pixels across and down LaMa fills.
pub const SIDE: usize = 512;
/// How far around a hole LaMa's square reaches at least, as MI-GAN's pipeline crops.
const MARGIN: u32 = 128;
/// How many times as long as it's wide a hole has to be to be filled in pieces: pieces of a hole
/// less long met with a seam where each was filled apart.
const LONG: u32 = 4;
/// The least a piece is long: its square is then [`SIDE`] long, shrunk not at all.
const PIECE_LEAST: u32 = SIDE as u32 - 2 * MARGIN;
/// The most pieces a hole is filled in, each a run of LaMa's: more, and each piece is longer.
const MOST_PIECES: u32 = 12;
/// How much longer the square is for the variants that take in more around the hole.
const WIDER: f64 = 1.5;
/// How many ways of giving LaMa the hole the seeds go through in turn.
const VARIANTS: u64 = 4;
/// How many pixels are worth a thread of their own, shrinking the square or blending a fill in.
const PER_THREAD: usize = 16_384;
/// The most threads worth shrinking or blending on, as memory sets the pace beyond them.
const MOST_THREADS: usize = 8;
/// The sums a pixel of the square shrunk across holds: its red, green and blue, each times how
/// much of it is outside the hole, how much is outside it, and how much is in it.
const SUMS: usize = 5;

/// A model that fills a hole as LaMa does. It's given a picture [`SIDE`] pixels square, its red,
/// green and blue each a plane of its own, one after the other, row by row, from 0 to 1 and black
/// in the hole, and the hole, a plane 1 where it is and 0 elsewhere; it gives the picture filled,
/// its planes as the picture's, from 0 to 255.
pub trait Inpaint: Send + Sync {
    fn inpaint(&self, image: Vec<f32>, hole: Vec<f32>) -> Result<Vec<f32>>;
}

/// LaMa as a fill, filling with its model, as the module says. A picture with alpha around the
/// hole, which LaMa doesn't fill, and a hole its model fails on, are filled by the fill built in,
/// why it failed kept to tell of ([`Lama::trouble`]).
#[derive(Clone)]
pub struct Lama {
    model: Arc<dyn Inpaint>,
    trouble: Arc<Mutex<Option<String>>>,
}

impl Lama {
    /// LaMa filling with `model`.
    pub fn new(model: Arc<dyn Inpaint>) -> Self {
        Self::telling(model, Arc::default())
    }

    /// LaMa filling with `model`, keeping why it last couldn't fill in `trouble`.
    pub(in crate::retouch) fn telling(
        model: Arc<dyn Inpaint>,
        trouble: Arc<Mutex<Option<String>>>,
    ) -> Self {
        Self { model, trouble }
    }

    /// Why its model last failed, so the fill built in filled in its place.
    pub fn trouble(&self) -> Option<String> {
        self.trouble
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `region`'s picture, of red, green and blue, with its hole filled by LaMa as `variant` gives
    /// it the hole, piece by piece; `None` once `cancel` is set, which it looks at between pieces.
    fn filled(
        &self,
        region: &Region,
        variant: Variant,
        cancel: &AtomicBool,
    ) -> Result<Option<Image>> {
        let image = &region.image;
        let size = (image.width as u32, image.height as u32);
        let whole = Rect {
            left: 0,
            top: 0,
            width: size.0,
            height: size.1,
        };
        let Some(hole) = (Mask {
            bounds: whole,
            inside: region.hole.clone(),
        })
        .trimmed() else {
            return Ok(Some(image.clone()));
        };
        let mut out = image.clone();
        // What's still to fill: the pieces after the one being filled.
        let mut left = region.hole.clone();
        for piece in pieces(&hole) {
            if cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let square = piece.square(variant, size);
            let (picture, mask) = square.shrunk(&out, &left);
            let filled = self.model.inpaint(picture, mask)?;
            ensure!(
                filled.len() == 3 * SIDE * SIDE,
                "LaMa gave {} samples, not {}",
                filled.len(),
                3 * SIDE * SIDE
            );
            let of_piece = |x: u32, y: u32| piece.has(&hole, x, y);
            square.blend_in(&mut out, &region.hole, &filled, piece.bounds, &of_piece);
            for y in piece.bounds.top..piece.bounds.bottom() {
                for x in piece.bounds.left..piece.bounds.right() {
                    if of_piece(x, y) {
                        left[y as usize * image.width + x as usize] = false;
                    }
                }
            }
        }
        Ok((!cancel.load(Ordering::Relaxed)).then_some(out))
    }
}

impl Fill for Lama {
    /// The squares around the pieces LaMa fills the hole in, as `seed` gives them: around the
    /// whole hole, unless it's long.
    fn window(&self, mask: &Mask, size: (u32, u32), seed: u64) -> Rect {
        let variant = Variant::of(seed);
        let Some(hole) = mask.clone().trimmed() else {
            return mask.bounds;
        };
        pieces(&hole)
            .iter()
            .map(|piece| piece.square(variant, size).crop)
            .reduce(Rect::union)
            .unwrap_or(hole.bounds)
    }

    /// The squares of any hole within `bounds`, as [`reads`] says: what the fill built in takes
    /// in LaMa's place, as for alpha round the hole, is the region LaMa's given.
    fn reads(&self, bounds: Rect, size: (u32, u32), seed: u64) -> Rect {
        reads(bounds, size, seed)
    }

    fn fill(
        &self,
        region: &Region,
        seed: u64,
        cancel: &AtomicBool,
        level: &mut dyn FnMut(&Level<'_>),
    ) -> Option<Image> {
        let Image {
            width,
            height,
            channels,
            ref samples,
        } = region.image;
        let whole = width * height;
        if region.hole.len() != whole
            || samples.len() != whole * channels
            || !region.hole.contains(&true)
        {
            return Some(region.image.clone());
        }
        // LaMa fills colors alone; the fill built in fills alpha too.
        if channels != 3 {
            return PatchMatch::default().fill(region, seed, cancel, level);
        }
        match self.filled(region, Variant::of(seed), cancel) {
            Ok(filled) => filled,
            Err(error) => {
                *self.trouble.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(format!("{error:#}"));
                PatchMatch::default().fill(region, seed, cancel, level)
            }
        }
    }
}

/// How a seed has LaMa given the hole: mirrored left to right, or not, and in a square
/// [`WIDER`], or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Variant {
    mirrored: bool,
    wider: bool,
}

impl Variant {
    /// The way of `seed`, in turn from 1: as it is, mirrored, wider, both, then as it is again.
    fn of(seed: u64) -> Self {
        let at = seed.wrapping_sub(1) % VARIANTS;
        Self {
            mirrored: at % 2 == 1,
            wider: at >= 2,
        }
    }

    /// How many times longer than its own its square is.
    fn scale(self) -> f64 {
        if self.wider { WIDER } else { 1.0 }
    }
}

/// A part of a hole LaMa fills at once: the hole's pixels within `range` along its longer side,
/// across or down, which lie in `bounds`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Piece {
    across: bool,
    range: Range<u32>,
    bounds: Rect,
}

impl Piece {
    /// Whether the pixel `(x, y)` of the picture is in it, as of `hole`.
    fn has(&self, hole: &Mask, x: u32, y: u32) -> bool {
        let along = if self.across { x } else { y };
        self.range.contains(&along) && in_hole(hole, x, y)
    }

    /// The rectangle its pixels of `hole` lie in; none when it has none.
    fn bounds_in(&self, hole: &Mask) -> Option<Rect> {
        let bounds = hole.bounds;
        let (columns, rows) = if self.across {
            (self.range.clone(), bounds.top..bounds.bottom())
        } else {
            (bounds.left..bounds.right(), self.range.clone())
        };
        let (mut least, mut most): (Option<(u32, u32)>, (u32, u32)) = (None, (0, 0));
        for y in rows {
            for x in columns.clone().filter(|&x| in_hole(hole, x, y)) {
                let (left, top) = least.unwrap_or((x, y));
                least = Some((left.min(x), top.min(y)));
                most = (most.0.max(x), most.1.max(y));
            }
        }
        let (left, top) = least?;
        Some(Rect {
            left,
            top,
            width: most.0 - left + 1,
            height: most.1 - top + 1,
        })
    }

    /// The square LaMa is given around it, in a picture `size`, as `variant` gives it.
    fn square(&self, variant: Variant, size: (u32, u32)) -> Square {
        let longer = self.bounds.width.max(self.bounds.height);
        let side = (f64::from(longer + 2 * MARGIN) * variant.scale()).round() as u32;
        let side = side.max(SIDE as u32);
        let (left, width, before_x) = span(self.bounds.left, self.bounds.width, side, size.0);
        let (top, height, before_y) = span(self.bounds.top, self.bounds.height, side, size.1);
        Square {
            crop: Rect {
                left,
                top,
                width,
                height,
            },
            side,
            before: (before_x, before_y),
            mirrored: variant.mirrored,
        }
    }
}

/// The pieces LaMa fills `hole` in: all of it, unless it's more than [`LONG`] times as long as
/// it's wide, then pieces along its longer side about as long as it's wide, at least
/// [`PIECE_LEAST`], and no more than [`MOST_PIECES`].
fn pieces(hole: &Mask) -> Vec<Piece> {
    let bounds = hole.bounds;
    let across = bounds.width >= bounds.height;
    let (long, short) = if across {
        (bounds.width, bounds.height)
    } else {
        (bounds.height, bounds.width)
    };
    let start = if across { bounds.left } else { bounds.top };
    let count = if long > LONG * short {
        let count = f64::from(long) / f64::from(short.max(PIECE_LEAST));
        (count.round() as u32).clamp(1, MOST_PIECES)
    } else {
        1
    };
    if count == 1 {
        return vec![Piece {
            across,
            range: start..start + long,
            bounds,
        }];
    }
    let at = |piece: u32| start + (u64::from(long) * u64::from(piece) / u64::from(count)) as u32;
    (0..count)
        .filter_map(|piece| {
            let piece = Piece {
                across,
                range: at(piece)..at(piece + 1),
                bounds,
            };
            let bounds = piece.bounds_in(hole)?;
            Some(Piece { bounds, ..piece })
        })
        .collect()
}

/// Where a square `side` long, centered on a span `length` long from `start`, lies in a picture
/// `total` long: where it starts and how long it is there, moved inside the picture, or all of it
/// where it's shorter than the square; and how much of the square the picture's edge cuts before
/// it, reflected in its place, so the span stays where the square has it.
fn span(start: u32, length: u32, side: u32, total: u32) -> (u32, u32, u32) {
    let middle = start + length / 2;
    if side >= total {
        let wanted = i64::from(middle) - i64::from(side / 2);
        let before = (-wanted).clamp(0, i64::from(side - total)) as u32;
        return (0, total, before);
    }
    let from = middle.saturating_sub(side / 2).min(total - side);
    (from, side, 0)
}

/// The place `at` takes in a span `length` long, reflected at its ends as many times as it takes,
/// the pixel at an end not taken twice.
fn reflected(at: i64, length: u32) -> u32 {
    let length = i64::from(length.max(1));
    let at = at.rem_euclid(2 * length);
    (if at < length { at } else { 2 * length - at - 1 }) as u32
}

/// Whether the pixel `(x, y)` of the picture is in `hole`.
fn in_hole(hole: &Mask, x: u32, y: u32) -> bool {
    let bounds = hole.bounds;
    x >= bounds.left
        && y >= bounds.top
        && hole.has((x - bounds.left) as usize, (y - bounds.top) as usize)
}

/// A rectangle of a picture `size` that holds LaMa's [`Fill::window`] for `seed` of any hole
/// within `bounds`, worked out without the hole: each piece's square is no longer than the one
/// round all of `bounds`, and centered on a point within it, and moved inside the picture only as
/// far as it has to go.
pub(in crate::retouch) fn reads(bounds: Rect, size: (u32, u32), seed: u64) -> Rect {
    let longer = bounds.width.max(bounds.height);
    let side = (f64::from(longer + 2 * MARGIN) * Variant::of(seed).scale()).round() as u32;
    let side = side.max(SIDE as u32);
    let span = |start: u32, end: u32, total: u32| {
        let from = start
            .saturating_sub(side / 2 + 1)
            .min(total.saturating_sub(side));
        let to = end.saturating_add(side / 2 + 1).max(side).min(total);
        (from, to)
    };
    let (left, right) = span(bounds.left, bounds.right(), size.0);
    let (top, bottom) = span(bounds.top, bounds.bottom(), size.1);
    Rect {
        left,
        top,
        width: right.saturating_sub(left),
        height: bottom.saturating_sub(top),
    }
}

/// The square LaMa is given around a piece of a hole: the part of the picture it covers, `crop`;
/// how long its sides are; how far into it the crop starts across and down, where the picture's
/// edges cut it; and whether it's mirrored left to right for LaMa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Square {
    crop: Rect,
    side: u32,
    before: (u32, u32),
    mirrored: bool,
}

impl Square {
    /// The column of the crop the square's column `x`, as LaMa's given it, shows: the crop's own,
    /// or one reflected into the part the picture's edges cut.
    fn column(&self, x: u32) -> u32 {
        let x = if self.mirrored { self.side - 1 - x } else { x };
        reflected(i64::from(x) - i64::from(self.before.0), self.crop.width)
    }

    /// The row of the crop the square's row `y` shows.
    fn row(&self, y: u32) -> u32 {
        reflected(i64::from(y) - i64::from(self.before.1), self.crop.height)
    }

    /// Where the crop's pixel `(x, y)` is in the square as LaMa's given it.
    fn of_crop(&self, x: u32, y: u32) -> (u32, u32) {
        let x = x + self.before.0;
        let x = if self.mirrored { self.side - 1 - x } else { x };
        (x, y + self.before.1)
    }

    /// The square as LaMa takes it, from `picture`, whose pixels `left` says are in the hole:
    /// shrunk to [`SIDE`] pixels square, red, green and blue each a plane of its own from 0 to 1,
    /// each pixel the mean of the pixels it covers that aren't in the hole, as much as it covers
    /// them; and the hole, 1 wherever any of its pixels is, where the picture is black.
    fn shrunk(&self, picture: &Image, left: &[bool]) -> (Vec<f32>, Vec<f32>) {
        let taps = taps(self.side);
        let columns: Vec<usize> = (0..self.side)
            .map(|x| (self.crop.left + self.column(x)) as usize)
            .collect();
        let rows: Vec<usize> = (0..self.side).map(|y| self.row(y) as usize).collect();
        // Across: each row of the crop shrunk to SIDE pixels of sums.
        let height = self.crop.height as usize;
        let mut across = vec![0.0_f32; height * SIDE * SUMS];
        let threads = parallel::threads(height * SIDE, PER_THREAD, MOST_THREADS);
        parallel::in_parallel(&mut across, SIDE * SUMS, threads, |first, sums| {
            for (row, sums) in (first..).zip(sums.chunks_exact_mut(SIDE * SUMS)) {
                let y = self.crop.top as usize + row;
                for (sum, (start, weights)) in sums.chunks_exact_mut(SUMS).zip(&taps) {
                    for (&x, &weight) in columns[*start..].iter().zip(weights) {
                        let at = y * picture.width + x;
                        if left[at] {
                            sum[4] += weight;
                        } else {
                            let color = &picture.samples[at * 3..at * 3 + 3];
                            for (sum, &level) in sum.iter_mut().zip(color) {
                                *sum += weight * level;
                            }
                            sum[3] += weight;
                        }
                    }
                }
            }
        });
        // Down: each pixel of the square shrunk, from the sums of the rows it covers.
        let mut down = vec![0.0_f32; SIDE * SIDE * 4];
        let threads = parallel::threads(SIDE * SIDE, PER_THREAD, MOST_THREADS);
        parallel::in_parallel(&mut down, SIDE * 4, threads, |first, pixels| {
            let mut sums = vec![0.0_f32; SIDE * SUMS];
            for ((start, weights), pixels) in
                taps[first..].iter().zip(pixels.chunks_exact_mut(SIDE * 4))
            {
                sums.fill(0.0);
                for (&row, &weight) in rows[*start..].iter().zip(weights) {
                    let from = &across[row * SIDE * SUMS..][..SIDE * SUMS];
                    for (sum, &value) in sums.iter_mut().zip(from) {
                        *sum += weight * value;
                    }
                }
                for (pixel, sum) in pixels.chunks_exact_mut(4).zip(sums.chunks_exact(SUMS)) {
                    if sum[4] > 0.0 {
                        pixel[3] = 1.0;
                    } else if sum[3] > 0.0 {
                        for (level, &total) in pixel.iter_mut().zip(&sum[..3]) {
                            *level = total / sum[3] / 255.0;
                        }
                    }
                }
            }
        });
        let plane = SIDE * SIDE;
        let mut image = vec![0.0_f32; 3 * plane];
        let mut hole = vec![0.0_f32; plane];
        for (at, pixel) in down.chunks_exact(4).enumerate() {
            for (channel, &level) in pixel[..3].iter().enumerate() {
                image[channel * plane + at] = level;
            }
            hole[at] = pixel[3];
        }
        (image, hole)
    }

    /// Puts LaMa's fill of the square, `filled`, into the pixels of `out` in `bounds` that
    /// `of_piece` says: enlarged back to the square's size by Catmull-Rom's cubic, and blended in
    /// as [`kept`] says how much of each pixel's own color stays, `hole` being the whole hole, so
    /// a pixel next to a piece filled before keeps none.
    fn blend_in(
        &self,
        out: &mut Image,
        hole: &[bool],
        filled: &[f32],
        bounds: Rect,
        of_piece: &(dyn Fn(u32, u32) -> bool + Sync),
    ) {
        let width = out.width;
        let kept = kept(hole, width, out.height, bounds);
        let scale = SIDE as f64 / f64::from(self.side);
        let place = |at: u32| Cubic::at((f64::from(at) + 0.5) * scale - 0.5);
        let across: Vec<Cubic> = (bounds.left..bounds.right())
            .map(|x| place(self.of_crop(x - self.crop.left, 0).0))
            .collect();
        let down: Vec<Cubic> = (bounds.top..bounds.bottom())
            .map(|y| place(self.of_crop(0, y - self.crop.top).1))
            .collect();
        let row = bounds.width as usize * 3;
        let mut made = vec![0.0_f32; row * bounds.height as usize];
        let threads = parallel::threads(made.len() / 3, PER_THREAD, MOST_THREADS);
        let own = &out.samples;
        parallel::in_parallel(&mut made, row, threads, |first, rows| {
            for (y, made) in (first..).zip(rows.chunks_exact_mut(row)) {
                let picture_y = bounds.top as usize + y;
                for (x, made) in made.chunks_exact_mut(3).enumerate() {
                    let picture_x = bounds.left as usize + x;
                    let at = (picture_y * width + picture_x) * 3;
                    let own = &own[at..at + 3];
                    if !of_piece(picture_x as u32, picture_y as u32) {
                        made.copy_from_slice(own);
                        continue;
                    }
                    let keep = kept[y * bounds.width as usize + x];
                    let fill = sampled(filled, &across[x], &down[y]);
                    for ((made, &own), fill) in made.iter_mut().zip(own).zip(fill) {
                        *made = own * keep + fill * (1.0 - keep);
                    }
                }
            }
        });
        for (y, made) in made.chunks_exact(row).enumerate() {
            let at = ((bounds.top as usize + y) * width + bounds.left as usize) * 3;
            out.samples[at..at + row].copy_from_slice(made);
        }
    }
}

/// For each of the [`SIDE`] pixels a span `side` long is shrunk to, the first pixel of the span it
/// covers, and how much of that one and each after it it covers, in parts of a pixel.
fn taps(side: u32) -> Vec<(usize, Vec<f32>)> {
    let scale = f64::from(side) / SIDE as f64;
    (0..SIDE)
        .map(|at| {
            let (from, to) = (at as f64 * scale, (at + 1) as f64 * scale);
            let first = from.floor() as usize;
            let end = (to.ceil() as usize).clamp(first + 1, side as usize);
            let weights = (first..end)
                .map(|pixel| {
                    let covered = ((pixel + 1) as f64).min(to) - (pixel as f64).max(from);
                    // What rounding leaves of a pixel not covered at all counts for nothing.
                    if covered > 1e-9 { covered as f32 } else { 0.0 }
                })
                .collect();
            (first, weights)
        })
        .collect()
}

/// How much of each pixel of `bounds` of a picture `width` by `height` keeps its own color as a
/// fill is blended in, the hole being where `hole` says: all of it outside the hole, less and less
/// over the hole's three outermost pixels, and none from the fourth in. What's outside the hole, grown a
/// pixel into it and blurred by a Gaussian of σ 1, as MI-GAN's pipeline blends; past the
/// picture's edges, the pixels at them go on.
fn kept(hole: &[bool], width: usize, height: usize, bounds: Rect) -> Vec<f32> {
    let kernel = [-2.0_f32, -1.0, 0.0, 1.0, 2.0].map(|d| (-d * d / 2.0).exp());
    let total: f32 = kernel.iter().sum();
    let clamp = |at: i64, length: usize| at.clamp(0, length as i64 - 1) as usize;
    let grown = bounds.grown(2, (width as u32, height as u32));
    let (grown_width, grown_height) = (grown.width as usize, grown.height as usize);
    let (grown_left, grown_top) = (grown.left as usize, grown.top as usize);
    // What's outside the hole, grown a pixel into it.
    let mut outside = vec![0.0_f32; grown_width * grown_height];
    for (y, row) in (grown.top as i64..).zip(outside.chunks_exact_mut(grown_width)) {
        for (x, value) in (grown.left as i64..).zip(row) {
            let near = (-1..=1).any(|dy| {
                (-1..=1).any(|dx| !hole[clamp(y + dy, height) * width + clamp(x + dx, width)])
            });
            *value = if near { 1.0 } else { 0.0 };
        }
    }
    // Blurred across, for each row of `grown` and column of `bounds`, then down.
    let bounds_width = bounds.width as usize;
    let mut across = vec![0.0_f32; grown_height * bounds_width];
    for (y, row) in across.chunks_exact_mut(bounds_width).enumerate() {
        for (x, value) in (bounds.left as i64..).zip(row) {
            let sum: f32 = (-2..=2)
                .zip(kernel)
                .map(|(d, weight)| {
                    weight * outside[y * grown_width + clamp(x + d, width) - grown_left]
                })
                .sum();
            *value = sum / total;
        }
    }
    let mut kept = vec![0.0_f32; bounds_width * bounds.height as usize];
    for (y, row) in (bounds.top as i64..).zip(kept.chunks_exact_mut(bounds_width)) {
        for (x, value) in row.iter_mut().enumerate() {
            let sum: f32 = (-2..=2)
                .zip(kernel)
                .map(|(d, weight)| {
                    weight * across[(clamp(y + d, height) - grown_top) * bounds_width + x]
                })
                .sum();
            *value = sum / total;
        }
    }
    kept
}

/// Where a pixel of the square, enlarged back, lies along an axis of LaMa's picture: the four of
/// its pixels around it, within the picture, and how much each counts, by Catmull-Rom's cubic.
#[derive(Debug, Clone, Copy)]
struct Cubic {
    pixels: [usize; 4],
    weights: [f32; 4],
}

impl Cubic {
    /// At `position`, in LaMa's pixels, from the middle of the first.
    fn at(position: f64) -> Self {
        let base = position.floor();
        let t = position - base;
        let (t2, t3) = (t * t, t * t * t);
        let weights = [
            (-t3 + 2.0 * t2 - t) / 2.0,
            (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0,
            (-3.0 * t3 + 4.0 * t2 + t) / 2.0,
            (t3 - t2) / 2.0,
        ]
        .map(|weight| weight as f32);
        let base = base as i64;
        let pixels = [-1, 0, 1, 2].map(|offset| (base + offset).clamp(0, SIDE as i64 - 1) as usize);
        Self { pixels, weights }
    }
}

/// The color LaMa's picture `filled` has where `across` and `down` say, from the 16 pixels around
/// it, within 0 to 255.
fn sampled(filled: &[f32], across: &Cubic, down: &Cubic) -> [f32; 3] {
    let plane = SIDE * SIDE;
    let mut color = [0.0_f32; 3];
    for (&y, &down_weight) in down.pixels.iter().zip(&down.weights) {
        for (&x, &across_weight) in across.pixels.iter().zip(&across.weights) {
            let weight = down_weight * across_weight;
            let at = y * SIDE + x;
            for (channel, level) in color.iter_mut().enumerate() {
                *level += weight * filled[channel * plane + at];
            }
        }
    }
    color.map(|level| level.clamp(0.0, 255.0))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use anyhow::anyhow;
    use image::imageops::{self, FilterType};

    use super::*;

    /// A model that fills the hole with `color`, keeping what it's given elsewhere, and remembers
    /// what it was given.
    struct Painting {
        color: [f32; 3],
        given: Mutex<Vec<(Vec<f32>, Vec<f32>)>>,
    }

    impl Painting {
        fn new(color: [f32; 3]) -> Arc<Self> {
            Arc::new(Self {
                color,
                given: Mutex::default(),
            })
        }

        /// What it was given, each picture and hole in turn.
        fn given(&self) -> Vec<(Vec<f32>, Vec<f32>)> {
            self.given.lock().unwrap().clone()
        }
    }

    impl Inpaint for Painting {
        fn inpaint(&self, image: Vec<f32>, hole: Vec<f32>) -> Result<Vec<f32>> {
            let plane = SIDE * SIDE;
            let filled = (0..3 * plane)
                .map(|at| {
                    if hole[at % plane] > 0.5 {
                        self.color[at / plane]
                    } else {
                        image[at] * 255.0
                    }
                })
                .collect();
            self.given.lock().unwrap().push((image, hole));
            Ok(filled)
        }
    }

    /// A model that fills each pixel with where it is: red its column, green its row.
    struct Places;

    impl Inpaint for Places {
        fn inpaint(&self, _: Vec<f32>, _: Vec<f32>) -> Result<Vec<f32>> {
            let plane = SIDE * SIDE;
            Ok((0..3 * plane)
                .map(|at| match at / plane {
                    0 => (at % SIDE) as f32 / 2.0,
                    1 => (at % plane / SIDE) as f32 / 2.0,
                    _ => 0.0,
                })
                .collect())
        }
    }

    /// A model that fails.
    struct Failing;

    impl Inpaint for Failing {
        fn inpaint(&self, _: Vec<f32>, _: Vec<f32>) -> Result<Vec<f32>> {
            Err(anyhow!("the model is broken"))
        }
    }

    /// A region `width` by `height` painted as `paint` says, with the hole `hole` says, as the
    /// fill built in's tests make them.
    fn region(
        width: usize,
        height: usize,
        paint: impl Fn(usize, usize) -> [f32; 3],
        hole: impl Fn(usize, usize) -> bool,
    ) -> Region {
        let mut samples = Vec::with_capacity(width * height * 3);
        let mut inside = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                samples.extend(paint(x, y));
                inside.push(hole(x, y));
            }
        }
        Region {
            image: Image {
                width,
                height,
                channels: 3,
                samples,
            },
            hole: inside,
        }
    }

    /// Whether `(x, y)` lies in the rectangle from `(left, top)` to `(right, bottom)`.
    fn within(
        left: usize,
        top: usize,
        right: usize,
        bottom: usize,
    ) -> impl Fn(usize, usize) -> bool {
        move |x, y| (left..right).contains(&x) && (top..bottom).contains(&y)
    }

    fn fill(model: Arc<dyn Inpaint>, region: &Region, seed: u64) -> Image {
        Lama::new(model)
            .fill(region, seed, &AtomicBool::new(false), &mut |_| {})
            .unwrap()
    }

    /// The samples of `image`'s pixel `(x, y)`.
    fn pixel(image: &Image, x: usize, y: usize) -> &[f32] {
        &image.samples[(y * image.width + x) * image.channels..][..image.channels]
    }

    const GREY: [f32; 3] = [128.0, 128.0, 128.0];
    const RED: [f32; 3] = [220.0, 30.0, 30.0];

    #[test]
    fn a_hole_takes_what_lama_fills_blended_at_its_edge() {
        let hole = within(130, 120, 170, 180);
        let region = region(300, 300, |_, _| GREY, &hole);
        let model = Painting::new([0.0, 200.0, 0.0]);

        let filled = fill(model.clone(), &region, 1);

        // Deep in the hole, LaMa's color; outside it, the picture's own.
        let near = |got: &[f32], expected: [f32; 3]| {
            got.iter()
                .zip(expected)
                .all(|(got, expected)| (got - expected).abs() < 0.01)
        };
        assert!(near(pixel(&filled, 150, 150), [0.0, 200.0, 0.0]));
        assert!(near(pixel(&filled, 133, 150), [0.0, 200.0, 0.0]));
        assert_eq!(pixel(&filled, 129, 150), GREY);
        // At its edge, some of each, the outermost pixel most of the picture's.
        let edge = pixel(&filled, 130, 150)[1];
        let next = pixel(&filled, 131, 150)[1];
        assert!(
            128.0 < edge && edge < next && next < 200.0,
            "{edge}, {next}"
        );
        assert_eq!(model.given().len(), 1);
    }

    #[test]
    fn the_square_is_the_holes_longer_side_and_128_each_side_at_least_512() {
        let lama = Lama::new(Painting::new(GREY));
        let mask = |left, top, width, height| Mask {
            bounds: Rect {
                left,
                top,
                width,
                height,
            },
            inside: vec![true; (width * height) as usize],
        };
        let rect = |left, top, width, height| Rect {
            left,
            top,
            width,
            height,
        };
        // A small hole's is 512, about its middle.
        assert_eq!(
            lama.window(&mask(500, 400, 100, 60), (2000, 1000), 1),
            rect(294, 174, 512, 512)
        );
        // A larger one's is its longer side and 128 each side, moved inside the picture.
        assert_eq!(
            lama.window(&mask(20, 300, 700, 300), (2000, 1000), 1),
            rect(0, 0, 956, 956)
        );
        // Wider for the variants that take in more, by half.
        assert_eq!(
            lama.window(&mask(500, 300, 400, 300), (2000, 1000), 3),
            rect(208, 0, 984, 984)
        );
        // Cut by a picture shorter than it.
        assert_eq!(
            lama.window(&mask(500, 50, 100, 300), (2000, 400), 1),
            rect(272, 0, 556, 400)
        );
    }

    #[test]
    fn the_square_shrinks_to_512_leaving_out_whats_in_the_hole() {
        // A hole 768 by 200 from column 101: its square 1024 from (0, 288), shrunk to half, its
        // left edge half a pixel into the shrunk pixel 50, and its right one into 434.
        let hole = within(101, 700, 869, 900);
        let region = region(
            1500,
            1500,
            |x, y| if hole(x, y) { RED } else { GREY },
            &hole,
        );
        let model = Painting::new(GREY);

        fill(model.clone(), &region, 1);

        let (image, holes) = model.given().remove(0);
        let plane = SIDE * SIDE;
        for y in 0..SIDE {
            for x in 0..SIDE {
                let at = y * SIDE + x;
                // In the hole wherever any of its pixels is.
                let expected = (50..435).contains(&x) && (206..306).contains(&y);
                assert_eq!(holes[at] > 0.5, expected, "({x}, {y})");
                // Elsewhere nothing of the hole's red, black in it.
                let levels = [image[at], image[plane + at], image[2 * plane + at]];
                let wanted = if expected {
                    [0.0; 3]
                } else {
                    GREY.map(|level| level / 255.0)
                };
                assert_eq!(levels, wanted, "({x}, {y})");
            }
        }
    }

    #[test]
    fn a_square_the_pictures_edges_cut_is_made_up_by_reflection() {
        // Rows 0 to 299, each its own level; the hole's square, 512, from 131 rows before the
        // picture's first, those reflected in, and 81 after its last.
        let hole = within(390, 110, 410, 140);
        let region = region(800, 300, |_, y| [y as f32 * 0.8, 0.0, 0.0], &hole);
        let model = Painting::new(GREY);

        fill(model.clone(), &region, 1);

        let (image, _) = model.given().remove(0);
        let level = |row: usize| (image[row * SIDE] * 255.0 / 0.8).round() as usize;
        assert_eq!(
            [level(0), level(130), level(131), level(430)],
            [130, 0, 0, 299]
        );
        assert_eq!([level(431), level(511)], [299, 219]);

        // What LaMa fills there goes back where it was given from.
        let filled = fill(Arc::new(Places), &region, 1);
        let [x, y] = [400, 125];
        let shown = pixel(&filled, x, y);
        // The square is from column 144 and row -131 of the picture, shrunk none.
        assert_eq!(
            [shown[0], shown[1]],
            [(x - 144) as f32 / 2.0, (y + 131) as f32 / 2.0]
        );
    }

    #[test]
    fn mirrored_lama_sees_the_square_from_its_right_and_its_fill_goes_back() {
        let hole = within(390, 290, 410, 310);
        let region = region(800, 600, |x, _| [x as f32 * 0.25, 0.0, 0.0], &hole);
        let model = Painting::new(GREY);

        // Seed 2 mirrors: LaMa's first column is the square's last, 144 + 511.
        fill(model.clone(), &region, 2);

        let (image, _) = model.given().remove(0);
        let column = |at: usize| (image[44 * SIDE + at] * 255.0 / 0.25).round() as usize;
        assert_eq!([column(0), column(511)], [655, 144]);
        let filled = fill(Arc::new(Places), &region, 2);
        let shown = pixel(&filled, 400, 300);
        assert_eq!(shown[0], (655 - 400) as f32 / 2.0);
    }

    #[test]
    fn each_seed_in_turn_gives_lama_the_hole_another_way() {
        let ways: Vec<(bool, bool)> = (1..=5)
            .map(Variant::of)
            .map(|variant| (variant.mirrored, variant.wider))
            .collect();
        assert_eq!(
            ways,
            [
                (false, false),
                (true, false),
                (false, true),
                (true, true),
                (false, false)
            ]
        );
    }

    #[test]
    fn a_long_thin_hole_is_filled_in_pieces_each_seeing_those_before() {
        // 2000 by 20: eight pieces of 250, each square 512.
        let hole = within(100, 290, 2100, 310);
        let region = region(2200, 600, |_, _| GREY, &hole);
        let model = Painting::new(RED);

        let filled = fill(model.clone(), &region, 1);

        let given = model.given();
        assert_eq!(given.len(), 8);
        // The second piece's square, from (219, 44), sees the first's red fill, at 100 to 350,
        // where it isn't hole.
        let (image, holes) = &given[1];
        let at = (300 - 44) * SIDE + (300 - 219);
        assert!(holes[at] < 0.5, "filled already");
        assert!((image[at] * 255.0 - RED[0]).abs() < 0.01);
        // Filled, and where two pieces meet, nothing of the grey taken out is kept.
        let red = |x, y| {
            pixel(&filled, x, y)
                .iter()
                .zip(RED)
                .all(|(got, red)| (got - red).abs() < 0.01)
        };
        assert!(red(2000, 300) && red(349, 300) && red(350, 300));
    }

    #[test]
    fn a_picture_with_alpha_or_a_model_that_fails_takes_the_fill_built_in() {
        let mut clear = region(64, 48, |_, _| GREY, within(25, 18, 35, 28));
        clear.image.channels = 4;
        clear.image.samples = clear
            .image
            .samples
            .chunks_exact(3)
            .flat_map(|color| [color[0], color[1], color[2], 100.0])
            .collect();
        let model = Painting::new(RED);
        let filled = fill(model.clone(), &clear, 1);
        assert!(model.given().is_empty());
        assert!(
            filled
                .samples
                .chunks_exact(4)
                .all(|pixel| pixel == [128.0, 128.0, 128.0, 100.0])
        );

        let region = region(64, 48, |_, _| GREY, within(25, 18, 35, 28));
        let lama = Lama::new(Arc::new(Failing));
        let filled = lama
            .fill(&region, 1, &AtomicBool::new(false), &mut |_| {})
            .unwrap();
        assert!(filled.samples.iter().all(|&level| level == 128.0));
        assert!(lama.trouble().unwrap().contains("broken"));
    }

    #[test]
    fn stops_once_cancelled() {
        let region = region(300, 300, |_, _| GREY, within(130, 120, 170, 180));
        let model = Painting::new(RED);
        let filled = Lama::new(model.clone()).fill(&region, 1, &AtomicBool::new(true), &mut |_| {});
        assert!(filled.is_none());
        assert!(model.given().is_empty());
    }

    /// The repository's `models` folder, where `just models` puts LaMa's.
    fn models() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models")
    }

    /// LaMa's example, from its model card, as the card gives it to LaMa: its picture and its hole,
    /// squashed to 512, the hole wherever its mask has any of it; and the card's fill of it.
    fn example() -> (Vec<f32>, Vec<f32>, image::RgbImage) {
        let folder = models().join("lama-example");
        let open = |name: &str| {
            image::open(folder.join(name)).unwrap_or_else(|error| {
                panic!("LaMa's example {name} in {}: {error}", folder.display())
            })
        };
        let side = SIDE as u32;
        let picture = imageops::resize(
            &open("image.jpg").to_rgb8(),
            side,
            side,
            FilterType::CatmullRom,
        );
        let mask = imageops::resize(
            &open("mask.png").to_luma8(),
            side,
            side,
            FilterType::CatmullRom,
        );
        let plane = SIDE * SIDE;
        let mut image = vec![0.0_f32; 3 * plane];
        let mut hole = vec![0.0_f32; plane];
        for (at, (color, covered)) in picture.pixels().zip(mask.pixels()).enumerate() {
            if covered.0[0] > 0 {
                hole[at] = 1.0;
            } else {
                for (channel, &level) in color.0.iter().enumerate() {
                    image[channel * plane + at] = f32::from(level) / 255.0;
                }
            }
        }
        (image, hole, open("output_onnx_fp32.png").to_rgb8())
    }

    /// Runs LaMa's model, `models/lama_fp16.onnx`, on its example, as its card did: the PSNR
    /// against the card's fill has to be 40 dB or more (42.5 in step 11's trial), and a second run
    /// the same bytes. Prints how long loading and a run took. `cargo test -p imangoe-core --release
    /// --lib lama -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs models/lama_fp16.onnx and LaMa's example in models/lama-example"]
    fn lama_fills_its_example_as_its_card_does() {
        let path = models().join("lama_fp16.onnx");
        let started = std::time::Instant::now();
        let model = LamaModel::load(&path).unwrap();
        let loaded = started.elapsed();
        let (image, hole, card) = example();
        let started = std::time::Instant::now();
        let filled = model.inpaint(image.clone(), hole.clone()).unwrap();
        let ran = started.elapsed();
        let again = model.inpaint(image, hole).unwrap();

        let plane = SIDE * SIDE;
        let squares: f64 = card
            .pixels()
            .enumerate()
            .flat_map(|(at, color)| {
                let filled = &filled;
                color
                    .0
                    .into_iter()
                    .enumerate()
                    .map(move |(channel, level)| {
                        let made =
                            f64::from(filled[channel * plane + at].round().clamp(0.0, 255.0));
                        (made - f64::from(level)).powi(2)
                    })
            })
            .sum();
        let psnr = 10.0 * (255.0 * 255.0 / (squares / (3 * plane) as f64)).log10();
        println!(
            "Loaded in {:.2} s, ran in {:.2} s, {psnr:.1} dB from the card's fill",
            loaded.as_secs_f64(),
            ran.as_secs_f64()
        );
        assert!(psnr >= 40.0, "{psnr:.1} dB");
        assert!(
            filled
                .iter()
                .zip(&again)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }
}
