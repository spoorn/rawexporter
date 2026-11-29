//! Sony RAW (ARW) files: the camera-rendered JPEGs embedded in them, and their orientation. ARW is
//! TIFF-based, and its chain of TIFF directories points at each embedded JPEG. An a6700 ARW holds
//! a 160x120 thumbnail, a 1616x1080 preview and a full-size 6192x4128 JPEG.

use std::collections::HashSet;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::ops::Range;

use anyhow::{Result, anyhow, bail};

use crate::info::DateTaken;
use crate::jpeg;

const MAX_IFD_COUNT: usize = 64;
const TAG_ORIENTATION: u16 = 0x0112;
const TAG_JPEG_OFFSET: u16 = 0x0201;
const TAG_JPEG_LENGTH: u16 = 0x0202;
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_DATE_TIME_ORIGINAL: u16 = 0x9003;
const TAG_DATE_TIME_DIGITIZED: u16 = 0x9004;

#[derive(Debug, Clone, Copy)]
enum Endian {
    Little,
    Big,
}

/// A JPEG embedded in an ARW: where it is, its size, and which TIFF directory points at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedJpeg {
    pub range: Range<u64>,
    pub width: u32,
    pub height: u32,
    pub ifd_index: usize,
}

impl EmbeddedJpeg {
    pub fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// What an ARW holds besides the sensor data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArwContents {
    /// Every valid embedded JPEG, in directory order. Pointers outside the file, and data that
    /// isn't a JPEG, are left out.
    pub jpegs: Vec<EmbeddedJpeg>,
    /// The EXIF orientation in the first directory; 1, upright, when it's missing.
    pub orientation: u16,
    /// When the photo was taken, from the EXIF directory the first directory points at.
    pub taken: Option<DateTaken>,
}

impl ArwContents {
    /// The largest embedded JPEG; on an a6700, the full-size one.
    pub fn largest(&self) -> Option<&EmbeddedJpeg> {
        self.jpegs
            .iter()
            .max_by_key(|jpeg| (jpeg.area(), jpeg.range.end - jpeg.range.start))
    }
}

/// Reads an ARW's directory chain. Only the directories and the embedded JPEGs' headers are read,
/// by seeking to them, so wrap a file in a `BufReader`.
pub fn read_arw<R: Read + Seek>(reader: &mut R) -> Result<ArwContents> {
    let len = reader.seek(SeekFrom::End(0))?;
    let mut tiff = Tiff {
        reader,
        len,
        endian: Endian::Little,
    };
    let header = tiff.read_at(0, 8)?;
    tiff.endian = match &header[0..2] {
        b"II" => Endian::Little,
        b"MM" => Endian::Big,
        _ => bail!("not a TIFF-based ARW file"),
    };
    if tiff.u16(&header[2..4]) != 42 {
        bail!("invalid TIFF magic number");
    }

    let mut contents = ArwContents {
        jpegs: Vec::new(),
        orientation: 1,
        taken: None,
    };
    let mut exif_directory = None;
    let mut visited = HashSet::new();
    let mut ifd_offset = u64::from(tiff.u32(&header[4..8]));
    for ifd_index in 0..MAX_IFD_COUNT {
        if ifd_offset == 0 {
            break;
        }
        if !visited.insert(ifd_offset) {
            bail!("cyclic TIFF directory chain at offset {ifd_offset}");
        }

        let count = tiff.read_at(ifd_offset, 2)?;
        let count = usize::from(tiff.u16(&count));
        let directory = tiff.read_at(ifd_offset + 2, count * 12 + 4)?;
        let (entries, next) = directory.split_at(count * 12);
        let (mut jpeg_offset, mut jpeg_length) = (None, None);
        for entry in entries.chunks_exact(12) {
            match tiff.u16(&entry[0..2]) {
                TAG_JPEG_OFFSET => jpeg_offset = tiff.single_unsigned(entry),
                TAG_JPEG_LENGTH => jpeg_length = tiff.single_unsigned(entry),
                TAG_ORIENTATION if ifd_index == 0 => {
                    if let Some(orientation) = tiff
                        .single_unsigned(entry)
                        .and_then(|value| u16::try_from(value).ok())
                    {
                        contents.orientation = orientation;
                    }
                }
                TAG_EXIF_IFD if ifd_index == 0 => exif_directory = tiff.single_unsigned(entry),
                _ => {}
            }
        }

        if let (Some(start), Some(length)) = (jpeg_offset, jpeg_length) {
            let range = u64::from(start)..u64::from(start) + u64::from(length);
            if range.end <= len
                && let Ok((width, height)) = jpeg::dimensions_at(&mut *tiff.reader, range.clone())
            {
                contents.jpegs.push(EmbeddedJpeg {
                    range,
                    width,
                    height,
                    ifd_index,
                });
            }
        }
        ifd_offset = u64::from(tiff.u32(next));
    }
    contents.taken = exif_directory.and_then(|offset| tiff.date_taken(u64::from(offset)));
    Ok(contents)
}

/// Finds the largest embedded JPEG in an ARW held in memory.
pub fn find_camera_jpeg(data: &[u8]) -> Result<EmbeddedJpeg> {
    read_arw(&mut Cursor::new(data))?
        .largest()
        .cloned()
        .ok_or_else(|| anyhow!("no valid embedded JPEG found"))
}

/// Reads a TIFF file's numbers in its byte order, never past the end of the file.
struct Tiff<'a, R> {
    reader: &'a mut R,
    len: u64,
    endian: Endian,
}

impl<R: Read + Seek> Tiff<'_, R> {
    /// Reads `count` bytes at `offset`, failing unless they're all in the file.
    fn read_at(&mut self, offset: u64, count: usize) -> Result<Vec<u8>> {
        let in_file = offset
            .checked_add(count as u64)
            .is_some_and(|end| end <= self.len);
        if !in_file {
            bail!("truncated TIFF data at offset {offset}");
        }
        self.reader.seek(SeekFrom::Start(offset))?;
        let mut bytes = vec![0; count];
        self.reader.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn u16(&self, bytes: &[u8]) -> u16 {
        let bytes = [bytes[0], bytes[1]];
        match self.endian {
            Endian::Little => u16::from_le_bytes(bytes),
            Endian::Big => u16::from_be_bytes(bytes),
        }
    }

    fn u32(&self, bytes: &[u8]) -> u32 {
        let bytes = [bytes[0], bytes[1], bytes[2], bytes[3]];
        match self.endian {
            Endian::Little => u32::from_le_bytes(bytes),
            Endian::Big => u32::from_be_bytes(bytes),
        }
    }

    /// The value of a 12-byte directory entry that holds a single unsigned number.
    fn single_unsigned(&self, entry: &[u8]) -> Option<u32> {
        if self.u32(&entry[4..8]) != 1 {
            return None;
        }
        match self.u16(&entry[2..4]) {
            1 => Some(u32::from(entry[8])),
            3 => Some(u32::from(self.u16(&entry[8..10]))),
            // 13 is a directory's offset, as some files type the EXIF directory's pointer.
            4 | 13 => Some(self.u32(&entry[8..12])),
            _ => None,
        }
    }

    /// When the photo was taken, from the EXIF directory at `offset`: `DateTimeOriginal`, or else
    /// `DateTimeDigitized`. A missing or damaged directory gives `None`.
    fn date_taken(&mut self, offset: u64) -> Option<DateTaken> {
        let count = self.read_at(offset, 2).ok()?;
        let count = usize::from(self.u16(&count));
        let entries = self.read_at(offset + 2, count * 12).ok()?;
        for tag in [TAG_DATE_TIME_ORIGINAL, TAG_DATE_TIME_DIGITIZED] {
            let Some(entry) = entries
                .chunks_exact(12)
                .find(|entry| self.u16(&entry[0..2]) == tag)
            else {
                continue;
            };
            // ASCII, long enough for `YYYY:MM:DD HH:MM:SS`, so too long to sit in the entry.
            let length = self.u32(&entry[4..8]);
            if self.u16(&entry[2..4]) != 2 || !(19..=64).contains(&length) {
                continue;
            }
            let at = u64::from(self.u32(&entry[8..12]));
            if let Some(date) = self
                .read_at(at, length as usize)
                .ok()
                .and_then(|text| DateTaken::from_exif(&text))
            {
                return Some(date);
            }
        }
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn bytes_of<'a>(data: &'a [u8], jpeg: &EmbeddedJpeg) -> &'a [u8] {
        let start = usize::try_from(jpeg.range.start).unwrap();
        let end = usize::try_from(jpeg.range.end).unwrap();
        &data[start..end]
    }

    #[test]
    fn chooses_largest_top_level_jpeg() {
        let small = fake_jpeg(160, 120);
        let medium = fake_jpeg(1616, 1080);
        let full = fake_jpeg(6192, 4128);
        let data = fake_arw(&[&medium, &small, &full]);

        let selected = find_camera_jpeg(&data).unwrap();

        assert_eq!((selected.width, selected.height), (6192, 4128));
        assert_eq!(selected.ifd_index, 2);
        assert_eq!(bytes_of(&data, &selected), full);
    }

    #[test]
    fn rejects_out_of_bounds_candidate() {
        let mut data = fake_arw(&[&fake_jpeg(160, 120)]);
        data[18..22].copy_from_slice(&u32::MAX.to_le_bytes());

        let error = find_camera_jpeg(&data).unwrap_err();

        assert!(error.to_string().contains("no valid embedded JPEG"));
    }

    #[test]
    fn lists_every_embedded_jpeg_in_directory_order() {
        let data = fake_arw(&[
            &fake_jpeg(1616, 1080),
            &fake_jpeg(160, 120),
            &fake_jpeg(6192, 4128),
        ]);

        let contents = read_arw(&mut Cursor::new(&data)).unwrap();

        let sizes: Vec<(u32, u32, usize)> = contents
            .jpegs
            .iter()
            .map(|jpeg| (jpeg.width, jpeg.height, jpeg.ifd_index))
            .collect();
        assert_eq!(sizes, [(1616, 1080, 0), (160, 120, 1), (6192, 4128, 2)]);
        assert_eq!(contents.orientation, 1);
    }

    #[test]
    fn reads_the_orientation_of_the_first_directory() {
        let data = fake_arw_with_orientation(&[&fake_jpeg(1616, 1080)], Some(6));

        let contents = read_arw(&mut Cursor::new(&data)).unwrap();

        assert_eq!(contents.orientation, 6);
        assert_eq!(contents.jpegs.len(), 1);
    }

    #[test]
    fn fails_on_truncated_and_cyclic_files() {
        let data = fake_arw(&[&fake_jpeg(160, 120)]);
        assert!(read_arw(&mut Cursor::new(&data[..12])).is_err());
        assert!(read_arw(&mut Cursor::new(&data[..4])).is_err());

        // Point the only directory's next-directory offset back at itself.
        let mut cyclic = data.clone();
        cyclic[34..38].copy_from_slice(&8_u32.to_le_bytes());
        let error = read_arw(&mut Cursor::new(&cyclic)).unwrap_err();
        assert!(error.to_string().contains("cyclic"));
    }

    /// The committed a6700 fixture ends before its full-size JPEG, so the pointer to that one has
    /// to be skipped.
    #[test]
    fn reads_a_real_a6700_file_cut_short() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/a6700.arw");
        let mut reader = std::io::BufReader::new(std::fs::File::open(path).unwrap());

        let contents = read_arw(&mut reader).unwrap();

        let sizes: Vec<(u32, u32, usize)> = contents
            .jpegs
            .iter()
            .map(|jpeg| (jpeg.width, jpeg.height, jpeg.ifd_index))
            .collect();
        assert_eq!(sizes, [(1616, 1080, 0), (160, 120, 1)]);
        assert_eq!(contents.orientation, 1);
        assert_eq!(
            contents.taken,
            Some(DateTaken {
                year: 2026,
                month: 8,
                day: 2,
                hour: 16,
                minute: 10,
                second: 52,
            })
        );
    }

    /// Builds a TIFF-structured ARW with one directory per JPEG, in the given order.
    pub(crate) fn fake_arw(jpegs: &[&[u8]]) -> Vec<u8> {
        fake_arw_with_orientation(jpegs, None)
    }

    /// Like [`fake_arw`], with an orientation tag in the first directory.
    pub(crate) fn fake_arw_with_orientation(jpegs: &[&[u8]], orientation: Option<u16>) -> Vec<u8> {
        let entry_counts: Vec<usize> = (0..jpegs.len())
            .map(|index| 2 + usize::from(index == 0 && orientation.is_some()))
            .collect();
        let ifd_sizes: Vec<usize> = entry_counts
            .iter()
            .map(|count| 2 + count * 12 + 4)
            .collect();
        let mut data = vec![0; 8 + ifd_sizes.iter().sum::<usize>()];
        data[0..2].copy_from_slice(b"II");
        data[2..4].copy_from_slice(&42_u16.to_le_bytes());
        data[4..8].copy_from_slice(&8_u32.to_le_bytes());

        let mut ifd_offset = 8;
        let mut jpeg_offset = data.len();
        for (index, jpeg) in jpegs.iter().enumerate() {
            let count = entry_counts[index];
            data[ifd_offset..ifd_offset + 2].copy_from_slice(&(count as u16).to_le_bytes());
            let mut entry = ifd_offset + 2;
            if index == 0
                && let Some(orientation) = orientation
            {
                write_entry(&mut data, entry, TAG_ORIENTATION, 3, u32::from(orientation));
                entry += 12;
            }
            write_entry(&mut data, entry, TAG_JPEG_OFFSET, 4, jpeg_offset as u32);
            write_entry(&mut data, entry + 12, TAG_JPEG_LENGTH, 4, jpeg.len() as u32);
            let next = if index + 1 < jpegs.len() {
                (ifd_offset + ifd_sizes[index]) as u32
            } else {
                0
            };
            let next_at = ifd_offset + 2 + count * 12;
            data[next_at..next_at + 4].copy_from_slice(&next.to_le_bytes());
            ifd_offset += ifd_sizes[index];
            jpeg_offset += jpeg.len();
        }
        for jpeg in jpegs {
            data.extend_from_slice(jpeg);
        }
        data
    }

    /// Writes a little-endian directory entry holding one value: a SHORT (type 3) or LONG (4).
    fn write_entry(data: &mut [u8], offset: usize, tag: u16, field_type: u16, value: u32) {
        data[offset..offset + 2].copy_from_slice(&tag.to_le_bytes());
        data[offset + 2..offset + 4].copy_from_slice(&field_type.to_le_bytes());
        data[offset + 4..offset + 8].copy_from_slice(&1_u32.to_le_bytes());
        if field_type == 3 {
            data[offset + 8..offset + 10].copy_from_slice(&(value as u16).to_le_bytes());
        } else {
            data[offset + 8..offset + 12].copy_from_slice(&value.to_le_bytes());
        }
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
