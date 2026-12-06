//! A HEVC picture's YCbCr as RGB, worked out here rather than by the decoder. The decoder's own
//! conversion gives 8 bits, cutting a 10-bit picture's last two off rather than rounding, and
//! gives each colour sample of a 4:2:2 picture to two pixels alike, so a sharp colour edge steps
//! every two pixels. Here each colour sample is blended across the pixels it lies between, as
//! HEVC places them, and the result is rounded once: to 8 bits to show, or to 16, which keeps all
//! of a 10-bit picture, for an edit saved.

use anyhow::{Result, bail, ensure};
use hpvcd::{Cicp, FrameYuv, MatrixCoefficients, SampleBuf};
use image::{Pixel, Primitive, Rgb, Rgba};

use crate::parallel;

/// A pixel a HEIF picture decodes to: 8-bit RGBA, to show, or 16-bit RGB, for an edit saved.
pub(crate) trait HeifPixel:
    Pixel<Subpixel = <Self as HeifPixel>::Channel> + Send + Sync + 'static
{
    /// A channel's level.
    type Channel: Primitive + Send + Sync + 'static;

    /// The pixel of a colour whose channels are 0 to 1, or past them, each clamped and rounded
    /// to the nearest level.
    fn from_unit(rgb: [f32; 3]) -> Self;

    /// The pixel of a colour of 8-bit levels.
    fn from_levels(rgb: [u8; 3]) -> Self;
}

impl HeifPixel for Rgba<u8> {
    type Channel = u8;

    fn from_unit(rgb: [f32; 3]) -> Self {
        let [r, g, b] = rgb.map(|channel| (channel.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        Rgba([r, g, b, u8::MAX])
    }

    fn from_levels([r, g, b]: [u8; 3]) -> Self {
        Rgba([r, g, b, u8::MAX])
    }
}

impl HeifPixel for Rgb<u16> {
    type Channel = u16;

    fn from_unit(rgb: [f32; 3]) -> Self {
        Rgb(rgb.map(|channel| (channel.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16))
    }

    fn from_levels(rgb: [u8; 3]) -> Self {
        Rgb(rgb.map(|level| u16::from(level) * 257))
    }
}

/// How a picture's samples become RGB, as H.273 defines it: luma and the two colour differences
/// each scaled to 0 to 1 and −½ to ½ by the picture's range, then the matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Conversion {
    /// Luma's level for black, and what a level is of white's.
    luma_black: f32,
    luma_scale: f32,
    /// A colour difference's level for none, and what a level is of the range.
    chroma_zero: f32,
    chroma_scale: f32,
    /// What red takes of Cr, green of Cb and of Cr, and blue of Cb.
    cr_to_r: f32,
    cb_to_g: f32,
    cr_to_g: f32,
    cb_to_b: f32,
}

impl Conversion {
    /// The conversion `colour` says for samples of `bits` bits, or `None` for a matrix this
    /// doesn't do, such as GBR's, which the decoder's own conversion then does.
    pub(crate) fn new(colour: Cicp, bits: u8) -> Option<Self> {
        // An unspecified matrix is BT.601's, as the decoder, libheif and FFmpeg have it.
        let (kr, kb) = match colour.matrix {
            MatrixCoefficients::Bt470Bg
            | MatrixCoefficients::Smpte170m
            | MatrixCoefficients::Unspecified => (0.299, 0.114),
            MatrixCoefficients::Bt709 => (0.2126, 0.0722),
            MatrixCoefficients::Bt2020Ncl => (0.2627, 0.0593),
            _ => return None,
        };
        if !(8..=16).contains(&bits) {
            return None;
        }
        let kg = 1.0 - kr - kb;
        // A level of an 8-bit picture, in this picture's levels.
        let step = f64::from(1_u32 << (bits - 8));
        let largest = f64::from((1_u32 << bits) - 1);
        let (luma_black, luma_scale, chroma_scale) = if colour.full_range {
            (0.0, 1.0 / largest, 1.0 / largest)
        } else {
            (16.0 * step, 1.0 / (219.0 * step), 1.0 / (224.0 * step))
        };
        Some(Self {
            luma_black: luma_black as f32,
            luma_scale: luma_scale as f32,
            chroma_zero: (128.0 * step) as f32,
            chroma_scale: chroma_scale as f32,
            cr_to_r: (2.0 * (1.0 - kr)) as f32,
            cb_to_g: (-2.0 * kb * (1.0 - kb) / kg) as f32,
            cr_to_g: (-2.0 * kr * (1.0 - kr) / kg) as f32,
            cb_to_b: (2.0 * (1.0 - kb)) as f32,
        })
    }
}

/// How many pixels are worth a thread of their own when making their colours: about 2 ms' work.
const PIXELS_PER_THREAD: usize = 1 << 18;

/// The top left corner of `yuv`, a picture with colour, as `P` pixels through `conversion`, into
/// `rows`: the picture's row `y` into `rows[y]`, as many pixels as it holds. The rows are shared
/// out among up to `threads` threads, when there are enough of them.
///
/// HEVC places a colour sample over the first of the two pixels across it stands for, and in a
/// 4:2:0 picture between the two rows it stands for. So across, a pixel under a sample takes it,
/// and the one after takes the mean of the samples either side; down a 4:2:0 picture, each row
/// takes three quarters of the nearer sample row and a quarter of the farther. At the picture's
/// right and bottom edges the last sample stands alone; at the corner's, the samples past it
/// blend in as they do for the whole picture.
pub(crate) fn convert_into<P: HeifPixel>(
    yuv: &FrameYuv,
    conversion: &Conversion,
    rows: &mut [&mut [P::Channel]],
    threads: usize,
) -> Result<()> {
    match (&yuv.y, &yuv.cb, &yuv.cr) {
        (SampleBuf::U8(luma), SampleBuf::U8(cb), SampleBuf::U8(cr)) => {
            planes::<_, P>(yuv, [luma, cb, cr], conversion, rows, threads)
        }
        (SampleBuf::U16(luma), SampleBuf::U16(cb), SampleBuf::U16(cr)) => {
            planes::<_, P>(yuv, [luma, cb, cr], conversion, rows, threads)
        }
        _ => bail!("the decoder gave the picture's planes in different depths"),
    }
}

/// [`convert_into`] for planes of samples of one kind.
fn planes<T: Copy + Into<f32> + Sync, P: HeifPixel>(
    yuv: &FrameYuv,
    [luma, cb, cr]: [&[T]; 3],
    conversion: &Conversion,
    rows: &mut [&mut [P::Channel]],
    threads: usize,
) -> Result<()> {
    let (width, height) = (yuv.width, yuv.height);
    let (chroma_width, chroma_height) = (yuv.chroma_width, yuv.chroma_height);
    let (across, down) = (yuv.chroma.sub_w(), yuv.chroma.sub_h());
    ensure!(width > 0 && height > 0, "the picture is empty");
    ensure!(
        !yuv.chroma.is_monochrome()
            && (1..=2).contains(&across)
            && (1..=2).contains(&down)
            && chroma_width == width.div_ceil(across)
            && chroma_height == height.div_ceil(down),
        "the picture's colour planes are the wrong size"
    );
    ensure!(
        luma.len() >= width * height
            && cb.len() >= chroma_width * chroma_height
            && cr.len() >= chroma_width * chroma_height,
        "the decoder gave too few samples"
    );
    let Conversion {
        luma_black,
        luma_scale,
        chroma_zero,
        chroma_scale,
        cr_to_r,
        cb_to_g,
        cr_to_g,
        cb_to_b,
    } = *conversion;
    let channels = usize::from(P::CHANNEL_COUNT);
    ensure!(
        fits(rows, channels, (width, height)),
        "the pixels asked for aren't all in the picture"
    );
    let pixels = rows.iter().map(|row| row.len() / channels).sum();
    let threads = parallel::threads(pixels, PIXELS_PER_THREAD, threads);
    parallel::in_parallel(rows, 1, threads, |first, rows| {
        // The colour differences of the row being made: a sample row's, blended down, then each
        // pixel's, blended across.
        let (mut blue_samples, mut red_samples) =
            (vec![0.0; chroma_width], vec![0.0; chroma_width]);
        let (mut blue, mut red) = (vec![0.0_f32; width], vec![0.0_f32; width]);
        for (y, row) in (first..).zip(rows.iter_mut()) {
            let shown = row.len() / channels;
            let (nearer, farther, far_share) = if down == 2 {
                let nearer = y / 2;
                let farther = if y % 2 == 0 {
                    nearer.saturating_sub(1)
                } else {
                    (nearer + 1).min(chroma_height - 1)
                };
                (nearer, farther, 0.25)
            } else {
                (y, y, 0.0)
            };
            let (near_at, far_at) = (nearer * chroma_width, farther * chroma_width);
            let blended = |plane: &[T], i: usize| {
                let level = plane[near_at + i].into() * (1.0 - far_share)
                    + plane[far_at + i].into() * far_share;
                (level - chroma_zero) * chroma_scale
            };
            for i in 0..chroma_width {
                blue_samples[i] = blended(cb, i);
                red_samples[i] = blended(cr, i);
            }
            if across == 2 {
                for x in 0..shown {
                    let i = x / 2;
                    (blue[x], red[x]) = if x % 2 == 0 {
                        (blue_samples[i], red_samples[i])
                    } else {
                        let next = (i + 1).min(chroma_width - 1);
                        (
                            (blue_samples[i] + blue_samples[next]) * 0.5,
                            (red_samples[i] + red_samples[next]) * 0.5,
                        )
                    };
                }
            } else {
                blue.copy_from_slice(&blue_samples);
                red.copy_from_slice(&red_samples);
            }
            let lumas = &luma[y * width..][..shown];
            for (x, (out, &sample)) in row.chunks_exact_mut(channels).zip(lumas).enumerate() {
                let light = (sample.into() - luma_black) * luma_scale;
                let (pb, pr) = (blue[x], red[x]);
                let rgb = [
                    light + cr_to_r * pr,
                    light + cb_to_g * pb + cr_to_g * pr,
                    light + cb_to_b * pb,
                ];
                *P::from_slice_mut(out) = P::from_unit(rgb);
            }
        }
    });
    Ok(())
}

/// `rgba`, 8-bit RGBA `width` by `height` as the decoder's own conversion gives it, as `P` pixels
/// into `rows`, as [`convert_into`] has them.
pub(crate) fn from_rgba8_into<P: HeifPixel>(
    rgba: &[u8],
    (width, height): (usize, usize),
    rows: &mut [&mut [P::Channel]],
) -> Result<()> {
    let channels = usize::from(P::CHANNEL_COUNT);
    ensure!(
        width > 0 && rgba.len() == width * height * 4,
        "the decoder gave the wrong number of pixels"
    );
    ensure!(
        fits(rows, channels, (width, height)),
        "the pixels asked for aren't all in the picture"
    );
    for (row, source) in rows.iter_mut().zip(rgba.chunks_exact(width * 4)) {
        for (out, pixel) in row.chunks_exact_mut(channels).zip(source.chunks_exact(4)) {
            *P::from_slice_mut(out) = P::from_levels([pixel[0], pixel[1], pixel[2]]);
        }
    }
    Ok(())
}

/// Whether `rows` of pixels of `channels` levels each lie in the top left corner of a picture
/// `width` by `height`.
fn fits<C>(rows: &[&mut [C]], channels: usize, (width, height): (usize, usize)) -> bool {
    rows.len() <= height
        && rows
            .iter()
            .all(|row| row.len() <= width * channels && row.len() % channels == 0)
}

#[cfg(test)]
mod tests {
    use hpvcd::ChromaFormat;

    use super::*;

    /// HEIF's default: BT.601's matrix, full range.
    const FULL_601: Cicp = Cicp::heif_default();

    /// A 10-bit picture `width` by `height` of `chroma`, its planes as given.
    fn ten_bit(
        (width, height): (usize, usize),
        chroma: ChromaFormat,
        luma: Vec<u16>,
        cb: Vec<u16>,
        cr: Vec<u16>,
    ) -> FrameYuv {
        FrameYuv {
            y: SampleBuf::U16(luma),
            cb: SampleBuf::U16(cb),
            cr: SampleBuf::U16(cr),
            width,
            height,
            chroma_width: width.div_ceil(chroma.sub_w()),
            chroma_height: height.div_ceil(chroma.sub_h()),
            bit_depth: 10,
            chroma,
        }
    }

    /// A 10-bit picture `width` by `height` of `chroma` whose samples differ from each other, the
    /// same every time.
    fn varied((width, height): (usize, usize), chroma: ChromaFormat) -> FrameYuv {
        let mut seed = 7_u32;
        let mut samples = |count: usize| -> Vec<u16> {
            (0..count)
                .map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    ((seed >> 16) % 1024) as u16
                })
                .collect()
        };
        let chroma_samples = width.div_ceil(chroma.sub_w()) * height.div_ceil(chroma.sub_h());
        let luma = samples(width * height);
        let cb = samples(chroma_samples);
        let cr = samples(chroma_samples);
        ten_bit((width, height), chroma, luma, cb, cr)
    }

    /// The whole of `yuv` as `P` pixels, its rows shared out among up to `threads` threads.
    fn convert<P: HeifPixel>(
        yuv: &FrameYuv,
        conversion: &Conversion,
        threads: usize,
    ) -> Result<Vec<P::Channel>> {
        let row = yuv.width * usize::from(P::CHANNEL_COUNT);
        let mut pixels = vec![<P::Channel as Primitive>::DEFAULT_MIN_VALUE; row * yuv.height];
        let mut rows: Vec<_> = pixels.chunks_exact_mut(row.max(1)).collect();
        convert_into::<P>(yuv, conversion, &mut rows, threads)?;
        Ok(pixels)
    }

    fn rgba(yuv: &FrameYuv, colour: Cicp) -> Vec<[u8; 3]> {
        let conversion = Conversion::new(colour, yuv.bit_depth).unwrap();
        let pixels = convert::<Rgba<u8>>(yuv, &conversion, 1).unwrap();
        assert!(pixels.chunks_exact(4).all(|pixel| pixel[3] == u8::MAX));
        pixels
            .chunks_exact(4)
            .map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect()
    }

    fn rgb16(yuv: &FrameYuv, colour: Cicp) -> Vec<[u16; 3]> {
        let conversion = Conversion::new(colour, yuv.bit_depth).unwrap();
        let pixels = convert::<Rgb<u16>>(yuv, &conversion, 1).unwrap();
        pixels
            .chunks_exact(3)
            .map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect()
    }

    #[test]
    fn rounds_ten_bits_rather_than_cutting_them_short() {
        // Greys, full range: the decoder's own conversion gives 0, 0, 1, 128 and 255, each level
        // a quarter of the 10-bit one, cut short.
        let luma = vec![0, 3, 7, 512, 1023, 1023];
        let yuv = ten_bit(
            (6, 1),
            ChromaFormat::Yuv422,
            luma,
            vec![512; 3],
            vec![512; 3],
        );

        let greys: Vec<u8> = rgba(&yuv, FULL_601).iter().map(|pixel| pixel[0]).collect();
        assert_eq!(greys, [0, 1, 2, 128, 255, 255]);
        assert!(
            rgba(&yuv, FULL_601)
                .iter()
                .all(|[r, g, b]| r == g && g == b)
        );
        // In 16 bits, every 10-bit level keeps a level of its own.
        let deep: Vec<u16> = rgb16(&yuv, FULL_601).iter().map(|pixel| pixel[0]).collect();
        assert_eq!(deep, [0, 192, 448, 32800, 65535, 65535]);
    }

    #[test]
    fn blends_a_colour_sample_across_the_pixels_it_lies_between() {
        // A 4:2:2 row whose colour turns from red to cyan between its second and third samples:
        // each sample over pixels 0, 2, 4 and 6.
        let (warm, cool) = (512 + 300, 512 - 300);
        let yuv = ten_bit(
            (8, 1),
            ChromaFormat::Yuv422,
            vec![512; 8],
            vec![512; 4],
            vec![warm, warm, cool, cool],
        );

        let pixels = rgba(&yuv, FULL_601);

        // Pixel 3 lies halfway between a red sample and a cyan one: grey, where the decoder's
        // own conversion gives it the red of pixel 2.
        let [r, g, b] = pixels[3];
        assert!(r == g && g == b, "{:?}", pixels[3]);
        assert_eq!(pixels[1], pixels[0], "between two alike, the same");
        assert!(pixels[2][0] > 220 && pixels[4][0] < 40, "{pixels:?}");
        // The last pixel has no sample after it: it takes the one before.
        assert_eq!(pixels[7], pixels[6]);
    }

    #[test]
    fn blends_a_420_picture_down_from_the_sample_rows_either_side() {
        // Two pixels across and four down, a red sample row over a cyan one, each between the
        // two pixel rows it stands for.
        let (warm, cool) = (512 + 200, 512 - 200);
        let yuv = ten_bit(
            (2, 4),
            ChromaFormat::Yuv420,
            vec![512; 8],
            vec![512; 2],
            vec![warm, cool],
        );

        let reds: Vec<u8> = rgba(&yuv, FULL_601)
            .chunks_exact(2)
            .map(|row| {
                assert_eq!(row[0], row[1]);
                row[0][0]
            })
            .collect();

        // The first row has only the red row above it; the second takes a quarter of the cyan
        // row below, the third a quarter of the red row above, and the last only the cyan row.
        let red_of = |cr: f64| (((512.0 + 1.402 * (cr - 512.0)) / 1023.0) * 255.0).round() as u8;
        let middle = |near: f64, far: f64| red_of(0.75 * near + 0.25 * far);
        let (warm, cool) = (f64::from(warm), f64::from(cool));
        assert_eq!(
            reds,
            [
                red_of(warm),
                middle(warm, cool),
                middle(cool, warm),
                red_of(cool)
            ]
        );
    }

    /// `rgb`, 8-bit, as a 10-bit picture's Y, Cb and Cr would code it under `kr` and `kb`, in
    /// the range `full_range` says.
    fn coded(rgb: [u8; 3], (kr, kb): (f64, f64), full_range: bool) -> [u16; 3] {
        let [r, g, b] = rgb.map(|level| f64::from(level) / 255.0);
        let luma = kr * r + (1.0 - kr - kb) * g + kb * b;
        let (pb, pr) = (
            (b - luma) / (2.0 * (1.0 - kb)),
            (r - luma) / (2.0 * (1.0 - kr)),
        );
        let levels = if full_range {
            [luma * 1023.0, pb * 1023.0 + 512.0, pr * 1023.0 + 512.0]
        } else {
            [
                (219.0 * luma + 16.0) * 4.0,
                (224.0 * pb + 128.0) * 4.0,
                (224.0 * pr + 128.0) * 4.0,
            ]
        };
        levels.map(|level| level.round().clamp(0.0, 1023.0) as u16)
    }

    #[test]
    fn converts_as_the_matrix_and_range_say() {
        let colours = [
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [250, 180, 40],
            [12, 90, 160],
            [128, 128, 128],
        ];
        let matrices = [
            (MatrixCoefficients::Smpte170m, (0.299, 0.114)),
            (MatrixCoefficients::Unspecified, (0.299, 0.114)),
            (MatrixCoefficients::Bt709, (0.2126, 0.0722)),
            (MatrixCoefficients::Bt2020Ncl, (0.2627, 0.0593)),
        ];
        for (matrix, weights) in matrices {
            for full_range in [true, false] {
                let codes: Vec<[u16; 3]> = colours
                    .iter()
                    .map(|&colour| coded(colour, weights, full_range))
                    .collect();
                let plane = |c: usize| codes.iter().map(|code| code[c]).collect();
                let yuv = ten_bit(
                    (colours.len(), 1),
                    ChromaFormat::Yuv444,
                    plane(0),
                    plane(1),
                    plane(2),
                );
                let colour = Cicp {
                    matrix,
                    full_range,
                    ..FULL_601
                };

                for (made, expected) in rgba(&yuv, colour).iter().zip(colours) {
                    assert!(
                        made.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1),
                        "{matrix:?}, full range {full_range}: {made:?} for {expected:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn leaves_other_matrices_to_the_decoder() {
        for matrix in [
            MatrixCoefficients::Identity,
            MatrixCoefficients::YCgCo,
            MatrixCoefficients::Fcc,
            MatrixCoefficients::Bt2020Cl,
        ] {
            let colour = Cicp { matrix, ..FULL_601 };
            assert_eq!(Conversion::new(colour, 10), None, "{matrix:?}");
        }
        assert_eq!(Conversion::new(FULL_601, 7), None, "too few bits");
        // What the decoder converts, as 16-bit pixels.
        let mut pixel = [0_u16; 3];
        from_rgba8_into::<Rgb<u16>>(&[255, 128, 0, 255], (1, 1), &mut [&mut pixel[..]]).unwrap();
        assert_eq!(pixel, [65535, 128 * 257, 0]);
    }

    #[test]
    fn refuses_planes_that_do_not_fit_the_picture() {
        let conversion = Conversion::new(FULL_601, 10).unwrap();
        let short = ten_bit(
            (4, 2),
            ChromaFormat::Yuv422,
            vec![512; 7],
            vec![512; 4],
            vec![512; 4],
        );
        let mut mixed = ten_bit(
            (2, 1),
            ChromaFormat::Yuv422,
            vec![512; 2],
            vec![512],
            vec![512],
        );
        mixed.cb = SampleBuf::U8(vec![128]);
        let mut misshapen = ten_bit(
            (4, 1),
            ChromaFormat::Yuv422,
            vec![512; 4],
            vec![512; 2],
            vec![512; 2],
        );
        misshapen.chroma_width = 4;
        let empty = ten_bit((0, 0), ChromaFormat::Yuv422, vec![], vec![], vec![]);

        for yuv in [short, mixed, misshapen, empty] {
            assert!(convert::<Rgba<u8>>(&yuv, &conversion, 1).is_err());
        }
        // Nor pixels outside the picture.
        let picture = ten_bit(
            (4, 2),
            ChromaFormat::Yuv422,
            vec![512; 8],
            vec![512; 4],
            vec![512; 4],
        );
        let (mut wide, mut deep) = ([0_u8; 5 * 4], [0_u8; 4 * 4]);
        let mut too_wide = [&mut wide[..]];
        let mut too_deep: Vec<&mut [u8]> = deep.chunks_exact_mut(4).take(3).collect();
        for rows in [&mut too_wide[..], &mut too_deep[..]] {
            assert!(convert_into::<Rgba<u8>>(&picture, &conversion, rows, 1).is_err());
        }
    }

    #[test]
    fn makes_a_corner_as_the_whole_picture_has_it() {
        // The corner's last column and row blend with the samples past them, in every layout.
        let conversion = Conversion::new(FULL_601, 10).unwrap();
        let (width, (corner_width, corner_height)) = (13, (8, 6));
        for chroma in [
            ChromaFormat::Yuv420,
            ChromaFormat::Yuv422,
            ChromaFormat::Yuv444,
        ] {
            let yuv = varied((width, 9), chroma);
            let whole = convert::<Rgb<u16>>(&yuv, &conversion, 1).unwrap();

            let mut corner = vec![0_u16; corner_width * corner_height * 3];
            let mut rows: Vec<_> = corner.chunks_exact_mut(corner_width * 3).collect();
            convert_into::<Rgb<u16>>(&yuv, &conversion, &mut rows, 1).unwrap();

            for (y, row) in corner.chunks_exact(corner_width * 3).enumerate() {
                let expected = &whole[y * width * 3..][..corner_width * 3];
                assert_eq!(row, expected, "{chroma:?}, row {y}");
            }
        }
    }

    #[test]
    fn shares_the_rows_out_among_threads_alike() {
        // Enough pixels for several threads, each making the rows from where its share starts.
        let conversion = Conversion::new(FULL_601, 10).unwrap();
        let yuv = varied((1024, 1100), ChromaFormat::Yuv420);
        assert_eq!(
            convert::<Rgba<u8>>(&yuv, &conversion, 8).unwrap(),
            convert::<Rgba<u8>>(&yuv, &conversion, 1).unwrap()
        );
    }
}
