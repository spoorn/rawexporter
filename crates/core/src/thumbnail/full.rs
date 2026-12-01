//! A photo's full picture at the precision its file has, for an edit saved: 16 bits a channel for
//! a HIF, which keeps its HEVC's 10, and for a 16-bit PNG, else 8, with the colour profile a JPEG
//! or PNG says its colours are in.

use std::io::{BufRead, Seek};
use std::path::Path;

use anyhow::{Context as _, Result};
use image::codecs::png::PngDecoder;
use image::{DynamicImage, ImageBuffer, ImageDecoder as _, Rgb, Rgba, RgbaImage};

use super::thumbnail;
use crate::format::{ImageFormat, open_image};
use crate::heif;

/// Pixels of 16-bit red, green and blue.
pub type Rgb16Image = ImageBuffer<Rgb<u16>, Vec<u16>>;

/// Pixels of 16-bit red, green, blue and alpha.
pub type Rgba16Image = ImageBuffer<Rgba<u16>, Vec<u16>>;

/// A photo's full picture, the right way up, at the precision its file has.
#[derive(Debug, Clone)]
pub struct FullPicture {
    pub pixels: FullPixels,
    /// The ICC profile of the colour space its colours are in, as a JPEG or PNG can say, for a
    /// JPEG made of them to say too. `None` is sRGB, as the a6700's photos are.
    pub icc: Option<Vec<u8>>,
}

/// The pixels of a [`FullPicture`].
#[derive(Debug, Clone)]
pub enum FullPixels {
    /// 8 bits a channel, with alpha: a JPEG's, the JPEG an ARW holds, and a PNG's of 8 bits or
    /// fewer.
    Rgba8(RgbaImage),
    /// 16 bits a channel: a HIF's, or a 16-bit PNG's without alpha.
    Rgb16(Rgb16Image),
    /// 16 bits a channel with alpha: a 16-bit PNG's.
    Rgba16(Rgba16Image),
}

impl FullPixels {
    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Rgba8(image) => image.dimensions(),
            Self::Rgb16(image) => image.dimensions(),
            Self::Rgba16(image) => image.dimensions(),
        }
    }
}

/// The full picture of the photo at `path`, the right way up: as [`thumbnail`] gives it at full
/// size, but for a HIF, whose colours keep 16 bits, and a 16-bit PNG, whose colours keep their
/// own. Reads and decodes the whole photo, a second or so for a full-size HIF, so call it off the
/// UI thread.
pub fn full_picture(path: &Path) -> Result<FullPicture> {
    picture_of(path).with_context(|| format!("unable to read the picture of {}", path.display()))
}

fn picture_of(path: &Path) -> Result<FullPicture> {
    let (format, mut reader) = open_image(path)?;
    match format {
        ImageFormat::Heif => {
            let file = heif::read_heif(&mut reader)?;
            let primary = file.primary()?;
            let pixels =
                file.decode_as::<Rgb<u16>, _>(&mut reader, &primary, heif::MAX_TILE_THREADS)?;
            Ok(FullPicture {
                pixels: FullPixels::Rgb16(pixels),
                icc: None,
            })
        }
        ImageFormat::Png => png_picture(reader),
        ImageFormat::Jpeg => {
            // The profile is among the segments before the picture data, which is all this reads.
            let icc = {
                let mut decoder = jpeg_decoder::Decoder::new(&mut reader);
                decoder
                    .read_info()
                    .ok()
                    .and_then(|()| decoder.icc_profile())
            };
            Ok(FullPicture {
                pixels: FullPixels::Rgba8(thumbnail(path, u32::MAX)?.image),
                icc,
            })
        }
        // The camera's JPEG in an ARW has no profile: it's sRGB, or Adobe RGB, which only its
        // EXIF says.
        ImageFormat::Arw => Ok(FullPicture {
            pixels: FullPixels::Rgba8(thumbnail(path, u32::MAX)?.image),
            icc: None,
        }),
    }
}

/// A PNG's picture, the right way up, in 16 bits a channel if it has more than 8.
fn png_picture<R: BufRead + Seek>(reader: R) -> Result<FullPicture> {
    let mut decoder = PngDecoder::new(reader)?;
    let icc = decoder.icc_profile().ok().flatten();
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let pixels = match image {
        DynamicImage::ImageRgb16(_) | DynamicImage::ImageLuma16(_) => {
            FullPixels::Rgb16(image.into_rgb16())
        }
        DynamicImage::ImageRgba16(_) | DynamicImage::ImageLumaA16(_) => {
            FullPixels::Rgba16(image.into_rgba16())
        }
        image => FullPixels::Rgba8(image.into_rgba8()),
    };
    Ok(FullPicture { pixels, icc })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use image::{ImageEncoder as _, Luma};

    use super::*;
    use crate::jpeg::{self, Layout};

    #[test]
    fn a_hif_keeps_16_bits_as_its_8_bit_picture_rounds_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("DSC00273.HIF");
        fs::write(&path, heif::tests::decodable(None)).unwrap();

        let picture = full_picture(&path).unwrap();

        let FullPixels::Rgb16(deep) = &picture.pixels else {
            panic!("{:?}", picture.pixels.dimensions());
        };
        assert_eq!(deep.dimensions(), (320, 212));
        assert_eq!(picture.icc, None);
        let shown = thumbnail(&path, u32::MAX).unwrap().image;
        for (deep, shown) in deep.pixels().zip(shown.pixels()) {
            for channel in 0..3 {
                let rounded = (u32::from(deep[channel]) * 255 + 32767) / 65535;
                assert!(rounded.abs_diff(u32::from(shown[channel])) <= 1);
            }
        }
        // Levels between the 8-bit ones: there's more in it than 8 bits hold.
        assert!(deep.pixels().any(|pixel| pixel[0] % 257 != 0));
    }

    #[test]
    fn a_16_bit_png_keeps_its_levels_and_an_8_bit_one_has_8() {
        let dir = tempfile::tempdir().unwrap();
        let grey = dir.path().join("grey.png");
        ImageBuffer::from_fn(4, 2, |x, _| Luma([x as u16 * 1000 + 1]))
            .save(&grey)
            .unwrap();
        let clear = dir.path().join("clear.png");
        ImageBuffer::from_pixel(3, 3, Rgba([1_u16, 2, 3, 40_000]))
            .save(&clear)
            .unwrap();
        let plain = dir.path().join("plain.png");
        RgbaImage::from_pixel(2, 2, Rgba([9, 8, 7, 255]))
            .save(&plain)
            .unwrap();

        let FullPixels::Rgb16(grey) = full_picture(&grey).unwrap().pixels else {
            panic!("not 16-bit RGB");
        };
        assert_eq!(grey.get_pixel(3, 1).0, [3001, 3001, 3001]);
        let FullPixels::Rgba16(clear) = full_picture(&clear).unwrap().pixels else {
            panic!("not 16-bit RGBA");
        };
        assert_eq!(clear.get_pixel(1, 1).0, [1, 2, 3, 40_000]);
        assert!(matches!(
            full_picture(&plain).unwrap().pixels,
            FullPixels::Rgba8(_)
        ));
    }

    #[test]
    fn keeps_the_colour_profile_a_jpeg_or_png_has() {
        let dir = tempfile::tempdir().unwrap();
        let profile: Vec<u8> = (0..3000).map(|i| (i % 253) as u8).collect();
        let jpeg_path = dir.path().join("wide.jpg");
        let pixels = [120_u8, 60, 30].repeat(8 * 8);
        let bytes = jpeg::encode(&pixels, (8, 8), Layout::Rgb, 90, None, Some(&profile)).unwrap();
        fs::write(&jpeg_path, bytes).unwrap();
        let png_path = dir.path().join("wide.png");
        let mut png = Vec::new();
        let mut encoder = image::codecs::png::PngEncoder::new(&mut png);
        encoder.set_icc_profile(profile.clone()).unwrap();
        encoder
            .write_image(&pixels, 8, 8, image::ExtendedColorType::Rgb8)
            .unwrap();
        fs::write(&png_path, png).unwrap();

        for path in [&jpeg_path, &png_path] {
            let picture = full_picture(path).unwrap();
            assert_eq!(picture.icc.as_ref(), Some(&profile), "{}", path.display());
            assert_eq!(picture.pixels.dimensions(), (8, 8));
        }
    }

    #[test]
    fn an_error_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.HIF");
        fs::write(&path, b"\0\0\0\x10ftypheix\0\0\0\0").unwrap();

        let error = full_picture(&path).unwrap_err();

        assert!(format!("{error:#}").contains("broken.HIF"), "{error:#}");
    }
}
