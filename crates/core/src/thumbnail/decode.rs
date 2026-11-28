//! Making a thumbnail of one image file. The format comes from the file's first bytes. Neither ARW
//! nor JPEG is fully decoded: an ARW thumbnail comes from the smallest embedded preview that's big
//! enough, and a JPEG is decoded at 1/2, 1/4 or 1/8 size before the final shrink.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result, anyhow, bail};
use image::codecs::png::PngDecoder;
use image::metadata::Orientation;
use image::{DynamicImage, GrayImage, ImageDecoder as _, RgbImage, RgbaImage, imageops};
use jpeg_decoder::PixelFormat;

use crate::arw::{self, EmbeddedJpeg};
use crate::format::ImageFormat;

/// A thumbnail, and the size of the image it shows.
#[derive(Debug, Clone)]
pub struct Thumbnail {
    /// The thumbnail, the right way up, at most the requested size on its longer side.
    pub image: RgbaImage,
    /// The full image's width, the right way up.
    pub full_width: u32,
    /// The full image's height, the right way up.
    pub full_height: u32,
}

/// Whether thumbnails of this format can be made yet. HEIF comes later.
pub fn can_thumbnail(format: ImageFormat) -> bool {
    format != ImageFormat::Heif
}

/// Makes a thumbnail of the image at `path`, at most `max_side` pixels on its longer side. A small
/// image keeps its size. Damaged files give an error.
pub fn thumbnail(path: &Path, max_side: u32) -> Result<Thumbnail> {
    make(path, max_side.max(1))
        .with_context(|| format!("unable to make a thumbnail of {}", path.display()))
}

fn make(path: &Path, max_side: u32) -> Result<Thumbnail> {
    let mut file = File::open(path)?;
    let mut header = Vec::with_capacity(ImageFormat::SNIFF_LEN);
    (&mut file)
        .take(ImageFormat::SNIFF_LEN as u64)
        .read_to_end(&mut header)?;
    file.seek(SeekFrom::Start(0))?;
    let format =
        ImageFormat::sniff(&header).ok_or_else(|| anyhow!("not a JPEG, PNG, HEIF or ARW image"))?;

    let reader = BufReader::new(file);
    match format {
        ImageFormat::Jpeg => jpeg_thumbnail(reader, None, max_side),
        ImageFormat::Png => png_thumbnail(reader, max_side),
        ImageFormat::Arw => arw_thumbnail(reader, max_side),
        ImageFormat::Heif => bail!("HEIF thumbnails aren't supported yet"),
    }
}

/// Decodes a JPEG at the smallest scale that still covers `max_side`, turns it the right way up
/// and shrinks it to fit. `orientation` overrides the JPEG's own EXIF orientation, for previews
/// inside an ARW.
fn jpeg_thumbnail<R: Read>(
    reader: R,
    orientation: Option<Orientation>,
    max_side: u32,
) -> Result<Thumbnail> {
    let mut decoder = jpeg_decoder::Decoder::new(reader);
    decoder.read_info()?;
    let info = decoder
        .info()
        .ok_or_else(|| anyhow!("missing JPEG frame header"))?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));

    let (target_width, target_height) = fit(width, height, max_side);
    let (scaled_width, scaled_height) =
        decoder.scale(clamp_to_u16(target_width), clamp_to_u16(target_height))?;
    let pixels = decoder.decode()?;
    let image = to_image(
        pixels,
        u32::from(scaled_width),
        u32::from(scaled_height),
        info.pixel_format,
    )?;
    let orientation = orientation
        .or_else(|| decoder.exif_data().and_then(Orientation::from_exif_chunk))
        .unwrap_or(Orientation::NoTransforms);
    Ok(finish(image, width, height, orientation, max_side))
}

fn png_thumbnail<R: std::io::BufRead + Seek>(reader: R, max_side: u32) -> Result<Thumbnail> {
    let mut decoder = PngDecoder::new(reader)?;
    let orientation = decoder.orientation()?;
    let image = DynamicImage::from_decoder(decoder)?;
    let (width, height) = (image.width(), image.height());
    Ok(finish(image, width, height, orientation, max_side))
}

/// Makes the thumbnail from the smallest preview that covers `max_side`, turned by the ARW's
/// orientation. The full size is the largest embedded JPEG's.
fn arw_thumbnail<R: Read + Seek>(mut reader: R, max_side: u32) -> Result<Thumbnail> {
    let contents = arw::read_arw(&mut reader)?;
    let full = contents
        .largest()
        .ok_or_else(|| anyhow!("no embedded preview"))?;
    let preview = choose_preview(&contents.jpegs, full, max_side);
    let orientation = u8::try_from(contents.orientation)
        .ok()
        .and_then(Orientation::from_exif)
        .unwrap_or(Orientation::NoTransforms);

    reader.seek(SeekFrom::Start(preview.range.start))?;
    let jpeg = (&mut reader).take(preview.range.end - preview.range.start);
    let mut thumbnail = jpeg_thumbnail(jpeg, Some(orientation), max_side)?;
    (thumbnail.full_width, thumbnail.full_height) = oriented(full.width, full.height, orientation);
    Ok(thumbnail)
}

/// The smallest embedded JPEG with the full image's shape that covers `max_side`, or the full one
/// when none does. Other shapes are skipped, such as the 4:3 thumbnail Sony letterboxes a 3:2
/// photo into.
fn choose_preview<'a>(
    jpegs: &'a [EmbeddedJpeg],
    full: &'a EmbeddedJpeg,
    max_side: u32,
) -> &'a EmbeddedJpeg {
    let same_shape = |jpeg: &EmbeddedJpeg| {
        let a = u64::from(jpeg.width) * u64::from(full.height);
        let b = u64::from(full.width) * u64::from(jpeg.height);
        // Within 2%.
        a.abs_diff(b) * 50 <= a.max(b)
    };
    jpegs
        .iter()
        .filter(|jpeg| same_shape(jpeg) && jpeg.width.max(jpeg.height) >= max_side)
        .min_by_key(|jpeg| jpeg.area())
        .unwrap_or(full)
}

/// Wraps decoded JPEG pixels as an image. CMYK, which the decoder has already un-inverted, is
/// converted to RGB.
fn to_image(pixels: Vec<u8>, width: u32, height: u32, format: PixelFormat) -> Result<DynamicImage> {
    let image = match format {
        PixelFormat::RGB24 => RgbImage::from_raw(width, height, pixels).map(DynamicImage::from),
        PixelFormat::L8 => GrayImage::from_raw(width, height, pixels).map(DynamicImage::from),
        PixelFormat::L16 => {
            // Big-endian samples; the high byte is enough for a thumbnail.
            let gray = pixels.chunks_exact(2).map(|sample| sample[0]).collect();
            GrayImage::from_raw(width, height, gray).map(DynamicImage::from)
        }
        PixelFormat::CMYK32 => {
            let rgb = pixels
                .chunks_exact(4)
                .flat_map(|cmyk| {
                    let white = 255 - u32::from(cmyk[3]);
                    [cmyk[0], cmyk[1], cmyk[2]]
                        .map(|ink| ((255 - u32::from(ink)) * white / 255) as u8)
                })
                .collect();
            RgbImage::from_raw(width, height, rgb).map(DynamicImage::from)
        }
    };
    image.ok_or_else(|| anyhow!("the decoded JPEG has the wrong number of pixels"))
}

/// Turns the image the right way up and shrinks it to fit `max_side`. `width` and `height` are the
/// full image's, before turning.
fn finish(
    mut image: DynamicImage,
    width: u32,
    height: u32,
    orientation: Orientation,
    max_side: u32,
) -> Thumbnail {
    image.apply_orientation(orientation);
    let (full_width, full_height) = oriented(width, height, orientation);
    let (target_width, target_height) = fit(image.width(), image.height(), max_side);
    let image = image.into_rgba8();
    let image = if (target_width, target_height) == image.dimensions() {
        image
    } else {
        imageops::thumbnail(&image, target_width, target_height)
    };
    Thumbnail {
        image,
        full_width,
        full_height,
    }
}

/// A width and height after turning by `orientation`.
fn oriented(width: u32, height: u32, orientation: Orientation) -> (u32, u32) {
    match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    }
}

/// The size with the same shape as `width` by `height` whose longer side is `max_side`, or the
/// size itself when it's already smaller.
fn fit(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let longer = width.max(height);
    if longer <= max_side {
        return (width.max(1), height.max(1));
    }
    let scale = f64::from(max_side) / f64::from(longer);
    let side = |length: u32| ((f64::from(length) * scale).round() as u32).clamp(1, max_side);
    (side(width), side(height))
}

fn clamp_to_u16(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use image::codecs::jpeg::JpegEncoder;
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder as _};

    use super::*;
    use crate::arw::tests::fake_arw_with_orientation;

    const RED: [u8; 3] = [220, 20, 20];
    const GREEN: [u8; 3] = [20, 200, 20];
    const BLUE: [u8; 3] = [20, 20, 220];

    fn jpeg(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let pixels: Vec<u8> = color
            .iter()
            .copied()
            .cycle()
            .take((width * height * 3) as usize)
            .collect();
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 90)
            .encode(&pixels, width, height, ExtendedColorType::Rgb8)
            .unwrap();
        bytes
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let pixels = vec![128; (width * height * 4) as usize];
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(&pixels, width, height, ExtendedColorType::Rgba8)
            .unwrap();
        bytes
    }

    /// A JPEG with EXIF holding only an orientation tag.
    fn with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend_from_slice(&1_u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
        tiff.extend_from_slice(&3_u16.to_le_bytes());
        tiff.extend_from_slice(&1_u32.to_le_bytes());
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        crate::jpeg::inject_exif(jpeg, &tiff).unwrap()
    }

    /// Writes `bytes` to `name` in a temp folder and makes a thumbnail of it.
    fn thumbnail_of(name: &str, bytes: &[u8], max_side: u32) -> Result<Thumbnail> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        thumbnail(&path, max_side)
    }

    fn size(thumbnail: &Thumbnail) -> (u32, u32) {
        thumbnail.image.dimensions()
    }

    fn full_size(thumbnail: &Thumbnail) -> (u32, u32) {
        (thumbnail.full_width, thumbnail.full_height)
    }

    /// The color at the thumbnail's center, which tells which preview it came from.
    fn center(thumbnail: &Thumbnail) -> [u8; 3] {
        let (width, height) = thumbnail.image.dimensions();
        let pixel = thumbnail.image.get_pixel(width / 2, height / 2);
        [pixel[0], pixel[1], pixel[2]]
    }

    fn close_to(actual: [u8; 3], expected: [u8; 3]) -> bool {
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| actual.abs_diff(expected) <= 12)
    }

    /// An ARW with a 4:3 thumbnail in red, a 480x320 preview in green and a 960x640 full-size
    /// JPEG in blue.
    fn arw(orientation: Option<u16>) -> Vec<u8> {
        fake_arw_with_orientation(
            &[
                &jpeg(480, 320, GREEN),
                &jpeg(160, 120, RED),
                &jpeg(960, 640, BLUE),
            ],
            orientation,
        )
    }

    #[test]
    fn shrinks_a_jpeg_to_fit() {
        let thumbnail = thumbnail_of("photo.jpg", &jpeg(800, 600, GREEN), 256).unwrap();

        assert_eq!(size(&thumbnail), (256, 192));
        assert_eq!(full_size(&thumbnail), (800, 600));
        assert!(close_to(center(&thumbnail), GREEN));
    }

    #[test]
    fn turns_a_jpeg_the_right_way_up() {
        let rotated = with_orientation(&jpeg(800, 600, GREEN), 6);

        let thumbnail = thumbnail_of("portrait.jpg", &rotated, 256).unwrap();

        assert_eq!(size(&thumbnail), (192, 256));
        assert_eq!(full_size(&thumbnail), (600, 800));
    }

    #[test]
    fn keeps_a_small_image_at_its_size() {
        let thumbnail = thumbnail_of("icon.png", &png(100, 50), 256).unwrap();

        assert_eq!(size(&thumbnail), (100, 50));
        assert_eq!(full_size(&thumbnail), (100, 50));
    }

    #[test]
    fn uses_the_smallest_arw_preview_that_covers_the_size() {
        let arw = arw(None);

        let small = thumbnail_of("DSC00001.ARW", &arw, 100).unwrap();
        assert_eq!(size(&small), (100, 67));
        // The 4:3 thumbnail is the wrong shape, so the 3:2 preview is used.
        assert!(close_to(center(&small), GREEN));

        let medium = thumbnail_of("DSC00001.ARW", &arw, 256).unwrap();
        assert_eq!(size(&medium), (256, 171));
        assert!(close_to(center(&medium), GREEN));

        let large = thumbnail_of("DSC00001.ARW", &arw, 600).unwrap();
        assert_eq!(size(&large), (600, 400));
        assert!(close_to(center(&large), BLUE));
        assert_eq!(full_size(&large), (960, 640));
    }

    #[test]
    fn turns_an_arw_the_right_way_up() {
        let thumbnail = thumbnail_of("DSC00002.ARW", &arw(Some(8)), 256).unwrap();

        assert_eq!(size(&thumbnail), (171, 256));
        assert_eq!(full_size(&thumbnail), (640, 960));
    }

    #[test]
    fn reads_the_format_from_the_file_not_its_name() {
        let thumbnail = thumbnail_of("really-a-png.jpg", &png(64, 64), 256).unwrap();

        assert_eq!(size(&thumbnail), (64, 64));
    }

    #[test]
    fn fails_cleanly_on_damaged_files() {
        let photo = jpeg(800, 600, GREEN);
        let picture = png(64, 64);
        let raw = arw(None);
        // The ARW's three directories end at byte 98; its JPEGs come after.
        let directories_only = &raw[..98];
        let damaged: [(&str, &[u8]); 6] = [
            ("empty.jpg", &[]),
            ("noise.jpg", b"this is not an image at all"),
            ("headers-cut.jpg", &photo[..20]),
            ("half.png", &picture[..picture.len() / 2]),
            ("header-only.arw", &raw[..16]),
            ("no-previews.arw", directories_only),
        ];
        for (name, bytes) in damaged {
            let error = thumbnail_of(name, bytes, 256).unwrap_err();
            assert!(format!("{error:#}").contains(name), "{name}: {error:#}");
        }

        // A JPEG cut off in its image data may decode partly; it just mustn't panic.
        let _ = thumbnail_of("half.jpg", &photo[..photo.len() / 2], 256);
    }

    #[test]
    fn does_not_make_heif_thumbnails_yet() {
        let error = thumbnail_of("DSC00001.HIF", b"\0\0\0\x18ftypheix\0\0\0\0", 256).unwrap_err();

        assert!(format!("{error:#}").contains("HEIF"));
        assert!(!can_thumbnail(ImageFormat::Heif));
    }

    #[test]
    fn fits_sizes_without_enlarging() {
        assert_eq!(fit(6192, 4128, 256), (256, 171));
        assert_eq!(fit(4128, 6192, 256), (171, 256));
        assert_eq!(fit(100, 50, 256), (100, 50));
        assert_eq!(fit(10000, 1, 256), (256, 1));
    }
}
