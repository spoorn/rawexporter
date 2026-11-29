//! Tests against real camera files.
//!
//! `fixtures/` holds cut-down files small enough to commit, which the tests here read on every
//! run; its README says how each was made. The full-size photos in the git-ignored `samples/`
//! folder at the repo root are only read by the `#[ignore]` test, run with
//! `cargo test -p imangoe-core -- --ignored`.

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Instant;

use exif::{In, Reader, Tag};
use imangoe_core::export::{Exported, Job, Outcome, export_embedded_jpeg};
use imangoe_core::format::ImageFormat;
use imangoe_core::thumbnail::{
    Thumbnail, ThumbnailCache, ThumbnailRequest, can_thumbnail, thumbnail,
};
use tempfile::TempDir;

/// Where the fixture keeps the orientation of its first directory: 16 bits, little-endian.
const FIXTURE_ORIENTATION_AT: usize = 78;

/// The start of an a6700 ARW, up to the end of its 1616x1080 preview.
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/a6700.arw")
}

/// A copy of the fixture in `dir` whose orientation says the camera was turned.
fn turned_fixture(dir: &TempDir, orientation: u16) -> PathBuf {
    let mut bytes = fs::read(fixture()).unwrap();
    let value = FIXTURE_ORIENTATION_AT..FIXTURE_ORIENTATION_AT + 2;
    assert_eq!(
        bytes[value.clone()],
        1_u16.to_le_bytes(),
        "the fixture is upright"
    );
    bytes[value].copy_from_slice(&orientation.to_le_bytes());
    let path = dir.path().join("turned.arw");
    fs::write(&path, bytes).unwrap();
    path
}

/// Exports the largest JPEG embedded in `source`, with the camera's EXIF.
fn export(source: &Path, output: &Path) -> Exported {
    let job = Job {
        source: source.to_path_buf(),
        output: output.to_path_buf(),
    };
    match export_embedded_jpeg(&job, false, true).unwrap() {
        Outcome::Exported(exported) => exported,
        Outcome::Skipped => panic!("{} already exists", output.display()),
    }
}

fn size(thumbnail: &Thumbnail) -> (u32, u32) {
    thumbnail.image.dimensions()
}

fn full_size(thumbnail: &Thumbnail) -> (u32, u32) {
    (thumbnail.full_width, thumbnail.full_height)
}

#[test]
fn makes_a_thumbnail_of_an_a6700_arw() {
    let made = thumbnail(&fixture(), 256).unwrap();

    assert_eq!(size(&made), (256, 171));
    // The fixture ends before the full-size JPEG, so the preview is the largest one in it.
    assert_eq!(full_size(&made), (1616, 1080));
    // The middle of the frame isn't blank: the preview really was decoded.
    let (width, height) = size(&made);
    let row: Vec<_> = (0..width)
        .map(|x| made.image.get_pixel(x, height / 2).0)
        .collect();
    assert!(row.iter().any(|pixel| pixel != &row[0]));
    assert!(row.iter().all(|pixel| pixel[3] == 255));
}

#[test]
fn turns_an_a6700_arw_the_right_way_up() {
    let dir = tempfile::tempdir().unwrap();
    // 6: the picture needs a quarter turn clockwise.
    let turned = turned_fixture(&dir, 6);

    let made = thumbnail(&turned, 256).unwrap();

    assert_eq!(size(&made), (171, 256));
    assert_eq!(full_size(&made), (1080, 1616));
}

#[test]
fn exports_the_embedded_jpeg_with_the_cameras_exif() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("a6700.jpg");

    let exported = export(&fixture(), &output);

    assert_eq!((exported.width, exported.height), (1616, 1080));
    assert_eq!(exported.ifd_index, 0);
    let exif = Reader::new()
        .read_from_container(&mut BufReader::new(File::open(&output).unwrap()))
        .unwrap();
    let text = |tag| {
        exif.get_field(tag, In::PRIMARY)
            .unwrap_or_else(|| panic!("the export has no {tag}"))
            .display_value()
            .to_string()
    };
    assert_eq!(text(Tag::Make), "\"SONY\"");
    assert_eq!(text(Tag::Model), "\"ILCE-6700\"");
    assert_eq!(text(Tag::DateTimeOriginal), "2026-08-02 16:10:52");
    assert_eq!(text(Tag::PixelXDimension), "1616");
    assert_eq!(text(Tag::PixelYDimension), "1080");
    assert!(exif.get_field(Tag::MakerNote, In::PRIMARY).is_none());

    // The export is an ordinary JPEG file that thumbnails like the ARW it came from.
    let made = thumbnail(&output, 256).unwrap();
    assert_eq!(size(&made), (256, 171));
    assert_eq!(full_size(&made), (1616, 1080));
}

#[test]
fn an_exported_jpeg_keeps_the_orientation() {
    let dir = tempfile::tempdir().unwrap();
    // 8: the picture needs a quarter turn counter-clockwise.
    let turned = turned_fixture(&dir, 8);
    let output = dir.path().join("turned.jpg");

    export(&turned, &output);

    let made = thumbnail(&output, 256).unwrap();
    assert_eq!(size(&made), (171, 256));
    assert_eq!(full_size(&made), (1080, 1616));
}

#[test]
fn keeps_an_a6700_thumbnail_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let cache = ThumbnailCache::new(dir.path().join("thumbnails"), 1 << 30);
    let listed = fs::metadata(fixture()).unwrap();
    let request = ThumbnailRequest {
        path: fixture(),
        size: Some(listed.len()),
        modified: Some(listed.modified().unwrap()),
        max_side: 256,
    };
    let made = thumbnail(&fixture(), 256).unwrap();

    cache.put(&request, &made).unwrap();
    let kept = cache.get(&request).unwrap();

    assert_eq!(size(&kept), (256, 171));
    assert_eq!(full_size(&kept), (1616, 1080));
    // The JPEG it's kept as changes each color by about one step in 255, on average.
    let total: u64 = made
        .image
        .as_raw()
        .iter()
        .zip(kept.image.as_raw())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    let average = total as f64 / made.image.as_raw().len() as f64;
    let entries: Vec<_> = fs::read_dir(cache.dir()).unwrap().collect();
    let bytes = entries[0].as_ref().unwrap().metadata().unwrap().len();
    eprintln!("kept in {bytes} bytes, {average:.2} steps from the thumbnail made");
    assert_eq!(entries.len(), 1);
    assert!(average < 2.5, "{average:.2} steps on average");
}

/// Makes a thumbnail of `path` and prints how long it took.
fn timed_thumbnail(path: &Path) -> Thumbnail {
    let started = Instant::now();
    let made = thumbnail(path, 256).unwrap_or_else(|error| panic!("{error:#}"));
    let (width, height) = size(&made);
    eprintln!(
        "{}: {width}x{height} of {}x{} in {:?}",
        path.display(),
        made.full_width,
        made.full_height,
        started.elapsed()
    );
    assert!(width.max(height) <= 256 && width > 0 && height > 0);
    made
}

/// Goes through every photo in `samples/`, which needs at least one ARW:
///
/// - Each JPEG, PNG and ARW gets a thumbnail. One with "portrait" in its name has to come out
///   taller than wide.
/// - Each ARW's full-size JPEG is exported and gets a thumbnail too, as a real camera JPEG.
/// - HEIF files only have to be refused with a clear error, until they're supported.
#[test]
#[ignore = "needs full-size photos in samples/"]
fn handles_the_sample_photos() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let entries = fs::read_dir(&folder).unwrap_or_else(|error| {
        panic!("{}: {error}; put full-size photos there", folder.display())
    });
    let dir = tempfile::tempdir().unwrap();
    let mut arws = 0;
    for entry in entries {
        let path = entry.unwrap().path();
        let Some(format) = ImageFormat::from_path(&path) else {
            continue;
        };
        if !can_thumbnail(format) {
            let error = thumbnail(&path, 256).unwrap_err();
            assert!(format!("{error:#}").contains("HEIF"), "{error:#}");
            eprintln!("{}: {}, not supported yet", path.display(), format.label());
            continue;
        }

        let made = timed_thumbnail(&path);
        let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
        if name.contains("portrait") {
            let (width, height) = size(&made);
            assert!(height > width, "{} isn't upright", path.display());
        }
        if format == ImageFormat::Arw {
            arws += 1;
            let output = dir.path().join(format!("{name}.jpg"));
            let exported = export(&path, &output);
            eprintln!(
                "{}: exported {}x{}, {} bytes",
                path.display(),
                exported.width,
                exported.height,
                exported.jpeg_bytes
            );
            let from_jpeg = timed_thumbnail(&output);
            assert_eq!(size(&from_jpeg), size(&made));
            assert_eq!(full_size(&from_jpeg), full_size(&made));
        }
    }
    assert!(arws > 0, "{} has no ARW photo", folder.display());
}
