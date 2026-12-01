//! What depends on where a pixel is: the vignette, which darkens or lightens toward the corners,
//! and film grain.

use std::f64::consts::FRAC_1_SQRT_2;
use std::sync::LazyLock;

use super::color::{decode, encode, smoothstep};
use super::in_parallel;
use super::lut::ChannelOrder;

/// How finely [`ENCODED`] covers linear light.
const ENCODE_SIZE: usize = 4096;

/// The linear light of each level a channel has.
static DECODED: LazyLock<[f64; 256]> =
    LazyLock::new(|| std::array::from_fn(|level| decode(level as f64 / 255.0)));

/// The level, 0 to 255, of linear light from 0 to 1 in [`ENCODE_SIZE`] steps.
static ENCODED: LazyLock<Vec<f64>> = LazyLock::new(|| {
    (0..=ENCODE_SIZE)
        .map(|i| encode(i as f64 / ENCODE_SIZE as f64) * 255.0)
        .collect()
});

/// Adds the vignette and grain to `pixels`, `width` by `height` in `order`. `vignette`, −1 to 1,
/// darkens the corners by up to 1.6 stops, or lightens them, the same at any size as it's
/// measured from the frame. `grain`, 0 to 1, is noise of about a pixel and a half, strongest in
/// the midtones; on a picture at `scale` of the photo's full size it's as faint as it would look
/// shrunk that much. Alpha stays.
pub(super) fn apply(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    order: ChannelOrder,
    vignette: f64,
    grain: f64,
    scale: f64,
) {
    if (vignette == 0.0 && grain == 0.0) || width == 0 || height == 0 {
        return;
    }
    let amplitude = grain * 0.07 * 255.0 * scale.min(1.0);
    let offsets = order.offsets();
    in_parallel(pixels, width * 4, |first_row, rows| {
        let mut noise = (grain != 0.0).then(|| Grain::new(width, height));
        for (y, line) in (first_row..).zip(rows.chunks_exact_mut(width * 4)) {
            let dy = (y as f64 + 0.5) / height as f64 - 0.5;
            let grain_row = noise.as_mut().map(|noise| noise.row(y));
            for (x, pixel) in line.chunks_exact_mut(4).enumerate() {
                let levels = offsets.map(|offset| pixel[offset]);
                let mut rgb = levels.map(f64::from);
                if vignette != 0.0 {
                    let dx = (x as f64 + 0.5) / width as f64 - 0.5;
                    let reach = (dx * dx + dy * dy).sqrt() / FRAC_1_SQRT_2;
                    let mask = smoothstep(0.3, 1.05, reach);
                    if mask > 0.0 {
                        let gain = 2_f64.powf(1.6 * vignette * mask) * ENCODE_SIZE as f64;
                        rgb = levels.map(|level| {
                            let at = (DECODED[usize::from(level)] * gain + 0.5) as usize;
                            ENCODED[at.min(ENCODE_SIZE)]
                        });
                    }
                }
                if let Some(grain_row) = &grain_row {
                    let luma = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]) / 255.0;
                    let add =
                        amplitude * f64::from(grain_row[x]) * (0.25 + 3.0 * luma * (1.0 - luma));
                    rgb = rgb.map(|channel| channel + add);
                }
                for (offset, channel) in offsets.into_iter().zip(rgb) {
                    pixel[offset] = (channel.clamp(0.0, 255.0) + 0.5) as u8;
                }
            }
        }
    });
}

/// A number from 0 to 1 for a pixel and a seed, the same every time.
fn hash(x: u32, y: u32, seed: u32) -> f64 {
    let mut h = x.wrapping_mul(374_761_393)
        ^ y.wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(1_442_695_041);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    f64::from(h) / 4_294_967_296.0
}

/// The grain of a picture, row by row: each pixel's noise is the sum of four even ones, near a
/// bell curve, softened with its neighbors by a 3×3 blur, with a mean of 0 and a standard
/// deviation of 1.
struct Grain {
    width: usize,
    height: usize,
    /// The noise of a row before softening.
    raw: Vec<f32>,
    /// The rows above, at and below the last one asked for, softened across.
    above: Vec<f32>,
    here: Vec<f32>,
    below: Vec<f32>,
    /// The last row asked for.
    at: Option<usize>,
    row: Vec<f32>,
}

impl Grain {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            raw: vec![0.0; width],
            above: vec![0.0; width],
            here: vec![0.0; width],
            below: vec![0.0; width],
            at: None,
            row: vec![0.0; width],
        }
    }

    /// The grain of row `y`, for each pixel of it. Quickest asked for row after row.
    fn row(&mut self, y: usize) -> Vec<f32> {
        let last = self.height - 1;
        if self.at.is_some_and(|at| at + 1 == y) {
            std::mem::swap(&mut self.above, &mut self.here);
            std::mem::swap(&mut self.here, &mut self.below);
            let mut below = std::mem::take(&mut self.below);
            self.soften((y + 1).min(last), &mut below);
            self.below = below;
        } else {
            for (row, target) in [(y.saturating_sub(1), 0), (y, 1), ((y + 1).min(last), 2)] {
                let mut softened = vec![0.0; self.width];
                self.soften(row, &mut softened);
                match target {
                    0 => self.above = softened,
                    1 => self.here = softened,
                    _ => self.below = softened,
                }
            }
        }
        self.at = Some(y);
        for (x, out) in self.row.iter_mut().enumerate() {
            *out = (self.above[x] + 2.0 * self.here[x] + self.below[x]) / 6.0;
        }
        self.row.clone()
    }

    /// Row `y`'s noise softened across, a pixel's twice its neighbors', into `out`.
    fn soften(&mut self, y: usize, out: &mut [f32]) {
        let row = y as u32;
        for (x, raw) in self.raw.iter_mut().enumerate() {
            let column = x as u32;
            let sum = (1..=4).map(|seed| hash(column, row, seed)).sum::<f64>();
            *raw = ((sum - 2.0) * 3_f64.sqrt()) as f32;
        }
        let last = self.width - 1;
        for (x, out) in out.iter_mut().enumerate() {
            *out = self.raw[x.saturating_sub(1)] + 2.0 * self.raw[x] + self.raw[(x + 1).min(last)];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(width: usize, height: usize, level: u8) -> Vec<u8> {
        [level, level, level, 255].repeat(width * height)
    }

    #[test]
    fn the_vignette_darkens_the_corners_and_leaves_the_middle() {
        let (width, height) = (300, 200);
        let mut pixels = grey(width, height, 180);
        apply(
            &mut pixels,
            width,
            height,
            ChannelOrder::Rgba,
            -0.5,
            0.0,
            1.0,
        );
        let at = |x: usize, y: usize| pixels[(y * width + x) * 4];
        assert_eq!(at(150, 100), 180, "the middle stays");
        assert!(at(0, 0) < 150, "a corner darker: {}", at(0, 0));
        assert!(at(150, 0) < 180 && at(150, 0) > at(0, 0), "an edge between");
        assert_eq!(pixels[3], 255, "alpha stays");

        // The same at another size, as it's measured from the frame.
        let (small_width, small_height) = (150, 100);
        let mut small = grey(small_width, small_height, 180);
        apply(
            &mut small,
            small_width,
            small_height,
            ChannelOrder::Bgra,
            -0.5,
            0.0,
            0.5,
        );
        assert!((i32::from(small[0]) - i32::from(at(0, 0))).abs() <= 2);
    }

    #[test]
    fn grain_is_the_same_every_time_and_keeps_the_brightness() {
        let (width, height) = (400, 300);
        let mut once = grey(width, height, 128);
        apply(&mut once, width, height, ChannelOrder::Rgba, 0.0, 0.5, 1.0);
        let mut again = grey(width, height, 128);
        apply(&mut again, width, height, ChannelOrder::Rgba, 0.0, 0.5, 1.0);
        assert_eq!(once, again);

        let (mean, deviation) = spread(&once);
        assert!((mean - 128.0).abs() < 0.2, "{mean}");
        // 0.07 of the range at full grain, here half, all of it in the midtones.
        assert!((deviation - 0.5 * 0.07 * 255.0).abs() < 0.6, "{deviation}");
        assert!(
            once.chunks_exact(4)
                .all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2])
        );

        // On a picture at a quarter of the photo's size it's a quarter as strong.
        let mut shrunk = grey(width, height, 128);
        apply(
            &mut shrunk,
            width,
            height,
            ChannelOrder::Rgba,
            0.0,
            0.5,
            0.25,
        );
        let (_, shrunk_deviation) = spread(&shrunk);
        assert!(
            (shrunk_deviation / deviation - 0.25).abs() < 0.05,
            "{shrunk_deviation}"
        );
    }

    /// The mean and standard deviation of the red of `pixels`.
    fn spread(pixels: &[u8]) -> (f64, f64) {
        let reds: Vec<f64> = pixels
            .chunks_exact(4)
            .map(|pixel| f64::from(pixel[0]))
            .collect();
        let mean = reds.iter().sum::<f64>() / reds.len() as f64;
        let variance = reds.iter().map(|red| (red - mean).powi(2)).sum::<f64>() / reds.len() as f64;
        (mean, variance.sqrt())
    }

    #[test]
    fn grain_rows_come_out_the_same_in_any_order() {
        let mut in_order = Grain::new(50, 20);
        let rows: Vec<Vec<f32>> = (0..20).map(|y| in_order.row(y)).collect();
        let mut out_of_order = Grain::new(50, 20);
        for y in [7, 3, 19, 0, 12] {
            assert_eq!(out_of_order.row(y), rows[y], "row {y}");
        }
    }

    #[test]
    fn nothing_to_add_changes_nothing() {
        let mut pixels = grey(64, 64, 77);
        apply(&mut pixels, 64, 64, ChannelOrder::Rgba, 0.0, 0.0, 1.0);
        assert_eq!(pixels, grey(64, 64, 77));
    }
}
