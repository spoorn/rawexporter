//! Fitted pictures and quick previews. The format comes from the file's first bytes. A fitted
//! picture can use the full image; a quick preview uses a smaller source or returns `None`.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result, anyhow};
use image::codecs::png::PngDecoder;
use image::metadata::Orientation;
use image::{DynamicImage, GrayImage, ImageDecoder as _, RgbImage, RgbaImage, imageops};
use jpeg_decoder::{CodingProcess, Decoder, PixelFormat};

use crate::format::{ImageFormat, open_image};
use crate::heif::{self, Picture};
use crate::{arw, jpeg, parallel};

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

/// Makes a thumbnail of the image at `path`, at most `max_side` pixels on its longer side. A small
/// image keeps its size. Damaged files give an error.
pub fn thumbnail(path: &Path, max_side: u32) -> Result<Thumbnail> {
    thumbnail_with_tile_threads(path, max_side, heif::MAX_TILE_THREADS)
}

/// Like [`thumbnail`], with a limit on HEIF tile decoding for callers processing several photos
/// at once. Use one to do all work on the calling thread; with more, the colours of a HEIF and
/// the RGBA pixels of a large picture of any format are shared out among threads too.
pub fn thumbnail_with_tile_threads(
    path: &Path,
    max_side: u32,
    max_tile_threads: usize,
) -> Result<Thumbnail> {
    make(path, Request::Fit(max_side.max(1)), max_tile_threads)
        .and_then(|image| image.context("no picture to decode"))
        .with_context(|| format!("unable to make a thumbnail of {}", path.display()))
}

/// Makes a quick first picture for the viewer, without decoding the full image. Uses the
/// largest smaller embedded picture of the same shape in an ARW or HEIF, or a 1/8-scale JPEG
/// decode. `max_side` caps the output; it never enlarges a preview. `Ok(None)` means there is
/// no such picture (including PNG and lossless JPEG); the caller can request a fitted image.
pub fn preview(path: &Path, max_side: u32) -> Result<Option<Thumbnail>> {
    make(
        path,
        Request::Preview(max_side.max(1)),
        heif::MAX_TILE_THREADS,
    )
    .with_context(|| format!("unable to read a preview of {}", path.display()))
}

#[derive(Clone, Copy)]
enum Request {
    Fit(u32),
    Preview(u32),
}

impl Request {
    fn max_side(self) -> u32 {
        match self {
            Self::Fit(side) | Self::Preview(side) => side,
        }
    }
}

fn make(path: &Path, request: Request, max_tile_threads: usize) -> Result<Option<Thumbnail>> {
    let (format, reader) = open_image(path)?;
    // Copying pixels goes as fast as memory: eight threads keep it busy.
    let threads = if max_tile_threads > 1 {
        parallel::COPYING
    } else {
        1
    };
    match format {
        ImageFormat::Jpeg => jpeg_picture(reader, request, threads),
        ImageFormat::Png => match request {
            Request::Preview(_) => Ok(None),
            Request::Fit(side) => png_thumbnail(reader, side, threads).map(Some),
        },
        ImageFormat::Arw => arw_picture(reader, request, threads),
        ImageFormat::Heif => heif_picture(reader, request, max_tile_threads),
    }
}

/// Swaps each pixel's red and blue, in place, four bytes a pixel: RGBA pixels become BGRA, the
/// order Windows draws them in, and back. On up to eight threads for a large picture.
pub fn swap_red_and_blue(pixels: &mut [u8]) {
    let threads = parallel::threads(pixels.len(), parallel::BYTES_PER_COPY, parallel::COPYING);
    parallel::in_parallel(pixels, 4, threads, |_, run| {
        for pixel in run.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
    });
}

fn jpeg_picture<R: Read + Seek>(
    mut reader: R,
    request: Request,
    threads: usize,
) -> Result<Option<Thumbnail>> {
    let mut decoder = Decoder::new(&mut reader);
    decoder.read_info()?;
    let info = decoder.info().context("missing JPEG frame header")?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));

    let decode_side = match request {
        Request::Preview(_) if info.coding_process == CodingProcess::Lossless => return Ok(None),
        // Asking for a single pixel selects the decoder's cheapest IDCT, one sample per block.
        Request::Preview(_) => 1,
        Request::Fit(side) => side,
    };
    let decoded = jpeg_pixels(&mut decoder, decode_side)?;
    let orientation = decoder
        .exif_data()
        .and_then(Orientation::from_exif_chunk)
        .unwrap_or(Orientation::NoTransforms);
    drop(decoder);
    let image = decoded.into_image(|| sample_bits(&mut reader, 0..u64::MAX))?;
    Ok(Some(finish(
        image,
        width,
        height,
        orientation,
        request.max_side(),
        threads,
    )))
}

/// A JPEG's pixels as the decoder gives them.
struct Decoded {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    format: PixelFormat,
}

impl Decoded {
    /// The pixels as an image. `bits` reads how many bits a sample has from the frame header,
    /// which the decoder doesn't say, for one of more than 8.
    fn into_image(self, bits: impl FnOnce() -> u8) -> Result<DynamicImage> {
        let bits = if self.format == PixelFormat::L16 {
            bits()
        } else {
            8
        };
        to_image(self.pixels, self.width, self.height, self.format, bits)
    }
}

/// Decodes at the smallest supported scale covering `side`, before orientation or resizing.
fn jpeg_pixels<R: Read>(decoder: &mut Decoder<R>, side: u32) -> Result<Decoded> {
    decoder.read_info()?;
    let info = decoder.info().context("missing JPEG frame header")?;
    let (scaled_width, scaled_height) = if info.coding_process == CodingProcess::Lossless {
        (info.width, info.height)
    } else {
        // The decoder stops when *either* axis covers its target. Asking for the long side in
        // both axes prevents, for example, a 1-pixel-high panorama satisfying 100% at 1/8 size.
        let side = clamp_to_u16(side);
        decoder.scale(side, side)?
    };
    let pixels = decoder.decode()?;
    Ok(Decoded {
        pixels,
        width: u32::from(scaled_width),
        height: u32::from(scaled_height),
        format: info.pixel_format,
    })
}

/// How many bits a sample of the JPEG at `range` in `reader` has, from its frame header: up to 16
/// for a lossless JPEG. A header that can't be read is taken as 16.
fn sample_bits<R: Read + Seek>(reader: &mut R, range: std::ops::Range<u64>) -> u8 {
    jpeg::frame_at(reader, range).map_or(16, |frame| frame.precision)
}

fn png_thumbnail<R: std::io::BufRead + Seek>(
    reader: R,
    max_side: u32,
    threads: usize,
) -> Result<Thumbnail> {
    let mut decoder = PngDecoder::new(reader)?;
    let orientation = decoder.orientation()?;
    let image = DynamicImage::from_decoder(decoder)?;
    let (width, height) = (image.width(), image.height());
    Ok(finish(image, width, height, orientation, max_side, threads))
}

/// An ARW's full size is the largest embedded JPEG's. The ARW supplies the orientation.
fn arw_picture<R: Read + Seek>(
    mut reader: R,
    request: Request,
    threads: usize,
) -> Result<Option<Thumbnail>> {
    let contents = arw::read_arw(&mut reader)?;
    let full = contents
        .largest()
        .ok_or_else(|| anyhow!("no embedded preview"))?;
    let Some(picture) = choose_picture(&contents.jpegs, full, request, |jpeg| {
        (jpeg.width, jpeg.height)
    }) else {
        return Ok(None);
    };
    reader.seek(SeekFrom::Start(picture.range.start))?;
    let max_side = request.max_side();
    let decoded = {
        let mut decoder = Decoder::new((&mut reader).take(picture.range.end - picture.range.start));
        jpeg_pixels(&mut decoder, max_side)?
    };
    let image = decoded.into_image(|| sample_bits(&mut reader, picture.range.clone()))?;
    let orientation = u8::try_from(contents.orientation)
        .ok()
        .and_then(Orientation::from_exif)
        .unwrap_or(Orientation::NoTransforms);
    let shape = match request {
        Request::Fit(_) => (picture.width, picture.height), // Keep existing thumbnail sizes.
        Request::Preview(_) => (full.width, full.height),
    };
    let mut made = finish(image, shape.0, shape.1, orientation, max_side, threads);
    (made.full_width, made.full_height) = oriented(full.width, full.height, orientation);
    Ok(Some(made))
}

/// HEIF pictures come the right way up by their own rotation and mirroring, not EXIF.
fn heif_picture<R: Read + Seek>(
    mut reader: R,
    request: Request,
    max_tile_threads: usize,
) -> Result<Option<Thumbnail>> {
    let file = heif::read_heif(&mut reader)?;
    let full = file.primary()?;
    let thumbnails = file.thumbnails();
    let size = |picture: &Picture| match request {
        Request::Fit(_) => (picture.width, picture.height),
        Request::Preview(_) => picture.shown_size(),
    };
    let Some(picture) = choose_picture(&thumbnails, &full, request, size) else {
        return Ok(None);
    };
    let image = file.decode(&mut reader, picture, max_tile_threads)?;
    let (full_width, full_height) = full.shown_size();
    Ok(Some(finish(
        DynamicImage::ImageRgba8(image),
        full_width,
        full_height,
        Orientation::NoTransforms,
        request.max_side(),
        1,
    )))
}

/// Fit uses the smallest source that covers the target, falling back to the full image. A quick
/// preview uses the largest smaller source and never falls back. Both skip different shapes,
/// such as the 4:3 thumbnail Sony letterboxes a 3:2 photo into.
fn choose_picture<'a, T>(
    previews: &'a [T],
    full: &'a T,
    request: Request,
    size: impl Fn(&T) -> (u32, u32),
) -> Option<&'a T> {
    let (full_width, full_height) = size(full);
    let same_shape = |(width, height): (u32, u32)| {
        let a = u64::from(width) * u64::from(full_height);
        let b = u64::from(full_width) * u64::from(height);
        // Within 2%.
        a.abs_diff(b) <= a.max(b) / 50
    };
    let matching = previews.iter().filter(|picture| same_shape(size(picture)));
    let area = |picture: &T| {
        let (width, height) = size(picture);
        u64::from(width) * u64::from(height)
    };
    match request {
        Request::Fit(side) => matching
            .filter(|picture| {
                let (width, height) = size(picture);
                width.max(height) >= side
            })
            .min_by_key(|picture| area(picture))
            .or(Some(full)),
        Request::Preview(_) => matching
            .filter(|picture| area(picture) < u64::from(full_width) * u64::from(full_height))
            .max_by_key(|picture| area(picture)),
    }
}

/// Wraps decoded JPEG pixels as an image. CMYK, which the decoder has already un-inverted, is
/// converted to RGB. A 16-bit sample, as a lossless JPEG has, holds `bits` bits, and is made 8.
fn to_image(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    format: PixelFormat,
    bits: u8,
) -> Result<DynamicImage> {
    let image = match format {
        PixelFormat::RGB24 => RgbImage::from_raw(width, height, pixels).map(DynamicImage::from),
        PixelFormat::L8 => GrayImage::from_raw(width, height, pixels).map(DynamicImage::from),
        PixelFormat::L16 => {
            // The decoder gives the samples in the machine's byte order, each of `bits` bits.
            let largest = (1_u32 << bits.clamp(1, 16)) - 1;
            let gray = pixels
                .chunks_exact(2)
                .map(|sample| {
                    let sample = u32::from(u16::from_ne_bytes([sample[0], sample[1]]));
                    ((sample.min(largest) * 255 + largest / 2) / largest) as u8
                })
                .collect();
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

/// Turns the image the right way up and shrinks it to fit `max_side`, making it RGBA on up to
/// `threads` threads. `width` and `height` are the full image's, before turning.
fn finish(
    mut image: DynamicImage,
    width: u32,
    height: u32,
    orientation: Orientation,
    max_side: u32,
    threads: usize,
) -> Thumbnail {
    image.apply_orientation(orientation);
    let (full_width, full_height) = oriented(width, height, orientation);
    // The full image's shape, which a camera's preview can be a row off from, so a RAW and its
    // HEIF get the same size. Never larger than the picture it's made from.
    let longest = image.width().max(image.height());
    let (target_width, target_height) = fit(full_width, full_height, max_side.min(longest));
    let image = rgba_of(image, threads);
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

/// `image` as RGBA pixels. RGB, as a JPEG decodes, is copied in bands of rows on up to `threads`
/// threads, where the `image` crate would copy it on one: a full-size a6700 picture took 52 ms
/// that way, and 13 on eight threads.
fn rgba_of(image: DynamicImage, threads: usize) -> RgbaImage {
    let rgb = match image {
        DynamicImage::ImageRgb8(rgb) => rgb,
        other => return other.into_rgba8(),
    };
    let (width, height) = rgb.dimensions();
    let mut rgba = RgbaImage::new(width, height);
    let row = width as usize * 4;
    let threads = parallel::threads(rgba.len(), parallel::BYTES_PER_COPY, threads);
    let source = rgb.as_raw();
    parallel::in_parallel(&mut rgba, row, threads, |first_row, rows| {
        let from = &source[first_row * width as usize * 3..];
        for (pixel, from) in rows.chunks_exact_mut(4).zip(from.chunks_exact(3)) {
            pixel[..3].copy_from_slice(from);
            pixel[3] = u8::MAX;
        }
    });
    rgba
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

    /// The grey levels of a lossless JPEG's samples of `bits` bits, as the decoder gives them.
    fn grey_of(samples: &[u16], bits: u8) -> Vec<u8> {
        let pixels = samples
            .iter()
            .flat_map(|sample| sample.to_ne_bytes())
            .collect();
        let width = samples.len() as u32;
        to_image(pixels, width, 1, PixelFormat::L16, bits)
            .unwrap()
            .to_luma8()
            .into_raw()
    }

    #[test]
    fn reads_the_samples_of_a_lossless_jpeg_as_the_decoder_gives_them() {
        // In the machine's byte order, and as many bits as the frame header says.
        assert_eq!(grey_of(&[0, 2048, 4095], 12), [0, 128, 255]);
        assert_eq!(grey_of(&[0, 0x0100, 0x8000, 0xffff], 16), [0, 1, 128, 255]);
        // A smooth ramp stays smooth: no level comes out darker than the one before.
        let ramp: Vec<u16> = (0..=4095).step_by(7).collect();
        assert!(grey_of(&ramp, 12).windows(2).all(|pair| pair[0] <= pair[1]));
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
    fn jpeg_preview_is_an_eighth_size_decode_even_for_a_large_request() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rotated.png"); // Decode by content, not by extension.
        fs::write(&path, with_orientation(&jpeg(800, 600, BLUE), 6)).unwrap();

        let large = preview(&path, u32::MAX).unwrap().unwrap();
        assert_eq!(size(&large), (75, 100));
        assert_eq!(full_size(&large), (600, 800));
        assert!(close_to(center(&large), BLUE));
        assert_eq!(size(&preview(&path, 40).unwrap().unwrap()), (30, 40));
    }

    #[test]
    fn a_thin_jpeg_uses_its_long_side_for_fit_and_full_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("strip.jpg");
        fs::write(&path, jpeg(800, 1, RED)).unwrap();

        assert_eq!(size(&preview(&path, 800).unwrap().unwrap()), (100, 1));
        assert_eq!(size(&thumbnail(&path, 200).unwrap()), (200, 1));
        assert_eq!(size(&thumbnail(&path, u32::MAX).unwrap()), (800, 1));
    }

    #[test]
    fn lossless_jpeg_has_no_reduced_decode_but_can_be_fitted() {
        // A 16x8 grayscale lossless JPEG. Its single Huffman code (0) says a one-bit
        // difference follows. Each pair of bits 01 adds one to the predicted pixel.
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xc4, 0, 20, 0, 1];
        bytes.extend_from_slice(&[0; 15]);
        bytes.push(1);
        bytes.extend_from_slice(&[0xff, 0xc3, 0, 11, 8, 0, 8, 0, 16, 1, 1, 0x11, 0]);
        bytes.extend_from_slice(&[0xff, 0xda, 0, 8, 1, 1, 0, 1, 0, 0]);
        bytes.extend_from_slice(&[0x55; 32]);
        bytes.extend_from_slice(&[0xff, 0xd9]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lossless.jpg");
        fs::write(&path, bytes).unwrap();

        assert!(preview(&path, 256).unwrap().is_none());
        let full = thumbnail(&path, u32::MAX).unwrap();
        let fitted = thumbnail(&path, 4).unwrap();
        assert_eq!(size(&full), (16, 8));
        assert_eq!(fitted.image, imageops::thumbnail(&full.image, 4, 2));
    }

    #[test]
    fn png_has_no_quick_preview() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, png(30, 20)).unwrap();

        assert!(preview(&path, 512).unwrap().is_none());
        assert_eq!(size(&thumbnail(&path, 512).unwrap()), (30, 20));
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
    fn arw_preview_uses_the_largest_smaller_jpeg_and_the_raw_orientation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.arw");
        fs::write(
            &path,
            fake_arw_with_orientation(
                &[
                    &jpeg(90, 60, RED),
                    &jpeg(180, 120, GREEN),
                    &jpeg(360, 240, BLUE),
                ],
                Some(6),
            ),
        )
        .unwrap();

        for (side, expected) in [(4000, (120, 180)), (60, (40, 60)), (0, (1, 1))] {
            let made = preview(&path, side).unwrap().unwrap();
            assert_eq!(size(&made), expected);
            assert_eq!(full_size(&made), (240, 360));
            assert!(close_to(center(&made), GREEN));
        }
    }

    #[test]
    fn arw_preview_skips_a_letterboxed_thumbnail_without_using_the_full_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.arw");
        fs::write(
            &path,
            fake_arw_with_orientation(&[&jpeg(160, 120, RED), &jpeg(360, 240, BLUE)], None),
        )
        .unwrap();
        assert!(preview(&path, 80).unwrap().is_none());
        assert!(close_to(center(&thumbnail(&path, 80).unwrap()), BLUE));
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
    fn makes_heif_thumbnails_from_the_smallest_picture_that_covers_them() {
        let hif = crate::heif::tests::fixture();

        // The 320x212 thumbnail covers 256 pixels; 512 needs the 1616x1080 preview. Thumbnails
        // take the main picture's 3:2 shape, which the previews are a row or so off from.
        for (side, expected) in [(256, (256, 171)), (512, (512, 341)), (1616, (1616, 1077))] {
            let made = thumbnail_of("DSC00001.HIF", &hif, side).unwrap();
            assert_eq!(made.image.dimensions(), expected, "{side}");
            assert_eq!((made.full_width, made.full_height), (6192, 4128));
        }
        // Past the preview, the main picture is needed, whose tiles the fixture leaves out.
        let error = thumbnail_of("DSC00001.HIF", &hif, 2000).unwrap_err();
        assert!(format!("{error:#}").contains("DSC00001.HIF"), "{error:#}");
    }

    #[test]
    fn heif_preview_uses_the_hd_picture_without_reading_the_missing_grid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.hif");
        fs::write(&path, crate::heif::tests::fixture()).unwrap();

        let made = preview(&path, 6192).unwrap().unwrap();
        assert_eq!(size(&made), (1616, 1077));
        assert_eq!(full_size(&made), (6192, 4128));
        assert!(made.image == thumbnail(&path, 1616).unwrap().image);
        assert_eq!(size(&preview(&path, 512).unwrap().unwrap()), (512, 341));
    }

    #[test]
    fn a_preview_read_error_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.hif");
        fs::write(&path, b"\0\0\0\x10ftypheix\0\0\0\0").unwrap();

        let error = preview(&path, 400).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("broken.hif") && message.contains("no meta box"),
            "{message}"
        );
    }

    #[test]
    fn a_heif_file_without_pictures_gives_an_error() {
        let error = thumbnail_of("empty.hif", b"\0\0\0\x10ftypheix\0\0\0\0", 256).unwrap_err();

        assert!(format!("{error:#}").contains("no meta box"), "{error:#}");
    }

    #[test]
    fn fits_sizes_without_enlarging() {
        assert_eq!(fit(6192, 4128, 256), (256, 171));
        assert_eq!(fit(4128, 6192, 256), (171, 256));
        assert_eq!(fit(100, 50, 256), (100, 50));
        assert_eq!(fit(10000, 1, 256), (256, 1));
    }

    /// An RGB picture `width` by `height` whose pixels differ from each other.
    fn varied(width: u32, height: u32) -> DynamicImage {
        let mut seed = 3_u32;
        DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let [r, g, b, _] = seed.to_le_bytes();
            image::Rgb([r, g, b])
        }))
    }

    #[test]
    fn makes_rgb_rgba_as_the_image_crate_does_on_any_number_of_threads() {
        // Large enough for several threads, and small ones, odd sizes and grey among them.
        for (width, height) in [(1601, 1403), (7, 3), (0, 0)] {
            let image = varied(width, height);
            for threads in [1, 8] {
                assert_eq!(
                    rgba_of(image.clone(), threads),
                    image.to_rgba8(),
                    "{width}x{height} on {threads}"
                );
            }
        }
        let grey = DynamicImage::ImageLuma8(GrayImage::from_raw(2, 1, vec![9, 200]).unwrap());
        assert_eq!(rgba_of(grey.clone(), 8), grey.to_rgba8());
    }

    #[test]
    fn swaps_red_and_blue_in_place() {
        let mut pixels = [1, 2, 3, 4, 5, 6, 7, 8];
        swap_red_and_blue(&mut pixels);
        assert_eq!(pixels, [3, 2, 1, 4, 7, 6, 5, 8]);
        // A picture large enough for several threads comes back as it was, swapped twice.
        let picture = varied(1601, 1403).to_rgba8().into_raw();
        let mut swapped = picture.clone();
        swap_red_and_blue(&mut swapped);
        assert!(
            swapped
                .chunks_exact(4)
                .zip(picture.chunks_exact(4))
                .all(|(a, b)| a == [b[2], b[1], b[0], b[3]])
        );
        swap_red_and_blue(&mut swapped);
        assert_eq!(swapped, picture);
    }
}
