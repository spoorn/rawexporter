//! What the Details columns show about an image besides its file: its size in pixels, the right
//! way up, and when it was taken. Only headers and metadata are read, never the pixels, so it's
//! quick even for a folder of RAW files.

use std::io::{BufRead, Read, Seek};
use std::path::Path;

use anyhow::{Context as _, Result, anyhow};
use exif::{Exif, In, Reader, Tag, Value};
use image::ImageDecoder as _;
use image::codecs::png::PngDecoder;

use crate::format::{ImageFormat, open_image};
use crate::{arw, heif};

/// An image's size and when it was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    /// The width, the right way up.
    pub width: u32,
    /// The height, the right way up.
    pub height: u32,
    /// When the photo was taken, if its metadata says.
    pub taken: Option<DateTaken>,
}

/// When a photo was taken, by the camera's clock: EXIF `DateTimeOriginal`. It names no time zone,
/// so it reads as the camera's local time. The order of the fields makes the order of dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTaken {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl DateTaken {
    /// Reads EXIF's `YYYY:MM:DD HH:MM:SS`. A date left unset, written as zeros or spaces, or one
    /// that can't be, gives `None`.
    pub(crate) fn from_exif(text: &[u8]) -> Option<Self> {
        let text = text.get(..19)?;
        let separators = [(4, b':'), (7, b':'), (10, b' '), (13, b':'), (16, b':')];
        if separators
            .iter()
            .any(|&(at, separator)| text[at] != separator)
        {
            return None;
        }
        let number = |from: usize, to: usize| -> Option<u16> {
            let digits = &text[from..to];
            digits.iter().all(u8::is_ascii_digit).then(|| {
                digits
                    .iter()
                    .fold(0, |value, digit| value * 10 + u16::from(digit - b'0'))
            })
        };
        let small = |from, to| number(from, to).and_then(|value| u8::try_from(value).ok());
        let date = Self {
            year: number(0, 4)?,
            month: small(5, 7)?,
            day: small(8, 10)?,
            hour: small(11, 13)?,
            minute: small(14, 16)?,
            second: small(17, 19)?,
        };
        let valid = date.year > 0
            && (1..=12).contains(&date.month)
            && (1..=31).contains(&date.day)
            && date.hour < 24
            && date.minute < 60
            && date.second < 60;
        valid.then_some(date)
    }
}

/// Reads the size of the image at `path` and when it was taken. The format comes from the file's
/// first bytes. Damaged files give an error.
pub fn image_info(path: &Path) -> Result<ImageInfo> {
    read(path).with_context(|| format!("unable to read the details of {}", path.display()))
}

fn read(path: &Path) -> Result<ImageInfo> {
    let (format, mut reader) = open_image(path)?;
    match format {
        ImageFormat::Jpeg => Ok(jpeg_headers(reader)?.info()),
        ImageFormat::Png => Ok(png_headers(reader)?.info()),
        ImageFormat::Arw => {
            let contents = arw::read_arw(&mut reader)?;
            let full = contents
                .largest()
                .ok_or_else(|| anyhow!("no embedded JPEG"))?;
            let (width, height) = turned(full.width, full.height, contents.orientation);
            Ok(ImageInfo {
                width,
                height,
                taken: contents.taken,
            })
        }
        ImageFormat::Heif => {
            let file = heif::read_heif(&mut reader)?;
            // HEIF turns its pictures by their own properties; EXIF orientation doesn't apply.
            let (width, height) = file.primary()?.shown_size();
            let taken = file
                .exif(&mut reader)
                .and_then(|tiff| exif_fields(tiff).taken);
            Ok(ImageInfo {
                width,
                height,
                taken,
            })
        }
    }
}

/// What a JPEG's or a PNG's headers say: its size as stored, before EXIF turns it, and its EXIF.
pub(crate) struct Headers {
    pub width: u32,
    pub height: u32,
    /// EXIF data, a TIFF structure.
    pub exif: Option<Vec<u8>>,
}

impl Headers {
    /// The size turned the right way up by the EXIF orientation, and the date taken.
    fn info(self) -> ImageInfo {
        let fields = self.exif.map(exif_fields).unwrap_or_default();
        let (width, height) = turned(self.width, self.height, fields.orientation.unwrap_or(1));
        ImageInfo {
            width,
            height,
            taken: fields.taken,
        }
    }
}

/// Reads a JPEG's headers, up to its frame header, including its EXIF.
pub(crate) fn jpeg_headers<R: Read>(reader: R) -> Result<Headers> {
    let mut decoder = jpeg_decoder::Decoder::new(reader);
    decoder.read_info()?;
    let info = decoder
        .info()
        .ok_or_else(|| anyhow!("missing JPEG frame header"))?;
    Ok(Headers {
        width: u32::from(info.width),
        height: u32::from(info.height),
        exif: decoder.exif_data().map(<[u8]>::to_vec),
    })
}

/// Reads a PNG's header, and its EXIF chunk, which most PNGs don't have.
pub(crate) fn png_headers<R: BufRead + Seek>(reader: R) -> Result<Headers> {
    let mut decoder = PngDecoder::new(reader)?;
    let (width, height) = decoder.dimensions();
    Ok(Headers {
        width,
        height,
        exif: decoder.exif_metadata()?,
    })
}

/// Parses EXIF data, a TIFF structure. Damaged data gives what could be read, and data that
/// can't be read at all gives `None`.
pub(crate) fn parse_exif(tiff: Vec<u8>) -> Option<Exif> {
    Reader::new()
        .continue_on_error(true)
        .read_raw(tiff)
        .or_else(|error| error.distill_partial_result(|_| {}))
        .ok()
}

/// What the Details columns use from EXIF.
#[derive(Debug, Default)]
struct ExifFields {
    orientation: Option<u16>,
    taken: Option<DateTaken>,
}

/// Reads the orientation and the date taken from EXIF data, a TIFF structure. Damaged data
/// gives what could be read.
fn exif_fields(tiff: Vec<u8>) -> ExifFields {
    let Some(exif) = parse_exif(tiff) else {
        return ExifFields::default();
    };
    let orientation = exif
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|field| field.value.get_uint(0))
        .and_then(|value| u16::try_from(value).ok());
    let taken = [Tag::DateTimeOriginal, Tag::DateTimeDigitized]
        .into_iter()
        .find_map(|tag| match &exif.get_field(tag, In::PRIMARY)?.value {
            Value::Ascii(values) => DateTaken::from_exif(values.first()?),
            _ => None,
        });
    ExifFields { orientation, taken }
}

/// A width and height turned by an EXIF orientation: 5 to 8 turn the picture a quarter.
fn turned(width: u32, height: u32, orientation: u16) -> (u32, u32) {
    if (5..=8).contains(&orientation) {
        (height, width)
    } else {
        (width, height)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::io::Cursor;

    use exif::Field;
    use exif::experimental::Writer;
    use image::codecs::jpeg::JpegEncoder;
    use image::{ExtendedColorType, ImageEncoder as _, RgbImage};

    use super::*;

    const TAKEN: DateTaken = DateTaken {
        year: 2026,
        month: 8,
        day: 2,
        hour: 16,
        minute: 10,
        second: 52,
    };

    /// EXIF data with an orientation and a date taken.
    pub(crate) fn exif(orientation: u16, taken: &[u8]) -> Vec<u8> {
        let fields = [
            Field {
                tag: Tag::Orientation,
                ifd_num: In::PRIMARY,
                value: Value::Short(vec![orientation]),
            },
            Field {
                tag: Tag::DateTimeOriginal,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![taken.to_vec()]),
            },
        ];
        let mut writer = Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut tiff = Cursor::new(Vec::new());
        writer.write(&mut tiff, false).unwrap();
        tiff.into_inner()
    }

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        let mut jpeg = Vec::new();
        JpegEncoder::new(&mut jpeg)
            .write_image(
                RgbImage::new(width, height).as_raw(),
                width,
                height,
                ExtendedColorType::Rgb8,
            )
            .unwrap();
        jpeg
    }

    fn info_of(name: &str, bytes: &[u8]) -> Result<ImageInfo> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        image_info(&path)
    }

    #[test]
    fn reads_exif_dates() {
        assert_eq!(DateTaken::from_exif(b"2026:08:02 16:10:52"), Some(TAKEN));
        assert_eq!(DateTaken::from_exif(b"2026:08:02 16:10:52\0"), Some(TAKEN));
        for unset in [
            &b"0000:00:00 00:00:00"[..],
            b"                   ",
            b"2026:13:02 16:10:52",
            b"2026:08:02 24:10:52",
            b"2026-08-02 16:10:52",
            b"2026:08:0+ 16:10:52",
            b"2026:08:02",
        ] {
            assert_eq!(DateTaken::from_exif(unset), None, "{unset:?}");
        }
        // Dates order as they happened.
        let earlier = DateTaken { hour: 9, ..TAKEN };
        assert!(earlier < TAKEN);
    }

    #[test]
    fn reads_a_jpegs_size_and_date_turned_by_its_orientation() {
        let photo =
            crate::jpeg::inject_exif(&jpeg(60, 40), &exif(6, b"2026:08:02 16:10:52")).unwrap();

        let info = info_of("portrait.jpg", &photo).unwrap();

        assert_eq!(
            info,
            ImageInfo {
                width: 40,
                height: 60,
                taken: Some(TAKEN)
            }
        );
    }

    #[test]
    fn a_jpeg_without_exif_has_no_date() {
        let info = info_of("plain.jpg", &jpeg(60, 40)).unwrap();

        assert_eq!(
            info,
            ImageInfo {
                width: 60,
                height: 40,
                taken: None
            }
        );
    }

    #[test]
    fn reads_a_pngs_size() {
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[0; 3 * 5 * 2], 5, 2, ExtendedColorType::Rgb8)
            .unwrap();

        let info = info_of("icon.png", &png).unwrap();

        assert_eq!(
            info,
            ImageInfo {
                width: 5,
                height: 2,
                taken: None
            }
        );
    }

    #[test]
    fn reads_an_a6700_arw() {
        let arw = fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/a6700.arw"
        ))
        .unwrap();

        let info = info_of("DSC00273.ARW", &arw).unwrap();

        // The fixture ends before the full-size JPEG, so the preview is the largest picture.
        assert_eq!(
            info,
            ImageInfo {
                width: 1616,
                height: 1080,
                taken: Some(TAKEN)
            }
        );
    }

    #[test]
    fn reads_an_a6700_hif_and_its_exif_item() {
        let mut hif = crate::heif::tests::fixture();
        // The fixture's Exif item, at 61440, is zeroed. Write one there: an offset of 0, then TIFF.
        let tiff = exif(1, b"2026:08:02 16:10:52");
        assert!(
            hif[61440..61440 + 4 + tiff.len()]
                .iter()
                .all(|&byte| byte == 0)
        );

        let without_exif = info_of("DSC00273.HIF", &hif).unwrap();
        hif[61444..61444 + tiff.len()].copy_from_slice(&tiff);
        let with_exif = info_of("DSC00273.HIF", &hif).unwrap();

        assert_eq!(
            without_exif,
            ImageInfo {
                width: 6192,
                height: 4128,
                taken: None
            }
        );
        assert_eq!(with_exif.taken, Some(TAKEN));
    }

    #[test]
    fn damaged_files_give_errors() {
        let photo = jpeg(60, 40);
        let arw = fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/a6700.arw"
        ))
        .unwrap();
        for (name, bytes) in [
            ("empty.jpg", &[][..]),
            ("noise.jpg", b"not an image at all"),
            ("headers-cut.jpg", &photo[..12]),
            ("header-only.arw", &arw[..16]),
            ("box-only.hif", b"\0\0\0\x10ftypheix\0\0\0\0"),
        ] {
            let error = info_of(name, bytes).unwrap_err();
            assert!(format!("{error:#}").contains(name), "{name}: {error:#}");
        }
        // Every cut of the ARW's directories, which must not panic.
        for cut in (0..44_000).step_by(97) {
            let _ = info_of("cut.arw", &arw[..cut]);
        }
    }
}
