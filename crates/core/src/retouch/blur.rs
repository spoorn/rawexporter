//! Blurring, as a Blur retouch does to its area and a feather to an area's edge: three box blurs
//! one after another, across then down, which come close to a Gaussian (the widths as Kovesi
//! chose them, "Fast almost-Gaussian filtering", 2010). Each box is a running sum, so a blur takes
//! as long however far it reaches. Past a picture's edge, its edge pixels carry on.

use super::Coverage;
use super::fill::Image;
use super::pixels::Target;

/// The widths of three boxes, each odd, whose blurs one after another come close to a Gaussian
/// of `sigma` pixels; at most a σ of a pixel's width, boxes of 1, which blur nothing.
pub(super) fn boxes(sigma: f64) -> [usize; 3] {
    const BOXES: f64 = 3.0;
    let sigma = if sigma.is_finite() {
        sigma.max(0.0)
    } else {
        0.0
    };
    let ideal = (12.0 * sigma * sigma / BOXES + 1.0).sqrt();
    let mut lower = ideal.floor() as usize;
    if lower.is_multiple_of(2) {
        lower = lower.saturating_sub(1).max(1);
    }
    let lower_f = lower as f64;
    let narrower =
        ((12.0 * sigma * sigma - BOXES * lower_f * lower_f - 4.0 * BOXES * lower_f - 3.0 * BOXES)
            / (-4.0 * lower_f - 4.0))
            .round()
            .clamp(0.0, BOXES) as usize;
    [0, 1, 2].map(|at| if at < narrower { lower } else { lower + 2 })
}

/// How far, in pixels, blurs by `boxes` reach from a pixel.
pub(super) fn reach(boxes: [usize; 3]) -> usize {
    boxes.iter().map(|width| width / 2).sum()
}

/// Blurs `image` by `boxes` in turn, across then down, as if its edge pixels went on past it.
pub(super) fn blur_image(image: &mut Image, boxes: [usize; 3]) {
    let Image {
        width,
        height,
        channels,
        ..
    } = *image;
    if width == 0 || height == 0 || channels == 0 {
        return;
    }
    let mut spare = Vec::new();
    for radius in boxes
        .map(|width| width / 2)
        .into_iter()
        .filter(|&radius| radius > 0)
    {
        across(
            &mut image.samples,
            (width, height, channels),
            radius,
            &mut spare,
        );
        down(
            &mut image.samples,
            (width, height, channels),
            radius,
            &mut spare,
        );
    }
}

/// A box blur `radius` either way along each row of `samples`, `width` by `height` with
/// `channels` samples a pixel. `spare` is room to work in.
fn across(
    samples: &mut [f32],
    (width, _, channels): (usize, usize, usize),
    radius: usize,
    spare: &mut Vec<f32>,
) {
    let row = width * channels;
    let scale = 1.0 / (2 * radius + 1) as f64;
    for line in samples.chunks_exact_mut(row) {
        spare.clear();
        spare.extend_from_slice(line);
        for channel in 0..channels {
            let at = |x: isize| {
                f64::from(spare[x.clamp(0, width as isize - 1) as usize * channels + channel])
            };
            let radius = radius as isize;
            let mut sum: f64 = (-radius..=radius).map(at).sum();
            for x in 0..width as isize {
                line[x as usize * channels + channel] = (sum * scale) as f32;
                sum += at(x + radius + 1) - at(x - radius);
            }
        }
    }
}

/// A box blur `radius` either way down each column of `samples`, `width` by `height` with
/// `channels` samples a pixel, a row at a time. `spare` is room to work in.
fn down(
    samples: &mut [f32],
    (width, height, channels): (usize, usize, usize),
    radius: usize,
    spare: &mut Vec<f32>,
) {
    let row = width * channels;
    spare.clear();
    spare.extend_from_slice(samples);
    let line = |y: isize| &spare[y.clamp(0, height as isize - 1) as usize * row..][..row];
    let radius = radius as isize;
    let scale = 1.0 / (2 * radius + 1) as f64;
    let mut sums = vec![0.0_f64; row];
    for y in -radius..=radius {
        for (sum, sample) in sums.iter_mut().zip(line(y)) {
            *sum += f64::from(*sample);
        }
    }
    for (y, out) in samples.chunks_exact_mut(row).enumerate() {
        for (out, sum) in out.iter_mut().zip(&sums) {
            *out = (sum * scale) as f32;
        }
        let y = y as isize;
        for ((sum, coming), going) in sums
            .iter_mut()
            .zip(line(y + radius + 1))
            .zip(line(y - radius))
        {
            *sum += f64::from(*coming) - f64::from(*going);
        }
    }
}

/// Blurs the part of `target` `coverage` covers by a Gaussian of `sigma` pixels, each pixel
/// mixed in as much as the coverage says: the blur takes in the pixels around the part, as far as
/// it reaches.
pub(super) fn blur(target: &mut Target<'_>, coverage: &Coverage, sigma: f64) {
    let boxes = boxes(sigma);
    let reach = reach(boxes);
    if reach == 0 {
        return;
    }
    let around = coverage.bounds.grown(reach as u32, target.size());
    let mut image = target.read(around);
    blur_image(&mut image, boxes);
    let part = image.part(
        coverage.bounds.left - around.left,
        coverage.bounds.top - around.top,
        coverage.bounds.width,
        coverage.bounds.height,
    );
    target.mix(coverage.bounds, &part, &coverage.alpha);
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage, imageops};

    use super::super::tests::square;
    use super::*;
    use crate::grade::ChannelOrder;
    use crate::thumbnail::FullPixels;

    #[test]
    fn three_boxes_come_close_to_a_gaussian() {
        // Boxes of odd widths can't make a σ of a pixel or two closely, but blur by about it.
        assert_eq!(boxes(1.0), [1, 1, 3]);
        for sigma in [2.5, 4.0, 10.0, 40.0] {
            let boxes = boxes(sigma);
            assert!(boxes.iter().all(|width| width % 2 == 1), "{boxes:?}");
            // The variance of a box of width w is (w² − 1) / 12; of three, the sum.
            let variance: f64 = boxes
                .iter()
                .map(|&width| ((width * width) as f64 - 1.0) / 12.0)
                .sum();
            assert!(
                (variance.sqrt() - sigma).abs() / sigma < 0.1,
                "{sigma}: {boxes:?} make {}",
                variance.sqrt()
            );
        }
        assert_eq!(boxes(0.0), [1, 1, 1]);
        assert_eq!(boxes(f64::NAN), [1, 1, 1]);
    }

    /// A picture `width` by `height` of fine stripes and a gradient, to blur.
    fn busy(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            let stripe = if (x / 3 + y / 5) % 2 == 0 { 200 } else { 40 };
            Rgba([
                stripe,
                (x * 255 / width) as u8,
                (y * 255 / height) as u8,
                255,
            ])
        })
    }

    #[test]
    fn a_flat_color_stays_flat_and_nothing_outside_the_area_changes() {
        let flat = RgbaImage::from_pixel(60, 40, Rgba([90, 140, 200, 255]));
        let mut picture = FullPixels::Rgba8(flat.clone());
        let coverage = square(0.2, 0.2, 0.8, 0.8).mask(60, 40).unwrap();
        blur(&mut Target::Full(&mut picture), &coverage, 3.0);
        let FullPixels::Rgba8(blurred) = picture else {
            unreachable!()
        };
        assert_eq!(blurred, flat);

        let original = busy(60, 40);
        let mut picture = FullPixels::Rgba8(original.clone());
        let mut area = square(0.3, 0.3, 0.6, 0.6);
        area.feather = 0.02;
        let coverage = area.mask(60, 40).unwrap();
        blur(&mut Target::Full(&mut picture), &coverage, 2.0);
        let FullPixels::Rgba8(blurred) = picture else {
            unreachable!()
        };
        let bounds = coverage.bounds;
        for (x, y, pixel) in blurred.enumerate_pixels() {
            let inside = (bounds.left..bounds.right()).contains(&x)
                && (bounds.top..bounds.bottom()).contains(&y)
                && coverage.alpha[((y - bounds.top) * bounds.width + x - bounds.left) as usize]
                    > 0.0;
            if !inside {
                assert_eq!(pixel, original.get_pixel(x, y), "({x}, {y})");
            }
        }
        assert_ne!(
            blurred.get_pixel(27, 18),
            original.get_pixel(27, 18),
            "inside, blurred"
        );
    }

    #[test]
    fn a_blur_on_screen_looks_like_the_full_size_blur_shrunk() {
        let (width, height) = (400, 240);
        let original = busy(width, height);
        let area = square(0.2, 0.2, 0.8, 0.8);
        // At the full size, then shrunk to a quarter.
        let mut picture = FullPixels::Rgba8(original.clone());
        blur(
            &mut Target::Full(&mut picture),
            &area.mask(width, height).unwrap(),
            8.0,
        );
        let FullPixels::Rgba8(full) = picture else {
            unreachable!()
        };
        let shrunk = imageops::thumbnail(&full, width / 4, height / 4);
        // On a quarter of the picture, a quarter as far.
        let quarter = imageops::thumbnail(&original, width / 4, height / 4);
        let mut pixels = quarter.into_raw();
        let mut screen = Target::Screen {
            pixels: &mut pixels,
            width: width / 4,
            height: height / 4,
            order: ChannelOrder::Rgba,
        };
        blur(&mut screen, &area.mask(width / 4, height / 4).unwrap(), 2.0);
        // Compared inside the area, as PSNR.
        let (mut squares, mut count) = (0.0, 0.0);
        for y in 15..45 {
            for x in 25..75 {
                let at = ((y * (width / 4) + x) * 4) as usize;
                for channel in 0..3 {
                    let difference = f64::from(pixels[at + channel])
                        - f64::from(shrunk.get_pixel(x, y)[channel]);
                    squares += difference * difference;
                    count += 1.0;
                }
            }
        }
        let psnr = 10.0 * (255.0 * 255.0 / (squares / count).max(1e-9)).log10();
        assert!(psnr > 35.0, "{psnr:.1} dB");
    }
}
