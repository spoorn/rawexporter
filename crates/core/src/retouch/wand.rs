//! The magic wand: the part of a photo like the pixel clicked, as a selection. It picks from a
//! picture of the whole photo, upright, at most [`WAND_MOST`] pixels on its longer side, which the
//! caller makes with the retouches before it. From the pixel clicked, it takes the pixels whose
//! colors are within its tolerance of that one's: their distance in OKLab, which goes by how far
//! apart colors look, with how far apart their opacities are. Contiguous, it takes those reached
//! from the pixel clicked through others taken, across their sides, as a flood fill does;
//! otherwise, every one in the picture. What it picks is a [`Shape::Bitmap`] of that picture's
//! size, which [`super::Area::mask`] draws at any size, its edges smoothed when larger.

use image::RgbaImage;

use super::Shape;
use crate::grade;
use crate::parallel;

/// The longer side of the picture the wand picks from, at most: a third of an a6700 photo's, so
/// an edge follows what it's the edge of within a few of the photo's pixels, and the wand picks
/// in tens of milliseconds.
pub const WAND_MOST: u32 = 2048;

/// How far apart in OKLab the colors the wand takes are from the one clicked, at most, at a
/// Tolerance of 100: black and white are 1 apart, and colors that look a hair apart about 0.02.
const TOLERANCE_MOST: f64 = 0.5;

/// How many pixels are worth a thread of their own when working out which are like the one
/// clicked.
const PIXELS_PER_THREAD: usize = 1 << 16;

/// How far apart in OKLab the colors the wand takes at a Tolerance of `tolerance`, 0 to 100, are
/// from the one clicked, at most.
fn reach(tolerance: f32) -> f64 {
    let tolerance = if tolerance.is_finite() {
        tolerance
    } else {
        0.0
    };
    f64::from(tolerance.clamp(0.0, 100.0)) / 100.0 * TOLERANCE_MOST
}

/// What the wand picks of `picture`, a picture of the whole photo, upright, clicked at `at`, a
/// point of the photo as parts of its width and height: the pixels whose colors are within
/// `tolerance` of the one clicked, from 0 to 100, which reaches 0.5 apart in OKLab at 100, and
/// with `contiguous`, only those reached from it through others taken, across their sides.
/// `None` for a click off the picture.
pub fn wand(picture: &RgbaImage, at: [f32; 2], tolerance: f32, contiguous: bool) -> Option<Shape> {
    let (width, height) = picture.dimensions();
    let x = (f64::from(at[0]) * f64::from(width)).floor();
    let y = (f64::from(at[1]) * f64::from(height)).floor();
    let inside = (0.0..f64::from(width)).contains(&x) && (0.0..f64::from(height)).contains(&y);
    if !inside {
        return None;
    }
    let (x, y) = (x as u32, y as u32);
    let clicked = color_of(picture.get_pixel(x, y).0);
    let like = alike(picture, clicked, reach(tolerance));
    let (width_px, height_px) = (width as usize, height as usize);
    let runs = if contiguous {
        flood(&like, (width_px, height_px), (x as usize, y as usize))
    } else {
        runs_of(&like, width_px)
    };
    (!runs.is_empty()).then(|| Shape::Bitmap {
        width,
        height,
        runs: runs.into(),
    })
}

/// A pixel's color in OKLab, with its opacity from 0 to 1.
fn color_of([r, g, b, a]: [u8; 4]) -> [f64; 4] {
    let [lightness, green_red, blue_yellow] = grade::oklab_of([r, g, b]);
    [lightness, green_red, blue_yellow, f64::from(a) / 255.0]
}

/// Whether each pixel of `picture`, row by row, is within `reach` of `clicked` in OKLab, with its
/// opacity.
fn alike(picture: &RgbaImage, clicked: [f64; 4], reach: f64) -> Vec<bool> {
    let width = picture.width() as usize;
    let mut like = vec![false; picture.as_raw().len() / 4];
    let samples = picture.as_raw();
    let reach = reach * reach;
    let threads = parallel::threads(like.len(), PIXELS_PER_THREAD, usize::MAX);
    parallel::in_parallel(&mut like, width.max(1), threads, |first_row, run| {
        let pixels = samples[first_row * width * 4..].chunks_exact(4);
        // Pixels side by side are often of one color: it's worked out once for them.
        let mut last: Option<([u8; 4], bool)> = None;
        for (like, pixel) in run.iter_mut().zip(pixels) {
            let pixel = [pixel[0], pixel[1], pixel[2], pixel[3]];
            *like = match last {
                Some((color, like)) if color == pixel => like,
                _ => {
                    let color = color_of(pixel);
                    let apart: f64 = color
                        .iter()
                        .zip(clicked)
                        .map(|(a, b)| (a - b) * (a - b))
                        .sum();
                    let like = apart <= reach;
                    last = Some((pixel, like));
                    like
                }
            };
        }
    });
    like
}

/// The runs of pixels `like` says, row by row, each a row and its first pixel and the one past its
/// last, of a picture `width` across.
fn runs_of(like: &[bool], width: usize) -> Vec<[u32; 3]> {
    let mut runs = Vec::new();
    for (y, row) in like.chunks_exact(width.max(1)).enumerate() {
        let mut x = 0;
        while x < row.len() {
            if !row[x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < row.len() && row[x] {
                x += 1;
            }
            runs.push([y as u32, start as u32, x as u32]);
        }
    }
    runs
}

/// The runs of the pixels `like` says that are reached from `from`, through others it says,
/// across their sides, in a picture `size`, row by row, each a row and its first pixel and the
/// one past its last: none if `from` is none of them.
fn flood(like: &[bool], (width, height): (usize, usize), from: (usize, usize)) -> Vec<[u32; 3]> {
    let mut taken = vec![false; like.len()];
    let free = |taken: &[bool], at: usize| like[at] && !taken[at];
    let mut runs = Vec::new();
    let mut seeds = vec![from];
    while let Some((x, y)) = seeds.pop() {
        let row = y * width;
        if !free(&taken, row + x) {
            continue;
        }
        // As far as it goes each way along its row.
        let mut start = x;
        while start > 0 && free(&taken, row + start - 1) {
            start -= 1;
        }
        let mut end = x + 1;
        while end < width && free(&taken, row + end) {
            end += 1;
        }
        taken[row + start..row + end].fill(true);
        runs.push([y as u32, start as u32, end as u32]);
        // A seed for each run of free pixels beside it in the rows above and below.
        let rows = [y.checked_sub(1), (y + 1 < height).then_some(y + 1)];
        for next in rows.into_iter().flatten() {
            let row = next * width;
            let mut x = start;
            while x < end {
                if free(&taken, row + x) {
                    seeds.push((x, next));
                    while x < end && free(&taken, row + x) {
                        x += 1;
                    }
                } else {
                    x += 1;
                }
            }
        }
    }
    runs.sort_unstable();
    // Runs of a row that meet are one.
    let mut joined: Vec<[u32; 3]> = Vec::with_capacity(runs.len());
    for run in runs {
        match joined.last_mut() {
            Some(last) if last[0] == run[0] && last[2] == run[1] => last[2] = run[2],
            _ => joined.push(run),
        }
    }
    joined
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    const GREY: [u8; 4] = [128, 128, 128, 255];
    const RED: [u8; 4] = [220, 30, 30, 255];

    /// A grey picture `width` by `height` with red squares in it, each from `(left, top)` to
    /// `(right, bottom)`, in pixels.
    fn grey_with_squares(width: u32, height: u32, squares: &[(u32, u32, u32, u32)]) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            let red = squares.iter().any(|&(left, top, right, bottom)| {
                (left..right).contains(&x) && (top..bottom).contains(&y)
            });
            Rgba(if red { RED } else { GREY })
        })
    }

    /// The runs a bitmap has.
    fn runs(shape: &Shape) -> &[[u32; 3]] {
        match shape {
            Shape::Bitmap { runs, .. } => runs,
            _ => panic!("not a bitmap: {shape:?}"),
        }
    }

    /// The runs of a square from `(left, top)` to `(right, bottom)`.
    fn square_runs((left, top, right, bottom): (u32, u32, u32, u32)) -> Vec<[u32; 3]> {
        (top..bottom).map(|row| [row, left, right]).collect()
    }

    #[test]
    fn a_click_inside_a_square_selects_it_exactly() {
        let square = (40, 30, 60, 50);
        let picture = grey_with_squares(100, 80, &[square]);

        for tolerance in [0.0, 10.0, 30.0] {
            let picked = wand(&picture, [0.5, 0.5], tolerance, true).unwrap();
            assert!(matches!(
                picked,
                Shape::Bitmap {
                    width: 100,
                    height: 80,
                    ..
                }
            ));
            assert_eq!(runs(&picked), square_runs(square), "{tolerance}");
        }
        // Clicked on the grey, the grey round it: each row of the square two runs either side.
        let picked = wand(&picture, [0.05, 0.05], 10.0, true).unwrap();
        let picked = runs(&picked);
        assert_eq!(picked.len(), 30 + 2 * 20 + 30);
        assert!(picked.contains(&[35, 0, 40]) && picked.contains(&[35, 60, 100]));
        assert!(picked.contains(&[0, 0, 100]) && picked.contains(&[79, 0, 100]));
        // Off the picture, nothing.
        assert_eq!(wand(&picture, [1.2, 0.5], 10.0, true), None);
        assert_eq!(wand(&picture, [0.5, -0.01], 10.0, true), None);
    }

    #[test]
    fn a_higher_tolerance_reaches_further_across_a_gradient() {
        // From black on the left to white on the right, a level a pixel.
        let picture = RgbaImage::from_fn(256, 8, |x, _| Rgba([x as u8, x as u8, x as u8, 255]));
        let reached = |tolerance: f32| {
            let picked = wand(&picture, [0.5, 0.5], tolerance, true).unwrap();
            let picked = runs(&picked);
            assert_eq!(picked.len(), 8, "a run a row");
            assert!(picked.iter().all(|run| run[1..] == picked[0][1..]));
            (picked[0][1], picked[0][2])
        };

        let (narrow, wide, wider) = (reached(2.0), reached(10.0), reached(30.0));

        assert!(narrow.0 <= 128 && narrow.1 > 128, "{narrow:?}");
        assert!(
            wide.0 < narrow.0 && wide.1 > narrow.1,
            "{narrow:?} {wide:?}"
        );
        assert!(wider.0 < wide.0 && wider.1 > wide.1, "{wide:?} {wider:?}");
        // At 2, a hundredth apart: about three levels of grey either way there.
        assert!(narrow.1 - narrow.0 <= 8, "{narrow:?}");
        // At 100, half the way from black to white, and nearly all of this.
        let all = reached(100.0);
        assert!(all.0 < 20 && all.1 == 256, "{all:?}");
    }

    #[test]
    fn not_contiguous_it_takes_every_like_pixel_in_the_picture() {
        let (first, second) = ((10, 10, 30, 30), (60, 40, 90, 70));
        let picture = grey_with_squares(100, 80, &[first, second]);

        let contiguous = wand(&picture, [0.2, 0.2], 10.0, true).unwrap();
        let everywhere = wand(&picture, [0.2, 0.2], 10.0, false).unwrap();

        assert_eq!(runs(&contiguous), square_runs(first));
        let mut both = square_runs(first);
        both.extend(square_runs(second));
        both.sort_unstable();
        assert_eq!(runs(&everywhere), both);
    }

    #[test]
    fn a_flood_goes_round_corners_but_not_across_them() {
        // An L of red, and a red pixel touching its end at a corner alone.
        let mut picture = grey_with_squares(20, 20, &[(2, 2, 4, 12), (2, 10, 12, 12)]);
        picture.put_pixel(12, 12, Rgba(RED));

        let picked = wand(&picture, [0.15, 0.15], 10.0, true).unwrap();

        let covered: u32 = runs(&picked)
            .iter()
            .map(|[_, start, end]| end - start)
            .sum();
        assert_eq!(covered, 2 * 10 + 8 * 2, "the L alone");
        assert!(!runs(&picked).iter().any(|run| run[0] == 12));
    }

    #[test]
    fn opacity_counts_as_color_does() {
        let picture = RgbaImage::from_fn(10, 10, |x, _| {
            if x < 5 {
                Rgba([200, 200, 200, 255])
            } else {
                Rgba([200, 200, 200, 0])
            }
        });

        let picked = wand(&picture, [0.1, 0.5], 40.0, true).unwrap();

        assert!(runs(&picked).iter().all(|run| run[1..] == [0, 5]));
    }

    #[test]
    fn the_tolerance_reaches_as_far_as_its_slider_goes() {
        assert_eq!(reach(0.0), 0.0);
        assert_eq!(reach(100.0), TOLERANCE_MOST);
        assert_eq!(reach(250.0), TOLERANCE_MOST);
        assert_eq!(reach(f32::NAN), 0.0);
        assert!((reach(20.0) - 0.1).abs() < 1e-12);
    }
}
