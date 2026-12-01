//! Photo Details: what a photo's file and metadata say about it, for the dialog that shows them.
//!
//! The metadata is the photo's EXIF, read from where its format keeps it: a JPEG's APP1 segment,
//! a PNG's eXIf chunk, a HEIF file's Exif item, or an ARW's own TIFF directories. Its fields come
//! out as labelled lines, written the way cameras show them, such as `1/250 s` and `f/2.8`.

use std::io::{BufRead, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;
use std::time::SystemTime;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use exif::{Exif, In, Tag, Value};

use crate::format::{ImageFormat, open_image};
use crate::heif;
use crate::info::{self, ImageInfo};

/// At most this much of a TIFF-based file, such as an ARW, is read for its EXIF, and none of it
/// from further in. An a6700's directories and their values, its 38 KB MakerNote among them,
/// end 44 KB in.
const MAX_TIFF_EXIF_BYTES: u64 = 4 * 1024 * 1024;
/// The tags in a TIFF file's first directory that point at its EXIF and GPS directories.
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_GPS_IFD: u16 = 0x8825;
/// TIFF's types for a 32-bit number and for a directory's offset. Some files give the pointer
/// to the EXIF directory the second.
const TYPE_LONG: u16 = 4;
const TYPE_IFD: u16 = 13;
/// Exposures shorter than this show as fractions of a second, as cameras show 1/3 s and then
/// 0.4 s.
const LONGEST_FRACTION: f64 = 0.35;
const MINUS: char = '\u{2212}';

/// What's known about a photo.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoDetails {
    pub format: ImageFormat,
    /// The file's size in bytes.
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
    /// The file is read-only, as a photo protected in the camera is.
    pub read_only: bool,
    /// Its size the right way up and when it was taken, if they could be read.
    pub info: Option<ImageInfo>,
    /// What its metadata says, as labelled lines in the order they're shown, such as
    /// `("Camera", "SONY ILCE-6700")` or `("Shutter speed", "1/250 s")`.
    pub exif: Vec<(&'static str, String)>,
}

/// Reads the details of the photo at `path`. Only the file's headers and metadata are read,
/// never its pixels. The format comes from the file's first bytes. A photo without EXIF has no
/// lines of it, and one whose headers can't be read gives an error.
pub fn photo_details(path: &Path) -> Result<PhotoDetails> {
    read(path).with_context(|| format!("unable to read the details of {}", path.display()))
}

fn read(path: &Path) -> Result<PhotoDetails> {
    let (format, mut reader) = open_image(path)?;
    let file = reader.get_ref().metadata()?;
    let exif = exif_data(format, &mut reader)?
        .and_then(info::parse_exif)
        .map(|exif| lines(&exif))
        .unwrap_or_default();
    Ok(PhotoDetails {
        format,
        size: file.len(),
        modified: file.modified().ok(),
        created: file.created().ok(),
        read_only: file.permissions().readonly(),
        info: info::image_info(path).ok(),
        exif,
    })
}

/// A photo's EXIF data, a TIFF structure, from where its format keeps it. A photo without any
/// gives `None`, and one whose headers can't be read gives an error.
pub(crate) fn exif_data<R: BufRead + Seek>(
    format: ImageFormat,
    reader: &mut R,
) -> Result<Option<Vec<u8>>> {
    Ok(match format {
        ImageFormat::Jpeg => info::jpeg_headers(reader)?.exif,
        ImageFormat::Png => info::png_headers(reader)?.exif,
        ImageFormat::Heif => heif::read_heif(reader)?.exif(reader),
        ImageFormat::Arw => Some(tiff_exif(reader)?),
    })
}

/// Reads the EXIF of a TIFF-based file, such as an ARW: its first directory, the EXIF and GPS
/// directories that one points at, and the values they hold. Each part is copied to where it is
/// in the file, with zeros between, so kamadak-exif reads the copy as it would the whole file,
/// while the pictures are never read: an a6700's EXIF is 44 KB of its 30 MB. A first directory
/// that can't be read gives an error; any other part that can't be read is left out.
fn tiff_exif<R: Read + Seek>(reader: &mut R) -> Result<Vec<u8>> {
    let len = reader.seek(SeekFrom::End(0))?;
    let mut tiff = TiffCopy {
        reader,
        len,
        read: 0,
        little_endian: true,
        bytes: Vec::new(),
    };
    tiff.copy(0, 8)?;
    tiff.little_endian = match &tiff.bytes[..4] {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => bail!("not a TIFF file"),
    };
    let first = tiff.u32_at(4);
    ensure!(first != 0, "the TIFF file has no directories");
    for offset in tiff.copy_directory(u64::from(first))? {
        // A damaged EXIF or GPS directory leaves out only what it holds.
        let _ = tiff.copy_directory(offset);
    }
    Ok(tiff.bytes)
}

/// Parts of a TIFF file, each copied to where it is in the file, with zeros between them.
struct TiffCopy<'a, R> {
    reader: &'a mut R,
    /// The file's length.
    len: u64,
    /// How many bytes have been read.
    read: u64,
    little_endian: bool,
    bytes: Vec<u8>,
}

impl<R: Read + Seek> TiffCopy<'_, R> {
    /// Copies the `count` bytes at `offset`, and says where they are in the copy.
    fn copy(&mut self, offset: u64, count: u64) -> Result<Range<usize>> {
        let end = offset
            .checked_add(count)
            .filter(|&end| end <= self.len)
            .ok_or_else(|| anyhow!("truncated TIFF data at offset {offset}"))?;
        ensure!(
            end <= MAX_TIFF_EXIF_BYTES && self.read + count <= MAX_TIFF_EXIF_BYTES,
            "too much TIFF data to read at offset {offset}"
        );
        let range = usize::try_from(offset)?..usize::try_from(end)?;
        if self.bytes.len() < range.end {
            self.bytes.resize(range.end, 0);
        }
        self.reader.seek(SeekFrom::Start(offset))?;
        self.reader.read_exact(&mut self.bytes[range.clone()])?;
        self.read += count;
        Ok(range)
    }

    /// The 16-bit number copied at `at`.
    fn u16_at(&self, at: usize) -> u16 {
        let bytes = [self.bytes[at], self.bytes[at + 1]];
        if self.little_endian {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }
    }

    /// The 32-bit number copied at `at`.
    fn u32_at(&self, at: usize) -> u32 {
        let bytes = [
            self.bytes[at],
            self.bytes[at + 1],
            self.bytes[at + 2],
            self.bytes[at + 3],
        ];
        if self.little_endian {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    }

    /// Copies the directory at `offset`, with the next directory's offset after it, and each
    /// value too long to sit in its entry. Says where the EXIF and GPS directories are, if this
    /// one points at them.
    fn copy_directory(&mut self, offset: u64) -> Result<Vec<u64>> {
        let count = self.copy(offset, 2)?;
        let count = u64::from(self.u16_at(count.start));
        let directory = self.copy(offset + 2, count * 12 + 4)?;
        let mut pointers = Vec::new();
        for entry in (directory.start..directory.end - 4).step_by(12) {
            let kind = self.u16_at(entry + 2);
            let values = u64::from(self.u32_at(entry + 4));
            let value = u64::from(self.u32_at(entry + 8));
            let size = type_size(kind) * values;
            if size > 4 {
                // A value that can't be read is left out, and kamadak-exif skips its field.
                let _ = self.copy(value, size);
            } else if matches!(self.u16_at(entry), TAG_EXIF_IFD | TAG_GPS_IFD)
                && matches!(kind, TYPE_LONG | TYPE_IFD)
                && values == 1
            {
                pointers.push(value);
                // kamadak-exif follows a pointer only when it's typed as a number.
                let long = if self.little_endian {
                    TYPE_LONG.to_le_bytes()
                } else {
                    TYPE_LONG.to_be_bytes()
                };
                self.bytes[entry + 2..entry + 4].copy_from_slice(&long);
            }
        }
        Ok(pointers)
    }
}

/// The bytes one value of a TIFF type takes, or 0 for a type TIFF doesn't define.
fn type_size(kind: u16) -> u64 {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | TYPE_IFD => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

/// The lines of the dialog that come from EXIF, in the order they're shown. Each is left out
/// when the photo doesn't have it.
fn lines(exif: &Exif) -> Vec<(&'static str, String)> {
    let value = |tag| exif.get_field(tag, In::PRIMARY).map(|field| &field.value);
    let text = |tag| value(tag).and_then(text_in);
    let number = |tag| value(tag).and_then(|value| number_in(value, 0));
    let whole = |tag| value(tag).and_then(|value| value.get_uint(0));

    // ShutterSpeedValue is in APEX, a power of two: 8 is 1/256 s.
    let exposure = number(Tag::ExposureTime)
        .and_then(shutter_speed)
        .or_else(|| number(Tag::ShutterSpeedValue).and_then(|apex| shutter_speed((-apex).exp2())));
    let speed = iso(
        whole(Tag::PhotographicSensitivity),
        whole(Tag::RecommendedExposureIndex),
        whole(Tag::ISOSpeed),
    );
    let latitude = value(Tag::GPSLatitude)
        .zip(text(Tag::GPSLatitudeRef))
        .and_then(|(dms, reference)| coordinate(dms, &reference, 'N', 'S'));
    let longitude = value(Tag::GPSLongitude)
        .zip(text(Tag::GPSLongitudeRef))
        .and_then(|(dms, reference)| coordinate(dms, &reference, 'E', 'W'));
    let place = latitude
        .zip(longitude)
        .and_then(|(latitude, longitude)| location(latitude, longitude));
    // An altitude without a place, as when a camera leaves the place unset, is left out too.
    let altitude = number(Tag::GPSAltitude)
        .filter(|_| place.is_some())
        .map(|metres| {
            // 1 is below sea level, and so is 3, which EXIF 3.0 added.
            let below = whole(Tag::GPSAltitudeRef).is_some_and(|reference| reference % 2 == 1);
            format!("{} m", decimal(if below { -metres } else { metres }))
        });
    let word =
        |tag, words: fn(u32) -> Option<&'static str>| whole(tag).and_then(words).map(str::to_owned);

    [
        ("Camera", camera(text(Tag::Make), text(Tag::Model))),
        ("Lens", lens(text(Tag::LensMake), text(Tag::LensModel))),
        ("Shutter speed", exposure),
        ("Aperture", number(Tag::FNumber).and_then(aperture)),
        ("ISO", speed),
        (
            "Focal length",
            number(Tag::FocalLength)
                .and_then(|mm| focal_length(mm, whole(Tag::FocalLengthIn35mmFilm))),
        ),
        (
            "Exposure compensation",
            number(Tag::ExposureBiasValue).map(exposure_compensation),
        ),
        (
            "Exposure program",
            word(Tag::ExposureProgram, exposure_program),
        ),
        ("Metering mode", word(Tag::MeteringMode, metering_mode)),
        (
            "Flash",
            whole(Tag::Flash).map(|flash| fired(flash).to_owned()),
        ),
        ("White balance", word(Tag::WhiteBalance, white_balance)),
        (
            "Time zone",
            text(Tag::OffsetTimeOriginal).and_then(|offset| time_zone(&offset)),
        ),
        ("Location", place),
        ("Altitude", altitude),
        ("Software", text(Tag::Software)),
        ("Artist", text(Tag::Artist)),
        ("Copyright", text(Tag::Copyright)),
    ]
    .into_iter()
    .filter_map(|(label, line)| Some((label, line?)))
    .collect()
}

/// A text field's text, without the NULs and spaces cameras pad it with. A field can hold more
/// than one text, as a copyright of the photographer's and then the editor's does: they come one
/// after the other, between semicolons. Empty text, and dashes alone, the placeholder Sony writes
/// for a lens it can't name, give `None`.
fn text_in(value: &Value) -> Option<String> {
    let Value::Ascii(texts) = value else {
        return None;
    };
    let texts: Vec<String> = texts
        .iter()
        .map(|text| {
            String::from_utf8_lossy(text)
                .trim_matches(|c: char| c == '\0' || c.is_whitespace())
                .to_owned()
        })
        .filter(|text| !text.is_empty() && !text.chars().all(|c| c == '-'))
        .collect();
    (!texts.is_empty()).then(|| texts.join("; "))
}

/// The number at `index` in a field's value, whatever its numeric type. A fraction over zero
/// gives `None`.
fn number_in(value: &Value, index: usize) -> Option<f64> {
    let number = match value {
        Value::Byte(values) => f64::from(*values.get(index)?),
        Value::Short(values) => f64::from(*values.get(index)?),
        Value::Long(values) => f64::from(*values.get(index)?),
        Value::SByte(values) => f64::from(*values.get(index)?),
        Value::SShort(values) => f64::from(*values.get(index)?),
        Value::SLong(values) => f64::from(*values.get(index)?),
        Value::Rational(values) => values.get(index)?.to_f64(),
        Value::SRational(values) => values.get(index)?.to_f64(),
        Value::Float(values) => f64::from(*values.get(index)?),
        Value::Double(values) => *values.get(index)?,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

/// A number to one decimal place, without a trailing `.0` and with a real minus sign: `2.8`,
/// `11`, `−0.7`. Anything that rounds to zero is `0`.
fn decimal(number: f64) -> String {
    let tenths = (number * 10.0).round();
    if tenths == 0.0 {
        return "0".to_owned();
    }
    let digits = format!("{:.1}", tenths.abs() / 10.0);
    let digits = digits.strip_suffix(".0").unwrap_or(&digits);
    if tenths < 0.0 {
        format!("{MINUS}{digits}")
    } else {
        digits.to_owned()
    }
}

/// The camera: its make and model, or the model alone when it starts with the maker's name, as
/// `Canon EOS R5` does.
fn camera(make: Option<String>, model: Option<String>) -> Option<String> {
    match (make, model) {
        (Some(make), Some(model)) if !starts_with_word(&model, maker(&make)) => {
            Some(format!("{make} {model}"))
        }
        (_, Some(model)) => Some(model),
        (make, None) => make,
    }
}

/// The lens: its model, after its make unless the model has the maker's name in it already.
fn lens(make: Option<String>, model: Option<String>) -> Option<String> {
    let model = model?;
    Some(match make {
        Some(make) if !model.to_lowercase().contains(&maker(&make).to_lowercase()) => {
            format!("{make} {model}")
        }
        _ => model,
    })
}

/// The maker's name in a make: its first word, such as `NIKON` in `NIKON CORPORATION`.
fn maker(make: &str) -> &str {
    make.split_whitespace().next().unwrap_or(make)
}

/// Whether `text` starts with `word`, ignoring case, followed by a space or nothing.
fn starts_with_word(text: &str, word: &str) -> bool {
    text.split_at_checked(word.len())
        .is_some_and(|(start, rest)| {
            start.eq_ignore_ascii_case(word) && rest.chars().next().is_none_or(char::is_whitespace)
        })
}

/// An exposure time as cameras show it: a fraction of a second up to 1/3 s, such as `1/250 s`,
/// then seconds, such as `0.4 s`, `2.5 s` or `30 s`.
fn shutter_speed(seconds: f64) -> Option<String> {
    if !(1e-6..=1e6).contains(&seconds) {
        return None;
    }
    Some(if seconds < LONGEST_FRACTION {
        format!("1/{} s", (1.0 / seconds).round())
    } else {
        format!("{} s", decimal(seconds))
    })
}

/// An f-number, such as `f/2.8` or `f/11`.
fn aperture(f_number: f64) -> Option<String> {
    (f_number > 0.0).then(|| format!("f/{}", decimal(f_number)))
}

/// The ISO speed. `PhotographicSensitivity` has 16 bits, so past ISO 65535 it stays at 65535,
/// and the 32-bit `RecommendedExposureIndex` or `ISOSpeed` has the speed. They stand in when
/// it's missing too.
fn iso(
    sensitivity: Option<u32>,
    exposure_index: Option<u32>,
    iso_speed: Option<u32>,
) -> Option<String> {
    let set = |speed: &u32| *speed > 0;
    let speed = sensitivity
        .filter(|&sensitivity| set(&sensitivity) && sensitivity != u32::from(u16::MAX))
        .or(exposure_index.filter(set))
        .or(iso_speed.filter(set))
        .or(sensitivity.filter(set))?;
    Some(format!("ISO {speed}"))
}

/// A focal length, and the 35 mm film one when that's a millimetre or more away from it, as an
/// APS-C camera's is: `18 mm (27 mm in 35 mm terms)`.
fn focal_length(mm: f64, in_35mm_film: Option<u32>) -> Option<String> {
    if mm <= 0.0 {
        return None;
    }
    let focal_length = format!("{} mm", decimal(mm));
    Some(
        match in_35mm_film.filter(|&film| film > 0 && (f64::from(film) - mm).abs() >= 1.0) {
            Some(film) => format!("{focal_length} ({film} mm in 35 mm terms)"),
            None => focal_length,
        },
    )
}

/// An exposure compensation to a tenth of a stop, with its sign: `+0.3 EV`, `0 EV` or
/// `−0.7 EV`.
fn exposure_compensation(ev: f64) -> String {
    let plus = if (ev * 10.0).round() > 0.0 { "+" } else { "" };
    format!("{plus}{} EV", decimal(ev))
}

/// How the exposure was set. 0 is EXIF's "not defined".
fn exposure_program(program: u32) -> Option<&'static str> {
    Some(match program {
        1 => "Manual",
        2 => "Program",
        3 => "Aperture priority",
        4 => "Shutter priority",
        5 => "Creative",
        6 => "Action",
        7 => "Portrait",
        8 => "Landscape",
        _ => return None,
    })
}

/// How the light was metered. 0 is EXIF's "unknown".
fn metering_mode(mode: u32) -> Option<&'static str> {
    Some(match mode {
        1 => "Average",
        2 => "Center-weighted average",
        3 => "Spot",
        4 => "Multi-spot",
        5 => "Multi-segment",
        6 => "Partial",
        255 => "Other",
        _ => return None,
    })
}

/// Whether the flash fired: the lowest bit of EXIF's `Flash`.
fn fired(flash: u32) -> &'static str {
    if flash & 1 == 1 {
        "Fired"
    } else {
        "Didn't fire"
    }
}

/// Whether the white balance was set by the camera or by hand.
fn white_balance(mode: u32) -> Option<&'static str> {
    match mode {
        0 => Some("Auto"),
        1 => Some("Manual"),
        _ => None,
    }
}

/// A time zone offset as EXIF writes it, `+01:00` or `-08:00`, with a real minus sign. Blanks,
/// EXIF's way of leaving it unset, or anything else give `None`.
fn time_zone(offset: &str) -> Option<String> {
    let bytes = offset.as_bytes();
    let well_formed = bytes.len() == 6
        && matches!(bytes[0], b'+' | b'-')
        && bytes[3] == b':'
        && [1, 2, 4, 5].iter().all(|&at| bytes[at].is_ascii_digit());
    well_formed.then(|| offset.replacen('-', &MINUS.to_string(), 1))
}

/// A GPS latitude or longitude in degrees, from its degrees, minutes and seconds, negative when
/// its reference is the `negative` hemisphere's letter: south or west. Any other reference
/// gives `None`.
fn coordinate(dms: &Value, reference: &str, positive: char, negative: char) -> Option<f64> {
    let part = |index| number_in(dms, index);
    let degrees = part(0)? + part(1).unwrap_or(0.0) / 60.0 + part(2).unwrap_or(0.0) / 3600.0;
    let mut letters = reference.chars().map(|letter| letter.to_ascii_uppercase());
    match (letters.next(), letters.next()) {
        (Some(letter), None) if letter == positive => Some(degrees),
        (Some(letter), None) if letter == negative => Some(-degrees),
        _ => None,
    }
}

/// Where a photo was taken, to five decimal places, about a metre: `47.60620° N, 122.33210° W`.
/// 0, 0 is how a camera leaves it unset.
fn location(latitude: f64, longitude: f64) -> Option<String> {
    let valid = latitude.abs() <= 90.0
        && longitude.abs() <= 180.0
        && !(latitude == 0.0 && longitude == 0.0);
    valid.then(|| {
        let north_south = if latitude < 0.0 { 'S' } else { 'N' };
        let east_west = if longitude < 0.0 { 'W' } else { 'E' };
        format!(
            "{:.5}° {north_south}, {:.5}° {east_west}",
            latitude.abs(),
            longitude.abs()
        )
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;

    use exif::experimental::Writer;
    use exif::{Field, Rational, SRational};
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder as _};

    use super::*;
    use crate::arw::tests::{fake_arw, fake_jpeg};

    fn field(tag: Tag, value: Value) -> Field {
        Field {
            tag,
            ifd_num: In::PRIMARY,
            value,
        }
    }

    fn text(text: &str) -> Value {
        Value::Ascii(vec![text.as_bytes().to_vec()])
    }

    fn fraction(num: u32, denom: u32) -> Value {
        Value::Rational(vec![Rational { num, denom }])
    }

    fn signed(num: i32, denom: i32) -> Value {
        Value::SRational(vec![SRational { num, denom }])
    }

    fn short(value: u16) -> Value {
        Value::Short(vec![value])
    }

    /// Degrees, minutes and hundredths of seconds, as a GPS position holds them.
    fn dms(degrees: u32, minutes: u32, hundredths: u32) -> Value {
        Value::Rational(vec![
            (degrees, 1).into(),
            (minutes, 1).into(),
            (hundredths, 100).into(),
        ])
    }

    /// EXIF data holding `fields`, little-endian as Sony writes it.
    fn tiff(fields: &[Field]) -> Vec<u8> {
        let mut writer = Writer::new();
        for field in fields {
            writer.push_field(field);
        }
        let mut tiff = Cursor::new(Vec::new());
        writer.write(&mut tiff, true).unwrap();
        tiff.into_inner()
    }

    /// The EXIF of a shot with every line the dialog shows, a GPS position among them.
    fn shot() -> Vec<Field> {
        vec![
            field(Tag::Make, text("SONY")),
            // Padded, as cameras pad text.
            field(Tag::Model, text("ILCE-6700\0\0  ")),
            field(Tag::LensMake, text("SIGMA")),
            field(
                Tag::LensModel,
                text("18-50mm F2.8 DC DN | Contemporary 021"),
            ),
            field(Tag::ExposureTime, fraction(1, 250)),
            field(Tag::FNumber, fraction(56, 10)),
            // Past ISO 65535, the 16-bit field stays at 65535.
            field(Tag::PhotographicSensitivity, short(65535)),
            field(Tag::RecommendedExposureIndex, Value::Long(vec![102_400])),
            field(Tag::FocalLength, fraction(350, 10)),
            field(Tag::FocalLengthIn35mmFilm, short(52)),
            field(Tag::ExposureBiasValue, signed(-7, 10)),
            field(Tag::ExposureProgram, short(3)),
            field(Tag::MeteringMode, short(2)),
            // Fired, as the camera made it.
            field(Tag::Flash, short(9)),
            field(Tag::WhiteBalance, short(1)),
            field(Tag::OffsetTimeOriginal, text("-08:00")),
            field(Tag::GPSLatitudeRef, text("N")),
            field(Tag::GPSLatitude, dms(47, 36, 2232)),
            field(Tag::GPSLongitudeRef, text("W")),
            field(Tag::GPSLongitude, dms(122, 19, 5556)),
            field(Tag::GPSAltitudeRef, Value::Byte(vec![0])),
            field(Tag::GPSAltitude, fraction(1205, 10)),
            field(Tag::Software, text("ILCE-6700 v2.00")),
            field(Tag::Artist, text("A. Photographer")),
            // The photographer's copyright, then the editor's.
            field(
                Tag::Copyright,
                Value::Ascii(vec![b"A. Photographer".to_vec(), b"An Editor".to_vec()]),
            ),
        ]
    }

    /// The lines `shot` gives.
    const SHOT: [(&str, &str); 17] = [
        ("Camera", "SONY ILCE-6700"),
        ("Lens", "SIGMA 18-50mm F2.8 DC DN | Contemporary 021"),
        ("Shutter speed", "1/250 s"),
        ("Aperture", "f/5.6"),
        ("ISO", "ISO 102400"),
        ("Focal length", "35 mm (52 mm in 35 mm terms)"),
        ("Exposure compensation", "−0.7 EV"),
        ("Exposure program", "Aperture priority"),
        ("Metering mode", "Center-weighted average"),
        ("Flash", "Fired"),
        ("White balance", "Manual"),
        ("Time zone", "−08:00"),
        ("Location", "47.60620° N, 122.33210° W"),
        ("Altitude", "120.5 m"),
        ("Software", "ILCE-6700 v2.00"),
        ("Artist", "A. Photographer"),
        ("Copyright", "A. Photographer; An Editor"),
    ];

    fn lines_of(fields: &[Field]) -> Vec<(&'static str, String)> {
        lines(&info::parse_exif(tiff(fields)).unwrap())
    }

    /// Lines as string slices, to compare.
    fn shown<'a>(lines: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
        lines
            .iter()
            .map(|(label, line)| (*label, line.as_str()))
            .collect()
    }

    /// The details of a file named `name` in `dir` that holds `bytes`.
    fn details_in(dir: &Path, name: &str, bytes: &[u8]) -> Result<PhotoDetails> {
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        photo_details(&path)
    }

    fn details_of(name: &str, bytes: &[u8]) -> Result<PhotoDetails> {
        let dir = tempfile::tempdir().unwrap();
        details_in(dir.path(), name, bytes)
    }

    fn a6700_arw() -> Vec<u8> {
        fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/a6700.arw"
        ))
        .unwrap()
    }

    #[test]
    fn writes_shutter_speeds_as_cameras_show_them() {
        for (seconds, shown) in [
            (1.0 / 8000.0, "1/8000 s"),
            (1.0 / 250.0, "1/250 s"),
            // A fraction with more than 1 over the line.
            (10.0 / 2500.0, "1/250 s"),
            (1.0 / 3.0, "1/3 s"),
            (0.4, "0.4 s"),
            // What a camera writes for 0.8 s.
            (10.0 / 13.0, "0.8 s"),
            (1.0, "1 s"),
            (2.5, "2.5 s"),
            (30.0, "30 s"),
        ] {
            assert_eq!(shutter_speed(seconds).as_deref(), Some(shown), "{seconds}");
        }
        for unset in [0.0, -1.0, f64::NAN] {
            assert_eq!(shutter_speed(unset), None, "{unset}");
        }
        // Without ExposureTime, or with it unset, the APEX ShutterSpeedValue: 2 to the power of
        // −7.966, in seconds.
        let apex = || field(Tag::ShutterSpeedValue, signed(7_965_784, 1_000_000));
        let unset = field(Tag::ExposureTime, fraction(0, 1));
        assert_eq!(shown(&lines_of(&[apex()])), [("Shutter speed", "1/250 s")]);
        assert_eq!(
            shown(&lines_of(&[unset, apex()])),
            [("Shutter speed", "1/250 s")]
        );
    }

    #[test]
    fn signs_exposure_compensation() {
        for (ev, shown) in [
            (1.0 / 3.0, "+0.3 EV"),
            (5.0 / 3.0, "+1.7 EV"),
            (1.0, "+1 EV"),
            (0.0, "0 EV"),
            (-0.04, "0 EV"),
            (-2.0 / 3.0, "−0.7 EV"),
            (-2.0, "−2 EV"),
        ] {
            assert_eq!(exposure_compensation(ev), shown, "{ev}");
        }
    }

    #[test]
    fn writes_gps_positions_in_degrees() {
        let latitude = coordinate(&dms(47, 36, 2232), "N", 'N', 'S').unwrap();
        let longitude = coordinate(&dms(122, 19, 5556), "W", 'E', 'W').unwrap();
        assert_eq!(
            location(latitude, longitude).as_deref(),
            Some("47.60620° N, 122.33210° W")
        );
        assert_eq!(
            location(-33.8688, 151.2093).as_deref(),
            Some("33.86880° S, 151.20930° E")
        );
        // Degrees alone, with a reference in lower case.
        let south = Value::Rational(vec![(33, 1).into()]);
        assert_eq!(coordinate(&south, "s", 'N', 'S'), Some(-33.0));
        // A longitude's reference on a latitude, and a reference that isn't one letter.
        assert_eq!(coordinate(&dms(47, 36, 2232), "E", 'N', 'S'), None);
        assert_eq!(coordinate(&dms(47, 36, 2232), "NS", 'N', 'S'), None);
        // Unset, and places that can't be.
        assert_eq!(location(0.0, 0.0), None);
        assert_eq!(location(91.0, 10.0), None);
        assert_eq!(location(10.0, -180.5), None);
    }

    #[test]
    fn writes_the_other_values_in_words_and_units() {
        assert_eq!(aperture(2.8).as_deref(), Some("f/2.8"));
        assert_eq!(aperture(11.0).as_deref(), Some("f/11"));
        assert_eq!(aperture(0.0), None);
        assert_eq!(
            focal_length(18.0, Some(27)).as_deref(),
            Some("18 mm (27 mm in 35 mm terms)")
        );
        // The same in 35 mm terms, give or take its rounding to whole millimetres.
        assert_eq!(focal_length(35.0, Some(35)).as_deref(), Some("35 mm"));
        assert_eq!(focal_length(24.6, Some(25)).as_deref(), Some("24.6 mm"));
        assert_eq!(focal_length(35.0, Some(0)).as_deref(), Some("35 mm"));
        assert_eq!(focal_length(0.0, Some(27)), None);
        assert_eq!(iso(Some(100), None, None).as_deref(), Some("ISO 100"));
        assert_eq!(
            iso(Some(65535), Some(102_400), None).as_deref(),
            Some("ISO 102400")
        );
        assert_eq!(iso(None, None, Some(200)).as_deref(), Some("ISO 200"));
        assert_eq!(iso(Some(0), Some(400), None).as_deref(), Some("ISO 400"));
        assert_eq!(iso(Some(65535), None, None).as_deref(), Some("ISO 65535"));
        assert_eq!(iso(Some(0), None, None), None);
        assert_eq!(time_zone("+01:00").as_deref(), Some("+01:00"));
        assert_eq!(time_zone("-08:00").as_deref(), Some("−08:00"));
        assert_eq!(time_zone("   :  "), None);
        assert_eq!(time_zone("+1:00"), None);
        // Off, and on as the camera made it.
        assert_eq!(fired(16), "Didn't fire");
        assert_eq!(fired(25), "Fired");
        assert_eq!(exposure_program(1), Some("Manual"));
        assert_eq!(exposure_program(0), None);
        assert_eq!(metering_mode(5), Some("Multi-segment"));
        assert_eq!(metering_mode(0), None);
        assert_eq!(white_balance(0), Some("Auto"));
        assert_eq!(white_balance(2), None);
    }

    #[test]
    fn names_the_maker_once() {
        let some = |text: &str| Some(text.to_owned());
        for (make, model, shown) in [
            ("SONY", "ILCE-6700", "SONY ILCE-6700"),
            ("Canon", "Canon EOS R5", "Canon EOS R5"),
            ("NIKON CORPORATION", "NIKON Z 6_2", "NIKON Z 6_2"),
            // A model that starts with the maker's letters, not its name.
            ("OM Digital Solutions", "OM-1", "OM Digital Solutions OM-1"),
        ] {
            assert_eq!(
                camera(some(make), some(model)).as_deref(),
                Some(shown),
                "{make}"
            );
        }
        assert_eq!(
            camera(None, some("ILCE-6700")).as_deref(),
            Some("ILCE-6700")
        );
        assert_eq!(camera(some("SONY"), None).as_deref(), Some("SONY"));
        assert_eq!(camera(None, None), None);

        assert_eq!(
            lens(None, some("E 18-135mm F3.5-5.6 OSS")).as_deref(),
            Some("E 18-135mm F3.5-5.6 OSS")
        );
        assert_eq!(
            lens(some("SIGMA"), some("18-50mm F2.8 DC DN")).as_deref(),
            Some("SIGMA 18-50mm F2.8 DC DN")
        );
        assert_eq!(
            lens(some("Sony"), some("SONY FE 50mm F1.8")).as_deref(),
            Some("SONY FE 50mm F1.8")
        );
        assert_eq!(lens(some("SIGMA"), None), None);
    }

    #[test]
    fn reads_text_as_cameras_pad_it() {
        let texts = |texts: &[&str]| {
            Value::Ascii(texts.iter().map(|text| text.as_bytes().to_vec()).collect())
        };
        assert_eq!(text_in(&texts(&["SONY"])).as_deref(), Some("SONY"));
        assert_eq!(
            text_in(&texts(&["ILCE-6700  \0\0"])).as_deref(),
            Some("ILCE-6700")
        );
        assert_eq!(text_in(&texts(&["A", "", "B "])).as_deref(), Some("A; B"));
        // Blanks, and the dashes Sony writes for a lens it can't name.
        let unset: [&[&str]; 5] = [&[""], &["    "], &["----"], &[" ", ""], &[]];
        for unset in unset {
            assert_eq!(text_in(&texts(unset)), None, "{unset:?}");
        }
        assert_eq!(text_in(&short(1)), None);
    }

    #[test]
    fn leaves_out_what_the_camera_left_unset() {
        let unset = [
            field(Tag::Make, text("    ")),
            field(Tag::LensModel, text("----")),
            field(Tag::ExposureTime, fraction(0, 1)),
            field(Tag::FNumber, fraction(0, 0)),
            field(Tag::PhotographicSensitivity, short(0)),
            field(Tag::FocalLength, fraction(0, 10)),
            field(Tag::ExposureProgram, short(0)),
            field(Tag::MeteringMode, short(0)),
            field(Tag::OffsetTimeOriginal, text("   :  ")),
            field(Tag::GPSLatitudeRef, text("N")),
            field(Tag::GPSLatitude, dms(0, 0, 0)),
            field(Tag::GPSLongitudeRef, text("E")),
            field(Tag::GPSLongitude, dms(0, 0, 0)),
            field(Tag::GPSAltitude, fraction(0, 1)),
            field(Tag::Artist, text("")),
            field(
                Tag::Copyright,
                Value::Ascii(vec![b" ".to_vec(), Vec::new()]),
            ),
        ];

        let lines = lines_of(&unset);

        assert!(lines.is_empty(), "{lines:?}");
    }

    #[test]
    fn reads_a_jpegs_exif() {
        let photo = crate::jpeg::inject_exif(&fake_jpeg(60, 40), &tiff(&shot())).unwrap();

        let details = details_of("DSC01234.JPG", &photo).unwrap();

        assert_eq!(details.format, ImageFormat::Jpeg);
        assert_eq!(details.size, photo.len() as u64);
        assert_eq!(
            details.info,
            Some(ImageInfo {
                width: 60,
                height: 40,
                taken: None
            })
        );
        assert_eq!(shown(&details.exif), SHOT);
    }

    #[test]
    fn reads_a_pngs_exif_chunk() {
        let mut png = Vec::new();
        let mut encoder = PngEncoder::new(&mut png);
        encoder.set_exif_metadata(tiff(&shot())).unwrap();
        encoder
            .write_image(&[0; 3 * 5 * 2], 5, 2, ExtendedColorType::Rgb8)
            .unwrap();

        let details = details_of("export.png", &png).unwrap();

        assert_eq!(details.format, ImageFormat::Png);
        assert_eq!(
            details.info,
            Some(ImageInfo {
                width: 5,
                height: 2,
                taken: None
            })
        );
        assert_eq!(shown(&details.exif), SHOT);
    }

    #[test]
    fn reads_a_heif_files_exif_item() {
        let mut hif = crate::heif::tests::fixture();
        // The fixture's Exif item, at 61440, is zeroed. Write one there: an offset of 0, then TIFF.
        let tiff = tiff(&shot());
        assert!(hif[61440..61444 + tiff.len()].iter().all(|&byte| byte == 0));

        let without_exif = details_of("DSC01234.HIF", &hif).unwrap();
        hif[61444..61444 + tiff.len()].copy_from_slice(&tiff);
        let with_exif = details_of("DSC01234.HIF", &hif).unwrap();

        assert_eq!(without_exif.format, ImageFormat::Heif);
        assert!(without_exif.exif.is_empty());
        assert_eq!(shown(&with_exif.exif), SHOT);
    }

    #[test]
    fn reads_an_arws_exif_from_its_directories_alone() {
        // EXIF data is a TIFF file, as an ARW is. A megabyte after it stands for the pictures.
        let metadata = tiff(&shot());
        let mut arw = metadata.clone();
        arw.resize(metadata.len() + (1 << 20), 0xAA);

        let details = details_of("DSC01234.ARW", &arw).unwrap();
        let copy = tiff_exif(&mut Cursor::new(&arw)).unwrap();

        assert_eq!(details.format, ImageFormat::Arw);
        // It holds no picture, so it has no size.
        assert_eq!(details.info, None);
        assert_eq!(shown(&details.exif), SHOT);
        assert!(
            copy.len() <= metadata.len(),
            "read {} bytes into a file whose metadata ends at {}",
            copy.len(),
            metadata.len()
        );
    }

    #[test]
    fn follows_an_exif_pointer_typed_as_a_directory() {
        let mut arw = tiff(&shot());
        // Give the first directory's pointer to the EXIF directory type 13, a directory's offset.
        let first = u32::from_le_bytes(arw[4..8].try_into().unwrap()) as usize;
        let count = usize::from(u16::from_le_bytes([arw[first], arw[first + 1]]));
        let entry = (0..count)
            .map(|index| first + 2 + index * 12)
            .find(|&entry| arw[entry..entry + 2] == TAG_EXIF_IFD.to_le_bytes())
            .unwrap();
        arw[entry + 2..entry + 4].copy_from_slice(&TYPE_IFD.to_le_bytes());
        let as_written = info::parse_exif(arw.clone()).unwrap();
        assert!(
            as_written
                .get_field(Tag::ExposureTime, In::PRIMARY)
                .is_none()
        );

        let details = details_of("DSC01234.ARW", &arw).unwrap();

        assert_eq!(shown(&details.exif), SHOT);
    }

    #[test]
    fn a_photo_without_exif_has_no_lines() {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&[0; 3 * 5 * 2], 5, 2, ExtendedColorType::Rgb8)
            .unwrap();
        // The HIF fixture's Exif item is zeroed, and an ARW's first directory can point at its
        // pictures alone.
        for (name, bytes) in [
            ("plain.jpg", fake_jpeg(60, 40)),
            ("plain.png", png),
            ("DSC01234.HIF", crate::heif::tests::fixture()),
            ("DSC01234.ARW", fake_arw(&[&fake_jpeg(160, 120)])),
        ] {
            let details = details_of(name, &bytes).unwrap();

            assert!(details.info.is_some(), "{name}");
            assert!(details.exif.is_empty(), "{name}: {:?}", details.exif);
        }
    }

    #[test]
    fn reads_the_files_size_times_and_protection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("DSC01234.JPG");
        fs::write(&path, fake_jpeg(60, 40)).unwrap();
        let writable = fs::metadata(&path).unwrap().permissions();
        let mut protected = writable.clone();
        protected.set_readonly(true);

        let unprotected = photo_details(&path).unwrap();
        fs::set_permissions(&path, protected).unwrap();
        let read_only = photo_details(&path);
        // Writable again, for the temp folder to be deleted.
        fs::set_permissions(&path, writable).unwrap();

        let listed = fs::metadata(&path).unwrap();
        assert_eq!(unprotected.size, listed.len());
        assert!(unprotected.modified.is_some());
        assert_eq!(unprotected.modified, listed.modified().ok());
        assert_eq!(unprotected.created, listed.created().ok());
        assert!(!unprotected.read_only);
        assert!(read_only.unwrap().read_only);
    }

    #[test]
    fn damaged_files_give_errors() {
        let photo = crate::jpeg::inject_exif(&fake_jpeg(60, 40), &tiff(&shot())).unwrap();
        let arw = a6700_arw();
        let mut no_directories = arw[..16].to_vec();
        no_directories[4..8].fill(0);
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in [
            ("empty.jpg", &[][..]),
            ("noise.jpg", b"not an image at all"),
            ("headers-cut.jpg", &photo[..12]),
            ("header-only.arw", &arw[..16]),
            ("no-directories.arw", &no_directories[..]),
            ("box-only.hif", b"\0\0\0\x10ftypheix\0\0\0\0"),
        ] {
            let error = details_in(dir.path(), name, bytes).unwrap_err();
            assert!(format!("{error:#}").contains(name), "{name}: {error:#}");
        }
        let error = photo_details(&dir.path().join("missing.jpg")).unwrap_err();
        assert!(format!("{error:#}").contains("missing.jpg"), "{error:#}");

        // Every cut of the ARW's directories and of the JPEG's EXIF, which must not panic.
        for cut in (0..44_000).step_by(97) {
            let _ = details_in(dir.path(), "cut.arw", &arw[..cut]);
        }
        for cut in 0..photo.len() {
            let _ = details_in(dir.path(), "cut.jpg", &photo[..cut]);
        }
    }

    #[test]
    fn an_arw_cut_short_has_the_lines_it_holds() {
        // The a6700 fixture's first directory and its values end at 4544, and the EXIF directory
        // after them at 5090.
        let arw = a6700_arw();

        let details = details_of("cut.arw", &arw[..5000]).unwrap();

        assert_eq!(
            shown(&details.exif),
            [
                ("Camera", "SONY ILCE-6700"),
                ("Software", "ILCE-6700 v2.00")
            ]
        );
    }
}
