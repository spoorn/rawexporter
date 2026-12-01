use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

use anyhow::{Context as _, Result, anyhow, bail};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

const SOF_MARKERS: [u8; 13] = [
    0xc0, 0xc1, 0xc2, 0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf,
];

/// The quality of every JPEG the app encodes from a picture: an edit saved or copied, and a HIF's
/// Copy as JPEG. At 95 the steps the picture's detail is rounded to are a fraction of those of
/// the JPEG an a6700 puts in an ARW. The thumbnail cache, whose JPEGs nothing shares, keeps its
/// own.
pub(crate) const QUALITY: u8 = 95;

/// How the pixels given to [`encode`] are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    /// Red, green and blue, a byte each.
    Rgb,
    /// Red, green, blue and alpha, a byte each. Alpha is left out.
    Rgba,
}

/// `pixels`, `width` by `height` in `layout`, as a baseline JPEG at `quality`: a JFIF segment,
/// then `exif`, TIFF data, in an APP1 segment and `icc`, an ICC profile, in APP2 segments, when
/// they're given. Every colour sample is kept (4:4:4), each coefficient is rounded to its step
/// rather than cut first, as `image`'s encoder does, and the picture is one scan of all three
/// components, a row of blocks at a time, as every decoder reads.
///
/// The Huffman tables are the standard ones. Tables made for the picture would save a few percent,
/// but this encoder then writes a scan for each component, which is allowed and rare: the JPEG
/// decoder `image` uses reads a flat picture written so tens of levels off.
pub(crate) fn encode(
    pixels: &[u8],
    (width, height): (u32, u32),
    layout: Layout,
    quality: u8,
    exif: Option<&[u8]>,
    icc: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let too_large = || anyhow!("a {width}x{height} picture is too large for a JPEG");
    let width = u16::try_from(width).map_err(|_| too_large())?;
    let height = u16::try_from(height).map_err(|_| too_large())?;
    let mut jpeg = Vec::new();
    let mut encoder = Encoder::new(&mut jpeg, quality);
    encoder.set_sampling_factor(SamplingFactor::F_1_1);
    encoder.set_optimized_huffman_tables(false);
    encoder.set_progressive(false);
    if let Some(tiff) = exif {
        let mut segment = Vec::with_capacity(6 + tiff.len());
        segment.extend_from_slice(b"Exif\0\0");
        segment.extend_from_slice(tiff);
        encoder
            .add_app_segment(1, &segment)
            .context("the EXIF is too large for a JPEG")?;
    }
    if let Some(icc) = icc {
        encoder
            .add_icc_profile(icc)
            .context("the colour profile is too large for a JPEG")?;
    }
    let color_type = match layout {
        Layout::Rgb => ColorType::Rgb,
        Layout::Rgba => ColorType::Rgba,
    };
    encoder
        .encode(pixels, width, height, color_type)
        .context("unable to make the JPEG")?;
    Ok(jpeg)
}

/// What a JPEG's frame header says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// The bits of each sample: 8, or up to 16 for a lossless JPEG.
    pub precision: u8,
}

/// The width and height in the frame header of the JPEG at `range` in `reader`. Only the segment
/// headers before the frame header are read; the segments themselves are skipped over, so wrap a
/// file in a `BufReader`.
pub fn dimensions_at<R: Read + Seek>(reader: &mut R, range: Range<u64>) -> Result<(u32, u32)> {
    let frame = frame_at(reader, range)?;
    Ok((frame.width, frame.height))
}

/// The frame header of the JPEG at `range` in `reader`, read as [`dimensions_at`] reads it.
pub fn frame_at<R: Read + Seek>(reader: &mut R, range: Range<u64>) -> Result<Frame> {
    reader.seek(SeekFrom::Start(range.start))?;
    let mut segments = Segments {
        reader,
        position: range.start,
        end: range.end,
    };
    if segments.byte()? != 0xff || segments.byte()? != 0xd8 {
        bail!("invalid JPEG start marker");
    }

    loop {
        // A marker is 0xFF and a code, possibly after fill bytes.
        let mut byte = segments.byte()?;
        while byte != 0xff {
            byte = segments.byte()?;
        }
        while byte == 0xff {
            byte = segments.byte()?;
        }
        let marker = byte;

        if marker == 0x01 || marker == 0xd8 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        if marker == 0xd9 || marker == 0xda {
            bail!("JPEG dimensions not found");
        }
        let segment_length = u64::from(segments.u16()?);
        if segment_length < 2 {
            bail!("invalid JPEG segment length");
        }
        let body_length = segment_length - 2;
        if segments.remaining() < body_length {
            bail!("truncated JPEG segment");
        }

        if SOF_MARKERS.contains(&marker) {
            if segment_length < 8 {
                bail!("invalid JPEG frame header");
            }
            let precision = segments.byte()?;
            let height = u32::from(segments.u16()?);
            let width = u32::from(segments.u16()?);
            if width == 0 || height == 0 {
                bail!("invalid zero-sized JPEG frame");
            }
            return Ok(Frame {
                width,
                height,
                precision,
            });
        }
        segments.skip(body_length)?;
    }
}

/// Reads a JPEG's segment headers within its range of a file.
struct Segments<'a, R> {
    reader: &'a mut R,
    position: u64,
    end: u64,
}

impl<R: Read + Seek> Segments<'_, R> {
    fn byte(&mut self) -> Result<u8> {
        if self.position >= self.end {
            bail!("truncated JPEG data");
        }
        let mut byte = [0; 1];
        self.reader.read_exact(&mut byte)?;
        self.position += 1;
        Ok(byte[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes([self.byte()?, self.byte()?]))
    }

    fn remaining(&self) -> u64 {
        self.end.saturating_sub(self.position)
    }

    fn skip(&mut self, count: u64) -> Result<()> {
        let target = self
            .position
            .checked_add(count)
            .filter(|&target| target <= self.end)
            .ok_or_else(|| anyhow!("truncated JPEG segment"))?;
        self.reader.seek(SeekFrom::Start(target))?;
        self.position = target;
        Ok(())
    }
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
    use std::io::Cursor;

    use super::*;

    /// The width and height in the frame header of a JPEG held in memory.
    fn dimensions(jpeg: &[u8]) -> Result<(u32, u32)> {
        dimensions_at(&mut Cursor::new(jpeg), 0..jpeg.len() as u64)
    }

    #[test]
    fn reads_frame_dimensions() {
        assert_eq!(dimensions(&fake_jpeg(6192, 4128)).unwrap(), (6192, 4128));
    }

    #[test]
    fn reads_the_precision_of_a_lossless_frame() {
        // SOF3, lossless: 12 bits a sample, 32 by 16, one component.
        let jpeg = [
            0xff, 0xd8, 0xff, 0xc3, 0x00, 0x0b, 12, 0x00, 0x10, 0x00, 0x20, 1, 1, 0x11, 0,
        ];

        let frame = frame_at(&mut Cursor::new(&jpeg), 0..jpeg.len() as u64).unwrap();

        assert_eq!(
            frame,
            Frame {
                width: 32,
                height: 16,
                precision: 12
            }
        );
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

    /// A picture `width` by `height` with what a photo has: smooth gradients, fine texture, an
    /// edge and a little noise, the same every time. RGB, a byte each.
    fn photo_like(width: u32, height: u32) -> Vec<u8> {
        let mut seed = 7_u32;
        let mut pixels = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height {
            for x in 0..width {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = f64::from(seed >> 24) / 255.0 - 0.5;
                let (fx, fy) = (
                    f64::from(x) / f64::from(width),
                    f64::from(y) / f64::from(height),
                );
                let texture = (fx * 40.0).sin() * (fy * 25.0).cos();
                let edge = if x > width / 2 { 40.0 } else { 0.0 };
                let rgb = [
                    60.0 + 120.0 * fx + 25.0 * texture + 10.0 * noise + edge,
                    90.0 + 80.0 * fy + 20.0 * texture + 10.0 * noise,
                    150.0 - 70.0 * fx * fy + 15.0 * texture + 10.0 * noise - edge,
                ];
                pixels.extend(rgb.map(|value: f64| value.round().clamp(0.0, 255.0) as u8));
            }
        }
        pixels
    }

    /// The mean squared difference between `jpeg` decoded and `pixels`, RGB.
    fn error_of(jpeg: &[u8], pixels: &[u8]) -> f64 {
        let decoded = jpeg_decoder::Decoder::new(jpeg).decode().unwrap();
        assert_eq!(decoded.len(), pixels.len());
        let squared: f64 = decoded
            .iter()
            .zip(pixels)
            .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
            .sum();
        squared / pixels.len() as f64
    }

    /// The markers of `jpeg`'s segments before its picture data, after its start.
    fn markers(jpeg: &[u8]) -> Vec<u8> {
        let mut markers = Vec::new();
        let mut at = 2;
        while jpeg[at] == 0xff && jpeg[at + 1] != 0xda {
            markers.push(jpeg[at + 1]);
            at += 2 + usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        }
        markers
    }

    /// How many scans `jpeg`, with no segments of its own data, has.
    fn scans(jpeg: &[u8]) -> usize {
        // Inside a scan's data a 0xFF byte is always followed by 0 or a restart marker.
        jpeg.windows(2).filter(|pair| *pair == [0xff, 0xda]).count()
    }

    #[test]
    fn encodes_closer_to_the_picture_than_image_does() {
        let (width, height) = (192, 128);
        let pixels = photo_like(width, height);

        let ours = encode(&pixels, (width, height), Layout::Rgb, QUALITY, None, None).unwrap();

        // `image`'s encoder, at the same quality and with the same tables, cuts each coefficient
        // to a whole number before rounding it.
        let mut theirs = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut theirs, QUALITY)
            .encode(&pixels, width, height, image::ExtendedColorType::Rgb8)
            .unwrap();
        let (our_error, their_error) = (error_of(&ours, &pixels), error_of(&theirs, &pixels));
        assert!(
            our_error < their_error,
            "{our_error:.3} against {their_error:.3}"
        );
        assert_eq!(dimensions(&ours).unwrap(), (192, 128));
        // Every colour sample kept: each of the three components sampled once a pixel, in one
        // scan.
        assert_eq!(sampling(&ours), [0x11, 0x11, 0x11]);
        assert_eq!(scans(&ours), 1);
    }

    #[test]
    fn decodes_alike_in_the_decoders_at_hand() {
        // Flat areas, as a cutout put over white has, and a photo's detail. Written as a scan for
        // each component, the flat one came out over 200 levels off in `image`'s decoder.
        let flat: Vec<u8> = (0..32 * 16)
            .flat_map(|i| if i % 32 < 16 { [255_u8; 3] } else { [127; 3] })
            .collect();
        for (pixels, size) in [(flat, (32, 16)), (photo_like(192, 128), (192, 128))] {
            let jpeg = encode(&pixels, size, Layout::Rgb, QUALITY, None, None).unwrap();

            let ours = jpeg_decoder::Decoder::new(&jpeg[..]).decode().unwrap();
            let theirs = image::load_from_memory(&jpeg).unwrap().to_rgb8().into_raw();
            // Their inverse transforms round a little differently.
            let worst = ours
                .iter()
                .zip(&theirs)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(worst <= 4, "{size:?}: {worst} levels apart");
        }
    }

    /// The sampling factors of each component of `jpeg`, as its frame header has them.
    fn sampling(jpeg: &[u8]) -> Vec<u8> {
        let mut at = 2;
        while jpeg[at + 1] != 0xc0 {
            at += 2 + usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        }
        let count = usize::from(jpeg[at + 9]);
        (0..count).map(|i| jpeg[at + 11 + 3 * i]).collect()
    }

    #[test]
    fn writes_jfif_then_the_exif_then_the_colour_profile() {
        let pixels = [200_u8, 100, 50, 255].repeat(16 * 8);
        let tiff = b"II*\0\x08\0\0\0\0\0\0\0\0\0";
        // Longer than a segment holds, so it takes two.
        let icc: Vec<u8> = (0..70_000).map(|i| (i % 251) as u8).collect();

        let jpeg = encode(
            &pixels,
            (16, 8),
            Layout::Rgba,
            QUALITY,
            Some(tiff),
            Some(&icc),
        )
        .unwrap();

        assert_eq!(markers(&jpeg)[..4], [0xe0, 0xe1, 0xe2, 0xe2]);
        assert_eq!(&jpeg[6..11], b"JFIF\0");
        let mut decoder = jpeg_decoder::Decoder::new(&jpeg[..]);
        let decoded = decoder.decode().unwrap();
        assert_eq!(decoder.exif_data(), Some(&tiff[..]));
        assert_eq!(decoder.icc_profile(), Some(icc));
        // Alpha is left out.
        assert_eq!(decoded.len(), 16 * 8 * 3);
        assert!(decoded.chunks_exact(3).all(|pixel| {
            pixel
                .iter()
                .zip([200_u8, 100, 50])
                .all(|(&a, b)| a.abs_diff(b) <= 2)
        }));
    }

    #[test]
    fn a_picture_too_large_for_a_jpeg_is_an_error() {
        let pixels = vec![0; 3 * 70_000];

        let error = encode(&pixels, (70_000, 1), Layout::Rgb, QUALITY, None, None).unwrap_err();

        assert!(format!("{error:#}").contains("too large"), "{error:#}");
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
