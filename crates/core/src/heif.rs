//! HEIF images (`.HIF`, `.HEIC`). A HEIF file is a tree of ISO base media boxes. Its `meta` box
//! lists the items in the file, pictures and metadata such as Exif. For each item it says where
//! its bytes are (`iloc`), which properties it has (`iprp`: its size, rotation and colour, and the
//! configuration its HEVC decoder needs), and how items refer to each other (`iref`: the
//! thumbnails of a picture, the tiles of a grid).
//!
//! An a6700 HIF holds the full-size 6192x4128 picture as a 2x2 grid of HEVC tiles, a 1616x1080
//! HEVC preview, a 320x212 HEVC thumbnail and a 160x120 JPEG thumbnail. Each HEVC picture is coded
//! at a size padded to whole coding blocks, 320x256 for the thumbnail, and cropped to the size its
//! properties declare. HEVC is decoded by `hpvcd`, which is pure Rust, and its YCbCr made RGB
//! here (`convert`), as 8-bit RGBA to show or 16-bit RGB for an edit saved.

mod convert;

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::mem;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use hpvcd::{Cicp, FrameYuv, MatrixCoefficients, Primaries, TransferFunction, VideoDecoder};
use image::{ImageBuffer, RgbaImage, imageops};

pub(crate) use self::convert::HeifPixel;
use self::convert::{Conversion, convert_into, from_rgba8_into};

/// A picture decoded to `P` pixels.
pub(crate) type Decoded<P> = ImageBuffer<P, Vec<<P as HeifPixel>::Channel>>;

/// The largest `meta` box read. An a6700's is under 2 KB.
const MAX_META_BYTES: u64 = 16 * 1024 * 1024;
/// The largest item read. The tiles of an a6700's full-size picture are about 1.3 MB each.
const MAX_ITEM_BYTES: u64 = 256 * 1024 * 1024;
/// The largest Exif item read. An a6700's is 40 KB.
const MAX_EXIF_BYTES: u64 = 4 * 1024 * 1024;
/// The most pixels a decoded picture may have, four times an a6700's.
const MAX_PIXELS: u64 = 100_000_000;
const MAX_GRID_TILES: usize = 1024;
/// An a6700 grid has four tiles. Keep at most that many decoders in memory for any one grid.
pub(crate) const MAX_TILE_THREADS: usize = 4;

/// A picture in a HEIF file, as its properties describe it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub id: u32,
    /// The width as stored, before the transforms.
    pub width: u32,
    /// The height as stored, before the transforms.
    pub height: u32,
    /// The rotation and mirroring that turn the stored picture the right way up, in order.
    pub transforms: Vec<Transform>,
    is_grid: bool,
}

impl Picture {
    /// The size shown: the stored size, turned by the transforms.
    pub fn shown_size(&self) -> (u32, u32) {
        let quarter_turns: u32 = self
            .transforms
            .iter()
            .map(|transform| match transform {
                Transform::Rotate(turns) => u32::from(*turns),
                _ => 0,
            })
            .sum();
        if quarter_turns % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// A transform of a HEIF picture, from its `irot` and `imir` properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transform {
    /// Quarter turns anticlockwise, from 1 to 3.
    Rotate(u8),
    /// Top and bottom swap: mirroring with axis 0, as libheif reads it.
    FlipTopBottom,
    /// Left and right swap: mirroring with axis 1.
    FlipLeftRight,
}

/// What a HEIF file's `meta` box says about the items in it.
#[derive(Debug)]
pub struct HeifFile {
    len: u64,
    primary: u32,
    items: HashMap<u32, Item>,
    properties: Vec<Property>,
    references: Vec<Reference>,
    /// Where the `idat` box's data is in the file, as offset and length, for items stored there.
    idat: Option<(u64, u64)>,
}

#[derive(Debug, Default)]
struct Item {
    kind: [u8; 4],
    location: Option<Location>,
    /// Indexes into the file's properties, in the order the item lists them.
    properties: Vec<usize>,
}

#[derive(Debug)]
struct Location {
    in_idat: bool,
    /// The offset and length of each extent. A length of 0 runs to the end.
    extents: Vec<(u64, u64)>,
}

#[derive(Debug)]
enum Property {
    Size(u32, u32),
    HevcConfig(Vec<u8>),
    Rotation(u8),
    Mirror(u8),
    Colour(Cicp),
    Other,
}

#[derive(Debug)]
struct Reference {
    kind: [u8; 4],
    from: u32,
    to: Vec<u32>,
}

/// Reads a HEIF file's `meta` box. Only the top-level box headers and that box are read, by
/// seeking to them, so wrap a file in a `BufReader`.
pub fn read_heif<R: Read + Seek>(reader: &mut R) -> Result<HeifFile> {
    let len = reader.seek(SeekFrom::End(0))?;
    let mut position = 0;
    loop {
        ensure!(len.saturating_sub(position) >= 8, "no meta box");
        let header = read_at(reader, len, position, 8)?;
        let mut header = Bytes::new(&header);
        let size = header.u32()?;
        let kind = header.fourcc()?;
        let (size, header_len) = match size {
            0 => (len - position, 8),
            1 => (
                Bytes::new(&read_at(reader, len, position + 8, 8)?).u64()?,
                16,
            ),
            size => (u64::from(size), 8),
        };
        ensure!(size >= header_len, "invalid box size at offset {position}");
        if &kind == b"meta" {
            ensure!(size <= MAX_META_BYTES, "the meta box is too large");
            let body_len = usize::try_from(size - header_len)?;
            let body = read_at(reader, len, position + header_len, body_len)?;
            return parse_meta(&body, position + header_len, len);
        }
        position = position
            .checked_add(size)
            .ok_or_else(|| anyhow!("invalid box size at offset {position}"))?;
    }
}

impl HeifFile {
    /// The main picture.
    pub fn primary(&self) -> Result<Picture> {
        self.picture(self.primary)
            .context("unable to read the main picture")
    }

    /// The main picture's built-in thumbnails that can be decoded. A JPEG one is left out.
    pub fn thumbnails(&self) -> Vec<Picture> {
        self.references
            .iter()
            .filter(|reference| &reference.kind == b"thmb" && reference.to.contains(&self.primary))
            .filter_map(|reference| self.picture(reference.from).ok())
            .collect()
    }

    /// The main picture's Exif metadata, as TIFF data, if it has any that can be read.
    pub fn exif<R: Read + Seek>(&self, reader: &mut R) -> Option<Vec<u8>> {
        let id = self
            .references
            .iter()
            .filter(|reference| &reference.kind == b"cdsc" && reference.to.contains(&self.primary))
            .map(|reference| reference.from)
            .find(|id| self.items.get(id).is_some_and(|item| &item.kind == b"Exif"))?;
        let data = self.read_item(reader, id, MAX_EXIF_BYTES).ok()?;
        // The item starts with the distance from its next byte to the TIFF header.
        let mut item = Bytes::new(&data);
        let offset = usize::try_from(item.u32().ok()?).ok()?;
        item.rest().get(offset..).map(<[u8]>::to_vec)
    }

    /// Decodes a picture as 8-bit RGBA, cropped to its declared size and the right way up. For a
    /// grid, `max_tile_threads` includes the calling thread; one decodes all its tiles in
    /// sequence, and with more, each tile's colours are made on the cores the tiles decoding
    /// beside it leave. A picture that isn't a grid gets a decoder with that many threads of its
    /// own, which it shares work out to only for a stream coded in wavefronts and for the filters
    /// of a large picture, and its colours are made on as many.
    pub fn decode<R: Read + Seek>(
        &self,
        reader: &mut R,
        picture: &Picture,
        max_tile_threads: usize,
    ) -> Result<RgbaImage> {
        self.decode_as(reader, picture, max_tile_threads)
    }

    /// [`HeifFile::decode`] as `P` pixels: 16-bit RGB keeps all of a 10-bit picture.
    pub(crate) fn decode_as<P: HeifPixel, R: Read + Seek>(
        &self,
        reader: &mut R,
        picture: &Picture,
        max_tile_threads: usize,
    ) -> Result<Decoded<P>> {
        ensure!(
            u64::from(picture.width) * u64::from(picture.height) <= MAX_PIXELS,
            "the {}x{} picture is too large",
            picture.width,
            picture.height
        );
        let image = if picture.is_grid {
            self.decode_grid(reader, picture, max_tile_threads)?
        } else {
            let stream = self.hevc_stream(reader, picture.id)?;
            let threads = max_tile_threads.clamp(1, MAX_TILE_THREADS);
            let mut image = Decoded::<P>::new(picture.width, picture.height);
            let mut rows = rows_of(&mut image);
            self.decode_hevc::<P>(picture, &stream, threads, threads, &mut rows)?;
            drop(rows);
            image
        };
        Ok(apply_transforms(image, &picture.transforms))
    }

    fn picture(&self, id: u32) -> Result<Picture> {
        let item = self
            .items
            .get(&id)
            .ok_or_else(|| anyhow!("item {id} isn't listed"))?;
        let is_grid = match &item.kind {
            b"hvc1" => false,
            b"grid" => true,
            kind => bail!(
                "item {id} is a {} picture, which isn't supported",
                String::from_utf8_lossy(kind)
            ),
        };
        let mut size = None;
        let mut transforms = Vec::new();
        for property in self.properties_of(id) {
            match *property {
                Property::Size(width, height) => size = Some((width, height)),
                Property::Rotation(0) => {}
                Property::Rotation(turns) => transforms.push(Transform::Rotate(turns)),
                Property::Mirror(0) => transforms.push(Transform::FlipTopBottom),
                Property::Mirror(_) => transforms.push(Transform::FlipLeftRight),
                _ => {}
            }
        }
        let (width, height) = size.ok_or_else(|| anyhow!("item {id} has no size"))?;
        ensure!(width > 0 && height > 0, "item {id} is empty");
        Ok(Picture {
            id,
            width,
            height,
            transforms,
            is_grid,
        })
    }

    fn properties_of(&self, id: u32) -> impl Iterator<Item = &Property> {
        self.items
            .get(&id)
            .into_iter()
            .flat_map(|item| item.properties.iter())
            .filter_map(|&index| self.properties.get(index))
    }

    /// Reads an item's compressed stream. Only this part needs the shared seekable reader.
    fn hevc_stream<R: Read + Seek>(&self, reader: &mut R, id: u32) -> Result<Vec<u8>> {
        let config = self
            .properties_of(id)
            .find_map(|property| match property {
                Property::HevcConfig(config) => Some(config.as_slice()),
                _ => None,
            })
            .ok_or_else(|| anyhow!("item {id} has no HEVC configuration"))?;
        annex_b(config, &self.read_item(reader, id, MAX_ITEM_BYTES)?)
            .with_context(|| format!("item {id} has invalid HEVC data"))
    }

    /// Decodes a stream with a decoder of `threads` threads, and makes the pixels of `rows`, the
    /// item's rows from the top, as far across as each reaches, on up to `colour_threads`
    /// threads. The item's declared size crops the padding the decoded picture has, as stored.
    fn decode_hevc<P: HeifPixel>(
        &self,
        picture: &Picture,
        stream: &[u8],
        threads: usize,
        colour_threads: usize,
        rows: &mut [&mut [P::Channel]],
    ) -> Result<()> {
        let (id, width, height) = (picture.id, picture.width, picture.height);
        let colour = self.properties_of(id).find_map(|property| match property {
            Property::Colour(colour) => Some(*colour),
            _ => None,
        });
        let frame = decode_frame(stream, colour, threads)
            .with_context(|| format!("unable to decode item {id}"))?;
        let (coded_width, coded_height) = (frame.width, frame.height);
        ensure!(
            coded_width >= width && coded_height >= height,
            "item {id} decodes to {coded_width}x{coded_height}, smaller than its {width}x{height}"
        );
        let channels = usize::from(P::CHANNEL_COUNT);
        ensure!(
            rows.len() <= height as usize
                && rows
                    .iter()
                    .all(|row| row.len() <= width as usize * channels),
            "item {id} has fewer pixels than were asked for"
        );
        let size = (coded_width as usize, coded_height as usize);
        match &frame.samples {
            Samples::Yuv(yuv, conversion) => {
                convert_into::<P>(yuv, conversion, rows, colour_threads)
            }
            Samples::Rgba(rgba) => from_rgba8_into::<P>(rgba, size, rows),
        }
        .with_context(|| format!("unable to decode item {id}"))
    }

    /// Decodes a grid of HEVC tiles into one picture. Each tile's colour is converted alone, so
    /// at a tile's right edge its last colour sample stands alone, as at the picture's. Its
    /// pixels go straight into the picture, as far as it covers it.
    fn decode_grid<P: HeifPixel, R: Read + Seek>(
        &self,
        reader: &mut R,
        grid: &Picture,
        max_tile_threads: usize,
    ) -> Result<Decoded<P>> {
        let data = self.read_item(reader, grid.id, MAX_ITEM_BYTES)?;
        let mut layout = Bytes::new(&data);
        layout.u8()?;
        let flags = layout.u8()?;
        let rows = u32::from(layout.u8()?) + 1;
        let columns = u32::from(layout.u8()?) + 1;
        let (width, height) = if flags & 1 == 0 {
            (u32::from(layout.u16()?), u32::from(layout.u16()?))
        } else {
            (layout.u32()?, layout.u32()?)
        };
        ensure!(
            (width, height) == (grid.width, grid.height),
            "the grid's {width}x{height} layout doesn't match its {}x{} size",
            grid.width,
            grid.height
        );
        let tiles = self
            .references
            .iter()
            .find(|reference| &reference.kind == b"dimg" && reference.from == grid.id)
            .map_or(&[][..], |reference| reference.to.as_slice());
        ensure!(
            tiles.len() <= MAX_GRID_TILES && tiles.len() as u64 == u64::from(rows * columns),
            "the grid has {} tiles for {columns}x{rows}",
            tiles.len()
        );
        let first = self.picture(tiles[0])?;
        let (tile_width, tile_height) = (first.width, first.height);
        let tile_pixels = u64::from(tile_width) * u64::from(tile_height);
        ensure!(tile_pixels <= MAX_PIXELS, "the grid's tiles are too large");
        ensure!(
            u64::from(tile_width) * u64::from(columns) >= u64::from(width)
                && u64::from(tile_height) * u64::from(rows) >= u64::from(height),
            "the grid's tiles don't cover it"
        );
        let mut canvas = Decoded::<P>::new(width, height);
        let mut parts = tile_parts(&mut canvas, columns, (tile_width, tile_height), tiles.len());
        let cores = thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1);
        let threads = cores
            .min(max_tile_threads.clamp(1, MAX_TILE_THREADS))
            .min((MAX_PIXELS / tile_pixels) as usize);
        // A tile's colours are made on the cores the tiles decoding beside it leave it, unless
        // the caller does all the work on its own thread.
        let colour_threads = if max_tile_threads > 1 {
            (cores / threads).max(1)
        } else {
            1
        };
        // Read tiles on this thread. Each worker owns just one stream, and makes its tile's
        // pixels in the picture, so even a grid with hundreds of tiles holds no more than one
        // batch of them decoded at once.
        for (batch_index, batch) in tiles.chunks(threads).enumerate() {
            thread::scope(|scope| -> Result<()> {
                let mut workers = Vec::new();
                for (offset, &id) in batch.iter().enumerate() {
                    let picture = self.picture(id)?;
                    ensure!(
                        !picture.is_grid
                            && (picture.width, picture.height) == (tile_width, tile_height),
                        "the grid's tiles differ"
                    );
                    let stream = self.hevc_stream(reader, id)?;
                    let mut rows = mem::take(&mut parts[batch_index * threads + offset]);
                    // The tiles are decoded side by side already: each takes one thread.
                    let mut decode = move || {
                        self.decode_hevc::<P>(&picture, &stream, 1, colour_threads, &mut rows)
                    };
                    if offset + 1 == batch.len() {
                        // Decode the last tile here. A one-thread budget spawns no workers.
                        decode()?;
                    } else {
                        let worker = thread::Builder::new()
                            .spawn_scoped(scope, decode)
                            .context("unable to start a HEIF tile decoder")?;
                        workers.push(worker);
                    }
                }
                for worker in workers {
                    worker
                        .join()
                        .map_err(|_| anyhow!("a HEIF tile decoder panicked"))??;
                }
                Ok(())
            })?;
        }
        drop(parts);
        Ok(canvas)
    }

    /// An item's bytes, from the file or from the `idat` box, if there are at most `limit`.
    fn read_item<R: Read + Seek>(&self, reader: &mut R, id: u32, limit: u64) -> Result<Vec<u8>> {
        let location = self
            .items
            .get(&id)
            .and_then(|item| item.location.as_ref())
            .ok_or_else(|| anyhow!("item {id} has no data"))?;
        let (area_start, area_len) = if location.in_idat {
            self.idat
                .ok_or_else(|| anyhow!("item {id} is in a missing idat box"))?
        } else {
            (0, self.len)
        };
        let mut data = Vec::new();
        for &(offset, length) in &location.extents {
            let length = match length {
                0 => area_len.saturating_sub(offset),
                length => length,
            };
            let in_area = offset
                .checked_add(length)
                .is_some_and(|end| end <= area_len);
            ensure!(in_area, "item {id} runs past the end of the file");
            ensure!(
                data.len() as u64 + length <= limit,
                "item {id} is too large"
            );
            let bytes = read_at(
                reader,
                self.len,
                area_start + offset,
                usize::try_from(length)?,
            )?;
            data.extend_from_slice(&bytes);
        }
        Ok(data)
    }
}

fn parse_meta(meta: &[u8], meta_offset: u64, len: u64) -> Result<HeifFile> {
    let mut file = HeifFile {
        len,
        primary: 0,
        items: HashMap::new(),
        properties: Vec::new(),
        references: Vec::new(),
        idat: None,
    };
    let mut body = Bytes::new(meta);
    body.full_box()?;
    let children_offset = meta_offset + 4;
    let mut has_primary = false;
    for child in boxes(body.rest())? {
        let mut body = Bytes::new(child.body);
        match &child.kind {
            b"hdlr" => {
                body.full_box()?;
                body.u32()?;
                ensure!(&body.fourcc()? == b"pict", "the file holds no pictures");
            }
            b"pitm" => {
                let (version, _) = body.full_box()?;
                file.primary = if version == 0 {
                    u32::from(body.u16()?)
                } else {
                    body.u32()?
                };
                has_primary = true;
            }
            b"iinf" => parse_iinf(&mut file, body)?,
            b"iloc" => parse_iloc(&mut file, body)?,
            b"iref" => parse_iref(&mut file, body)?,
            b"iprp" => parse_iprp(&mut file, child.body)?,
            b"idat" => {
                let start = children_offset + child.offset as u64;
                file.idat = Some((start, child.body.len() as u64));
            }
            _ => {}
        }
    }
    ensure!(has_primary, "no main picture is named");
    Ok(file)
}

fn parse_iinf(file: &mut HeifFile, mut body: Bytes) -> Result<()> {
    let (version, _) = body.full_box()?;
    if version == 0 {
        body.u16()?;
    } else {
        body.u32()?;
    }
    for entry in boxes(body.rest())? {
        if &entry.kind != b"infe" {
            continue;
        }
        let mut entry = Bytes::new(entry.body);
        let (version, _) = entry.full_box()?;
        // Versions before 2 name no item type.
        if version < 2 {
            continue;
        }
        let id = if version == 2 {
            u32::from(entry.u16()?)
        } else {
            entry.u32()?
        };
        entry.u16()?;
        file.items.entry(id).or_default().kind = entry.fourcc()?;
    }
    Ok(())
}

fn parse_iloc(file: &mut HeifFile, mut body: Bytes) -> Result<()> {
    let (version, _) = body.full_box()?;
    ensure!(version <= 2, "unsupported iloc version {version}");
    let sizes = body.u8()?;
    let more_sizes = body.u8()?;
    let (offset_size, length_size, base_size) = (sizes >> 4, sizes & 15, more_sizes >> 4);
    let index_size = if version >= 1 { more_sizes & 15 } else { 0 };
    let count = if version < 2 {
        u32::from(body.u16()?)
    } else {
        body.u32()?
    };
    for _ in 0..count {
        let id = if version < 2 {
            u32::from(body.u16()?)
        } else {
            body.u32()?
        };
        let method = if version >= 1 { body.u16()? & 15 } else { 0 };
        body.u16()?;
        let base = body.sized(base_size)?;
        let extent_count = body.u16()?;
        let mut extents = Vec::new();
        for _ in 0..extent_count {
            body.sized(index_size)?;
            let offset = base
                .checked_add(body.sized(offset_size)?)
                .ok_or_else(|| anyhow!("item {id} has an invalid offset"))?;
            extents.push((offset, body.sized(length_size)?));
        }
        // Method 2 points into other items, which no camera does; such items can't be read.
        let location = match method {
            0 | 1 => Some(Location {
                in_idat: method == 1,
                extents,
            }),
            _ => None,
        };
        file.items.entry(id).or_default().location = location;
    }
    Ok(())
}

fn parse_iref(file: &mut HeifFile, mut body: Bytes) -> Result<()> {
    let (version, _) = body.full_box()?;
    let wide = version != 0;
    let id = |bytes: &mut Bytes| -> Result<u32> {
        if wide {
            bytes.u32()
        } else {
            bytes.u16().map(u32::from)
        }
    };
    for reference in boxes(body.rest())? {
        let mut bytes = Bytes::new(reference.body);
        let from = id(&mut bytes)?;
        let count = bytes.u16()?;
        let to = (0..count).map(|_| id(&mut bytes)).collect::<Result<_>>()?;
        file.references.push(Reference {
            kind: reference.kind,
            from,
            to,
        });
    }
    Ok(())
}

fn parse_iprp(file: &mut HeifFile, iprp: &[u8]) -> Result<()> {
    for child in boxes(iprp)? {
        match &child.kind {
            b"ipco" => {
                for property in boxes(child.body)? {
                    // A property that can't be read only matters to an item that needs it.
                    let parsed = parse_property(&property.kind, Bytes::new(property.body));
                    file.properties.push(parsed.unwrap_or(Property::Other));
                }
            }
            b"ipma" => {
                let mut body = Bytes::new(child.body);
                let (version, flags) = body.full_box()?;
                for _ in 0..body.u32()? {
                    let id = if version < 1 {
                        u32::from(body.u16()?)
                    } else {
                        body.u32()?
                    };
                    let count = body.u8()?;
                    let item = file.items.entry(id).or_default();
                    for _ in 0..count {
                        let index = if flags & 1 == 0 {
                            usize::from(body.u8()? & 0x7F)
                        } else {
                            usize::from(body.u16()? & 0x7FFF)
                        };
                        // Index 0 means no property; the rest count from 1.
                        if let Some(index) = index.checked_sub(1) {
                            item.properties.push(index);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_property(kind: &[u8; 4], mut body: Bytes) -> Result<Property> {
    Ok(match kind {
        b"ispe" => {
            body.full_box()?;
            Property::Size(body.u32()?, body.u32()?)
        }
        b"hvcC" => Property::HevcConfig(body.rest().to_vec()),
        b"irot" => Property::Rotation(body.u8()? & 3),
        b"imir" => Property::Mirror(body.u8()? & 1),
        b"colr" if &body.fourcc()? == b"nclx" => {
            // The code points are 16-bit; anything past 255 is unknown, read as unspecified.
            let mut code = || body.u16().map(|value| u8::try_from(value).unwrap_or(2));
            let primaries = Primaries::from_u8(code()?);
            let transfer = TransferFunction::from_u8(code()?);
            let matrix = MatrixCoefficients::from_u8(code()?);
            let full_range = body.u8()? >> 7 == 1;
            Property::Colour(Cicp {
                primaries,
                transfer,
                matrix,
                full_range,
            })
        }
        _ => Property::Other,
    })
}

/// The HEVC stream of a picture item: the parameter sets from its decoder configuration, then its
/// NAL units, each behind an Annex B start code.
fn annex_b(config: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    const START_CODE: [u8; 4] = [0, 0, 0, 1];
    let mut config = Bytes::new(config);
    config.take(21)?;
    let length_size = usize::from(config.u8()? & 3) + 1;
    let mut stream = Vec::with_capacity(data.len() + 1024);
    for _ in 0..config.u8()? {
        config.u8()?;
        for _ in 0..config.u16()? {
            let length = usize::from(config.u16()?);
            stream.extend_from_slice(&START_CODE);
            stream.extend_from_slice(config.take(length)?);
        }
    }
    let mut data = Bytes::new(data);
    while data.rest().len() >= length_size {
        let length = usize::try_from(data.number(length_size)?)?;
        // Zeros past the last NAL unit are padding.
        if length == 0 {
            break;
        }
        stream.extend_from_slice(&START_CODE);
        stream.extend_from_slice(data.take(length)?);
    }
    Ok(stream)
}

/// The first picture of an HEVC stream, at its coded size, before its colours become pixels.
struct Frame {
    width: u32,
    height: u32,
    samples: Samples,
}

/// What a frame's pixels are made of.
enum Samples {
    /// Its YCbCr, which the `Conversion` makes RGB here.
    Yuv(FrameYuv, Conversion),
    /// 8-bit RGBA from the decoder's own conversion, for what `Conversion` doesn't do.
    Rgba(Vec<u8>),
}

/// Decodes the first picture of an HEVC stream, whose colours are to be converted as `colour`
/// says, or else as the stream says, or else as HEIF's default: here, for the matrices
/// `Conversion` knows, and otherwise by the decoder's own conversion, in 8 bits. The decoder has
/// `threads` threads, which give the same pixels whatever their number: `hpvcd::decode_hevc`
/// starts one for each CPU for every picture, which on 28 had the thumbnail grid's workers, each
/// decoding a picture, make a third as many thumbnails. The decoder is a dependency: should it
/// panic on a damaged file, that becomes an error, not a crash.
fn decode_frame(stream: &[u8], colour: Option<Cicp>, threads: usize) -> Result<Frame> {
    let decoded = catch_unwind(AssertUnwindSafe(|| -> Result<_> {
        let frames = VideoDecoder::with_threads(threads).decode_all(stream)?;
        let frame = frames
            .first()
            .ok_or_else(|| anyhow!("the HEVC data holds no picture"))?;
        let colour = colour
            .or_else(|| frame.signaled_color())
            .unwrap_or_else(Cicp::heif_default);
        let width = u32::try_from(frame.width())?;
        let height = u32::try_from(frame.height())?;
        let conversion = Conversion::new(colour, frame.bit_depth())
            .filter(|_| !frame.chroma_format().is_monochrome());
        let samples = match conversion {
            Some(conversion) => Samples::Yuv(frame.to_yuv(), conversion),
            None => Samples::Rgba(frame.to_rgba8_with_color(colour)),
        };
        Ok(Frame {
            width,
            height,
            samples,
        })
    }));
    decoded.unwrap_or_else(|_| bail!("the HEVC decoder failed"))
}

/// `image`'s rows, each a slice of its levels.
fn rows_of<P: HeifPixel>(image: &mut Decoded<P>) -> Vec<&mut [P::Channel]> {
    let row = image.width() as usize * usize::from(P::CHANNEL_COUNT);
    image.chunks_exact_mut(row.max(1)).collect()
}

/// Each of the `count` tiles' parts of `canvas`, a grid of them `columns` across, each `size`,
/// in file order: of each of the canvas's rows the tile covers, the pixels it covers. A tile at
/// the canvas's right or bottom edge covers less of it, or none.
fn tile_parts<P: HeifPixel>(
    canvas: &mut Decoded<P>,
    columns: u32,
    (tile_width, tile_height): (u32, u32),
    count: usize,
) -> Vec<Vec<&mut [P::Channel]>> {
    let channels = usize::from(P::CHANNEL_COUNT);
    let (columns, tile_height) = (columns as usize, tile_height as usize);
    let tile_row = tile_width as usize * channels;
    let mut parts: Vec<Vec<&mut [P::Channel]>> = (0..count).map(|_| Vec::new()).collect();
    for (y, mut row) in rows_of(canvas).into_iter().enumerate() {
        let first = y / tile_height.max(1) * columns;
        for part in parts.iter_mut().skip(first).take(columns) {
            let covers = tile_row.min(row.len());
            let (covered, rest) = mem::take(&mut row).split_at_mut(covers);
            row = rest;
            if !covered.is_empty() {
                part.push(covered);
            }
        }
    }
    parts
}

fn apply_transforms<P: HeifPixel>(image: Decoded<P>, transforms: &[Transform]) -> Decoded<P> {
    transforms
        .iter()
        .fold(image, |image, transform| match transform {
            // `image` turns clockwise.
            Transform::Rotate(1) => imageops::rotate270(&image),
            Transform::Rotate(2) => imageops::rotate180(&image),
            Transform::Rotate(3) => imageops::rotate90(&image),
            Transform::Rotate(_) => image,
            Transform::FlipTopBottom => imageops::flip_vertical(&image),
            Transform::FlipLeftRight => imageops::flip_horizontal(&image),
        })
}

/// Reads `count` bytes at `offset`, failing unless they're all in the file.
fn read_at<R: Read + Seek>(reader: &mut R, len: u64, offset: u64, count: usize) -> Result<Vec<u8>> {
    let in_file = offset
        .checked_add(count as u64)
        .is_some_and(|end| end <= len);
    ensure!(
        in_file,
        "truncated file: {count} bytes at offset {offset} are missing"
    );
    reader.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0; count];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// A box inside another: its type, where its body starts in the parent's body, and the body.
struct RawBox<'a> {
    kind: [u8; 4],
    offset: usize,
    body: &'a [u8],
}

/// The boxes that make up `data`. Fewer than 8 bytes at the end are padding.
fn boxes(data: &[u8]) -> Result<Vec<RawBox<'_>>> {
    let mut found = Vec::new();
    let mut start = 0;
    while data.len() - start >= 8 {
        let mut header = Bytes::new(&data[start..]);
        let size = header.u32()?;
        let kind = header.fourcc()?;
        let (size, header_len) = match size {
            0 => ((data.len() - start) as u64, 8),
            1 => (header.u64()?, 16),
            size => (u64::from(size), 8),
        };
        let end = usize::try_from(size)
            .ok()
            .filter(|&size| size >= header_len)
            .and_then(|size| start.checked_add(size))
            .filter(|&end| end <= data.len())
            .ok_or_else(|| {
                anyhow!(
                    "the {} box at {start} runs past the box holding it",
                    String::from_utf8_lossy(&kind)
                )
            })?;
        found.push(RawBox {
            kind,
            offset: start + header_len,
            body: &data[start + header_len..end],
        });
        start = end;
    }
    Ok(found)
}

/// Reads big-endian numbers from a box, failing at its end.
struct Bytes<'a> {
    data: &'a [u8],
}

impl<'a> Bytes<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    fn rest(&self) -> &'a [u8] {
        self.data
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self
            .data
            .split_at_checked(count)
            .ok_or_else(|| anyhow!("truncated HEIF box"))?;
        self.data = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (taken, rest) = self
            .data
            .split_first_chunk::<N>()
            .ok_or_else(|| anyhow!("truncated HEIF box"))?;
        self.data = rest;
        Ok(*taken)
    }

    fn u8(&mut self) -> Result<u8> {
        self.array().map(|[byte]: [u8; 1]| byte)
    }

    fn u16(&mut self) -> Result<u16> {
        self.array().map(u16::from_be_bytes)
    }

    fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_be_bytes)
    }

    fn u64(&mut self) -> Result<u64> {
        self.array().map(u64::from_be_bytes)
    }

    fn fourcc(&mut self) -> Result<[u8; 4]> {
        self.array()
    }

    /// A full box's version and flags.
    fn full_box(&mut self) -> Result<(u8, u32)> {
        let [version, flags @ ..] = self.array::<4>()?;
        let [a, b, c] = flags;
        Ok((version, u32::from_be_bytes([0, a, b, c])))
    }

    /// A number `size` bytes long, as `iloc` codes them: 0, 4 or 8 bytes.
    fn sized(&mut self, size: u8) -> Result<u64> {
        match size {
            0 => Ok(0),
            4 => self.u32().map(u64::from),
            8 => self.u64(),
            _ => bail!("invalid iloc field size {size}"),
        }
    }

    /// A number of 1 to 8 bytes.
    fn number(&mut self, count: usize) -> Result<u64> {
        ensure!(count <= 8, "a {count}-byte number is too long");
        Ok(self
            .take(count)?
            .iter()
            .fold(0, |value, &byte| (value << 8) | u64::from(byte)))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::io::Cursor;

    use image::Rgba;

    use super::*;

    /// The committed a6700 HIF, cut down: see its README.
    pub(crate) fn fixture() -> Vec<u8> {
        fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/a6700.hif"
        ))
        .unwrap()
    }

    /// The fixture made into a HIF whose main picture can be decoded, with `exif` in its Exif
    /// item. The fixture's main picture is a grid whose tiles were cut, so its 320x212 thumbnail,
    /// item 7, becomes the main picture (`pitm`, at byte 97), which the Exif item describes
    /// (`cdsc`, at byte 430). The Exif item, bytes 61,440 to 102,399, is zeroed in the fixture:
    /// it starts with the distance to its TIFF header, 0, then `exif`, or stays zeroed without
    /// it.
    pub(crate) fn decodable(exif: Option<&[u8]>) -> Vec<u8> {
        let mut bytes = fixture();
        for at in [97, 430] {
            assert_eq!(
                bytes[at..at + 2],
                5_u16.to_be_bytes(),
                "item 5 at byte {at}"
            );
            bytes[at..at + 2].copy_from_slice(&7_u16.to_be_bytes());
        }
        if let Some(exif) = exif {
            let item = &mut bytes[61_440..102_400];
            assert!(item.iter().all(|&byte| byte == 0) && exif.len() + 4 <= item.len());
            item[4..4 + exif.len()].copy_from_slice(exif);
        }
        bytes
    }

    fn read(data: &[u8]) -> Result<HeifFile> {
        read_heif(&mut Cursor::new(data))
    }

    #[test]
    fn lists_the_pictures_in_an_a6700_file() {
        let file = read(&fixture()).unwrap();

        let primary = file.primary().unwrap();
        assert_eq!((primary.id, primary.width, primary.height), (5, 6192, 4128));
        assert!(primary.is_grid);
        assert!(primary.transforms.is_empty());
        // The 160x120 JPEG thumbnail, item 8, isn't one that can be decoded.
        let thumbnails: Vec<(u32, u32, u32)> = file
            .thumbnails()
            .iter()
            .map(|picture| (picture.id, picture.width, picture.height))
            .collect();
        assert_eq!(thumbnails, [(6, 1616, 1080), (7, 320, 212)]);
    }

    #[test]
    fn decodes_the_built_in_thumbnail_and_preview() {
        let data = fixture();
        let file = read(&data).unwrap();
        for picture in file.thumbnails() {
            let image = file
                .decode(&mut Cursor::new(&data), &picture, MAX_TILE_THREADS)
                .unwrap();

            assert_eq!(image.dimensions(), (picture.width, picture.height));
            // Cropped to the photo: the coded picture's padding below it is black.
            let bottom = image.height() - 1;
            let row: Vec<_> = (0..image.width())
                .map(|x| image.get_pixel(x, bottom).0)
                .collect();
            assert!(
                row.iter().any(|pixel| pixel[..3] != [0, 0, 0]),
                "{}",
                picture.id
            );
            assert!(row.iter().all(|pixel| pixel[3] == u8::MAX));
        }
    }

    #[test]
    fn says_when_the_main_picture_is_missing_its_tiles() {
        let data = fixture();
        let file = read(&data).unwrap();

        let error = file
            .decode(
                &mut Cursor::new(&data),
                &file.primary().unwrap(),
                MAX_TILE_THREADS,
            )
            .unwrap_err();

        assert!(
            format!("{error:#}").contains("item 1 runs past the end of the file"),
            "{error:#}"
        );
    }

    #[test]
    fn places_tiles_in_file_order_and_clips_the_last_row_and_column() {
        // The fixture has no full-size tiles. Build a small grid from the two intact HEVC
        // pictures, cropping the HD picture to the thumbnail's dimensions for a second tile.
        let mut data = fixture();
        let mut file = read(&data).unwrap();
        let thumb = file.picture(7).unwrap();
        let size_property = file.properties.len();
        file.properties
            .push(Property::Size(thumb.width, thumb.height));
        file.items
            .get_mut(&6)
            .unwrap()
            .properties
            .push(size_property);
        let ids = [7, 6, 7, 6, 7, 7];
        let mut grid = file.primary().unwrap();
        grid.width = 3 * thumb.width - 3;
        grid.height = 2 * thumb.height - 5;
        let layout = data.len() as u64;
        data.extend_from_slice(&[0, 0, 1, 2]); // Two rows, three columns.
        data.extend_from_slice(&(grid.width as u16).to_be_bytes());
        data.extend_from_slice(&(grid.height as u16).to_be_bytes());
        file.len = data.len() as u64;
        file.items.get_mut(&grid.id).unwrap().location = Some(Location {
            in_idat: false,
            extents: vec![(layout, 8)],
        });
        file.references
            .iter_mut()
            .find(|r| &r.kind == b"dimg")
            .unwrap()
            .to = ids.to_vec();

        let mut reader = Cursor::new(data);
        let a = file.decode(&mut reader, &thumb, 1).unwrap();
        let b = file
            .decode(&mut reader, &file.picture(6).unwrap(), 1)
            .unwrap();
        assert!(a != b);
        let expected = RgbaImage::from_fn(grid.width, grid.height, |x, y| {
            let index = (y / thumb.height * 3 + x / thumb.width) as usize;
            let source = if ids[index] == 7 { &a } else { &b };
            *source.get_pixel(x % thumb.width, y % thumb.height)
        });
        for limit in [1, MAX_TILE_THREADS] {
            assert!(file.decode(&mut reader, &grid, limit).unwrap() == expected);
        }
    }

    #[test]
    fn returns_errors_for_files_cut_short_or_damaged() {
        let data = fixture();
        // Every cut through the boxes at the start, then a few through the pictures.
        let cuts = (0..4200).chain((4200..data.len()).step_by(4093));
        for cut in cuts {
            let data = &data[..cut];
            if let Ok(file) = read(data) {
                for picture in file.thumbnails().iter().chain(file.primary().ok().as_ref()) {
                    let _ = file.decode(&mut Cursor::new(data), picture, MAX_TILE_THREADS);
                }
            }
        }
        // Each byte of the boxes at the start set to 0xFF in turn. Decoding takes a few
        // milliseconds, so only every 16th damaged file goes that far.
        for at in 0..1900 {
            let mut damaged = data.clone();
            damaged[at] = 0xFF;
            if let Ok(file) = read(&damaged) {
                let thumbnails = file.thumbnails();
                let _ = file.primary();
                if at % 16 == 0
                    && let Some(picture) = thumbnails.last()
                {
                    let _ = file.decode(&mut Cursor::new(&damaged), picture, MAX_TILE_THREADS);
                }
            }
        }
    }

    #[test]
    fn rejects_files_without_pictures() {
        for data in [&b""[..], b"\0\0\0\x10ftypheix\0\0\0\0", b"\0\0\0\x08meta"] {
            assert!(read(data).is_err());
        }
    }

    #[test]
    fn reads_box_sizes_safely() {
        // A box claiming more than it has, one with a 64-bit size, and one running to the end.
        assert!(boxes(b"\0\0\0\x20free\0\0\0\0").is_err());
        let long = b"\0\0\0\x01free\0\0\0\0\0\0\0\x14abcd";
        assert_eq!(boxes(long).unwrap()[0].body, b"abcd");
        let to_end = b"\0\0\0\0mdatxyz";
        assert_eq!(boxes(to_end).unwrap()[0].body, b"xyz");
        // A size smaller than the header.
        assert!(boxes(b"\0\0\0\x04free").is_err());
    }

    /// A 3x2 picture whose every pixel differs, for following where pixels go.
    fn numbered() -> RgbaImage {
        RgbaImage::from_fn(3, 2, |x, y| Rgba([(y * 3 + x) as u8, 0, 0, 255]))
    }

    fn values(image: &RgbaImage) -> Vec<Vec<u8>> {
        (0..image.height())
            .map(|y| {
                (0..image.width())
                    .map(|x| image.get_pixel(x, y)[0])
                    .collect()
            })
            .collect()
    }

    #[test]
    fn turns_anticlockwise_and_mirrors() {
        // 0 1 2
        // 3 4 5
        let turned = apply_transforms(numbered(), &[Transform::Rotate(1)]);
        assert_eq!(values(&turned), [[2, 5], [1, 4], [0, 3]]);
        let flipped = apply_transforms(numbered(), &[Transform::FlipTopBottom]);
        assert_eq!(values(&flipped), [[3, 4, 5], [0, 1, 2]]);
        let mirrored = apply_transforms(numbered(), &[Transform::FlipLeftRight]);
        assert_eq!(values(&mirrored), [[2, 1, 0], [5, 4, 3]]);
        // In order: a quarter turn anticlockwise, then left and right swap.
        let both = apply_transforms(
            numbered(),
            &[Transform::Rotate(1), Transform::FlipLeftRight],
        );
        assert_eq!(values(&both), [[5, 2], [4, 1], [3, 0]]);
    }

    #[test]
    fn the_shown_size_follows_the_turns() {
        let picture = |transforms| Picture {
            id: 1,
            width: 6192,
            height: 4128,
            transforms,
            is_grid: false,
        };

        assert_eq!(picture(vec![]).shown_size(), (6192, 4128));
        assert_eq!(
            picture(vec![Transform::Rotate(1)]).shown_size(),
            (4128, 6192)
        );
        assert_eq!(
            picture(vec![Transform::Rotate(2)]).shown_size(),
            (6192, 4128)
        );
        let mirrored = vec![Transform::Rotate(3), Transform::FlipTopBottom];
        assert_eq!(picture(mirrored).shown_size(), (4128, 6192));
    }

    #[test]
    fn builds_the_hevc_stream_from_its_configuration_and_data() {
        // A configuration with 4-byte lengths and one array holding one 3-byte NAL unit.
        let mut config = vec![0; 21];
        config.extend_from_slice(&[0xF3, 1, 0x20, 0, 1, 0, 3, 0x40, 0x01, 0x0C]);
        let data = [0, 0, 0, 2, 0x26, 0x01, 0, 0, 0, 0, 0, 0];

        let stream = annex_b(&config, &data).unwrap();

        assert_eq!(
            stream,
            [0, 0, 0, 1, 0x40, 0x01, 0x0C, 0, 0, 0, 1, 0x26, 0x01]
        );
        // A length running past the data.
        assert!(annex_b(&config, &[0, 0, 0, 9, 1]).is_err());
    }
}
