//! The engines: the content-aware fill built into imangoe, and the MI-GAN and LaMa models run by
//! ONNX Runtime, each filling a hole in a copy of the photo, 8 bits a sample.
//!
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
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use image::imageops::{self, FilterType};
use image::{GrayImage, Luma, Rgb, RgbImage};
use imangoe_core::retouch::fill::{self, Fill, Mask, PatchMatch, Rect, Region};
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

/// The models, loaded.
pub struct Models {
    migan: Session,
    lama: Session,
}

/// How long each model took to load.
pub struct Loaded {
    pub migan: Duration,
    pub lama: Duration,
}

impl Models {
    /// Loads MI-GAN's pipeline and LaMa from `folder`, each to run on `threads` threads.
    pub fn load(env: &Environment, folder: &Path, threads: usize) -> Result<(Self, Loaded)> {
        let started = Instant::now();
        let migan = session(env, &folder.join("migan_pipeline_v2.onnx"), threads)?;
        let migan_took = started.elapsed();
        let started = Instant::now();
        let lama = session(env, &folder.join("lama_fp32.onnx"), threads)?;
        let loaded = Loaded {
            migan: migan_took,
            lama: started.elapsed(),
        };
        Ok((Self { migan, lama }, loaded))
    }

    /// Fills `hole` in `photo` with MI-GAN's pipeline, piece by piece.
    pub fn migan(&mut self, photo: &RgbImage, hole: &Mask) -> Result<(RgbImage, Took)> {
        let session = &mut self.migan;
        by_pieces(photo, hole, |out, crop, left| {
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

    /// Fills `hole` in `photo` with LaMa, piece by piece: each square shrunk to [`SIDE`], the
    /// hole there as far as it's in any of the square's pixels, and what LaMa fills enlarged
    /// back and blended in as MI-GAN's pipeline blends.
    pub fn lama(&mut self, photo: &RgbImage, hole: &Mask) -> Result<(RgbImage, Took)> {
        let session = &mut self.lama;
        by_pieces(photo, hole, |out, crop, left| {
            let region =
                imageops::crop_imm(out, crop.left, crop.top, crop.width, crop.height).to_image();
            let holes = GrayImage::from_fn(crop.width, crop.height, |x, y| {
                Luma([if left(crop.left + x, crop.top + y) {
                    255
                } else {
                    0
                }])
            });
            let small = imageops::resize(&region, SIDE, SIDE, FilterType::Lanczos3);
            let small_holes = imageops::resize(&holes, SIDE, SIDE, FilterType::Triangle);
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
            let side = SIDE as usize;
            let image = Tensor::from_array(([1_usize, 3, side, side], image))?;
            let mask = Tensor::from_array(([1_usize, 1, side, side], mask))?;
            let started = Instant::now();
            let outputs = session.run(ort::inputs!["image" => image, "mask" => mask])?;
            let took = started.elapsed();
            let (_, result) = outputs[0].try_extract_tensor::<f32>()?;
            // Its colors come out from 0 to 255.
            let painted = RgbImage::from_fn(SIDE, SIDE, |x, y| {
                let at = (y * SIDE + x) as usize;
                Rgb([0, 1, 2]
                    .map(|channel| result[channel * plane + at].round().clamp(0.0, 255.0) as u8))
            });
            let back = imageops::resize(&painted, crop.width, crop.height, FilterType::CatmullRom);
            Ok((blended(&region, &back, &holes), took))
        })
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
/// it is, the square to fill, and whether a pixel of the photo is in the hole still, and gives
/// that square filled and how long its model took. Of what it gives, the piece's pixels and those
/// outside the hole are taken: the other pieces' are filled in turn.
fn by_pieces(
    photo: &RgbImage,
    hole: &Mask,
    mut fill: impl FnMut(&RgbImage, Rect, &dyn Fn(u32, u32) -> bool) -> Result<(RgbImage, Duration)>,
) -> Result<(RgbImage, Took)> {
    let started = Instant::now();
    let size = photo.dimensions();
    let mut out = photo.clone();
    let mut left = hole.inside.clone();
    let mut model = Duration::ZERO;
    let pieces = pieces(hole);
    for piece in &pieces {
        let crop = model_crop(piece.bounds, size);
        let bounds = hole.bounds;
        let still = |x: u32, y: u32| {
            has(hole, x, y) && left[((y - bounds.top) * bounds.width + x - bounds.left) as usize]
        };
        let (filled, took) = fill(&out, crop, &still)?;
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
    let side = (bounds.width.max(bounds.height) + 2 * PADDING).max(SIDE);
    let span = |start: u32, length: u32, total: u32| {
        let middle = start + length / 2;
        let (mut from, mut to) = (
            middle.saturating_sub(side / 2),
            (middle + side / 2).min(total),
        );
        let excess = side.saturating_sub(to - from);
        from = from.saturating_sub(excess);
        to = (to + excess).min(total);
        (from, to)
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
