//! Putting a photo on Windows' clipboard as a picture other programs can paste.
//!
//! The picture goes on as `CF_DIB`, the bitmap Paint, browsers, chat apps and Office all read.
//! GPUI's own clipboard writes only the registered "PNG" format, which many programs don't read.
//! The DIB's 24-bit pixels have no transparency, so a pixel that isn't opaque is shown over white.
//! A picture with transparency also goes on as a PNG, which keeps it for the programs that read
//! one.

use std::fmt;
use std::path::Path;

use anyhow::{Context as _, Result, anyhow, bail};
use image::RgbaImage;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};

use crate::thumbnail::thumbnail;

#[cfg(windows)]
mod windows;

/// The length of a `BITMAPINFOHEADER`, which a DIB starts with.
const HEADER_LEN: usize = 40;

/// 72 dpi in pixels per metre, the resolution a picture without one of its own usually gets.
const PIXELS_PER_METRE: i32 = 2835;

/// A photo made ready for the clipboard, at full size and the right way up.
pub struct ClipboardPicture {
    /// The picture's width in pixels.
    pub width: u32,
    /// The picture's height in pixels.
    pub height: u32,
    /// The file's name, for errors.
    name: String,
    /// The picture as `CF_DIB` takes it, made by [`dib`].
    dib: Vec<u8>,
    /// The picture as a PNG, kept only when it has transparency, which the DIB can't hold.
    png: Option<Vec<u8>>,
}

impl fmt::Debug for ClipboardPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The pictures run to megabytes, so only their lengths are shown.
        f.debug_struct("ClipboardPicture")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("name", &self.name)
            .field("dib_len", &self.dib.len())
            .field("png_len", &self.png.as_ref().map(Vec::len))
            .finish()
    }
}

/// Decodes the photo at `path` at full size, the right way up, for the clipboard. Slow for a
/// full-size photo, so call it off the UI thread.
pub fn picture(path: &Path) -> Result<ClipboardPicture> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    thumbnail(path, u32::MAX)
        .and_then(|full| from_pixels(full.image, name.clone()))
        .with_context(|| format!("unable to copy {name}"))
}

/// Puts `picture` on the clipboard, in place of what's there. While another program has the
/// clipboard open, it tries again for about 200 ms. It copies the picture, 77 MB for a full-size
/// a6700 photo, so call it off the UI thread too. Elsewhere than on Windows it gives an error.
pub fn put(picture: &ClipboardPicture) -> Result<()> {
    #[cfg(windows)]
    let put = windows::put(&picture.dib, picture.png.as_deref());
    #[cfg(not(windows))]
    let put: Result<()> = Err(anyhow!("the clipboard only works on Windows"));
    put.with_context(|| format!("unable to copy {}", picture.name))
}

/// Makes the clipboard's pictures of `image`, which is freed once they're made.
fn from_pixels(image: RgbaImage, name: String) -> Result<ClipboardPicture> {
    let dib = dib(&image)?;
    let png = if is_opaque(&image) {
        None
    } else {
        Some(png(&image)?)
    };
    Ok(ClipboardPicture {
        width: image.width(),
        height: image.height(),
        name,
        dib,
        png,
    })
}

/// `image` as a packed DIB, as `CF_DIB` takes it: a `BITMAPINFOHEADER` for 24-bit pixels, then
/// the rows from the bottom up, each pixel as blue, green and red, and each row padded with zeros
/// to a multiple of 4 bytes. A pixel that isn't opaque is shown over white.
fn dib(image: &RgbaImage) -> Result<Vec<u8>> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        bail!("the picture is empty");
    }
    let too_large = || anyhow!("a {width}x{height} picture is too large for the clipboard");
    let row_len = (width as usize)
        .checked_mul(3)
        .and_then(|len| len.checked_next_multiple_of(4))
        .ok_or_else(too_large)?;
    let pixels_len = row_len.checked_mul(height as usize).ok_or_else(too_large)?;
    let size_image = u32::try_from(pixels_len).map_err(|_| too_large())?;
    let dib_width = i32::try_from(width).map_err(|_| too_large())?;
    let dib_height = i32::try_from(height).map_err(|_| too_large())?;

    let mut dib = Vec::with_capacity(HEADER_LEN + pixels_len);
    dib.extend_from_slice(&(HEADER_LEN as u32).to_le_bytes()); // biSize
    dib.extend_from_slice(&dib_width.to_le_bytes()); // biWidth
    dib.extend_from_slice(&dib_height.to_le_bytes()); // biHeight, positive: bottom-up rows
    dib.extend_from_slice(&1_u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&24_u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0_u32.to_le_bytes()); // biCompression, BI_RGB: uncompressed
    dib.extend_from_slice(&size_image.to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&PIXELS_PER_METRE.to_le_bytes()); // biXPelsPerMeter
    dib.extend_from_slice(&PIXELS_PER_METRE.to_le_bytes()); // biYPelsPerMeter
    dib.extend_from_slice(&0_u32.to_le_bytes()); // biClrUsed: no colour table
    dib.extend_from_slice(&0_u32.to_le_bytes()); // biClrImportant
    dib.resize(HEADER_LEN + pixels_len, 0);

    // The image's buffer can be longer than its pixels, so only its rows are taken.
    let rows = image
        .as_raw()
        .chunks_exact(width as usize * 4)
        .take(height as usize);
    for (target, source) in dib[HEADER_LEN..].chunks_exact_mut(row_len).zip(rows.rev()) {
        for (bgr, rgba) in target.chunks_exact_mut(3).zip(source.chunks_exact(4)) {
            let alpha = rgba[3];
            bgr[0] = over_white(rgba[2], alpha);
            bgr[1] = over_white(rgba[1], alpha);
            bgr[2] = over_white(rgba[0], alpha);
        }
    }
    Ok(dib)
}

/// A colour channel of a pixel with `alpha`, as it shows over white, rounded.
fn over_white(channel: u8, alpha: u8) -> u8 {
    if alpha == u8::MAX {
        return channel;
    }
    let (channel, alpha) = (u32::from(channel), u32::from(alpha));
    ((channel * alpha + 255 * (255 - alpha) + 127) / 255) as u8
}

/// Whether every pixel of `image` is opaque. Of the four formats, only a PNG can have pixels
/// that aren't: JPEG, ARW and HEIF decode opaque.
fn is_opaque(image: &RgbaImage) -> bool {
    image.pixels().all(|pixel| pixel[3] == u8::MAX)
}

/// `image` as a PNG, the right way up, keeping the transparency the DIB loses. Compressed fast,
/// as it's made while the user waits and only lives on the clipboard.
fn png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    image
        .write_with_encoder(PngEncoder::new_with_quality(
            &mut png,
            CompressionType::Fast,
            FilterType::Adaptive,
        ))
        .context("unable to make a PNG of the picture")?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use image::codecs::jpeg::JpegEncoder;
    use image::{Rgb, RgbImage, Rgba};

    use super::*;

    const RED: [u8; 3] = [220, 20, 20];
    const BLUE: [u8; 3] = [20, 20, 220];

    fn jpeg(image: &RgbImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        image
            .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 90))
            .unwrap();
        bytes
    }

    fn png_file(image: &RgbaImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        image
            .write_with_encoder(PngEncoder::new(&mut bytes))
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

    /// Writes `bytes` to `name` in a temp folder and makes a clipboard picture of it.
    fn picture_of(name: &str, bytes: &[u8]) -> Result<ClipboardPicture> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        picture(&path)
    }

    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    fn i32_at(bytes: &[u8], at: usize) -> i32 {
        i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    /// The red, green and blue the DIB holds for the pixel at `x`, `y` counted from the top.
    fn pixel(picture: &ClipboardPicture, x: u32, y: u32) -> [u8; 3] {
        let row_len = (picture.width as usize * 3).next_multiple_of(4);
        let at = HEADER_LEN + (picture.height - 1 - y) as usize * row_len + x as usize * 3;
        let bgr = &picture.dib[at..at + 3];
        [bgr[2], bgr[1], bgr[0]]
    }

    fn close_to(actual: [u8; 3], expected: [u8; 3]) -> bool {
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| actual.abs_diff(expected) <= 12)
    }

    #[test]
    fn makes_a_dib_of_bottom_up_rows_in_blue_green_red_over_white() {
        #[rustfmt::skip]
        let image = RgbaImage::from_raw(3, 2, vec![
            // Red, green and blue on top.
            255, 0, 0, 255,   0, 255, 0, 255,   0, 0, 255, 255,
            // Half-transparent red, transparent and an opaque grey-blue below.
            255, 0, 0, 128,   10, 20, 30, 0,    10, 20, 30, 255,
        ])
        .unwrap();

        let dib = dib(&image).unwrap();

        // Three pixels take 9 bytes, padded to 12.
        assert_eq!(dib.len(), HEADER_LEN + 2 * 12);
        assert_eq!(u32_at(&dib, 0), 40, "biSize");
        assert_eq!(i32_at(&dib, 4), 3, "biWidth");
        assert_eq!(i32_at(&dib, 8), 2, "biHeight, positive for bottom-up rows");
        assert_eq!(u16_at(&dib, 12), 1, "biPlanes");
        assert_eq!(u16_at(&dib, 14), 24, "biBitCount");
        assert_eq!(u32_at(&dib, 16), 0, "biCompression, BI_RGB");
        assert_eq!(u32_at(&dib, 20), 24, "biSizeImage");
        assert_eq!(i32_at(&dib, 24), 2835, "biXPelsPerMeter, 72 dpi");
        assert_eq!(i32_at(&dib, 28), 2835, "biYPelsPerMeter, 72 dpi");
        assert_eq!(u32_at(&dib, 32), 0, "biClrUsed");
        assert_eq!(u32_at(&dib, 36), 0, "biClrImportant");
        // The bottom row comes first.
        #[rustfmt::skip]
        assert_eq!(dib[HEADER_LEN..], [
            127, 127, 255,   255, 255, 255,   30, 20, 10,   0, 0, 0,
            0, 0, 255,       0, 255, 0,       255, 0, 0,    0, 0, 0,
        ]);
    }

    #[test]
    fn pads_each_row_to_a_multiple_of_four_bytes() {
        for (width, row_len) in [(1, 4), (2, 8), (3, 12), (4, 12), (5, 16), (6192, 18576)] {
            let image = RgbaImage::from_pixel(width, 3, Rgba([1, 2, 3, 255]));

            let dib = dib(&image).unwrap();

            assert_eq!(dib.len(), HEADER_LEN + row_len * 3, "{width}");
            assert_eq!(u32_at(&dib, 20) as usize, row_len * 3, "{width}");
            for row in dib[HEADER_LEN..].chunks_exact(row_len) {
                assert!(row[width as usize * 3..].iter().all(|&byte| byte == 0));
            }
        }
    }

    #[test]
    fn an_empty_picture_is_an_error() {
        assert!(dib(&RgbaImage::new(0, 0)).is_err());
        assert!(dib(&RgbaImage::new(5, 0)).is_err());
    }

    #[test]
    fn copies_a_jpeg_at_full_size() {
        let photo = jpeg(&RgbImage::from_pixel(900, 600, Rgb(RED)));

        let picture = picture_of("DSC00001.JPG", &photo).unwrap();

        assert_eq!((picture.width, picture.height), (900, 600));
        assert_eq!(
            (i32_at(&picture.dib, 4), i32_at(&picture.dib, 8)),
            (900, 600)
        );
        assert_eq!(picture.dib.len(), HEADER_LEN + 2700 * 600);
        assert!(close_to(pixel(&picture, 450, 300), RED));
        assert!(picture.png.is_none());
    }

    #[test]
    fn keeps_a_png_only_of_a_picture_with_transparency() {
        let opaque = RgbaImage::from_pixel(30, 20, Rgba([20, 20, 220, 255]));
        let mut clear = opaque.clone();
        clear.put_pixel(4, 3, Rgba([20, 20, 220, 100]));

        let picture = picture_of("opaque.png", &png_file(&opaque)).unwrap();
        assert_eq!((picture.width, picture.height), (30, 20));
        assert!(picture.png.is_none());

        let picture = picture_of("clear.png", &png_file(&clear)).unwrap();
        assert_eq!((picture.width, picture.height), (30, 20));
        assert_eq!(pixel(&picture, 4, 3), [163, 163, 241]);
        assert_eq!(pixel(&picture, 5, 3), [20, 20, 220]);
        let kept = image::load_from_memory(picture.png.as_deref().unwrap()).unwrap();
        assert_eq!(kept.into_rgba8().into_raw(), clear.into_raw());
    }

    #[test]
    fn turns_a_jpeg_the_right_way_up() {
        // Red on the left and blue on the right. Orientation 6 turns it a quarter turn clockwise
        // to show it, which puts red on top.
        let stored = RgbImage::from_fn(40, 20, |x, _| Rgb(if x < 20 { RED } else { BLUE }));
        let photo = with_orientation(&jpeg(&stored), 6);

        let picture = picture_of("portrait.jpg", &photo).unwrap();

        assert_eq!((picture.width, picture.height), (20, 40));
        assert!(close_to(pixel(&picture, 10, 5), RED));
        assert!(close_to(pixel(&picture, 10, 35), BLUE));
    }

    #[test]
    fn an_error_names_the_file() {
        let error = picture_of("DSC00001.ARW", b"not a photo").unwrap_err();

        let message = format!("{error:#}");
        assert!(
            message.starts_with("unable to copy DSC00001.ARW: "),
            "{message}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn elsewhere_there_is_no_clipboard() {
        let image = RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 255]));
        let picture = from_pixels(image, "DSC00001.JPG".to_owned()).unwrap();

        let error = put(&picture).unwrap_err();

        assert_eq!(
            format!("{error:#}"),
            "unable to copy DSC00001.JPG: the clipboard only works on Windows"
        );
    }
}
