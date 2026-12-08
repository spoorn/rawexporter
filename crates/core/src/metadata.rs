use std::io::Cursor;

use anyhow::{Context as _, Result, bail};
use exif::experimental::Writer;
use exif::{Context as ExifContext, Field, In, Reader, Tag, Value};

const MAX_FIELD_BYTES: usize = 16 * 1024;

pub struct EncodedMetadata {
    pub tiff: Vec<u8>,
    pub warnings: Vec<String>,
}

/// How the pixels of a JPEG lie, against the picture its EXIF came with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// As the picture is stored, its orientation kept.
    Stored,
    /// The right way up, as its orientation said to turn them.
    Upright,
    /// The right way up, and then cropped, turned or mirrored, as an edit makes them.
    Edited,
}

pub fn encode_standard_exif(raw: Vec<u8>, width: u32, height: u32) -> Result<EncodedMetadata> {
    encode(raw, width, height, Frame::Stored)
}

/// Like [`encode_standard_exif`], for a JPEG whose pixels are already the right way up, as those
/// of one made of a HEIF picture are: its Orientation is 1, whatever `raw` says, so nothing turns
/// them again. Where that turned them, the subject's place, in the stored picture's pixels, goes.
pub fn encode_upright_exif(raw: Vec<u8>, width: u32, height: u32) -> Result<EncodedMetadata> {
    encode(raw, width, height, Frame::Upright)
}

/// Like [`encode_upright_exif`], for a JPEG of the picture cropped, turned or mirrored as an edit
/// says: the subject's place, in the stored picture's pixels, goes, as it's elsewhere in the
/// frame, or not in it at all.
pub fn encode_edited_exif(raw: Vec<u8>, width: u32, height: u32) -> Result<EncodedMetadata> {
    encode(raw, width, height, Frame::Edited)
}

fn encode(raw: Vec<u8>, width: u32, height: u32, frame: Frame) -> Result<EncodedMetadata> {
    let mut warnings = Vec::new();
    let exif = Reader::new()
        .continue_on_error(true)
        .read_raw(raw)
        .or_else(|error| {
            error.distill_partial_result(|errors| {
                warnings.extend(errors.iter().map(ToString::to_string));
            })
        })
        .context("unable to read standard EXIF metadata from ARW")?;

    let mut fields: Vec<Field> = exif
        .fields()
        .filter(|field| {
            if field.ifd_num != In::PRIMARY
                || field.tag == Tag::MakerNote
                || matches!(field.value, Value::Unknown(..))
            {
                return false;
            }

            let value_size = match &field.value {
                Value::Byte(values) | Value::Undefined(values, _) => values.len(),
                Value::Ascii(values) => values.iter().map(|value| value.len() + 1).sum(),
                Value::Short(values) => values.len() * 2,
                Value::Long(values) => values.len() * 4,
                Value::Rational(values) => values.len() * 8,
                Value::SByte(values) => values.len(),
                Value::SShort(values) => values.len() * 2,
                Value::SLong(values) => values.len() * 4,
                Value::Float(values) => values.len() * 4,
                Value::SRational(values) => values.len() * 8,
                Value::Double(values) => values.len() * 8,
                Value::Unknown(_, count, _) => usize::try_from(*count).unwrap_or(usize::MAX),
            };
            if value_size > MAX_FIELD_BYTES {
                return false;
            }

            match field.tag.context() {
                ExifContext::Exif | ExifContext::Gps | ExifContext::Interop => true,
                ExifContext::Tiff => matches!(
                    field.tag.number(),
                    0x010e // ImageDescription
                        | 0x010f // Make
                        | 0x0110 // Model
                        | 0x0112 // Orientation
                        | 0x011a // XResolution
                        | 0x011b // YResolution
                        | 0x0128 // ResolutionUnit
                        | 0x0131 // Software
                        | 0x0132 // DateTime
                        | 0x013b // Artist
                        | 0x8298 // Copyright
                ),
                _ => false,
            }
        })
        .cloned()
        .collect();
    fields.retain(|field| field.tag != Tag::PixelXDimension && field.tag != Tag::PixelYDimension);
    fields.push(Field {
        tag: Tag::PixelXDimension,
        ifd_num: In::PRIMARY,
        value: Value::Long(vec![width]),
    });
    fields.push(Field {
        tag: Tag::PixelYDimension,
        ifd_num: In::PRIMARY,
        value: Value::Long(vec![height]),
    });
    // The subject's place is in the stored picture's pixels: once those are turned or cropped,
    // it would point elsewhere.
    let turned = exif
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|field| field.value.get_uint(0))
        .is_some_and(|orientation| orientation != 1);
    let moved = match frame {
        Frame::Stored => false,
        Frame::Upright => turned,
        Frame::Edited => true,
    };
    if moved {
        fields.retain(|field| field.tag != Tag::SubjectArea && field.tag != Tag::SubjectLocation);
    }
    if frame != Frame::Stored {
        fields.retain(|field| field.tag != Tag::Orientation);
        fields.push(Field {
            tag: Tag::Orientation,
            ifd_num: In::PRIMARY,
            value: Value::Short(vec![1]),
        });
    }

    let tiff = write_fields(&fields, exif.little_endian())?;
    if tiff.len() + 8 > usize::from(u16::MAX) {
        bail!("standard EXIF metadata exceeds the JPEG APP1 size limit");
    }

    Ok(EncodedMetadata { tiff, warnings })
}

pub(crate) fn write_fields(fields: &[Field], little_endian: bool) -> Result<Vec<u8>> {
    let mut writer = Writer::new();
    for field in fields {
        writer.push_field(field);
    }
    let mut output = Cursor::new(Vec::new());
    writer
        .write(&mut output, little_endian)
        .context("unable to encode JPEG EXIF metadata")?;
    Ok(output.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_standard_fields_and_omits_maker_notes() {
        let fields = vec![
            Field {
                tag: Tag::Make,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"SONY".to_vec()]),
            },
            Field {
                tag: Tag::Model,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"ILCE-6700".to_vec()]),
            },
            Field {
                tag: Tag::Orientation,
                ifd_num: In::PRIMARY,
                value: Value::Short(vec![6]),
            },
            Field {
                tag: Tag::DateTimeOriginal,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"2026:03:13 20:52:10".to_vec()]),
            },
            Field {
                tag: Tag::MakerNote,
                ifd_num: In::PRIMARY,
                value: Value::Undefined(vec![1, 2, 3, 4], 0),
            },
        ];
        let raw = write_fields(&fields, true).unwrap();

        let encoded = encode_standard_exif(raw, 6192, 4128).unwrap();
        let parsed = Reader::new().read_raw(encoded.tiff).unwrap();

        assert_eq!(
            parsed
                .get_field(Tag::Orientation, In::PRIMARY)
                .and_then(|field| field.value.get_uint(0)),
            Some(6)
        );
        assert_eq!(
            parsed
                .get_field(Tag::PixelXDimension, In::PRIMARY)
                .and_then(|field| field.value.get_uint(0)),
            Some(6192)
        );
        assert_eq!(
            parsed
                .get_field(Tag::PixelYDimension, In::PRIMARY)
                .and_then(|field| field.value.get_uint(0)),
            Some(4128)
        );
        assert!(parsed.get_field(Tag::MakerNote, In::PRIMARY).is_none());
        assert!(
            parsed
                .get_field(Tag::DateTimeOriginal, In::PRIMARY)
                .is_some()
        );
    }

    #[test]
    fn says_upright_pixels_need_no_turning() {
        let field = |tag, value| Field {
            tag,
            ifd_num: In::PRIMARY,
            value,
        };
        let turned = vec![
            field(Tag::Make, Value::Ascii(vec![b"SONY".to_vec()])),
            field(Tag::Orientation, Value::Short(vec![6])),
            field(Tag::PixelXDimension, Value::Long(vec![6192])),
            field(Tag::GPSLatitudeRef, Value::Ascii(vec![b"N".to_vec()])),
            field(
                Tag::GPSLatitude,
                Value::Rational(vec![(1, 1).into(), (2, 1).into(), (3, 1).into()]),
            ),
            field(Tag::MakerNote, Value::Undefined(vec![1, 2, 3, 4], 0)),
        ];
        // Without an orientation of its own, it gets one too.
        let unturned = turned[..1].to_vec();

        for (fields, little_endian) in [(turned, true), (unturned, false)] {
            let raw = write_fields(&fields, little_endian).unwrap();

            let encoded = encode_upright_exif(raw, 1616, 1080).unwrap();

            let parsed = Reader::new().read_raw(encoded.tiff).unwrap();
            assert_eq!(parsed.little_endian(), little_endian);
            let number = |tag| {
                parsed
                    .get_field(tag, In::PRIMARY)
                    .and_then(|field| field.value.get_uint(0))
            };
            assert_eq!(number(Tag::Orientation), Some(1));
            assert_eq!(number(Tag::PixelXDimension), Some(1616));
            assert_eq!(number(Tag::PixelYDimension), Some(1080));
            assert!(parsed.get_field(Tag::Make, In::PRIMARY).is_some());
            assert!(parsed.get_field(Tag::MakerNote, In::PRIMARY).is_none());
            assert_eq!(
                parsed.get_field(Tag::GPSLatitude, In::PRIMARY).is_some(),
                little_endian,
                "GPS stays where there is some"
            );
        }
    }

    #[test]
    fn the_subjects_place_goes_once_the_pixels_are_turned_or_cropped() {
        let field = |tag, value| Field {
            tag,
            ifd_num: In::PRIMARY,
            value,
        };
        let with = |orientation: u16| {
            write_fields(
                &[
                    field(Tag::Orientation, Value::Short(vec![orientation])),
                    field(Tag::SubjectArea, Value::Short(vec![4500, 1000, 400, 300])),
                    field(Tag::SubjectLocation, Value::Short(vec![4500, 1000])),
                    field(
                        Tag::DateTimeOriginal,
                        Value::Ascii(vec![b"2026:03:13 20:52:10".to_vec()]),
                    ),
                ],
                true,
            )
            .unwrap()
        };
        let kept = |encoded: EncodedMetadata| {
            let parsed = Reader::new().read_raw(encoded.tiff).unwrap();
            let has = |tag| parsed.get_field(tag, In::PRIMARY).is_some();
            assert!(has(Tag::DateTimeOriginal));
            [has(Tag::SubjectArea), has(Tag::SubjectLocation)]
        };

        // As stored, and upright without a turn, the place is where it was.
        assert_eq!(
            kept(encode_standard_exif(with(6), 6000, 4000).unwrap()),
            [true; 2]
        );
        assert_eq!(
            kept(encode_upright_exif(with(1), 6000, 4000).unwrap()),
            [true; 2]
        );
        // Turned upright, or cropped, it's elsewhere.
        assert_eq!(
            kept(encode_upright_exif(with(6), 4000, 6000).unwrap()),
            [false; 2]
        );
        assert_eq!(
            kept(encode_edited_exif(with(1), 2000, 4000).unwrap()),
            [false; 2]
        );
    }
}
