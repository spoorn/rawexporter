//! Pixelating, as a Pixelate retouch does to its area: the photo split into blocks on a grid from
//! its top left, at the full size, and each pixel of the area the mean of its block, the whole
//! block's, so blocks the area's edge cuts through keep their color. On a smaller picture the grid
//! is as much smaller, its blocks then a fraction of a pixel more or less across: each pixel goes
//! to the block its middle is in.

use super::Coverage;
use super::Rect;
use super::fill::Image;
use super::pixels::Target;

/// Makes the part of `target` `coverage` covers blocks `(across, down)` pixels in size, on a grid
/// from the picture's top left, each pixel mixed in as much as the coverage says.
pub(super) fn pixelate(target: &mut Target<'_>, coverage: &Coverage, (across, down): (f64, f64)) {
    if !(across.is_finite() && down.is_finite() && across > 0.0 && down > 0.0) {
        return;
    }
    let (width, height) = target.size();
    let bounds = coverage.bounds;
    // The block a pixel's middle is in, and the first pixel whose middle is in a block.
    let block_of = |at: u32, side: f64| ((f64::from(at) + 0.5) / side).floor() as usize;
    let first_of = |block: usize, side: f64| ((block as f64 * side - 0.5).ceil().max(0.0)) as u32;
    let (left, right) = (
        block_of(bounds.left, across),
        block_of(bounds.right() - 1, across),
    );
    let (top, bottom) = (
        block_of(bounds.top, down),
        block_of(bounds.bottom() - 1, down),
    );
    let blocks = Rect {
        left: first_of(left, across).min(width),
        top: first_of(top, down).min(height),
        width: 0,
        height: 0,
    };
    let blocks = Rect {
        width: first_of(right + 1, across).min(width) - blocks.left,
        height: first_of(bottom + 1, down).min(height) - blocks.top,
        ..blocks
    };
    let image = target.read(blocks);
    let channels = image.channels;
    let (blocks_across, blocks_down) = (right - left + 1, bottom - top + 1);
    let mut sums = vec![0.0_f64; blocks_across * blocks_down * channels];
    let mut counts = vec![0_u32; blocks_across * blocks_down];
    for (y, row) in (blocks.top..).zip(image.samples.chunks_exact(image.width * channels)) {
        let block_y = (block_of(y, down) - top).min(blocks_down - 1);
        for (x, pixel) in (blocks.left..).zip(row.chunks_exact(channels)) {
            let block =
                block_y * blocks_across + (block_of(x, across) - left).min(blocks_across - 1);
            counts[block] += 1;
            for (sum, sample) in sums[block * channels..][..channels].iter_mut().zip(pixel) {
                *sum += f64::from(*sample);
            }
        }
    }
    let mut samples = Vec::with_capacity((bounds.width * bounds.height) as usize * channels);
    for y in bounds.top..bounds.bottom() {
        let block_y = (block_of(y, down) - top).min(blocks_down - 1);
        for x in bounds.left..bounds.right() {
            let block =
                block_y * blocks_across + (block_of(x, across) - left).min(blocks_across - 1);
            let count = f64::from(counts[block].max(1));
            samples.extend(
                sums[block * channels..][..channels]
                    .iter()
                    .map(|sum| (sum / count) as f32),
            );
        }
    }
    let part = Image {
        width: bounds.width as usize,
        height: bounds.height as usize,
        channels,
        samples,
    };
    target.mix(bounds, &part, &coverage.alpha);
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage, imageops};

    use super::super::tests::square;
    use super::*;
    use crate::grade::ChannelOrder;
    use crate::thumbnail::FullPixels;

    /// A picture `width` by `height` in which each pixel's red and green are its place.
    fn numbered(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| Rgba([x as u8, y as u8, 100, 255]))
    }

    #[test]
    fn each_pixel_takes_its_whole_blocks_mean() {
        let mut picture = FullPixels::Rgba8(numbered(100, 60));
        // Blocks of 10 on a grid from the top left; the area cuts through blocks.
        let coverage = square(0.25, 0.25, 0.55, 0.75).mask(100, 60).unwrap();
        pixelate(&mut Target::Full(&mut picture), &coverage, (10.0, 10.0));
        let FullPixels::Rgba8(pixelated) = picture else {
            unreachable!()
        };
        // The block from 20 to 30 across and 20 to 30 down: its mean is 24.5 each way, though the
        // area starts at 25 across.
        assert_eq!(pixelated.get_pixel(26, 22).0, [25, 25, 100, 255]);
        assert_eq!(pixelated.get_pixel(29, 29).0, [25, 25, 100, 255]);
        assert_eq!(pixelated.get_pixel(40, 40).0, [45, 45, 100, 255]);
        // Outside the area, as it was.
        assert_eq!(pixelated.get_pixel(24, 22).0, [24, 22, 100, 255]);
        assert_eq!(pixelated.get_pixel(56, 40).0, [56, 40, 100, 255]);
    }

    #[test]
    fn the_grid_lines_up_on_a_picture_a_quarter_the_size() {
        let (width, height) = (400, 240);
        let original = RgbaImage::from_fn(width, height, |x, y| {
            let mark = ((x + y) % 7 * 30) as u8;
            Rgba([(x * 255 / width) as u8, (y * 255 / height) as u8, mark, 255])
        });
        let area = square(0.1, 0.1, 0.9, 0.9);
        let mut picture = FullPixels::Rgba8(original.clone());
        pixelate(
            &mut Target::Full(&mut picture),
            &area.mask(width, height).unwrap(),
            (40.0, 40.0),
        );
        let FullPixels::Rgba8(full) = picture else {
            unreachable!()
        };
        let quarter = imageops::thumbnail(&original, width / 4, height / 4);
        let mut pixels = quarter.into_raw();
        pixelate(
            &mut Target::Screen {
                pixels: &mut pixels,
                width: width / 4,
                height: height / 4,
                order: ChannelOrder::Rgba,
            },
            &area.mask(width / 4, height / 4).unwrap(),
            (10.0, 10.0),
        );
        // Each block of 10 there is a block of 40 here, its color within a level of it.
        for (x, y) in [(15, 15), (19, 19), (20, 15), (55, 33), (75, 50)] {
            let shown = &pixels[((y * (width / 4) + x) * 4) as usize..][..3];
            let made = full.get_pixel(x * 4 + 1, y * 4 + 1);
            for channel in 0..3 {
                assert!(
                    shown[channel].abs_diff(made[channel]) <= 1,
                    "({x}, {y}): {shown:?} {made:?}"
                );
            }
        }
    }
}
