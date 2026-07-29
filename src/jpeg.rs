use anyhow::{Result, bail};

const SOF_MARKERS: [u8; 13] = [
    0xc0, 0xc1, 0xc2, 0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf,
];

pub fn dimensions(jpeg: &[u8]) -> Result<(u32, u32)> {
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        bail!("invalid JPEG start marker");
    }

    let mut position = 2;
    while position < jpeg.len() {
        while position < jpeg.len() && jpeg[position] != 0xff {
            position += 1;
        }
        while position < jpeg.len() && jpeg[position] == 0xff {
            position += 1;
        }
        let Some(&marker) = jpeg.get(position) else {
            break;
        };
        position += 1;

        if marker == 0x01 || marker == 0xd8 || marker == 0xd9 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let segment_length = usize::from(read_be_u16(jpeg, position)?);
        if segment_length < 2 {
            bail!("invalid JPEG segment length");
        }
        let segment_end = position
            .checked_add(segment_length)
            .ok_or_else(|| anyhow::anyhow!("JPEG segment length overflow"))?;
        if segment_end > jpeg.len() {
            bail!("truncated JPEG segment");
        }

        if SOF_MARKERS.contains(&marker) {
            if segment_length < 8 {
                bail!("invalid JPEG frame header");
            }
            let height = u32::from(read_be_u16(jpeg, position + 3)?);
            let width = u32::from(read_be_u16(jpeg, position + 5)?);
            if width == 0 || height == 0 {
                bail!("invalid zero-sized JPEG frame");
            }
            return Ok((width, height));
        }
        if marker == 0xda {
            break;
        }
        position = segment_end;
    }

    bail!("JPEG dimensions not found")
}

pub fn inject_exif(jpeg: &[u8], tiff: &[u8]) -> Result<Vec<u8>> {
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        bail!("invalid JPEG start marker");
    }

    let mut exif_payload = Vec::with_capacity(6 + tiff.len());
    exif_payload.extend_from_slice(b"Exif\0\0");
    exif_payload.extend_from_slice(tiff);
    let app1_length = exif_payload
        .len()
        .checked_add(2)
        .ok_or_else(|| anyhow::anyhow!("EXIF segment size overflow"))?;
    if app1_length > usize::from(u16::MAX) {
        bail!("standard EXIF metadata exceeds the JPEG APP1 size limit");
    }

    let mut output = Vec::with_capacity(jpeg.len() + exif_payload.len() + 4);
    output.extend_from_slice(&jpeg[..2]);
    output.extend_from_slice(&[0xff, 0xe1]);
    output.extend_from_slice(&(app1_length as u16).to_be_bytes());
    output.extend_from_slice(&exif_payload);

    let mut position = 2;
    while position < jpeg.len() {
        if jpeg.get(position) != Some(&0xff) {
            output.extend_from_slice(&jpeg[position..]);
            return Ok(output);
        }

        let marker_start = position;
        while position < jpeg.len() && jpeg[position] == 0xff {
            position += 1;
        }
        let Some(&marker) = jpeg.get(position) else {
            bail!("truncated JPEG marker");
        };
        position += 1;

        if marker == 0xda || marker == 0xd9 {
            output.extend_from_slice(&jpeg[marker_start..]);
            return Ok(output);
        }
        if marker == 0x01 || marker == 0xd8 || (0xd0..=0xd7).contains(&marker) {
            output.extend_from_slice(&jpeg[marker_start..position]);
            continue;
        }

        let segment_length = usize::from(read_be_u16(jpeg, position)?);
        if segment_length < 2 {
            bail!("invalid JPEG segment length");
        }
        let segment_end = position
            .checked_add(segment_length)
            .ok_or_else(|| anyhow::anyhow!("JPEG segment length overflow"))?;
        if segment_end > jpeg.len() {
            bail!("truncated JPEG segment");
        }
        let is_exif = marker == 0xe1
            && jpeg
                .get(position + 2..position + 8)
                .is_some_and(|payload| payload == b"Exif\0\0");
        if !is_exif {
            output.extend_from_slice(&jpeg[marker_start..segment_end]);
        }
        position = segment_end;
    }

    Ok(output)
}

fn read_be_u16(data: &[u8], offset: usize) -> Result<u16> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| anyhow::anyhow!("JPEG offset overflow"))?;
    let bytes: [u8; 2] = data
        .get(offset..end)
        .ok_or_else(|| anyhow::anyhow!("truncated JPEG data"))?
        .try_into()?;
    Ok(u16::from_be_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_frame_dimensions() {
        assert_eq!(dimensions(&fake_jpeg(6192, 4128)).unwrap(), (6192, 4128));
    }

    #[test]
    fn inserts_exif_without_changing_camera_jpeg_body() {
        let original = fake_jpeg(6192, 4128);
        let tiff = b"II*\0\x08\0\0\0\0\0\0\0\0\0";

        let output = inject_exif(&original, tiff).unwrap();

        let app1_length = usize::from(u16::from_be_bytes([output[4], output[5]]));
        assert_eq!(&output[6..12], b"Exif\0\0");
        let original_body_offset = 4 + app1_length;
        assert_eq!(&output[original_body_offset..], &original[2..]);
        assert_eq!(dimensions(&output).unwrap(), (6192, 4128));
    }

    #[test]
    fn replaces_existing_exif_segment() {
        let original = fake_jpeg(640, 480);
        let mut with_old_exif = vec![0xff, 0xd8, 0xff, 0xe1, 0x00, 0x0a];
        with_old_exif.extend_from_slice(b"Exif\0\0xx");
        with_old_exif.extend_from_slice(&original[2..]);

        let output = inject_exif(&with_old_exif, b"II*\0").unwrap();

        assert_eq!(
            output
                .windows(6)
                .filter(|window| *window == b"Exif\0\0")
                .count(),
            1
        );
        assert_eq!(dimensions(&output).unwrap(), (640, 480));
    }

    fn fake_jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xdb, 0x00, 0x04, 0, 0];
        jpeg.extend_from_slice(&[0xff, 0xc0, 0x00, 0x11, 0x08]);
        jpeg.extend_from_slice(&height.to_be_bytes());
        jpeg.extend_from_slice(&width.to_be_bytes());
        jpeg.extend_from_slice(&[3, 1, 0x21, 0, 2, 0x11, 1, 3, 0x11, 1]);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        jpeg
    }
}
