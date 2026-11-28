use std::collections::HashSet;
use std::ops::Range;

use anyhow::{Result, bail};

use crate::jpeg::dimensions;

const MAX_IFD_COUNT: usize = 64;

#[derive(Debug, Clone, Copy)]
enum Endian {
    Little,
    Big,
}

#[derive(Debug)]
pub struct EmbeddedJpeg {
    pub range: Range<usize>,
    pub width: u32,
    pub height: u32,
    pub ifd_index: usize,
}

pub fn find_camera_jpeg(data: &[u8]) -> Result<EmbeddedJpeg> {
    checked_slice(data, 0, 8)?;
    let endian = match &data[0..2] {
        b"II" => Endian::Little,
        b"MM" => Endian::Big,
        _ => bail!("not a TIFF-based ARW file"),
    };
    if read_u16(data, 2, endian)? != 42 {
        bail!("invalid TIFF magic number");
    }
    let mut ifd_offset = read_u32(data, 4, endian)?;
    let mut visited = HashSet::new();
    let mut candidates = Vec::new();

    for ifd_index in 0..MAX_IFD_COUNT {
        if ifd_offset == 0 {
            break;
        }
        if !visited.insert(ifd_offset) {
            bail!("cyclic TIFF directory chain at offset {ifd_offset}");
        }

        let offset = usize::try_from(ifd_offset)?;
        let entry_count = usize::from(read_u16(data, offset, endian)?);
        let entries_start = offset
            .checked_add(2)
            .ok_or_else(|| anyhow::anyhow!("TIFF directory offset overflow"))?;
        let entries_size = entry_count
            .checked_mul(12)
            .ok_or_else(|| anyhow::anyhow!("TIFF directory size overflow"))?;
        let next_offset_position = entries_start
            .checked_add(entries_size)
            .ok_or_else(|| anyhow::anyhow!("TIFF directory size overflow"))?;
        checked_slice(data, next_offset_position, 4)?;

        let mut jpeg_offset = None;
        let mut jpeg_length = None;
        for entry_index in 0..entry_count {
            let entry_offset = entries_start + entry_index * 12;
            let tag = read_u16(data, entry_offset, endian)?;
            match tag {
                0x0201 => jpeg_offset = read_single_unsigned(data, entry_offset, endian),
                0x0202 => jpeg_length = read_single_unsigned(data, entry_offset, endian),
                _ => {}
            }
        }

        if let (Some(start), Some(length)) = (jpeg_offset, jpeg_length) {
            let start = usize::try_from(start)?;
            let length = usize::try_from(length)?;
            if let Some(end) = start.checked_add(length)
                && let Some(jpeg) = data.get(start..end)
                && let Ok((width, height)) = dimensions(jpeg)
            {
                candidates.push(EmbeddedJpeg {
                    range: start..end,
                    width,
                    height,
                    ifd_index,
                });
            }
        }

        ifd_offset = read_u32(data, next_offset_position, endian)?;
    }

    candidates
        .into_iter()
        .max_by_key(|candidate| {
            (
                u64::from(candidate.width) * u64::from(candidate.height),
                candidate.range.len(),
            )
        })
        .ok_or_else(|| anyhow::anyhow!("no valid embedded JPEG found"))
}

fn read_single_unsigned(data: &[u8], entry_offset: usize, endian: Endian) -> Option<u32> {
    let field_type = read_u16(data, entry_offset + 2, endian).ok()?;
    let count = read_u32(data, entry_offset + 4, endian).ok()?;
    if count != 1 {
        return None;
    }

    match field_type {
        1 => data.get(entry_offset + 8).copied().map(u32::from),
        3 => read_u16(data, entry_offset + 8, endian).ok().map(u32::from),
        4 => read_u32(data, entry_offset + 8, endian).ok(),
        _ => None,
    }
}

fn read_u16(data: &[u8], offset: usize, endian: Endian) -> Result<u16> {
    let bytes: [u8; 2] = checked_slice(data, offset, 2)?.try_into()?;
    Ok(match endian {
        Endian::Little => u16::from_le_bytes(bytes),
        Endian::Big => u16::from_be_bytes(bytes),
    })
}

fn read_u32(data: &[u8], offset: usize, endian: Endian) -> Result<u32> {
    let bytes: [u8; 4] = checked_slice(data, offset, 4)?.try_into()?;
    Ok(match endian {
        Endian::Little => u32::from_le_bytes(bytes),
        Endian::Big => u32::from_be_bytes(bytes),
    })
}

fn checked_slice(data: &[u8], offset: usize, length: usize) -> Result<&[u8]> {
    let end = offset
        .checked_add(length)
        .ok_or_else(|| anyhow::anyhow!("file offset overflow"))?;
    data.get(offset..end)
        .ok_or_else(|| anyhow::anyhow!("truncated TIFF data at offset {offset}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn chooses_largest_top_level_jpeg() {
        let small = fake_jpeg(160, 120);
        let medium = fake_jpeg(1616, 1080);
        let full = fake_jpeg(6192, 4128);
        let data = fake_arw(&[&medium, &small, &full]);

        let selected = find_camera_jpeg(&data).unwrap();

        assert_eq!((selected.width, selected.height), (6192, 4128));
        assert_eq!(selected.ifd_index, 2);
        assert_eq!(&data[selected.range], full);
    }

    #[test]
    fn rejects_out_of_bounds_candidate() {
        let mut data = fake_arw(&[&fake_jpeg(160, 120)]);
        data[18..22].copy_from_slice(&u32::MAX.to_le_bytes());

        let error = find_camera_jpeg(&data).unwrap_err();

        assert!(error.to_string().contains("no valid embedded JPEG"));
    }

    /// Builds a TIFF-structured ARW with one IFD per JPEG, in the given order.
    pub(crate) fn fake_arw(jpegs: &[&[u8]]) -> Vec<u8> {
        let ifd_size = 2 + 2 * 12 + 4;
        let mut data = vec![0; 8 + ifd_size * jpegs.len()];
        data[0..2].copy_from_slice(b"II");
        data[2..4].copy_from_slice(&42_u16.to_le_bytes());
        data[4..8].copy_from_slice(&8_u32.to_le_bytes());

        let mut jpeg_offset = data.len();
        for (index, jpeg) in jpegs.iter().enumerate() {
            let ifd_offset = 8 + index * ifd_size;
            data[ifd_offset..ifd_offset + 2].copy_from_slice(&2_u16.to_le_bytes());
            write_entry(&mut data, ifd_offset + 2, 0x0201, jpeg_offset as u32);
            write_entry(&mut data, ifd_offset + 14, 0x0202, jpeg.len() as u32);
            let next = if index + 1 < jpegs.len() {
                (ifd_offset + ifd_size) as u32
            } else {
                0
            };
            data[ifd_offset + 26..ifd_offset + 30].copy_from_slice(&next.to_le_bytes());
            jpeg_offset += jpeg.len();
        }
        for jpeg in jpegs {
            data.extend_from_slice(jpeg);
        }
        data
    }

    fn write_entry(data: &mut [u8], offset: usize, tag: u16, value: u32) {
        data[offset..offset + 2].copy_from_slice(&tag.to_le_bytes());
        data[offset + 2..offset + 4].copy_from_slice(&4_u16.to_le_bytes());
        data[offset + 4..offset + 8].copy_from_slice(&1_u32.to_le_bytes());
        data[offset + 8..offset + 12].copy_from_slice(&value.to_le_bytes());
    }

    /// Builds a minimal JPEG: SOI, a frame header with the given size, EOI.
    pub(crate) fn fake_jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08];
        jpeg.extend_from_slice(&height.to_be_bytes());
        jpeg.extend_from_slice(&width.to_be_bytes());
        jpeg.extend_from_slice(&[3, 1, 0x21, 0, 2, 0x11, 1, 3, 0x11, 1]);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        jpeg
    }
}
