use std::io::Cursor;

use anyhow::{Context as _, Result, bail};
use exif::experimental::Writer;
use exif::{Context as ExifContext, Field, In, Reader, Tag, Value};

const MAX_FIELD_BYTES: usize = 16 * 1024;

pub struct EncodedMetadata {
    pub tiff: Vec<u8>,
    pub warnings: Vec<String>,
}

pub fn encode_standard_exif(raw: Vec<u8>, width: u32, height: u32) -> Result<EncodedMetadata> {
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

    let tiff = write_fields(&fields, exif.little_endian())?;
    if tiff.len() + 8 > usize::from(u16::MAX) {
        bail!("standard EXIF metadata exceeds the JPEG APP1 size limit");
    }

    Ok(EncodedMetadata { tiff, warnings })
}

fn write_fields(fields: &[Field], little_endian: bool) -> Result<Vec<u8>> {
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
}
