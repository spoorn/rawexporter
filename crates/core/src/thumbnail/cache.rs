//! Thumbnails saved on disk, so a folder shown before shows its thumbnails at once, even after a
//! restart.
//!
//! Each file and thumbnail size has one entry, named after a hash of the file's path. An entry
//! holds the file's size and modified time as listed, so a file that has changed since doesn't
//! match it, and the new thumbnail replaces it. Entries hold their full key, so two paths with the
//! same hash only miss each other's thumbnails.
//!
//! An entry is a short header and the thumbnail as a JPEG, or as a PNG when it has transparency.
//! It's written to a temporary file and renamed into place, and checked when read, so one that's
//! damaged or half-written is a miss and gets replaced. The cache keeps to a limit on its size by
//! deleting the entries used least recently, by their modified time, which using an entry moves
//! forward.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Cursor, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{PngDecoder, PngEncoder};
use image::{DynamicImage, ImageDecoder as _, RgbImage, RgbaImage};
use jpeg_decoder::PixelFormat;

use super::{Thumbnail, ThumbnailRequest};

/// What every entry starts with.
const MAGIC: &[u8; 8] = b"imangoeT";
/// The version of the entries' layout and of the thumbnails in them. Bump it when either changes,
/// such as when thumbnails start converting color profiles, so the entries made before are made
/// again. Version 2 corrects the scale of thin and lossless JPEGs; version 3 makes a HEIF's
/// colours here, blended between samples and rounded, rather than by the decoder.
const VERSION: u32 = 3;
const ENTRY_EXTENSION: &str = "thumb";
const TEMP_EXTENSION: &str = "tmp";
/// The largest thumbnail kept, on its longer side. Requests for larger ones aren't cached, and an
/// entry claiming a larger one is damaged.
const MAX_SIDE: u32 = 1024;
/// An entry larger than this is damaged: a PNG of the largest thumbnail is well under it.
const MAX_ENTRY_BYTES: u64 = 8 * 1024 * 1024;
/// The JPEG quality of the thumbnails kept, which looks the same as the original at thumbnail size.
const JPEG_QUALITY: u8 = 90;
/// How long after an entry was last marked as used, using it again is marked. Marking it writes its
/// modified time, so it isn't done every time.
const USE_MARK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// How old a temporary file has to be to count as left over from a crash. A younger one may still
/// be being written, by another copy of the app.
const STALE_TEMP_AGE: Duration = Duration::from_secs(60 * 60);
/// What a cache's `used` holds before the cache has been measured.
const UNMEASURED: u64 = u64::MAX;

/// How an entry stores its picture.
const JPEG: u8 = 1;
const PNG: u8 = 2;

pub struct ThumbnailCache {
    dir: PathBuf,
    limit: u64,
    /// The bytes the entries take, as last measured plus those written since.
    used: AtomicU64,
    /// Held while trimming, so only one thread trims at a time.
    trimming: Mutex<()>,
    /// Numbers the temporary files, which have to have names of their own.
    next_temp: AtomicU64,
}

/// What trimming did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Trimmed {
    /// How many entries were deleted to keep within the limit.
    pub removed: usize,
    /// The bytes the entries take now.
    pub used: u64,
}

impl ThumbnailCache {
    /// A cache in `dir`, which is created when the first thumbnail is saved, with its entries kept
    /// to `limit` bytes. Once over the limit, the entries used least recently are deleted until it
    /// takes 90% of the limit.
    pub fn new(dir: impl Into<PathBuf>, limit: u64) -> Self {
        Self {
            dir: dir.into(),
            limit,
            used: AtomicU64::new(UNMEASURED),
            trimming: Mutex::new(()),
            next_temp: AtomicU64::new(0),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The thumbnail `request` asks for, if the cache has one of this version of the file at this
    /// size. This counts as using it. An entry that can't be read is a miss.
    pub fn get(&self, request: &ThumbnailRequest) -> Option<Thumbnail> {
        let key = Key::of(request)?;
        let path = self.entry_path(request);
        let mut file = File::open(&path).ok()?;
        let metadata = file.metadata().ok()?;
        if metadata.len() > MAX_ENTRY_BYTES {
            return None;
        }
        let mut entry = Vec::with_capacity(usize::try_from(metadata.len()).ok()?);
        file.read_to_end(&mut entry).ok()?;
        drop(file);
        let thumbnail = decode_entry(&entry, &key)?;
        if metadata
            .modified()
            .is_ok_and(|modified| is_older_than(modified, SystemTime::now(), USE_MARK_INTERVAL))
        {
            mark_used(&path);
        }
        Some(thumbnail)
    }

    /// Saves `thumbnail` as what `request` asks for, replacing any entry for the same file and
    /// size. A file whose size or modified time isn't known isn't cached, since a change to it
    /// couldn't be told.
    ///
    /// When the cache goes over its limit, this trims it. Trimming is best effort: if it fails,
    /// the cache stays over its limit until it's next trimmed.
    pub fn put(&self, request: &ThumbnailRequest, thumbnail: &Thumbnail) -> Result<()> {
        let Some(key) = Key::of(request) else {
            return Ok(());
        };
        let entry = encode_entry(&key, thumbnail).with_context(|| {
            format!(
                "unable to encode the thumbnail of {}",
                request.path.display()
            )
        })?;
        let path = self.entry_path(request);
        self.write(&path, &entry)
            .with_context(|| format!("unable to save {}", path.display()))?;
        self.count(entry.len() as u64);
        Ok(())
    }

    /// Deletes the entries used least recently until the cache is within its limit, and the
    /// temporary files left over from a crash. Other files in the folder are left alone.
    pub fn trim(&self) -> Result<Trimmed> {
        let _trimming = self.trimming.lock().unwrap_or_else(PoisonError::into_inner);
        self.measure_and_trim()
    }

    /// Where the entry for `request`'s file and size is.
    fn entry_path(&self, request: &ThumbnailRequest) -> PathBuf {
        let hash = fnv1a(request.path.as_os_str().as_encoded_bytes());
        let side = request.max_side;
        self.dir
            .join(format!("{hash:016x}-{side}.{ENTRY_EXTENSION}"))
    }

    /// Writes an entry to a temporary file, creating the folder if it's missing, then renames it
    /// into place. Entries aren't flushed to the disk: one that a crash cuts short fails its checks
    /// and gets replaced.
    fn write(&self, path: &Path, entry: &[u8]) -> io::Result<()> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let number = self.next_temp.fetch_add(1, Ordering::Relaxed);
        let temporary = self.dir.join(format!(
            "{name}.{}-{number}.{TEMP_EXTENSION}",
            process::id()
        ));
        let written = match write_new(&temporary, entry) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(&self.dir).and_then(|()| write_new(&temporary, entry))
            }
            written => written,
        };
        let result = written.and_then(|()| fs::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    /// Adds the bytes of an entry just written to what the cache takes, and trims it when that's
    /// over the limit, or not measured yet.
    fn count(&self, bytes: u64) {
        let counted = self
            .used
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                (used != UNMEASURED).then(|| used.saturating_add(bytes))
            });
        let over = match counted {
            Ok(before) => before.saturating_add(bytes) > self.limit,
            Err(_unmeasured) => true,
        };
        if over {
            let _trimming = self.trimming.lock().unwrap_or_else(PoisonError::into_inner);
            // Another thread may have trimmed it while this one waited.
            let used = self.used.load(Ordering::Relaxed);
            if used == UNMEASURED || used > self.limit {
                // Best effort, as `put` says.
                let _ = self.measure_and_trim();
            }
        }
    }

    /// Measures the entries and deletes the least recently used ones beyond the limit. The caller
    /// holds `trimming`.
    fn measure_and_trim(&self) -> Result<Trimmed> {
        let trimmed = self.list_and_delete();
        // A failure counts as empty, so saving doesn't try again until another limit's worth of
        // thumbnails has been written.
        let used = trimmed.as_ref().map_or(0, |trimmed| trimmed.used);
        self.used.store(used, Ordering::Relaxed);
        trimmed
    }

    fn list_and_delete(&self) -> Result<Trimmed> {
        let listing = match fs::read_dir(&self.dir) {
            Ok(listing) => listing,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Trimmed::default());
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("unable to list {}", self.dir.display()));
            }
        };
        let now = SystemTime::now();
        let mut entries = Vec::new();
        let mut used: u64 = 0;
        // Files that vanish or can't be examined meanwhile are passed over.
        for item in listing.flatten() {
            let Ok(metadata) = item.metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let path = item.path();
            let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
            match path.extension().and_then(|extension| extension.to_str()) {
                Some(ENTRY_EXTENSION) => {
                    used = used.saturating_add(metadata.len());
                    entries.push((modified, metadata.len(), path));
                }
                Some(TEMP_EXTENSION) if is_older_than(modified, now, STALE_TEMP_AGE) => {
                    let _ = fs::remove_file(&path);
                }
                _ => {}
            }
        }
        let mut removed = 0;
        if used > self.limit {
            let target = self.limit - self.limit / 10;
            entries.sort_by_key(|(modified, _, _)| *modified);
            for (_, len, path) in entries {
                if used <= target {
                    break;
                }
                // One that can't be deleted, such as one open elsewhere, waits for the next time.
                if fs::remove_file(&path).is_ok() {
                    used -= len;
                    removed += 1;
                }
            }
        }
        Ok(Trimmed { removed, used })
    }
}

/// What an entry has to match: the file, its version and the thumbnail size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key<'a> {
    /// The path in the platform's own encoding of it. Were that to change in another Rust
    /// release, entries would only stop matching and be made again.
    path: &'a [u8],
    size: u64,
    /// Nanoseconds since 1970.
    modified: i128,
    side: u32,
}

impl<'a> Key<'a> {
    /// The key for a request, unless it can't be cached: when the file's size or modified time
    /// isn't known, or the thumbnail would be larger than any kept.
    fn of(request: &'a ThumbnailRequest) -> Option<Self> {
        if !(1..=MAX_SIDE).contains(&request.max_side) {
            return None;
        }
        Some(Self {
            path: request.path.as_os_str().as_encoded_bytes(),
            size: request.size?,
            modified: nanos_since_epoch(request.modified?),
            side: request.max_side,
        })
    }
}

/// An entry's bytes, all numbers little-endian:
///
/// | Bytes  | Contents                                 |
/// | ------ | ---------------------------------------- |
/// | 8      | [`MAGIC`]                                |
/// | 4      | [`VERSION`]                              |
/// | 4      | the thumbnail size asked for             |
/// | 8      | the file's size                          |
/// | 16     | the file's modified time, ns since 1970  |
/// | 4 + n  | the length of the file's path, the path  |
/// | 4 + 4  | the full image's width and height        |
/// | 4 + 4  | the thumbnail's width and height         |
/// | 1      | [`JPEG`] or [`PNG`]                      |
/// | 8      | the picture's FNV-1a hash                |
/// | 4 + n  | the length of the picture, the picture   |
fn encode_entry(key: &Key, thumbnail: &Thumbnail) -> Result<Vec<u8>> {
    let (width, height) = thumbnail.image.dimensions();
    if width == 0 || height == 0 || width.max(height) > key.side {
        bail!(
            "a {width}x{height} thumbnail is not at most {} pixels",
            key.side
        );
    }
    let (format, picture) = encode_picture(&thumbnail.image)?;
    let path_len = u32::try_from(key.path.len()).context("the path is too long")?;
    let picture_len = u32::try_from(picture.len()).context("the thumbnail is too large")?;
    let mut entry = Vec::with_capacity(80 + key.path.len() + picture.len());
    entry.extend_from_slice(MAGIC);
    entry.extend_from_slice(&VERSION.to_le_bytes());
    entry.extend_from_slice(&key.side.to_le_bytes());
    entry.extend_from_slice(&key.size.to_le_bytes());
    entry.extend_from_slice(&key.modified.to_le_bytes());
    entry.extend_from_slice(&path_len.to_le_bytes());
    entry.extend_from_slice(key.path);
    entry.extend_from_slice(&thumbnail.full_width.to_le_bytes());
    entry.extend_from_slice(&thumbnail.full_height.to_le_bytes());
    entry.extend_from_slice(&width.to_le_bytes());
    entry.extend_from_slice(&height.to_le_bytes());
    entry.push(format);
    entry.extend_from_slice(&fnv1a(&picture).to_le_bytes());
    entry.extend_from_slice(&picture_len.to_le_bytes());
    entry.extend_from_slice(&picture);
    Ok(entry)
}

/// The thumbnail in an entry, if the entry is whole and matches `key`.
fn decode_entry(entry: &[u8], key: &Key) -> Option<Thumbnail> {
    let mut reader = Reader(entry);
    if reader.take(MAGIC.len())? != MAGIC || reader.u32()? != VERSION {
        return None;
    }
    if reader.u32()? != key.side || reader.u64()? != key.size || reader.i128()? != key.modified {
        return None;
    }
    let path_len = usize::try_from(reader.u32()?).ok()?;
    if reader.take(path_len)? != key.path {
        return None;
    }
    let (full_width, full_height) = (reader.u32()?, reader.u32()?);
    let (width, height) = (reader.u32()?, reader.u32()?);
    // Bounds the memory decoding takes, since the key's size is at most MAX_SIDE.
    if width == 0 || height == 0 || width.max(height) > key.side {
        return None;
    }
    let format = reader.u8()?;
    let hash = reader.u64()?;
    let picture_len = usize::try_from(reader.u32()?).ok()?;
    let picture = reader.take(picture_len)?;
    if !reader.is_empty() || fnv1a(picture) != hash {
        return None;
    }
    let image = decode_picture(format, picture, width, height)?;
    Some(Thumbnail {
        image,
        full_width,
        full_height,
    })
}

/// Compresses a thumbnail: as a JPEG when it's opaque, which is much smaller, and as a PNG when
/// it has transparency, which a JPEG can't keep.
fn encode_picture(image: &RgbaImage) -> Result<(u8, Vec<u8>)> {
    let mut picture = Vec::new();
    if image.pixels().all(|pixel| pixel[3] == u8::MAX) {
        let rgb = DynamicImage::ImageRgba8(image.clone()).into_rgb8();
        rgb.write_with_encoder(JpegEncoder::new_with_quality(&mut picture, JPEG_QUALITY))?;
        Ok((JPEG, picture))
    } else {
        image.write_with_encoder(PngEncoder::new(&mut picture))?;
        Ok((PNG, picture))
    }
}

/// Decompresses a picture that has to be `width` by `height`.
fn decode_picture(format: u8, picture: &[u8], width: u32, height: u32) -> Option<RgbaImage> {
    match format {
        JPEG => {
            let mut decoder = jpeg_decoder::Decoder::new(picture);
            decoder.read_info().ok()?;
            let info = decoder.info()?;
            if (u32::from(info.width), u32::from(info.height)) != (width, height)
                || info.pixel_format != PixelFormat::RGB24
            {
                return None;
            }
            let pixels = decoder.decode().ok()?;
            let rgb = RgbImage::from_raw(width, height, pixels)?;
            Some(DynamicImage::ImageRgb8(rgb).into_rgba8())
        }
        PNG => {
            let decoder = PngDecoder::new(Cursor::new(picture)).ok()?;
            if decoder.dimensions() != (width, height) {
                return None;
            }
            Some(DynamicImage::from_decoder(decoder).ok()?.into_rgba8())
        }
        _ => None,
    }
}

/// Reads an entry's fields in order. Each read gives `None` past the end.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (taken, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*taken)
    }

    fn u8(&mut self) -> Option<u8> {
        self.array().map(|[byte]: [u8; 1]| byte)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    fn i128(&mut self) -> Option<i128> {
        self.array().map(i128::from_le_bytes)
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Creates a file that mustn't exist yet and writes `bytes` to it.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    File::create_new(path)?.write_all(bytes)
}

/// Marks an entry as used now, by its modified time, so trimming keeps it longer. Best effort: an
/// entry that can't be marked is only deleted sooner.
fn mark_used(path: &Path) {
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn is_older_than(time: SystemTime, now: SystemTime, age: Duration) -> bool {
    now.duration_since(time).is_ok_and(|elapsed| elapsed > age)
}

/// A time as nanoseconds since 1970, negative before.
fn nanos_since_epoch(time: SystemTime) -> i128 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
        Err(before) => {
            i128::try_from(before.duration().as_nanos()).map_or(i128::MIN, |nanos| -nanos)
        }
    }
}

/// The 64-bit FNV-1a hash. Unlike std's hashers it stays the same across runs and Rust releases,
/// which names on disk need.
fn fnv1a(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes.iter().fold(OFFSET, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
mod tests {
    use image::Rgba;
    use tempfile::TempDir;

    use super::*;

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    /// A request for a thumbnail of the photo `name`, of `size` bytes, modified at `modified`
    /// seconds after 2026-11-01. The cache never reads the photo, so it needn't exist.
    fn request(name: &str, size: u64, modified: u64) -> ThumbnailRequest {
        ThumbnailRequest {
            path: PathBuf::from(format!(r"D:\Photos\{name}")),
            size: Some(size),
            modified: Some(UNIX_EPOCH + Duration::from_secs(1_793_491_200 + modified)),
            max_side: 256,
        }
    }

    /// A smooth gradient, opaque, as a thumbnail of a 6192x4128 photo.
    fn gradient(width: u32, height: u32) -> Thumbnail {
        let image = RgbaImage::from_fn(width, height, |x, y| {
            Rgba([(x * 4) as u8, (y * 5) as u8, 128, u8::MAX])
        });
        Thumbnail {
            image,
            full_width: 6192,
            full_height: 4128,
        }
    }

    /// A cache in a temp folder, with plenty of room.
    fn cache() -> (TempDir, ThumbnailCache) {
        let dir = tempfile::tempdir().unwrap();
        let cache = ThumbnailCache::new(dir.path().join("thumbnails"), 1 << 30);
        (dir, cache)
    }

    /// The average difference between two images' color channels, from 0 to 255.
    fn difference(a: &RgbaImage, b: &RgbaImage) -> f64 {
        assert_eq!(a.dimensions(), b.dimensions());
        let total: u64 = a
            .pixels()
            .zip(b.pixels())
            .flat_map(|(a, b)| {
                (0..4).map(move |channel| u64::from(a[channel].abs_diff(b[channel])))
            })
            .sum();
        total as f64 / (a.len() as f64)
    }

    /// The entries in the cache's folder, by file name.
    fn entries(cache: &ThumbnailCache) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(cache.dir())
            .unwrap()
            .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn set_age(path: &Path, age: Duration) {
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    }

    fn age(path: &Path) -> Duration {
        let modified = fs::metadata(path).unwrap().modified().unwrap();
        SystemTime::now()
            .duration_since(modified)
            .unwrap_or_default()
    }

    #[test]
    fn finds_a_thumbnail_it_saved() {
        let (_dir, cache) = cache();
        let photo = request("DSC00001.ARW", 30_000_000, 0);
        let thumbnail = gradient(60, 40);

        cache.put(&photo, &thumbnail).unwrap();
        let found = cache.get(&photo).unwrap();

        assert_eq!((found.full_width, found.full_height), (6192, 4128));
        // Kept as a JPEG, so close to the original rather than the same.
        assert!(
            difference(&found.image, &thumbnail.image) < 2.,
            "too different"
        );
        assert!(found.image.pixels().all(|pixel| pixel[3] == u8::MAX));
        // Named after the FNV-1a hash of the path, and the size.
        assert_eq!(entries(&cache), ["004e9a5793195a5b-256.thumb"]);
    }

    #[test]
    fn keeps_transparency_exactly() {
        let (_dir, cache) = cache();
        let photo = request("logo.png", 2_000, 0);
        let mut thumbnail = gradient(30, 20);
        thumbnail.image.put_pixel(3, 4, Rgba([10, 20, 30, 0]));

        cache.put(&photo, &thumbnail).unwrap();

        assert_eq!(cache.get(&photo).unwrap().image, thumbnail.image);
    }

    #[test]
    fn misses_once_the_file_has_changed() {
        let (_dir, cache) = cache();
        let photo = request("DSC00001.ARW", 30_000_000, 0);
        cache.put(&photo, &gradient(60, 40)).unwrap();

        let resized = ThumbnailRequest {
            size: Some(30_000_001),
            ..photo.clone()
        };
        let touched = ThumbnailRequest {
            modified: photo.modified.map(|time| time + Duration::from_nanos(100)),
            ..photo.clone()
        };
        let larger = ThumbnailRequest {
            max_side: 512,
            ..photo.clone()
        };
        let other = request("DSC00002.ARW", 30_000_000, 0);

        for missing in [&resized, &touched, &larger, &other] {
            assert!(cache.get(missing).is_none(), "{missing:?}");
        }
        assert!(cache.get(&photo).is_some());
    }

    #[test]
    fn the_thumbnail_of_a_changed_file_replaces_the_old_one() {
        let (_dir, cache) = cache();
        let before = request("DSC00001.ARW", 30_000_000, 0);
        cache.put(&before, &gradient(60, 40)).unwrap();

        let after = request("DSC00001.ARW", 31_000_000, 60);
        cache.put(&after, &gradient(40, 60)).unwrap();

        assert!(cache.get(&before).is_none());
        assert_eq!(cache.get(&after).unwrap().image.dimensions(), (40, 60));
        assert_eq!(entries(&cache).len(), 1);
    }

    #[test]
    fn does_not_cache_files_whose_changes_it_could_not_tell() {
        let (_dir, cache) = cache();
        let no_time = ThumbnailRequest {
            modified: None,
            ..request("a.jpg", 1_000, 0)
        };
        let no_size = ThumbnailRequest {
            size: None,
            ..request("b.jpg", 1_000, 0)
        };

        for photo in [&no_time, &no_size] {
            cache.put(photo, &gradient(30, 20)).unwrap();
            assert!(cache.get(photo).is_none());
        }
        // Nothing was written, so not even the folder exists.
        assert!(!cache.dir().exists());
    }

    #[test]
    fn refuses_a_thumbnail_larger_than_asked_for() {
        let (_dir, cache) = cache();
        let photo = request("DSC00001.ARW", 30_000_000, 0);

        let error = cache.put(&photo, &gradient(300, 200)).unwrap_err();

        assert!(format!("{error:#}").contains("DSC00001.ARW"), "{error:#}");
        assert!(cache.get(&photo).is_none());
    }

    #[test]
    fn treats_damaged_entries_as_missing() {
        let photo = request("DSC00001.ARW", 30_000_000, 0);
        let key = Key::of(&photo).unwrap();
        let entry = encode_entry(&key, &gradient(60, 40)).unwrap();
        assert!(decode_entry(&entry, &key).is_some());

        // Cut short anywhere, as by a crash while writing.
        for len in 0..entry.len() {
            assert!(decode_entry(&entry[..len], &key).is_none(), "{len} bytes");
        }
        // With something after the picture.
        let mut longer = entry.clone();
        longer.push(0);
        assert!(decode_entry(&longer, &key).is_none());
        // With a byte of the picture changed.
        let mut changed = entry.clone();
        let last = changed.len() - 10;
        changed[last] ^= 0x40;
        assert!(decode_entry(&changed, &key).is_none());
        // From another version of the app.
        let mut newer = entry.clone();
        newer[8] += 1;
        assert!(decode_entry(&newer, &key).is_none());
        // Another file's entry under this one's name, as when two paths have the same hash.
        let other = request("DSC00002.ARW", 30_000_000, 0);
        assert!(decode_entry(&entry, &Key::of(&other).unwrap()).is_none());
    }

    #[test]
    fn treats_damaged_files_as_missing() {
        let (_dir, cache) = cache();
        let photo = request("DSC00001.ARW", 30_000_000, 0);
        cache.put(&photo, &gradient(60, 40)).unwrap();
        let path = cache.entry_path(&photo);
        let entry = fs::read(&path).unwrap();

        fs::write(&path, &entry[..entry.len() / 2]).unwrap();
        assert!(cache.get(&photo).is_none());

        fs::write(&path, "not an entry").unwrap();
        assert!(cache.get(&photo).is_none());

        // Saving again replaces it.
        cache.put(&photo, &gradient(60, 40)).unwrap();
        assert!(cache.get(&photo).is_some());
    }

    #[test]
    fn trims_the_entries_used_least_recently() {
        let (_dir, cache) = cache();
        let photos = ["a.jpg", "b.jpg", "c.jpg"].map(|name| request(name, 1_000, 0));
        for (photo, days) in photos.iter().zip([3, 1, 2]) {
            cache.put(photo, &gradient(60, 40)).unwrap();
            set_age(&cache.entry_path(photo), DAY * days);
        }
        let size = fs::metadata(cache.entry_path(&photos[0])).unwrap().len();
        // One byte too small for all three; trimming goes down to 90% of that.
        let smaller = ThumbnailCache::new(cache.dir(), 3 * size - 1);

        let trimmed = smaller.trim().unwrap();

        assert_eq!(
            trimmed,
            Trimmed {
                removed: 1,
                used: 2 * size
            }
        );
        // a.jpg was used three days ago, the longest ago.
        assert!(smaller.get(&photos[0]).is_none());
        assert!(smaller.get(&photos[1]).is_some());
        assert!(smaller.get(&photos[2]).is_some());
    }

    #[test]
    fn using_an_entry_keeps_it_longer() {
        let (_dir, cache) = cache();
        let [a, b] = ["a.jpg", "b.jpg"].map(|name| request(name, 1_000, 0));
        for (photo, days) in [(&a, 3), (&b, 2)] {
            cache.put(photo, &gradient(60, 40)).unwrap();
            set_age(&cache.entry_path(photo), DAY * days);
        }

        assert!(cache.get(&a).is_some());
        assert!(age(&cache.entry_path(&a)) < DAY);

        let size = fs::metadata(cache.entry_path(&a)).unwrap().len();
        let smaller = ThumbnailCache::new(cache.dir(), 2 * size - 1);
        smaller.trim().unwrap();
        assert!(smaller.get(&a).is_some());
        assert!(smaller.get(&b).is_none());
    }

    #[test]
    fn marks_an_entry_used_at_most_once_a_day() {
        let (_dir, cache) = cache();
        let photo = request("a.jpg", 1_000, 0);
        cache.put(&photo, &gradient(60, 40)).unwrap();
        let path = cache.entry_path(&photo);
        set_age(&path, Duration::from_secs(60 * 60));

        cache.get(&photo).unwrap();

        // Used an hour ago, which is recent enough.
        assert!(age(&path) > Duration::from_secs(59 * 60));
    }

    #[test]
    fn saving_past_the_limit_trims() {
        let (_dir, cache) = cache();
        let photos: Vec<ThumbnailRequest> = (0..6)
            .map(|n| request(&format!("{n}.jpg"), 1_000, 0))
            .collect();
        cache.put(&photos[0], &gradient(60, 40)).unwrap();
        let size = fs::metadata(cache.entry_path(&photos[0])).unwrap().len();
        let limit = 3 * size + size / 2;
        let small = ThumbnailCache::new(cache.dir(), limit);

        for photo in &photos[1..] {
            small.put(photo, &gradient(60, 40)).unwrap();
        }

        let used: u64 = fs::read_dir(small.dir())
            .unwrap()
            .map(|item| item.unwrap().metadata().unwrap().len())
            .sum();
        assert!(used <= limit, "{used} bytes, over {limit}");
        assert!(used >= 2 * size, "trimmed too far: {used} bytes");
    }

    #[test]
    fn removes_temporary_files_left_over_from_a_crash() {
        let (_dir, cache) = cache();
        fs::create_dir_all(cache.dir()).unwrap();
        let old = cache.dir().join("0123456789abcdef-256.thumb.17-0.tmp");
        let new = cache.dir().join("0123456789abcdef-256.thumb.18-0.tmp");
        let notes = cache.dir().join("notes.txt");
        for path in [&old, &new, &notes] {
            fs::write(path, "x").unwrap();
        }
        set_age(&old, Duration::from_secs(2 * 60 * 60));
        set_age(&notes, DAY * 30);

        let trimmed = cache.trim().unwrap();

        assert_eq!(trimmed, Trimmed::default());
        assert!(!old.exists());
        // Another copy of the app may still be writing that one.
        assert!(new.exists());
        assert!(notes.exists());
    }

    #[test]
    fn works_without_its_folder() {
        let (_dir, cache) = cache();
        let photo = request("a.jpg", 1_000, 0);

        assert!(cache.get(&photo).is_none());
        assert_eq!(cache.trim().unwrap(), Trimmed::default());

        cache.put(&photo, &gradient(60, 40)).unwrap();
        assert!(cache.get(&photo).is_some());
    }

    #[test]
    fn hashes_the_same_way_every_time() {
        // The published FNV-1a test vectors, which entry names depend on staying the same.
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn counts_time_from_1970_both_ways() {
        let second = Duration::from_secs(1);
        assert_eq!(nanos_since_epoch(UNIX_EPOCH + second), 1_000_000_000);
        assert_eq!(nanos_since_epoch(UNIX_EPOCH - second), -1_000_000_000);
    }
}
