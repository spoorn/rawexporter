//! A grade's lookup table: what each color of a 33×33×33 grid becomes, for grading a picture
//! quickly by blending the colors of the grid around each pixel's.

use super::in_parallel;

/// How many grid colors the table has along each channel.
pub(super) const LUT_SIZE: usize = 33;

/// The order of a picture's channels: GPUI's pictures are BGRA, `image`'s RGBA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelOrder {
    Rgba,
    Bgra,
}

impl ChannelOrder {
    /// Where red, green and blue are in a pixel.
    pub(super) fn offsets(self) -> [usize; 3] {
        match self {
            Self::Rgba => [0, 1, 2],
            Self::Bgra => [2, 1, 0],
        }
    }
}

/// How many of a picture's pixels have each level, 0 to 255, of red, green, blue and luma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Histogram {
    pub red: [u32; 256],
    pub green: [u32; 256],
    pub blue: [u32; 256],
    pub luma: [u32; 256],
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            red: [0; 256],
            green: [0; 256],
            blue: [0; 256],
            luma: [0; 256],
        }
    }
}

impl Histogram {
    /// How many of `pixels`, in `order`, have each level: of a picture as it is, where
    /// [`Lut::apply`] counts a graded one. A few milliseconds for a picture fitted to a screen.
    pub fn of(pixels: &[u8], order: ChannelOrder) -> Self {
        let offsets = order.offsets();
        let mut histogram = Self::default();
        for pixel in pixels.chunks_exact(4) {
            histogram.count(offsets.map(|offset| pixel[offset]));
        }
        histogram
    }

    fn count(&mut self, [r, g, b]: [u8; 3]) {
        self.red[usize::from(r)] += 1;
        self.green[usize::from(g)] += 1;
        self.blue[usize::from(b)] += 1;
        // Rec. 709's weights, out of 256.
        let luma = (54 * u32::from(r) + 183 * u32::from(g) + 19 * u32::from(b) + 128) >> 8;
        self.luma[luma.min(255) as usize] += 1;
    }

    fn add(&mut self, other: &Self) {
        for (sum, part) in [
            (&mut self.red, &other.red),
            (&mut self.green, &other.green),
            (&mut self.blue, &other.blue),
            (&mut self.luma, &other.luma),
        ] {
            for (count, more) in sum.iter_mut().zip(part) {
                *count += more;
            }
        }
    }
}

/// What each color of a grid becomes, red slowest, then green, then blue, each channel 0 to 255.
pub struct Lut {
    pub(super) size: usize,
    pub(super) data: Vec<f32>,
}

impl Lut {
    /// Grades `pixels`, in `order`, in place, blending for each the graded colors of the four grid
    /// colors around it (tetrahedral interpolation, which keeps greys grey). Alpha stays. Says how
    /// many of the graded pixels have each level. Uses up to a thread per core for a large picture.
    pub fn apply(&self, pixels: &mut [u8], order: ChannelOrder) -> Histogram {
        let parts = in_parallel(pixels, 4, |_, run| {
            let mut histogram = Histogram::default();
            for pixel in run.chunks_exact_mut(4) {
                let graded = self.color_of(order.offsets().map(|offset| pixel[offset]));
                for (offset, value) in order.offsets().into_iter().zip(graded) {
                    pixel[offset] = value;
                }
                histogram.count(graded);
            }
            histogram
        });
        let mut histogram = Histogram::default();
        for part in &parts {
            histogram.add(part);
        }
        histogram
    }

    /// Grades `pixels`, in `order`, in place, as [`Lut::apply`] does, mixing in the colors each of
    /// `locals` gives, a local adjustment's table with how much of each pixel its area covers, a
    /// mask as long as the pixels, in turn: worked out only where it covers some, and rounded once.
    /// Says how many of the graded pixels have each level.
    pub fn apply_mixed(
        &self,
        pixels: &mut [u8],
        order: ChannelOrder,
        locals: &[(&Lut, &[f32])],
    ) -> Histogram {
        let parts = in_parallel(pixels, 4, |first, run| {
            let mut histogram = Histogram::default();
            for (index, pixel) in (first..).zip(run.chunks_exact_mut(4)) {
                let rgb = order.offsets().map(|offset| pixel[offset]);
                let mut levels = self.levels_of(rgb);
                for (table, mask) in locals {
                    let covered = mask.get(index).copied().unwrap_or(0.0);
                    if covered > 0.0 {
                        let local = table.levels_of(rgb);
                        levels = std::array::from_fn(|channel| {
                            levels[channel] + (local[channel] - levels[channel]) * covered
                        });
                    }
                }
                let graded = levels.map(|level| (level + 0.5) as u8);
                for (offset, value) in order.offsets().into_iter().zip(graded) {
                    pixel[offset] = value;
                }
                histogram.count(graded);
            }
            histogram
        });
        let mut histogram = Histogram::default();
        for part in &parts {
            histogram.add(part);
        }
        histogram
    }

    /// What the color `rgb` becomes.
    pub(super) fn color_of(&self, rgb: [u8; 3]) -> [u8; 3] {
        self.levels_of(rgb).map(|level| (level + 0.5) as u8)
    }

    /// What the color `rgb` becomes, each channel 0 to 255, not yet rounded.
    fn levels_of(&self, rgb: [u8; 3]) -> [f32; 3] {
        let size = self.size;
        let scale = (size - 1) as f32 / 255.0;
        let [fr0, fg0, fb0] = rgb.map(|channel| f32::from(channel) * scale);
        let [r0, g0, b0] = [fr0, fg0, fb0].map(|f| (f as usize).min(size - 2));
        let (fr, fg, fb) = (fr0 - r0 as f32, fg0 - g0 as f32, fb0 - b0 as f32);
        let sg = size * 3;
        let sr = size * size * 3;
        let c000 = r0 * sr + g0 * sg + b0 * 3;
        let c111 = c000 + sr + sg + 3;
        // The tetrahedron of the cube around the color that holds it, by the order of its
        // fractions, and the weights of its four corners.
        let (ca, cb, weights) = if fr > fg {
            if fg > fb {
                (c000 + sr, c000 + sr + sg, [1.0 - fr, fr - fg, fg - fb, fb])
            } else if fr > fb {
                (c000 + sr, c000 + sr + 3, [1.0 - fr, fr - fb, fb - fg, fg])
            } else {
                (c000 + 3, c000 + sr + 3, [1.0 - fb, fb - fr, fr - fg, fg])
            }
        } else if fb > fg {
            (c000 + 3, c000 + sg + 3, [1.0 - fb, fb - fg, fg - fr, fr])
        } else if fb > fr {
            (c000 + sg, c000 + sg + 3, [1.0 - fg, fg - fb, fb - fr, fr])
        } else {
            (c000 + sg, c000 + sr + sg, [1.0 - fg, fg - fr, fr - fb, fb])
        };
        let data = &self.data;
        [0, 1, 2].map(|c| {
            weights[0] * data[c000 + c]
                + weights[1] * data[ca + c]
                + weights[2] * data[cb + c]
                + weights[3] * data[c111 + c]
        })
    }
}
