//! What depends on where a pixel is: the vignette, which darkens or lightens toward the corners,
//! and film grain.

use std::f64::consts::FRAC_1_SQRT_2;
use std::sync::LazyLock;

use super::color::{decode, encode, smoothstep};
use super::in_parallel;
use super::lut::ChannelOrder;

/// How finely [`ENCODED`] covers linear light.
const ENCODE_SIZE: usize = 4096;

/// The largest grain, in pixels of the photo's full size, across; the smallest is one.
const LARGEST_GRAIN: f64 = 8.0;

/// The linear light of each level a channel has.
static DECODED: LazyLock<[f64; 256]> =
    LazyLock::new(|| std::array::from_fn(|level| decode(level as f64 / 255.0)));

/// The level, 0 to 255, of linear light from 0 to 1 in [`ENCODE_SIZE`] steps.
static ENCODED: LazyLock<Vec<f64>> = LazyLock::new(|| {
    (0..=ENCODE_SIZE)
        .map(|i| encode(i as f64 / ENCODE_SIZE as f64) * 255.0)
        .collect()
});

/// An edit's vignette and grain, worked out from its grades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Effects {
    /// −1 to 1: the corners darker for negative, by up to 1.6 stops, or lighter.
    pub vignette: f64,
    /// 0 to 1: how far in from the corners the vignette reaches.
    pub size: f64,
    /// 0 to 1: how gently it comes in.
    pub feather: f64,
    /// 0 to 1.
    pub grain: f64,
    /// 0 to 1: from grains a pixel of the photo's full size across to [`LARGEST_GRAIN`].
    pub grain_size: f64,
}

impl Effects {
    /// Whether it adds anything to a picture.
    pub fn add_anything(&self) -> bool {
        self.vignette != 0.0 || self.grain != 0.0
    }
}

/// How much of the vignette a pixel gets, 0 to 1, `reach` of the way out from the middle to a
/// corner: none in the middle, rising across a band around it, an ellipse of the frame's shape.
/// `size` moves the band in from the corners and `feather` widens it; at 0.5 each it rises from
/// 0.3 of the way out to 1.05.
fn vignette_mask(reach: f64, size: f64, feather: f64) -> f64 {
    let middle = 0.675 - 0.6 * (size - 0.5);
    let half = (0.05 + 1.4 * feather) / 2.0;
    smoothstep(middle - half, middle + half, reach)
}

/// Adds the vignette and grain `effects` says to `pixels`, `width` by `height` in `order`, a
/// picture of the photo at `scale` of its full size, as [`Shading`] works them out, through the
/// tables of light: quick, for the screen. Alpha stays.
pub(super) fn apply(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    order: ChannelOrder,
    effects: &Effects,
    scale: f64,
) {
    if !effects.add_anything() || width == 0 || height == 0 {
        return;
    }
    let offsets = order.offsets();
    in_parallel(pixels, width * 4, |first_row, rows| {
        let mut shading = Shading::new(effects, width, height, scale);
        for (y, line) in (first_row..).zip(rows.chunks_exact_mut(width * 4)) {
            let row = shading.row(y);
            for (x, pixel) in line.chunks_exact_mut(4).enumerate() {
                let levels = offsets.map(|offset| f64::from(pixel[offset]));
                let shaded = row.shade(x, levels, table_light, table_level);
                for (offset, channel) in offsets.into_iter().zip(shaded) {
                    pixel[offset] = (channel.clamp(0.0, 255.0) + 0.5) as u8;
                }
            }
        }
    });
}

/// The linear light of `level`, a whole level from 0 to 255, from the table of each one's.
pub(super) fn table_light(level: f64) -> f64 {
    DECODED[(level as usize).min(255)]
}

/// The level, 0 to 255, of linear light from 0 to 1, from the table of [`ENCODE_SIZE`] steps.
pub(super) fn table_level(light: f64) -> f64 {
    ENCODED[((light * ENCODE_SIZE as f64 + 0.5) as usize).min(ENCODE_SIZE)]
}

/// The linear light of `level`, from 0 to 255, worked out exactly.
pub(super) fn exact_light(level: f64) -> f64 {
    decode(level / 255.0)
}

/// The level, 0 to 255, of linear light from 0 to 1, worked out exactly.
pub(super) fn exact_level(light: f64) -> f64 {
    encode(light.clamp(0.0, 1.0)) * 255.0
}

/// The vignette and grain of a picture `width` by `height`, at `scale` of the photo's full size,
/// worked out a row at a time, alike for the picture on screen and a JPEG saved. The vignette,
/// up to 1.6 stops, is the same at any size, as it's measured from the frame. The grain is noise
/// strongest in the midtones, of grains as large as `effects` says in the full size's pixels:
/// larger than the picture's pixels, they're the full size's own, as a picture of the photo shows
/// them at any size; smaller, each pixel has its own, as faint as grains that small would look
/// shrunk to it.
pub(super) struct Shading<'a> {
    effects: &'a Effects,
    width: usize,
    height: usize,
    /// How strong the grain is, in levels.
    amplitude: f64,
    noise: Option<Noise>,
}

impl<'a> Shading<'a> {
    pub(super) fn new(effects: &'a Effects, width: usize, height: usize, scale: f64) -> Self {
        // How many of the picture's pixels a grain is across.
        let spacing = LARGEST_GRAIN.powf(effects.grain_size.clamp(0.0, 1.0)) * scale;
        Self {
            effects,
            width,
            height,
            amplitude: effects.grain * 0.07 * 255.0 * spacing.min(1.0),
            noise: (effects.grain != 0.0).then(|| Noise::new(width, height, spacing)),
        }
    }

    /// Row `y`'s vignette and grain. Quickest asked for row after row.
    pub(super) fn row(&mut self, y: usize) -> Row<'a> {
        Row {
            effects: self.effects,
            width: self.width,
            dy: (y as f64 + 0.5) / self.height as f64 - 0.5,
            grain: self.noise.as_mut().map(|noise| noise.row(y)),
            amplitude: self.amplitude,
        }
    }
}

/// The vignette and grain of a row of a picture, from [`Shading::row`].
pub(super) struct Row<'a> {
    effects: &'a Effects,
    width: usize,
    /// How far the row is from the middle, down, the frame's height being 1.
    dy: f64,
    /// Each of its pixels' grain, with a standard deviation of 1.
    grain: Option<Vec<f32>>,
    amplitude: f64,
}

impl Row<'_> {
    /// What the vignette and grain make of `rgb`, levels from 0 to 255, at the pixel `x` of the
    /// row: the vignette multiplies its linear light, which `light` gives of a level and `level`
    /// turns back into one, then the grain adds to its levels.
    pub(super) fn shade(
        &self,
        x: usize,
        mut rgb: [f64; 3],
        light: impl Fn(f64) -> f64,
        level: impl Fn(f64) -> f64,
    ) -> [f64; 3] {
        let Effects {
            vignette,
            size,
            feather,
            ..
        } = *self.effects;
        if vignette != 0.0 {
            let dx = (x as f64 + 0.5) / self.width as f64 - 0.5;
            let reach = (dx * dx + self.dy * self.dy).sqrt() / FRAC_1_SQRT_2;
            let mask = vignette_mask(reach, size, feather);
            if mask > 0.0 {
                let gain = 2_f64.powf(1.6 * vignette * mask);
                rgb = rgb.map(|channel| level(light(channel) * gain));
            }
        }
        if let Some(grain) = &self.grain {
            let luma = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]) / 255.0;
            let add = self.amplitude * f64::from(grain[x]) * (0.25 + 3.0 * luma * (1.0 - luma));
            rgb = rgb.map(|channel| channel + add);
        }
        rgb
    }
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

/// A number near a bell curve for a point and the first of four seeds, the sum of four even ones:
/// a mean of 0 and a standard deviation of 1.
fn bell(x: u32, y: u32, first_seed: u32) -> f32 {
    let sum = (first_seed..first_seed + 4)
        .map(|seed| hash(x, y, seed))
        .sum::<f64>();
    ((sum - 2.0) * 3_f64.sqrt()) as f32
}

/// The grain of a picture, row by row, with a mean of 0 and a standard deviation of 1.
enum Noise {
    /// Grains no larger than the picture's pixels: each pixel's own.
    Fine(Fine),
    /// Grains larger than the picture's pixels.
    Coarse(Coarse),
}

impl Noise {
    /// The grain of a picture `width` by `height` whose grains are `spacing` of its pixels across.
    fn new(width: usize, height: usize, spacing: f64) -> Self {
        if spacing > 1.0 {
            Self::Coarse(Coarse::new(width, spacing))
        } else {
            Self::Fine(Fine::new(width, height))
        }
    }

    /// The grain of row `y`, for each pixel of it. Quickest asked for row after row.
    fn row(&mut self, y: usize) -> Vec<f32> {
        match self {
            Self::Fine(fine) => fine.row(y),
            Self::Coarse(coarse) => coarse.row(y),
        }
    }
}

/// Grains no larger than a pixel: each pixel's noise near a bell curve, softened with its
/// neighbors by a 3×3 blur, with a mean of 0 and a standard deviation of 1.
struct Fine {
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

impl Fine {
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
            *raw = bell(x as u32, row, 1);
        }
        let last = self.width - 1;
        for (x, out) in out.iter_mut().enumerate() {
            *out = self.raw[x.saturating_sub(1)] + 2.0 * self.raw[x] + self.raw[(x + 1).min(last)];
        }
    }
}

/// Where the pixel `at` falls among lattice points `spacing` pixels apart, the first over the
/// middle of the first `spacing` pixels: the point before it, and how far on toward the next, 0
/// to 1.
fn on_lattice(at: usize, spacing: f64) -> (i64, f64) {
    let place = (at as f64 + 0.5) / spacing - 0.5;
    let before = place.floor();
    (before as i64, place - before)
}

/// The cubic B-spline's weights of the four lattice points around a pixel `t` of the way from
/// the second to the third, scaled so their squares add up to 1: noise with a standard deviation
/// of 1 at the points keeps it between them.
fn weights(t: f64) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    let weights = [
        (1.0 - t).powi(3) / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    ];
    let norm = weights
        .iter()
        .map(|weight| weight * weight)
        .sum::<f64>()
        .sqrt();
    weights.map(|weight| (weight / norm) as f32)
}

/// Grains larger than a pixel: noise near a bell curve on a lattice of points a grain apart,
/// smoothed between them by a cubic B-spline, with a mean of 0 and a standard deviation of 1.
/// The lattice is laid over the photo's full size, a grain apart there, so a picture of the photo
/// at any size takes the same grains from it.
struct Coarse {
    /// How many pixels apart the lattice's points are.
    spacing: f64,
    /// The lattice's first column any pixel takes.
    first: i64,
    /// For each pixel of a row: the first of the four lattice columns it takes, counted from
    /// `first`, and their weights.
    columns: Vec<(usize, [f32; 4])>,
    /// Lattice rows made, by their place: those the last pixel row asked for took.
    rows: Vec<(i64, Vec<f32>)>,
    /// The lattice rows a pixel row takes, weighted and added, for each lattice column.
    across: Vec<f32>,
}

impl Coarse {
    fn new(width: usize, spacing: f64) -> Self {
        let first = on_lattice(0, spacing).0 - 1;
        let columns: Vec<(usize, [f32; 4])> = (0..width)
            .map(|x| {
                let (before, t) = on_lattice(x, spacing);
                ((before - 1 - first) as usize, weights(t))
            })
            .collect();
        let span = columns.last().map_or(0, |&(at, _)| at + 4);
        Self {
            spacing,
            first,
            columns,
            rows: Vec::new(),
            across: vec![0.0; span],
        }
    }

    /// The lattice's row `j`, a point for each lattice column from `first`.
    fn lattice_row(&self, j: i64) -> Vec<f32> {
        (0..self.across.len())
            .map(|i| bell((self.first + i as i64) as u32, j as u32, 5))
            .collect()
    }

    /// The grain of row `y`, for each pixel of it. Quickest asked for row after row.
    fn row(&mut self, y: usize) -> Vec<f32> {
        let (before, t) = on_lattice(y, self.spacing);
        let taken = before - 1..=before + 2;
        self.rows.retain(|(j, _)| taken.contains(j));
        for j in taken {
            if !self.rows.iter().any(|(made, _)| *made == j) {
                let row = self.lattice_row(j);
                self.rows.push((j, row));
            }
        }
        self.across.fill(0.0);
        for (k, weight) in weights(t).into_iter().enumerate() {
            let j = before - 1 + k as i64;
            if let Some((_, points)) = self.rows.iter().find(|(made, _)| *made == j) {
                for (sum, point) in self.across.iter_mut().zip(points) {
                    *sum += weight * point;
                }
            }
        }
        self.columns
            .iter()
            .map(|&(at, weights)| {
                let points = &self.across[at..at + 4];
                weights
                    .iter()
                    .zip(points)
                    .map(|(weight, point)| weight * point)
                    .sum()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(width: usize, height: usize, level: u8) -> Vec<u8> {
        [level, level, level, 255].repeat(width * height)
    }

    /// A vignette and grain of these amounts, shaped as they start.
    fn effects(vignette: f64, grain: f64) -> Effects {
        Effects {
            vignette,
            size: 0.5,
            feather: 0.5,
            grain,
            grain_size: 0.0,
        }
    }

    #[test]
    fn the_vignette_darkens_the_corners_and_leaves_the_middle() {
        let (width, height) = (300, 200);
        let mut pixels = grey(width, height, 180);
        let darker = effects(-0.5, 0.0);
        apply(&mut pixels, width, height, ChannelOrder::Rgba, &darker, 1.0);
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
            &darker,
            0.5,
        );
        assert!((i32::from(small[0]) - i32::from(at(0, 0))).abs() <= 2);
    }

    #[test]
    fn a_larger_vignette_reaches_further_in_and_a_softer_one_comes_in_more_gently() {
        let (width, height) = (400, 400);
        let shaded = |size: f64, feather: f64| {
            let mut pixels = grey(width, height, 180);
            let effects = Effects {
                size,
                feather,
                ..effects(-1.0, 0.0)
            };
            apply(
                &mut pixels,
                width,
                height,
                ChannelOrder::Rgba,
                &effects,
                1.0,
            );
            pixels
        };
        let at = |pixels: &[u8], x: usize, y: usize| pixels[(y * width + x) * 4];

        // A third of the way out to the corners, across from the middle.
        let (small, large) = (shaded(0.0, 0.5), shaded(1.0, 0.5));
        assert_eq!(at(&small, 299, 200), 180, "a small vignette leaves it");
        assert!(at(&large, 299, 200) < 150, "a large one reaches it");
        assert!(
            at(&small, 0, 0) < 180,
            "a small one still darkens the corners"
        );

        // Six tenths of the way out to a corner, and three quarters, on either side of where the
        // vignette is half as strong: no feather draws a hard edge between, much a gentle rise.
        let (hard, soft) = (shaded(0.5, 0.0), shaded(0.5, 1.0));
        let (inside, outside) = ((80, 80), (50, 50));
        assert_eq!(at(&hard, inside.0, inside.1), 180);
        assert!(at(&hard, outside.0, outside.1) < 120);
        assert!(at(&soft, inside.0, inside.1) < 170);
        assert!(at(&soft, outside.0, outside.1) > at(&hard, outside.0, outside.1));
    }

    #[test]
    fn grain_is_the_same_every_time_and_keeps_the_brightness() {
        let (width, height) = (400, 300);
        let mut once = grey(width, height, 128);
        apply(
            &mut once,
            width,
            height,
            ChannelOrder::Rgba,
            &effects(0.0, 0.5),
            1.0,
        );
        let mut again = grey(width, height, 128);
        apply(
            &mut again,
            width,
            height,
            ChannelOrder::Rgba,
            &effects(0.0, 0.5),
            1.0,
        );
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
            &effects(0.0, 0.5),
            0.25,
        );
        let (_, shrunk_deviation) = spread(&shrunk);
        assert!(
            (shrunk_deviation / deviation - 0.25).abs() < 0.05,
            "{shrunk_deviation}"
        );
    }

    #[test]
    fn larger_grain_is_smoother_and_as_strong() {
        let (width, height) = (300, 200);
        let grainy = |grain_size: f64| {
            let mut pixels = grey(width, height, 128);
            let effects = Effects {
                grain_size,
                ..effects(0.0, 1.0)
            };
            apply(
                &mut pixels,
                width,
                height,
                ChannelOrder::Rgba,
                &effects,
                1.0,
            );
            pixels
        };

        let (fine, coarse) = (grainy(0.0), grainy(1.0));

        let (_, fine_deviation) = spread(&fine);
        let (coarse_mean, coarse_deviation) = spread(&coarse);
        assert!((coarse_mean - 128.0).abs() < 2.0, "{coarse_mean}");
        assert!(
            (coarse_deviation / fine_deviation - 1.0).abs() < 0.15,
            "{coarse_deviation} against {fine_deviation}"
        );
        let (fine_alike, coarse_alike) = (neighbors(&fine, width), neighbors(&coarse, width));
        assert!(fine_alike < 0.8, "{fine_alike}");
        assert!(coarse_alike > 0.9, "{coarse_alike}");
        assert_eq!(grainy(1.0), coarse, "the same every time");
        let between = grainy(0.5);
        assert!(neighbors(&between, width) > fine_alike);
        assert!(neighbors(&between, width) < coarse_alike);
    }

    #[test]
    fn grain_larger_than_a_pixel_is_the_full_sizes_at_any_size() {
        let (width, height) = (400, 300);
        let effects = Effects {
            grain_size: 1.0,
            ..effects(0.0, 1.0)
        };
        let mut full = grey(width, height, 128);
        apply(&mut full, width, height, ChannelOrder::Rgba, &effects, 1.0);
        let (half_width, half_height) = (width / 2, height / 2);
        let mut half = grey(half_width, half_height, 128);
        apply(
            &mut half,
            half_width,
            half_height,
            ChannelOrder::Rgba,
            &effects,
            0.5,
        );

        // Each pixel at half size against the four of the full size it stands for.
        let red = |x: usize, y: usize| f64::from(full[(y * width + x) * 4]);
        let shrunk: Vec<f64> = (0..half_height)
            .flat_map(|y| (0..half_width).map(move |x| (x, y)))
            .map(|(x, y)| {
                let (x, y) = (2 * x, 2 * y);
                (red(x, y) + red(x + 1, y) + red(x, y + 1) + red(x + 1, y + 1)) / 4.0
            })
            .collect();
        let reds: Vec<f64> = half
            .chunks_exact(4)
            .map(|pixel| f64::from(pixel[0]))
            .collect();
        let alike = correlation(&shrunk, &reds);
        assert!(alike > 0.95, "{alike}");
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

    /// How alike `a` and `b` go up and down: their correlation, −1 to 1.
    fn correlation(a: &[f64], b: &[f64]) -> f64 {
        let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
        let (mean_a, mean_b) = (mean(a), mean(b));
        let mut products = 0.0;
        let (mut squares_a, mut squares_b) = (0.0, 0.0);
        for (a, b) in a.iter().zip(b) {
            products += (a - mean_a) * (b - mean_b);
            squares_a += (a - mean_a).powi(2);
            squares_b += (b - mean_b).powi(2);
        }
        products / (squares_a * squares_b).sqrt()
    }

    /// How alike the red of each pixel of `pixels`, `width` wide, is to its right neighbor's.
    fn neighbors(pixels: &[u8], width: usize) -> f64 {
        let reds: Vec<f64> = pixels
            .chunks_exact(4)
            .map(|pixel| f64::from(pixel[0]))
            .collect();
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for row in reds.chunks_exact(width) {
            left.extend_from_slice(&row[..width - 1]);
            right.extend_from_slice(&row[1..]);
        }
        correlation(&left, &right)
    }

    #[test]
    fn grain_rows_come_out_the_same_in_any_order() {
        let mut in_order = Fine::new(50, 20);
        let rows: Vec<Vec<f32>> = (0..20).map(|y| in_order.row(y)).collect();
        let mut out_of_order = Fine::new(50, 20);
        for y in [7, 3, 19, 0, 12] {
            assert_eq!(out_of_order.row(y), rows[y], "row {y}");
        }

        let mut in_order = Coarse::new(50, 3.5);
        let rows: Vec<Vec<f32>> = (0..20).map(|y| in_order.row(y)).collect();
        let mut out_of_order = Coarse::new(50, 3.5);
        for y in [7, 3, 19, 0, 12, 13] {
            assert_eq!(out_of_order.row(y), rows[y], "row {y}");
        }
    }

    #[test]
    fn nothing_to_add_changes_nothing() {
        let mut pixels = grey(64, 64, 77);
        apply(
            &mut pixels,
            64,
            64,
            ChannelOrder::Rgba,
            &effects(0.0, 0.0),
            1.0,
        );
        assert_eq!(pixels, grey(64, 64, 77));
    }
}
