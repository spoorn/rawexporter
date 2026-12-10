//! The pixels retouches change: a photo's full picture, at its precision, or a picture of it on
//! screen, 8 bits a sample in red, green, blue and alpha or blue, green, red and alpha. A part of
//! either is read as an [`Image`] of `f32` samples, red, green, blue and alpha, each from 0 to 255
//! with a 16-bit picture's fractions, and mixed back in, each pixel as much as a coverage says,
//! rounded to the picture's precision once. A patch is put in at any size, each pixel the patch's
//! pixels over it, as much of it as they cover.

use super::fill::Image;
use super::{Part, Patch, Rect};
use crate::grade::ChannelOrder;
use crate::thumbnail::FullPixels;

/// How many samples a pixel of an [`Image`] read from a target has: red, green, blue and alpha.
pub(super) const SAMPLES: usize = 4;

/// A picture retouches change.
pub(super) enum Target<'a> {
    /// A photo's full picture, upright.
    Full(&'a mut FullPixels),
    /// A picture of a photo on screen: `width` by `height` pixels of four samples, in `order`.
    Screen {
        pixels: &'a mut [u8],
        width: u32,
        height: u32,
        order: ChannelOrder,
    },
}

impl Target<'_> {
    pub(super) fn size(&self) -> (u32, u32) {
        match self {
            Self::Full(picture) => picture.dimensions(),
            Self::Screen { width, height, .. } => (*width, *height),
        }
    }

    /// The part `rect` of it, within it, as samples red, green, blue and alpha, the alpha of a
    /// picture without any 255.
    pub(super) fn read(&self, rect: Rect) -> Image {
        let (width, height) = (rect.width as usize, rect.height as usize);
        let mut samples = Vec::with_capacity(width * height * SAMPLES);
        for y in rect.top..rect.bottom() {
            for x in rect.left..rect.right() {
                samples.extend(self.pixel(x, y));
            }
        }
        Image {
            width,
            height,
            channels: SAMPLES,
            samples,
        }
    }

    /// The pixel `(x, y)`, red, green, blue and alpha.
    fn pixel(&self, x: u32, y: u32) -> [f32; SAMPLES] {
        match self {
            Self::Full(picture) => full_pixel(picture, x, y),
            Self::Screen {
                pixels,
                width,
                order,
                ..
            } => {
                let at = (y as usize * *width as usize + x as usize) * SAMPLES;
                let [first, green, last, alpha] =
                    [0, 1, 2, 3].map(|at_| f32::from(pixels[at + at_]));
                match order {
                    ChannelOrder::Rgba => [first, green, last, alpha],
                    ChannelOrder::Bgra => [last, green, first, alpha],
                }
            }
        }
    }

    /// Mixes `image`, red, green, blue and alpha, into the part `rect` of it, within it, each
    /// pixel as much as `alpha` says for it, from 0 to 1, row by row: in full where it's 1, not at
    /// all where it's 0.
    pub(super) fn mix(&mut self, rect: Rect, image: &Image, alpha: &[f32]) {
        let channels = image.channels;
        let pixels = (rect.top..rect.bottom())
            .flat_map(|y| (rect.left..rect.right()).map(move |x| (x, y)))
            .zip(image.samples.chunks_exact(channels))
            .zip(alpha);
        for (((x, y), new), &alpha) in pixels {
            if alpha <= 0.0 {
                continue;
            }
            let mut mixed = self.pixel(x, y);
            for (old, &new) in mixed.iter_mut().zip(new) {
                *old = if alpha >= 1.0 {
                    new
                } else {
                    *old + alpha * (new - *old)
                };
            }
            self.set(x, y, mixed);
        }
    }

    /// Sets the pixel `(x, y)` to `samples`, red, green, blue and alpha, rounded to its precision.
    fn set(&mut self, x: u32, y: u32, samples: [f32; SAMPLES]) {
        let level = |sample: f32| sample.round().clamp(0.0, 255.0) as u8;
        let deep = |sample: f32| (sample * 257.0).round().clamp(0.0, 65535.0) as u16;
        match self {
            Self::Full(FullPixels::Rgba8(image)) => {
                image.get_pixel_mut(x, y).0 = samples.map(level)
            }
            Self::Full(FullPixels::Rgb16(image)) => {
                let [red, green, blue, _] = samples.map(deep);
                image.get_pixel_mut(x, y).0 = [red, green, blue];
            }
            Self::Full(FullPixels::Rgba16(image)) => {
                image.get_pixel_mut(x, y).0 = samples.map(deep)
            }
            Self::Screen {
                pixels,
                width,
                order,
                ..
            } => {
                let at = (y as usize * *width as usize + x as usize) * SAMPLES;
                let [red, green, blue, alpha] = samples.map(level);
                let ordered = match order {
                    ChannelOrder::Rgba => [red, green, blue, alpha],
                    ChannelOrder::Bgra => [blue, green, red, alpha],
                };
                pixels[at..at + SAMPLES].copy_from_slice(&ordered);
            }
        }
    }
}

/// Puts `patch` into `target`, a picture of the whole photo, upright, which is `full` at its full
/// size, each of its parts in turn: each of its pixels the part's pixels over it, the mean of them
/// as much as each covers and as much of the pixel as they cover together, mixed in by that.
pub(super) fn put(target: &mut Target<'_>, full: (u32, u32), patch: &Patch) {
    for part in &patch.parts {
        put_part(target, full, part);
    }
}

/// Puts `part`, of a patch, into `target`, as [`put`] does.
fn put_part(target: &mut Target<'_>, full: (u32, u32), part: &Part) {
    let (width, height) = target.size();
    let (across, down) = (
        f64::from(width) / f64::from(full.0.max(1)),
        f64::from(height) / f64::from(full.1.max(1)),
    );
    // How many pixels of the full size a pixel of the patch is across and down.
    let step = f64::from(1_u32 << part.halvings.min(16));
    let (patch_width, patch_height) = part.pixels.dimensions();
    let (left, top) = (f64::from(part.bounds.left), f64::from(part.bounds.top));
    let right = left + f64::from(patch_width) * step;
    let bottom = top + f64::from(patch_height) * step;
    let start =
        |at: f64, scale: f64, length: u32| ((at * scale).floor().max(0.0) as u32).min(length);
    let end = |at: f64, scale: f64, length: u32| ((at * scale).ceil().max(0.0) as u32).min(length);
    let rect = Rect {
        left: start(left, across, width),
        top: start(top, down, height),
        width: end(right, across, width) - start(left, across, width),
        height: end(bottom, down, height) - start(top, down, height),
    };
    if rect.is_empty() || patch_width == 0 || patch_height == 0 {
        return;
    }
    let source = read_patch(&part.pixels);
    let mut samples = Vec::with_capacity((rect.width * rect.height) as usize * SAMPLES);
    let mut alpha = Vec::with_capacity((rect.width * rect.height) as usize);
    // Where a pixel of the target starts and ends in the patch's pixels, one way.
    let span = |at: u32, scale: f64, from: f64| {
        let start = (f64::from(at) / scale - from) / step;
        let end = (f64::from(at + 1) / scale - from) / step;
        (start, end)
    };
    for y in rect.top..rect.bottom() {
        let (top_in, bottom_in) = span(y, down, top);
        for x in rect.left..rect.right() {
            let (left_in, right_in) = span(x, across, left);
            let mut color = [0.0_f64; SAMPLES];
            let mut covered = 0.0_f64;
            let rows = (top_in.floor().max(0.0) as u32)
                ..(bottom_in.ceil().max(0.0) as u32).min(patch_height);
            for row in rows {
                let tall =
                    (bottom_in.min(f64::from(row + 1)) - top_in.max(f64::from(row))).max(0.0);
                let columns = (left_in.floor().max(0.0) as u32)
                    ..(right_in.ceil().max(0.0) as u32).min(patch_width);
                for column in columns {
                    let wide = (right_in.min(f64::from(column + 1))
                        - left_in.max(f64::from(column)))
                    .max(0.0);
                    let at = (row * patch_width + column) as usize;
                    let weight = tall * wide * f64::from(part.alpha[at]) / 255.0;
                    if weight <= 0.0 {
                        continue;
                    }
                    for (color, sample) in color
                        .iter_mut()
                        .zip(&source.samples[at * SAMPLES..][..SAMPLES])
                    {
                        *color += weight * f64::from(*sample);
                    }
                    covered += weight;
                }
            }
            let whole = (right_in - left_in) * (bottom_in - top_in);
            if covered > 0.0 && whole > 0.0 {
                samples.extend(color.map(|color| (color / covered) as f32));
                alpha.push((covered / whole).min(1.0) as f32);
            } else {
                samples.extend([0.0; SAMPLES]);
                alpha.push(0.0);
            }
        }
    }
    let image = Image {
        width: rect.width as usize,
        height: rect.height as usize,
        channels: SAMPLES,
        samples,
    };
    target.mix(rect, &image, &alpha);
}

/// The pixel `(x, y)` of `picture`, red, green, blue and alpha, the alpha of a picture without any
/// 255.
fn full_pixel(picture: &FullPixels, x: u32, y: u32) -> [f32; SAMPLES] {
    let deep = |sample: u16| f32::from(sample) / 257.0;
    match picture {
        FullPixels::Rgba8(image) => image.get_pixel(x, y).0.map(f32::from),
        FullPixels::Rgb16(image) => {
            let [red, green, blue] = image.get_pixel(x, y).0.map(deep);
            [red, green, blue, 255.0]
        }
        FullPixels::Rgba16(image) => image.get_pixel(x, y).0.map(deep),
    }
}

/// All of `pixels`, a patch's, as samples red, green, blue and alpha.
fn read_patch(pixels: &FullPixels) -> Image {
    let (width, height) = pixels.dimensions();
    let samples = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| full_pixel(pixels, x, y))
        .collect();
    Image {
        width: width as usize,
        height: height as usize,
        channels: SAMPLES,
        samples,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use image::{Rgb, Rgba, RgbaImage};

    use super::*;
    use crate::thumbnail::Rgb16Image;

    #[test]
    fn reads_and_mixes_back_at_the_pictures_precision() {
        let mut deep = FullPixels::Rgb16(Rgb16Image::from_pixel(4, 3, Rgb([1000, 2000, 65535])));
        let rect = Rect {
            left: 1,
            top: 1,
            width: 2,
            height: 1,
        };
        let mut target = Target::Full(&mut deep);
        let image = target.read(rect);
        assert_eq!(
            image.samples[..4],
            [1000.0 / 257.0, 2000.0 / 257.0, 255.0, 255.0]
        );
        // Mixed back unchanged, in full, every level is as it was.
        target.mix(rect, &image, &[1.0, 1.0]);
        // Half way to black, then not at all.
        let black = Image {
            width: 2,
            height: 1,
            channels: SAMPLES,
            samples: vec![0.0; 8],
        };
        target.mix(rect, &black, &[0.5, 0.0]);
        let FullPixels::Rgb16(deep) = deep else {
            unreachable!()
        };
        assert_eq!(deep.get_pixel(0, 0).0, [1000, 2000, 65535]);
        assert_eq!(deep.get_pixel(1, 1).0, [500, 1000, 32768]);
        assert_eq!(deep.get_pixel(2, 1).0, [1000, 2000, 65535]);
    }

    #[test]
    fn a_screen_picture_in_blue_green_red_order_reads_as_red_green_blue() {
        let mut pixels = vec![10, 20, 30, 255, 40, 50, 60, 128];
        let mut target = Target::Screen {
            pixels: &mut pixels,
            width: 2,
            height: 1,
            order: ChannelOrder::Bgra,
        };
        let rect = Rect {
            left: 0,
            top: 0,
            width: 2,
            height: 1,
        };
        let image = target.read(rect);
        assert_eq!(
            image.samples,
            [30.0, 20.0, 10.0, 255.0, 60.0, 50.0, 40.0, 128.0]
        );
        let red = Image {
            width: 2,
            height: 1,
            channels: SAMPLES,
            samples: vec![255.0, 0.0, 0.0, 255.0, 255.0, 0.0, 0.0, 255.0],
        };
        target.mix(rect, &red, &[1.0, 0.0]);
        assert_eq!(pixels, [0, 0, 255, 255, 40, 50, 60, 128]);
    }

    #[test]
    fn a_patch_goes_in_at_any_size_as_much_as_it_covers() {
        // A red patch 4 by 4 at (8, 8) of a photo 32 by 32, covering its left half, and a blue
        // part of it at (24, 24), all of it.
        let part = |left, color, alpha: Vec<u8>| {
            Arc::new(Part {
                bounds: Rect {
                    left,
                    top: left,
                    width: 4,
                    height: 4,
                },
                halvings: 0,
                pixels: FullPixels::Rgba8(RgbaImage::from_pixel(4, 4, Rgba(color))),
                alpha,
            })
        };
        let patch = Patch {
            photo: (32, 32),
            part_count: 2,
            parts: vec![
                part(
                    8,
                    [255, 0, 0, 255],
                    (0..16).map(|at| if at % 4 < 2 { 255 } else { 0 }).collect(),
                ),
                part(24, [0, 0, 255, 255], vec![255; 16]),
            ],
        };
        let grey = || FullPixels::Rgba8(RgbaImage::from_pixel(32, 32, Rgba([100, 100, 100, 255])));
        let mut full = grey();
        put(&mut Target::Full(&mut full), (32, 32), &patch);
        let FullPixels::Rgba8(full) = full else {
            unreachable!()
        };
        assert_eq!(full.get_pixel(9, 9).0, [255, 0, 0, 255]);
        assert_eq!(full.get_pixel(10, 9).0, [100, 100, 100, 255]);
        assert_eq!(full.get_pixel(7, 9).0, [100, 100, 100, 255]);
        assert_eq!(full.get_pixel(25, 27).0, [0, 0, 255, 255]);
        assert_eq!(
            full.get_pixel(20, 20).0,
            [100, 100, 100, 255],
            "between the parts"
        );
        // At a quarter, the 4 by 4 is a pixel, half covered.
        let mut pixels = vec![100_u8; 8 * 8 * 4];
        put(
            &mut Target::Screen {
                pixels: &mut pixels,
                width: 8,
                height: 8,
                order: ChannelOrder::Rgba,
            },
            (32, 32),
            &patch,
        );
        assert_eq!(pixels[(2 * 8 + 2) * 4..][..4], [178, 50, 50, 178]);
    }
}
