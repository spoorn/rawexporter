//! The engines: the content-aware fill built into imangoe, LaMa as the app runs it, its model
//! `lama_fp16.onnx` in rten through core's `retouch::fill::Lama`, and the MI-GAN model run by ONNX
//! Runtime, each filling a hole in a copy of the photo, 8 bits a sample.
//!
//! The rest of this says how MI-GAN is given a hole, and how this module's own copy of LaMa's
//! square, [`lama_with`], gives it LaMa for the trial of step 11, which core's engine took after:
//! The models work at 512 by 512. Each is given the same square around the hole, as MI-GAN's
//! pipeline crops: as wide as the hole's longer side and 128 pixels each side of it, at least
//! 512, moved inside the photo. MI-GAN's pipeline shrinks it to 512 itself, fills, enlarges what
//! it filled back and blends it in through the hole grown a pixel and blurred. LaMa is given the
//! same square shrunk to 512 here, and what it fills is enlarged and blended in the same way. A
//! hole more than four times as long as it's wide, as a wire, is filled in pieces about as long as
//! it is wide, one after the other, so a model doesn't shrink it to a thread. Pieces meet where
//! each was filled apart, with a seam, so a hole less long is filled whole.

use std::ops::Range;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use image::imageops::{self, FilterType};
use image::{GrayImage, Luma, Rgb, RgbImage};
use imangoe_core::retouch::fill::{
    self, Fill, Inpaint, Lama, LamaModel, Mask, PatchMatch, Rect, Region,
};
use imangoe_core::thumbnail::FullPixels;
use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;

use crate::holes::has;

/// The seed the built-in fill fills from, as the core's sample-photo test does.
pub const SEED: u64 = 2026;
/// The size the models fill at, across and down.
pub const SIDE: u32 = 512;
/// How far around a hole a model's square reaches at least, as MI-GAN's pipeline crops.
const PADDING: u32 = 128;
/// How many times as long as it's wide a hole has to be for a model to fill it in pieces.
const LONG: u32 = 4;

/// How long filling a hole took: all of it, and the model alone, and in how many pieces.
#[derive(Debug, Clone, Copy, Default)]
pub struct Took {
    pub total: Duration,
    pub model: Duration,
    pub pieces: usize,
}

/// `picture`, 8 bits a sample, RGB.
pub fn rgb_of(picture: &FullPixels) -> RgbImage {
    let level = |sample: u16| ((u32::from(sample) * 255 + 32767) / 65535) as u8;
    let (width, height) = picture.dimensions();
    match picture {
        FullPixels::Rgba8(image) => RgbImage::from_fn(width, height, |x, y| {
            let [red, green, blue, _] = image.get_pixel(x, y).0;
            Rgb([red, green, blue])
        }),
        FullPixels::Rgb16(image) => RgbImage::from_fn(width, height, |x, y| {
            Rgb(image.get_pixel(x, y).0.map(level))
        }),
        FullPixels::Rgba16(image) => RgbImage::from_fn(width, height, |x, y| {
            let [red, green, blue, _] = image.get_pixel(x, y).0.map(level);
            Rgb([red, green, blue])
        }),
    }
}

/// Fills `hole` in `picture` with the fill built in, on every core, from [`SEED`], as a Remove of
/// it does: the photo with the hole filled, 8 bits a sample.
pub fn built_in(picture: &FullPixels, hole: &Mask) -> Result<(RgbImage, Took)> {
    let mut after = picture.clone();
    let started = Instant::now();
    let size = picture.dimensions();
    let window = fill::window(hole, size);
    let region = Region::of(picture, window, hole);
    let filled = PatchMatch::default()
        .fill(&region, SEED, &AtomicBool::new(false), &mut |_| {})
        .context("the fill stopped")?;
    fill::put(&mut after, window, &region, &filled);
    let total = started.elapsed();
    let took = Took {
        total,
        model: total,
        pieces: 1,
    };
    Ok((rgb_of(&after), took))
}

/// The seed LaMa fills from, as a new Remove's is: its square as it is.
const LAMA_SEED: u64 = 1;

/// The models, loaded: MI-GAN's pipeline in ONNX Runtime, and LaMa as the app runs it.
pub struct Models {
    migan: Session,
    lama: Arc<TimedLama>,
}

/// LaMa's model as the app loads it, timing each of its runs.
pub struct TimedLama {
    model: LamaModel,
    /// How long its runs took, and how many there were, since they were last taken.
    runs: Mutex<(Duration, usize)>,
}

impl TimedLama {
    /// How long its runs took since this was last asked, and how many there were.
    fn take(&self) -> (Duration, usize) {
        std::mem::take(
            &mut *self
                .runs
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        )
    }
}

impl Inpaint for TimedLama {
    fn inpaint(&self, image: Vec<f32>, hole: Vec<f32>) -> Result<Vec<f32>> {
        let started = Instant::now();
        let filled = self.model.inpaint(image, hole);
        let mut runs = self
            .runs
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        runs.0 += started.elapsed();
        runs.1 += 1;
        filled
    }
}

/// How long each model took to load.
pub struct Loaded {
    pub migan: Duration,
    pub lama: Duration,
}

impl Models {
    /// Loads MI-GAN's pipeline from `folder`, to run on `threads` threads, and LaMa's model from
    /// it, `lama_fp16.onnx`, as the app does, which runs on a thread for each physical core.
    pub fn load(env: &Environment, folder: &Path, threads: usize) -> Result<(Self, Loaded)> {
        let started = Instant::now();
        let migan = session(env, &folder.join("migan_pipeline_v2.onnx"), threads)?;
        let migan_took = started.elapsed();
        let started = Instant::now();
        let model = LamaModel::load(&folder.join("lama_fp16.onnx"))?;
        let lama = Arc::new(TimedLama {
            model,
            runs: Mutex::default(),
        });
        let loaded = Loaded {
            migan: migan_took,
            lama: started.elapsed(),
        };
        Ok((Self { migan, lama }, loaded))
    }

    /// Fills `hole` in `photo` with MI-GAN's pipeline, piece by piece.
    pub fn migan(&mut self, photo: &RgbImage, hole: &Mask) -> Result<(RgbImage, Took)> {
        let session = &mut self.migan;
        let size = photo.dimensions();
        let crop_of = |bounds: Rect| model_crop(bounds, size);
        by_pieces(photo, hole, &crop_of, |out, crop, _piece, left| {
            let (width, height) = (crop.width as usize, crop.height as usize);
            let plane = width * height;
            let mut image = vec![0_u8; 3 * plane];
            let mut mask = vec![255_u8; plane];
            for y in 0..height {
                for x in 0..width {
                    let (at_x, at_y) = (crop.left + x as u32, crop.top + y as u32);
                    let pixel = out.get_pixel(at_x, at_y).0;
                    for (channel, sample) in pixel.into_iter().enumerate() {
                        image[channel * plane + y * width + x] = sample;
                    }
                    if left(at_x, at_y) {
                        mask[y * width + x] = 0;
                    }
                }
            }
            let image = Tensor::from_array(([1_usize, 3, height, width], image))?;
            let mask = Tensor::from_array(([1_usize, 1, height, width], mask))?;
            let started = Instant::now();
            let outputs = session.run(ort::inputs!["image" => image, "mask" => mask])?;
            let took = started.elapsed();
            let (_, result) = outputs[0].try_extract_tensor::<u8>()?;
            let filled = RgbImage::from_fn(crop.width, crop.height, |x, y| {
                let at = y as usize * width + x as usize;
                Rgb([0, 1, 2].map(|channel| result[channel * plane + at]))
            });
            Ok((filled, took))
        })
    }

    /// Fills `hole` in `picture` with LaMa as a Remove of it does in the app, from seed 1, at the
    /// picture's precision: the photo with the hole filled, 8 bits a sample. Fails where LaMa
    /// couldn't fill it, rather than taking the fill built in in its place as the app does.
    pub fn lama(&mut self, picture: &FullPixels, hole: &Mask) -> Result<(RgbImage, Took)> {
        let mut after = picture.clone();
        let started = Instant::now();
        self.lama.take();
        let lama = Lama::new(self.lama.clone());
        let size = picture.dimensions();
        let window = lama.window(hole, size, LAMA_SEED);
        let region = Region::of(picture, window, hole);
        let filled = lama
            .fill(&region, LAMA_SEED, &AtomicBool::new(false), &mut |_| {})
            .context("the fill stopped")?;
        if let Some(trouble) = lama.trouble() {
            bail!("LaMa couldn't fill it: {trouble}");
        }
        fill::put(&mut after, window, &region, &filled);
        let total = started.elapsed();
        let (model, pieces) = self.lama.take();
        let took = Took {
            total,
            model,
            pieces,
        };
        Ok((rgb_of(&after), took))
    }
}

/// How LaMa is given a hole: the square around it, as [`model_crop`] makes one with `margin`
/// each side and then `scale` times as large; whether it's mirrored left to right for LaMa and
/// back; and whether a square the photo's edges cut is padded to a square by reflection, rather
/// than shrunk to 512 out of shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LamaOptions {
    pub margin: u32,
    pub scale: f32,
    pub mirror: bool,
    pub pad_edges: bool,
}

impl Default for LamaOptions {
    /// As step 10 compared it: MI-GAN's square, as it is.
    fn default() -> Self {
        Self {
            margin: PADDING,
            scale: 1.0,
            mirror: false,
            pad_edges: false,
        }
    }
}

/// Fills `hole` in `photo` with LaMa, which `run` runs on its inputs, piece by piece: each square
/// shrunk to [`SIDE`], the hole there as far as it's in any of the square's pixels, and what LaMa
/// fills enlarged back and blended in as MI-GAN's pipeline blends.
pub fn lama_with(
    run: &mut dyn FnMut(Vec<f32>, Vec<f32>) -> Result<Vec<f32>>,
    photo: &RgbImage,
    hole: &Mask,
    options: &LamaOptions,
) -> Result<(RgbImage, Took)> {
    let size = photo.dimensions();
    let crop_of = |bounds: Rect| square_of(bounds, size, options.margin, options.scale);
    by_pieces(photo, hole, &crop_of, |out, crop, piece, left| {
        let region =
            imageops::crop_imm(out, crop.left, crop.top, crop.width, crop.height).to_image();
        let holes = GrayImage::from_fn(crop.width, crop.height, |x, y| {
            Luma([if left(crop.left + x, crop.top + y) {
                255
            } else {
                0
            }])
        });
        // Where the photo's edges cut the square, the part cut is made up by reflection, the hole
        // too, so the square keeps its shape: otherwise it's shrunk to the model's square out of
        // shape.
        let ((before_x, after_x), (before_y, after_y)) = if options.pad_edges {
            let side = square_side(piece, options.margin, options.scale);
            (
                cut(piece.left, piece.width, crop.left, crop.width, side),
                cut(piece.top, piece.height, crop.top, crop.height, side),
            )
        } else {
            ((0, 0), (0, 0))
        };
        let (square, square_holes) = if before_x + after_x + before_y + after_y > 0 {
            let width = before_x + crop.width + after_x;
            let height = before_y + crop.height + after_y;
            let at = |x: u32, y: u32| {
                (
                    reflected(i64::from(x) - i64::from(before_x), crop.width),
                    reflected(i64::from(y) - i64::from(before_y), crop.height),
                )
            };
            (
                RgbImage::from_fn(width, height, |x, y| {
                    let (x, y) = at(x, y);
                    *region.get_pixel(x, y)
                }),
                GrayImage::from_fn(width, height, |x, y| {
                    let (x, y) = at(x, y);
                    *holes.get_pixel(x, y)
                }),
            )
        } else {
            (region.clone(), holes.clone())
        };
        let (square, square_holes) = if options.mirror {
            (
                imageops::flip_horizontal(&square),
                imageops::flip_horizontal(&square_holes),
            )
        } else {
            (square, square_holes)
        };
        let small = imageops::resize(&square, SIDE, SIDE, FilterType::Lanczos3);
        let small_holes = imageops::resize(&square_holes, SIDE, SIDE, FilterType::Triangle);
        let plane = (SIDE * SIDE) as usize;
        let mut image = vec![0.0_f32; 3 * plane];
        let mut mask = vec![0.0_f32; plane];
        for (at, (pixel, hole)) in small.pixels().zip(small_holes.pixels()).enumerate() {
            if hole.0[0] > 0 {
                mask[at] = 1.0;
            } else {
                for (channel, &sample) in pixel.0.iter().enumerate() {
                    image[channel * plane + at] = f32::from(sample) / 255.0;
                }
            }
        }
        let started = Instant::now();
        let result = run(image, mask)?;
        let took = started.elapsed();
        // Its colors come out from 0 to 255.
        let painted = RgbImage::from_fn(SIDE, SIDE, |x, y| {
            let at = (y * SIDE + x) as usize;
            Rgb([0, 1, 2].map(|channel| {
                result
                    .get(channel * plane + at)
                    .map_or(0, |level| level.round().clamp(0.0, 255.0) as u8)
            }))
        });
        let painted = if options.mirror {
            imageops::flip_horizontal(&painted)
        } else {
            painted
        };
        let (width, height) = square.dimensions();
        let back = imageops::resize(&painted, width, height, FilterType::CatmullRom);
        let back =
            imageops::crop_imm(&back, before_x, before_y, crop.width, crop.height).to_image();
        Ok((blended(&region, &back, &holes), took))
    })
}

/// LaMa in rten, loaded from a file, run on a thread pool of its own or rten's.
pub struct RtenLama {
    model: rten::Model,
    image: rten::NodeId,
    mask: rten::NodeId,
    output: rten::NodeId,
    pool: Option<std::sync::Arc<rten::ThreadPool>>,
}

impl RtenLama {
    /// LaMa from `path`, its weights prepacked with `prepack`, and how long it took to load.
    pub fn load(path: &Path, prepack: bool) -> Result<(Self, Duration)> {
        let started = Instant::now();
        let model = rten::ModelOptions::with_all_ops()
            .prepack_weights(prepack)
            .load_file(path)
            .map_err(|error| anyhow!("{}: {error}", path.display()))?;
        let took = started.elapsed();
        let image = model.node_id("image")?;
        let mask = model.node_id("mask")?;
        let output = *model.output_ids().first().context("LaMa has no output")?;
        let lama = Self {
            model,
            image,
            mask,
            output,
            pool: None,
        };
        Ok((lama, took))
    }

    /// Runs it on `threads` threads from now on, or rten's own pool's with none.
    pub fn on_threads(&mut self, threads: Option<usize>) {
        self.pool =
            threads.map(|threads| std::sync::Arc::new(rten::ThreadPool::with_num_threads(threads)));
    }

    /// What LaMa gives for `image` and `mask`, as [`lama_with`] gives them.
    pub fn run(&self, image: Vec<f32>, mask: Vec<f32>) -> Result<Vec<f32>> {
        use rten_tensor::prelude::*;
        let side = SIDE as usize;
        let image = rten_tensor::Tensor::from_data(&[1, 3, side, side], image);
        let mask = rten_tensor::Tensor::from_data(&[1, 1, side, side], mask);
        let options = rten::RunOptions::default().with_thread_pool(self.pool.clone());
        let mut outputs = self
            .model
            .run(
                vec![(self.image, image.into()), (self.mask, mask.into())],
                &[self.output],
                Some(options),
            )
            .map_err(|error| anyhow!("{error}"))?;
        let output: rten_tensor::Tensor<f32> = outputs
            .remove(0)
            .try_into()
            .map_err(|error| anyhow!("{error:?}"))?;
        Ok(output.to_vec())
    }
}

/// A session of the model at `path`, on `threads` threads.
fn session(env: &Environment, path: &Path, threads: usize) -> Result<Session> {
    let build = || -> ort::Result<Session> {
        Session::builder(env)?
            .with_optimization_level(GraphOptimizationLevel::All)?
            .with_intra_threads(threads)?
            .commit_from_file(path)
    };
    build().map_err(|error| anyhow!("{}: {error}", path.display()))
}

/// Fills `hole` in a copy of `photo` piece by piece, each by `fill`, which is given the copy as
/// it is, the square to fill, as `crop_of` makes it around the piece, the piece's bounds, and
/// whether a pixel of the photo is in the hole still, and gives that square filled and how long its model took. Of what
/// it gives, the piece's pixels and those outside the hole are taken: the other pieces' are
/// filled in turn.
fn by_pieces(
    photo: &RgbImage,
    hole: &Mask,
    crop_of: &dyn Fn(Rect) -> Rect,
    mut fill: impl FnMut(
        &RgbImage,
        Rect,
        Rect,
        &dyn Fn(u32, u32) -> bool,
    ) -> Result<(RgbImage, Duration)>,
) -> Result<(RgbImage, Took)> {
    let started = Instant::now();
    let mut out = photo.clone();
    let mut left = hole.inside.clone();
    let mut model = Duration::ZERO;
    let pieces = pieces(hole);
    for piece in &pieces {
        let crop = crop_of(piece.bounds);
        let bounds = hole.bounds;
        let still = |x: u32, y: u32| {
            has(hole, x, y) && left[((y - bounds.top) * bounds.width + x - bounds.left) as usize]
        };
        let (filled, took) = fill(&out, crop, piece.bounds, &still)?;
        model += took;
        for y in 0..crop.height {
            for x in 0..crop.width {
                let (at_x, at_y) = (crop.left + x, crop.top + y);
                if still(at_x, at_y) && !piece.has(hole, at_x, at_y) {
                    continue;
                }
                out.put_pixel(at_x, at_y, *filled.get_pixel(x, y));
            }
        }
        for y in piece.bounds.top..piece.bounds.bottom() {
            for x in piece.bounds.left..piece.bounds.right() {
                if piece.has(hole, x, y) {
                    left[((y - bounds.top) * bounds.width + x - bounds.left) as usize] = false;
                }
            }
        }
    }
    let took = Took {
        total: started.elapsed(),
        model,
        pieces: pieces.len(),
    };
    Ok((out, took))
}

/// A part of a hole a model fills at once: the hole's pixels within `range` along its longer
/// side, across with `across`, which lie in `bounds`.
struct Piece {
    across: bool,
    range: Range<u32>,
    bounds: Rect,
}

impl Piece {
    /// Whether the pixel `(x, y)` of the photo is of the piece of `hole`.
    fn has(&self, hole: &Mask, x: u32, y: u32) -> bool {
        let along = if self.across { x } else { y };
        self.range.contains(&along) && has(hole, x, y)
    }
}

/// The pieces a model fills `hole` in: all of it, unless it's more than [`LONG`] times as long as
/// it's wide, then pieces about as long as it's wide, along its longer side.
fn pieces(hole: &Mask) -> Vec<Piece> {
    let bounds = hole.bounds;
    let across = bounds.width >= bounds.height;
    let (long, short) = if across {
        (bounds.width, bounds.height)
    } else {
        (bounds.height, bounds.width)
    };
    let count = if long > LONG * short {
        (f64::from(long) / f64::from(short.max(1))).round().max(1.0) as u32
    } else {
        1
    };
    let start = if across { bounds.left } else { bounds.top };
    (0..count)
        .filter_map(|at| {
            let range = start + long * at / count..start + long * (at + 1) / count;
            let mut piece = Piece {
                across,
                range,
                bounds,
            };
            piece.bounds = bounds_of(hole, &piece)?;
            Some(piece)
        })
        .collect()
}

/// The rectangle the pixels of `piece` of `hole` lie in; none when it has none.
fn bounds_of(hole: &Mask, piece: &Piece) -> Option<Rect> {
    let bounds = hole.bounds;
    let (mut least, mut most): (Option<(u32, u32)>, (u32, u32)) = (None, (0, 0));
    for y in bounds.top..bounds.bottom() {
        for x in bounds.left..bounds.right() {
            if piece.has(hole, x, y) {
                let (left, top) = least.unwrap_or((x, y));
                least = Some((left.min(x), top.min(y)));
                most = (most.0.max(x), most.1.max(y));
            }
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

/// The square a model is given around the part of a hole in `bounds`, in a photo `size`: as wide
/// as its longer side and [`PADDING`] each side, at least [`SIDE`], about its middle, moved
/// inside the photo, and cut by its edges where it's smaller, as MI-GAN's pipeline crops.
pub fn model_crop(bounds: Rect, size: (u32, u32)) -> Rect {
    square_of(bounds, size, PADDING, 1.0)
}

/// The square around the part of a hole in `bounds`, in a photo `size`, as [`model_crop`] makes
/// it, with `margin` each side in place of [`PADDING`], then `scale` times as large.
pub fn square_of(bounds: Rect, size: (u32, u32), margin: u32, scale: f32) -> Rect {
    let side = square_side(bounds, margin, scale);
    // Centered on the piece, moved inside the photo, or all of an axis it's longer than.
    let span = |start: u32, length: u32, total: u32| {
        if side >= total {
            return (0, total);
        }
        let from = (start + length / 2)
            .saturating_sub(side / 2)
            .min(total - side);
        (from, from + side)
    };
    let (left, right) = span(bounds.left, bounds.width, size.0);
    let (top, bottom) = span(bounds.top, bounds.height, size.1);
    Rect {
        left,
        top,
        width: right - left,
        height: bottom - top,
    }
}

/// How long a side [`square_of`] gives the square around `bounds`, before the photo's edges cut
/// it: the longer side of `bounds` with `margin` each side, `scale` times as large, at least
/// [`SIDE`].
pub fn square_side(bounds: Rect, margin: u32, scale: f32) -> u32 {
    let side = ((bounds.width.max(bounds.height) + 2 * margin) as f32 * scale).round() as u32;
    side.max(SIDE)
}

/// How much of a square `side` long, centered on a piece from `start` `length` long, the photo's
/// edges cut before and after the part of it, from `from` `span` long, that's in the photo.
fn cut(start: u32, length: u32, from: u32, span: u32, side: u32) -> (u32, u32) {
    let Some(missing) = side.checked_sub(span).filter(|&missing| missing > 0) else {
        return (0, 0);
    };
    let wanted = i64::from(start + length / 2) - i64::from(side / 2);
    let before = (i64::from(from) - wanted).clamp(0, i64::from(missing)) as u32;
    (before, missing - before)
}

/// The place `at` takes in a span `length` long, reflected at its ends as many times as it takes,
/// the pixel at an end not taken twice.
fn reflected(at: i64, length: u32) -> u32 {
    let length = i64::from(length);
    let period = 2 * length;
    let at = at.rem_euclid(period);
    (if at < length { at } else { period - at - 1 }) as u32
}

/// `filled` blended into `region` as MI-GAN's pipeline blends: through the part of the region
/// outside `holes`, grown by a pixel and blurred by a Gaussian of σ 1 five pixels across.
fn blended(region: &RgbImage, filled: &RgbImage, holes: &GrayImage) -> RgbImage {
    let (width, height) = region.dimensions();
    let at = |x: i64, y: i64| {
        let x = x.clamp(0, i64::from(width) - 1) as u32;
        let y = y.clamp(0, i64::from(height) - 1) as u32;
        (x, y)
    };
    // What's known, grown by a pixel.
    let known: Vec<f32> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| {
            let any_known = (-1..=1).any(|dy| {
                (-1..=1).any(|dx| {
                    let (x, y) = at(i64::from(x) + dx, i64::from(y) + dy);
                    holes.get_pixel(x, y).0[0] == 0
                })
            });
            if any_known { 1.0 } else { 0.0 }
        })
        .collect();
    let kernel: Vec<f32> = (-2..=2_i32)
        .map(|d| (-(d * d) as f32 / 2.0).exp())
        .collect();
    let total: f32 = kernel.iter().sum();
    let blur = |values: &[f32], across: bool| -> Vec<f32> {
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| {
                (-2..=2_i64)
                    .zip(&kernel)
                    .map(|(d, weight)| {
                        let (x, y) = if across {
                            at(i64::from(x) + d, i64::from(y))
                        } else {
                            at(i64::from(x), i64::from(y) + d)
                        };
                        weight * values[(y * width + x) as usize]
                    })
                    .sum::<f32>()
                    / total
            })
            .collect()
    };
    let weights = blur(&blur(&known, true), false);
    RgbImage::from_fn(width, height, |x, y| {
        let weight = weights[(y * width + x) as usize];
        let (kept, made) = (region.get_pixel(x, y).0, filled.get_pixel(x, y).0);
        Rgb([0, 1, 2].map(|channel| {
            (f32::from(kept[channel]) * weight + f32::from(made[channel]) * (1.0 - weight))
                .round()
                .clamp(0.0, 255.0) as u8
        }))
    })
}
