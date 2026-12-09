//! Tests against real camera files.
//!
//! `fixtures/` holds cut-down files small enough to commit, which the tests here read on every
//! run; its README says how each was made. The full-size photos in the git-ignored `samples/`
//! folder at the repo root are only read by the `#[ignore]` test, run with
//! `cargo test -p imangoe-core -- --ignored`.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use exif::{In, Reader, Tag};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};
use imangoe_core::clipboard::{MadeOf, jpeg_for};
use imangoe_core::details::photo_details;
use imangoe_core::export::{Exported, Job, Outcome, export_embedded_jpeg};
use imangoe_core::format::ImageFormat;
use imangoe_core::geometry::{Crop, Geometry, Turn};
use imangoe_core::grade::{
    ChannelOrder, Edit, Grade, Grain, Pipeline, Vignette, edit_name_in, looks, save_jpeg,
};
use imangoe_core::info::{DateTaken, ImageInfo, image_info};
use imangoe_core::retouch::fill::{self, Fill, Mask, PatchMatch, Rect, Region};
use imangoe_core::retouch::{
    Area, Engines, FillEngine, Kind, Op, Patches, PhotoKey, Retouch, WAND_MOST, apply,
    apply_scaled, wand,
};
use imangoe_core::thumbnail::{
    FullPixels, Thumbnail, ThumbnailCache, ThumbnailRequest, full_picture, preview, thumbnail,
    thumbnail_with_tile_threads,
};
use tempfile::TempDir;

/// Where the fixture keeps the orientation of its first directory: 16 bits, little-endian.
const FIXTURE_ORIENTATION_AT: usize = 78;

/// How closely two thumbnails of the same shot have to match, in dB: one from the ARW's JPEG
/// preview and one from the HIF's HEVC pictures. They're separate encodings of the camera's
/// rendering, shrunk along different paths: about 32 dB at 256 pixels. A misread picture, with
/// wrong colours or turned the wrong way, comes out far below.
const SAME_SHOT_PSNR: f64 = 28.0;

/// The start of an a6700 ARW, up to the end of its 1616x1080 preview.
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/a6700.arw")
}

/// The HIF the camera wrote with that ARW, cut down to its built-in thumbnail and preview.
fn hif_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/a6700.hif")
}

/// A copy of the HIF fixture in `dir` turned by its rotation property, which all its pictures
/// share: quarter turns anticlockwise.
fn turned_hif(dir: &TempDir, quarter_turns: u8) -> PathBuf {
    let mut bytes = fs::read(hif_fixture()).unwrap();
    let boxes = &bytes[..4096];
    let at: Vec<usize> = (0..boxes.len() - 4)
        .filter(|&i| &boxes[i..i + 4] == b"irot")
        .collect();
    assert_eq!(at.len(), 1, "one rotation property");
    let value = at[0] + 4;
    assert_eq!(bytes[value], 0, "the fixture is upright");
    bytes[value] = quarter_turns;
    let path = dir.path().join("turned.hif");
    fs::write(&path, bytes).unwrap();
    path
}

/// How closely two thumbnails match: the PSNR of their colours, in dB.
fn psnr(a: &Thumbnail, b: &Thumbnail) -> f64 {
    assert_eq!(size(a), size(b));
    let squared: f64 = a
        .image
        .pixels()
        .zip(b.image.pixels())
        .flat_map(|(a, b)| (0..3).map(move |c| (f64::from(a[c]) - f64::from(b[c])).powi(2)))
        .sum();
    let mean = squared / (a.image.len() / 4 * 3) as f64;
    10.0 * (255.0 * 255.0 / mean).log10()
}

/// `thumbnail` at the size of `like`. The ARW fixture has no full-size JPEG, so its full size is
/// its 1616x1080 preview's, and its thumbnails can come out a row off from the HIF's.
fn sized_like(mut thumbnail: Thumbnail, like: &Thumbnail) -> Thumbnail {
    let (width, height) = size(like);
    if size(&thumbnail) != (width, height) {
        thumbnail.image = imageops::resize(&thumbnail.image, width, height, FilterType::Triangle);
    }
    thumbnail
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
    match export_embedded_jpeg(&job, true).unwrap() {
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

#[test]
fn reads_the_details_of_an_a6700_raw_heif_pair() {
    let arw = photo_details(&fixture()).unwrap();
    let hif = photo_details(&hif_fixture()).unwrap();

    assert_eq!(arw.format, ImageFormat::Arw);
    assert_eq!(arw.size, fs::metadata(fixture()).unwrap().len());
    // The fixture ends before the full-size JPEG, so the preview is the largest picture.
    let taken = DateTaken {
        year: 2026,
        month: 8,
        day: 2,
        hour: 16,
        minute: 10,
        second: 52,
    };
    assert_eq!(
        arw.info,
        Some(ImageInfo {
            width: 1616,
            height: 1080,
            taken: Some(taken)
        })
    );
    // The camera wrote no GPS position, artist or copyright, and no lens make for its Sigma
    // lens.
    let lines: Vec<(&str, &str)> = arw
        .exif
        .iter()
        .map(|(label, line)| (*label, line.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            ("Camera", "SONY ILCE-6700"),
            ("Lens", "18-50mm F2.8 DC DN | Contemporary 021"),
            ("Shutter speed", "1/250 s"),
            ("Aperture", "f/2.8"),
            ("ISO", "ISO 2000"),
            ("Focal length", "18 mm (27 mm in 35 mm terms)"),
            ("Exposure compensation", "0 EV"),
            ("Exposure program", "Manual"),
            ("Metering mode", "Multi-segment"),
            ("Flash", "Didn't fire"),
            ("White balance", "Auto"),
            ("Time zone", "−08:00"),
            ("Software", "ILCE-6700 v2.00"),
        ]
    );

    // The HIF fixture's Exif item is zeroed, so it has no lines.
    assert_eq!(hif.format, ImageFormat::Heif);
    assert_eq!(
        hif.info,
        Some(ImageInfo {
            width: 6192,
            height: 4128,
            taken: None
        })
    );
    assert!(hif.exif.is_empty(), "{:?}", hif.exif);
}

#[test]
fn makes_thumbnails_of_an_a6700_hif_that_match_its_arw() {
    // 256 pixels come from the 4:2:0 320x212 thumbnail, 512 from the 4:2:2 1616x1080 preview.
    for (side, expected) in [(256, (256, 171)), (512, (512, 341))] {
        let from_hif = thumbnail(&hif_fixture(), side).unwrap();
        let from_arw = sized_like(thumbnail(&fixture(), side).unwrap(), &from_hif);

        assert_eq!(size(&from_hif), expected);
        assert_eq!(full_size(&from_hif), (6192, 4128));
        let db = psnr(&from_hif, &from_arw);
        eprintln!("{side} pixels: the HIF's thumbnail is {db:.1} dB from the ARW's");
        assert!(db > SAME_SHOT_PSNR, "{side} pixels: {db:.1} dB");
    }
}

#[test]
fn turns_an_a6700_hif_the_right_way_up() {
    let dir = tempfile::tempdir().unwrap();
    // Three quarter turns anticlockwise, a quarter turn clockwise: as EXIF orientation 6.
    let path = turned_hif(&dir, 3);
    let hif = thumbnail(&path, 256).unwrap();
    let arw = thumbnail(&turned_fixture(&dir, 6), 256).unwrap();

    assert_eq!(size(&hif), (171, 256));
    assert_eq!(full_size(&hif), (4128, 6192));
    let db = psnr(&hif, &arw);
    assert!(db > SAME_SHOT_PSNR, "turned the other way? {db:.1} dB");

    let quick = preview(&path, 512).unwrap().unwrap();
    assert_eq!(size(&quick), (341, 512));
    assert_eq!(full_size(&quick), (4128, 6192));
    assert!(quick.image == thumbnail(&path, 512).unwrap().image);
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

/// Times the read, decode, orientation and resize together, as seen by the caller.
fn timed<T>(path: &Path, label: &str, read: impl FnOnce() -> anyhow::Result<T>) -> T {
    let start = Instant::now();
    let result = read().unwrap_or_else(|error| panic!("{error:#}"));
    let milliseconds = start.elapsed().as_secs_f64() * 1000.0;
    eprintln!("{}: {label} in {milliseconds:.1} ms", path.display());
    result
}

/// Times each viewer size independently. Fitted sizes are for the actual viewport and photo
/// aspect ratio (a landscape 3:2 photo fits a 1920x1080 screen at 1620x1080).
fn viewer_pictures(path: &Path, format: ImageFormat, dimensions: (u32, u32)) -> Thumbnail {
    let (width, height) = dimensions;
    let longest = width.max(height);
    match timed(path, "quick preview", || preview(path, longest)) {
        Some(quick) => {
            assert_eq!(full_size(&quick), dimensions);
            eprintln!(
                "  preview pixels: {}x{}",
                quick.image.width(),
                quick.image.height()
            );
        }
        None => eprintln!("  no separate preview"),
    }

    for (screen_width, screen_height) in [(1920, 1080), (2560, 1440)] {
        let scale = (f64::from(screen_width) / f64::from(width))
            .min(f64::from(screen_height) / f64::from(height))
            .min(1.0);
        let side = (f64::from(longest) * scale).round() as u32;
        let label = format!("exact fit for {screen_width}x{screen_height} ({side} px)");
        let fitted = timed(path, &label, || thumbnail(path, side));
        assert_eq!(full_size(&fitted), dimensions);
        assert!(fitted.image.width().max(fitted.image.height()) <= side);
    }

    let full = timed(path, "full size", || thumbnail(path, u32::MAX));
    assert_eq!(size(&full), dimensions);
    if format == ImageFormat::Heif {
        let serial = timed(path, "full size, one tile at a time", || {
            thumbnail_with_tile_threads(path, u32::MAX, 1)
        });
        assert!(
            full.image == serial.image,
            "{}: grid pixels differ",
            path.display()
        );
    }
    full
}

/// Times grading the photo at `path`, whose full picture is `full`, with a palette look and a
/// setting of the panel's on top: the table, a picture fitted to a 2560x1440 screen and the full
/// picture through it, the full picture graded exactly, vignette and grain on it, and Save as
/// JPEG, into `dir`. A JPEG saved without an edit has to look like the photo.
fn timed_grading(path: &Path, full: &Thumbnail, dir: &Path) {
    let look = looks()
        .iter()
        .find(|look| look.name == "Blockbuster")
        .unwrap();
    let mut edit = Edit::look(look.grade.clone());
    edit.settings.temperature = 10.0;
    let pipeline = Pipeline::new(&edit);
    let lut = timed(path, "grading: a table", || Ok(pipeline.lut()));

    let (width, height) = size(full);
    let scale = (2560.0 / f64::from(width)).min(1440.0 / f64::from(height));
    let fitted = imageops::thumbnail(
        &full.image,
        (f64::from(width) * scale).round() as u32,
        (f64::from(height) * scale).round() as u32,
    );
    let label = format!(
        "grading: a {}x{} picture through the table",
        fitted.width(),
        fitted.height()
    );
    let mut pixels = fitted.into_raw();
    timed(path, &label, || {
        Ok(lut.apply(&mut pixels, ChannelOrder::Bgra))
    });
    let mut pixels = full.image.as_raw().clone();
    timed(path, "grading: the full picture through the table", || {
        Ok(lut.apply(&mut pixels, ChannelOrder::Rgba))
    });
    drop(pixels);
    let picture = timed(path, "the full picture at its precision", || {
        full_picture(path)
    });
    assert_eq!(picture.pixels.dimensions(), (width, height));
    timed(path, "grading: the full picture exactly", || {
        Ok(pipeline.render(&picture.pixels, &Geometry::default()))
    });
    // Turned a quarter, which reads the picture down its columns, and cropped to a third of it.
    let turned = Geometry {
        turn: Turn::new(1, false),
        crop: Crop {
            left: 0.2,
            top: 0.2,
            right: 0.8,
            bottom: 0.75,
        },
    };
    let framed = timed(path, "grading: the full picture turned and cropped", || {
        Ok(pipeline.render(&picture.pixels, &turned))
    });
    let (framed_width, framed_height) = turned.frame((width, height));
    assert_eq!(
        framed.len(),
        framed_width as usize * framed_height as usize * 3
    );
    drop(framed);
    // The finest grain is each pixel's own; any larger is smoothed from a lattice.
    for (grain_size, what) in [
        (0.0, "grading: vignette and fine grain on the full picture"),
        (
            100.0,
            "grading: vignette and coarse grain on the full picture",
        ),
    ] {
        let effects = Pipeline::of(&[Grade {
            vignette: Vignette {
                amount: -25.0,
                ..Vignette::default()
            },
            grain: Grain {
                amount: 20.0,
                size: grain_size,
            },
            ..Grade::default()
        }]);
        timed(path, what, || {
            Ok(effects.render(&picture.pixels, &Geometry::default()))
        });
    }
    drop(picture);

    let output = edit_name_in(dir, path).unwrap();
    timed(path, "Save as JPEG with Blockbuster", || {
        save_jpeg(path, &edit, &output, None, &Engines::default())
    });
    eprintln!("  {} bytes", fs::metadata(&output).unwrap().len());
    assert_eq!(image::image_dimensions(&output).unwrap(), (width, height));
    let exif = Reader::new()
        .read_from_container(&mut BufReader::new(File::open(&output).unwrap()))
        .unwrap();
    let orientation = exif
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|field| field.value.get_uint(0));
    assert_eq!(orientation, Some(1), "{}", output.display());

    let unedited = edit_name_in(dir, path).unwrap();
    save_jpeg(path, &Edit::default(), &unedited, None, &Engines::default()).unwrap();
    let photo = thumbnail(path, 256).unwrap();
    let db = psnr(
        &photo,
        &sized_like(thumbnail(&unedited, 256).unwrap(), &photo),
    );
    assert!(
        db > SAME_SHOT_PSNR,
        "{} saved unedited: {db:.1} dB",
        path.display()
    );
}

/// Goes through every photo in `samples/`, which needs at least one ARW:
///
/// - Each photo gets a thumbnail. One with "portrait" in its name has to come out taller than
///   wide.
/// - Each ARW's full-size JPEG is exported and gets a thumbnail too, as a real camera JPEG.
/// - Each HIF with an ARW of the same name, as the camera writes RAW+HEIF pairs, has to match
///   it: in thumbnails from their built-in pictures, and in their full-size pictures, which for
///   the HIF means decoding its grid of tiles. Their Photo Details have to say the same, which
///   reads the HIF's Exif item, zeroed in the fixture.
/// - Time the viewer's preview, 1080p fit, 1440p fit and full picture. Compare HEIF grid pixels
///   with one and multiple tile threads. Include the exported JPEG and one PNG made in the temp
///   folder from its pixels, so the same shot exercises all four formats.
/// - Time Copy as JPEG of each ARW and HIF, whose JPEG has to look like the photo.
/// - Time grading each ARW and HIF, and Save as JPEG, as [`timed_grading`] says.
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

        let made = timed_thumbnail(&path);
        let full = viewer_pictures(&path, format, full_size(&made));
        if matches!(format, ImageFormat::Arw | ImageFormat::Heif) {
            timed_grading(&path, &full, dir.path());
        }
        drop(full);
        if matches!(format, ImageFormat::Arw | ImageFormat::Heif) {
            // A folder of its own, which Copy as JPEG keeps to its newest few.
            let folder = dir.path().join("shared");
            let shared = timed(&path, "Copy as JPEG", || jpeg_for(&path, &folder));
            let jpeg = &shared.jpeg;
            eprintln!(
                "  {} bytes, made of {:?}",
                fs::metadata(jpeg).unwrap().len(),
                shared.made_of
            );
            let db = psnr(&made, &sized_like(thumbnail(jpeg, 256).unwrap(), &made));
            assert!(db > SAME_SHOT_PSNR, "{}'s JPEG: {db:.1} dB", path.display());
            // An ARW with the HIF the camera wrote with it gives that HIF's JPEG.
            let beside = ["HIF", "hif"].map(|extension| path.with_extension(extension));
            if format == ImageFormat::Arw
                && let Some(hif) = beside.into_iter().find(|hif| hif.exists())
            {
                assert_eq!(shared.made_of, MadeOf::Heif(hif), "{}", path.display());
            }
        }
        if format == ImageFormat::Heif
            && let Some(arw) = ["ARW", "arw"]
                .map(|extension| path.with_extension(extension))
                .into_iter()
                .find(|arw| arw.exists())
        {
            let from_arw = thumbnail(&arw, 256).unwrap();
            let db = psnr(&made, &from_arw);
            eprintln!("{}: {db:.1} dB from its ARW at 256 pixels", path.display());
            assert!(db > SAME_SHOT_PSNR, "{}: {db:.1} dB", path.display());

            let hif_info = image_info(&path).unwrap();
            eprintln!("{}: {hif_info:?}", path.display());
            assert!(hif_info.taken.is_some(), "{} has no date", path.display());
            assert_eq!(hif_info, image_info(&arw).unwrap(), "{}", path.display());
            let hif_lines = photo_details(&path).unwrap().exif;
            assert!(!hif_lines.is_empty(), "{} has no EXIF", path.display());
            assert_eq!(
                hif_lines,
                photo_details(&arw).unwrap().exif,
                "{}",
                path.display()
            );

            let started = Instant::now();
            let full_hif = thumbnail(&path, 1920).unwrap_or_else(|error| panic!("{error:#}"));
            let elapsed = started.elapsed();
            let full_arw = thumbnail(&arw, 1920).unwrap();
            let db = psnr(&full_hif, &full_arw);
            eprintln!(
                "{}: full-size picture decoded in {elapsed:?}, {db:.1} dB from its ARW",
                path.display()
            );
            assert!(db > SAME_SHOT_PSNR, "{}: {db:.1} dB", path.display());
        }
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
            let full = viewer_pictures(&output, ImageFormat::Jpeg, full_size(&from_jpeg));
            if arws == 1 {
                let png = dir.path().join("from-embedded-jpeg.png");
                full.image.save(&png).unwrap();
                drop(full);
                viewer_pictures(&png, ImageFormat::Png, full_size(&from_jpeg));
            }
        }
    }
    assert!(arws > 0, "{} has no ARW photo", folder.display());
}

/// The seed the sample photos' holes are filled from.
const FILL_SEED: u64 = 2026;

/// A hole in a photo `size`: an ellipse with its middle at `middle`, parts of the photo's width
/// and height from its top left, `axes` parts of its long side across and down.
fn ellipse(size: (u32, u32), middle: (f64, f64), axes: (f64, f64)) -> Mask {
    let long = f64::from(size.0.max(size.1));
    let (middle_x, middle_y) = (middle.0 * f64::from(size.0), middle.1 * f64::from(size.1));
    let (radius_x, radius_y) = (axes.0 * long / 2.0, axes.1 * long / 2.0);
    let left = (middle_x - radius_x).floor().max(0.0) as u32;
    let top = (middle_y - radius_y).floor().max(0.0) as u32;
    let right = ((middle_x + radius_x).ceil() as u32 + 1).min(size.0);
    let bottom = ((middle_y + radius_y).ceil() as u32 + 1).min(size.1);
    let (width, height) = (right - left, bottom - top);
    let inside = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| {
            let across = (f64::from(left + x) + 0.5 - middle_x) / radius_x;
            let down = (f64::from(top + y) + 0.5 - middle_y) / radius_y;
            across * across + down * down <= 1.0
        })
        .collect();
    let bounds = Rect {
        left,
        top,
        width,
        height,
    };
    Mask { bounds, inside }.trimmed().unwrap()
}

/// A wire across a photo `size`, as a power line: from `from` to `to`, parts of the photo's width
/// and height, sagging by `sag` of its height in the middle, `thickness` parts of its long side
/// thick.
fn wire(size: (u32, u32), from: (f64, f64), to: (f64, f64), sag: f64, thickness: f64) -> Mask {
    let half = thickness * f64::from(size.0.max(size.1)) / 2.0;
    let points: Vec<(f64, f64)> = (0..=32)
        .map(|step| {
            let along = f64::from(step) / 32.0;
            let x = from.0 + (to.0 - from.0) * along;
            let y = from.1 + (to.1 - from.1) * along + sag * 4.0 * along * (1.0 - along);
            (x * f64::from(size.0), y * f64::from(size.1))
        })
        .collect();
    let (width, height) = size;
    let mut inside = vec![false; width as usize * height as usize];
    for pair in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let left = (x0.min(x1) - half).floor().max(0.0) as u32;
        let top = (y0.min(y1) - half).floor().max(0.0) as u32;
        let right = ((x0.max(x1) + half).ceil() as u32 + 1).min(width);
        let bottom = ((y0.max(y1) + half).ceil() as u32 + 1).min(height);
        for y in top..bottom {
            for x in left..right {
                let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let along =
                    (((px - x0) * dx + (py - y0) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                if (px - x0 - along * dx).hypot(py - y0 - along * dy) <= half {
                    inside[(y * width + x) as usize] = true;
                }
            }
        }
    }
    let bounds = Rect {
        left: 0,
        top: 0,
        width,
        height,
    };
    Mask { bounds, inside }.trimmed().unwrap()
}

/// The holes the masks in `samples/masks/`, or the folder `IMANGOE_FILL_MASKS` names, draw in the
/// photo at `path`, `size`: each PNG whose name starts with the photo's, white where the hole is,
/// scaled to the photo's size, by name.
fn masks_of(path: &Path, size: (u32, u32)) -> Vec<(String, Mask)> {
    let named = std::env::var_os("IMANGOE_FILL_MASKS").map(PathBuf::from);
    let Some(folder) = named.or_else(|| path.parent().map(|folder| folder.join("masks"))) else {
        return Vec::new();
    };
    let stem = path.file_stem().unwrap().to_string_lossy().to_lowercase();
    let Ok(entries) = fs::read_dir(&folder) else {
        return Vec::new();
    };
    let mut masks: Vec<(String, Mask)> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|mask| {
            let name = mask.file_name().unwrap().to_string_lossy().to_lowercase();
            name.starts_with(&stem) && name.ends_with(".png")
        })
        .filter_map(|mask| {
            let name = mask.file_stem().unwrap().to_string_lossy().into_owned();
            let drawn = image::open(&mask).unwrap().to_luma8();
            let drawn = imageops::resize(&drawn, size.0, size.1, FilterType::Nearest);
            let inside = drawn.pixels().map(|pixel| pixel.0[0] > 127).collect();
            let bounds = Rect {
                left: 0,
                top: 0,
                width: size.0,
                height: size.1,
            };
            Some((name, Mask { bounds, inside }.trimmed()?))
        })
        .collect();
    masks.sort_by(|a, b| a.0.cmp(&b.0));
    masks
}

/// How many times a photo `size` is halved for the size a fill shows on a 2560x1440 screen first:
/// the smallest still as large as the photo fitted there.
fn screen_halvings(size: (u32, u32)) -> u32 {
    let fitted = (2560.0 / f64::from(size.0)).min(1440.0 / f64::from(size.1));
    let mut halvings = 0;
    while 0.5_f64.powi(halvings as i32 + 1) >= fitted {
        halvings += 1;
    }
    halvings
}

/// Around a hole in `bounds`, in a photo `size`, to look at it: with 40% of its larger side
/// around it, or 160 pixels, at most 2400 by 1800 about its middle.
fn crop_around(bounds: Rect, size: (u32, u32)) -> Rect {
    let margin = (bounds.width.max(bounds.height) * 2 / 5).max(160);
    let spread = |start: u32, end: u32, length: u32, most: u32| {
        let (mut start, mut end) = (start.saturating_sub(margin), (end + margin).min(length));
        if end - start > most {
            let middle = (start + end) / 2;
            (start, end) = (middle - most / 2, middle + most / 2);
        }
        (start, end)
    };
    let (left, right) = spread(bounds.left, bounds.right(), size.0, 2400);
    let (top, bottom) = spread(bounds.top, bounds.bottom(), size.1, 1800);
    Rect {
        left,
        top,
        width: right - left,
        height: bottom - top,
    }
}

/// The part `crop` of `picture` as 8-bit RGB, to look at, with the hole `tint` gives tinted
/// magenta.
fn rgb_of(picture: &FullPixels, crop: Rect, tint: Option<&Mask>) -> RgbImage {
    RgbImage::from_fn(crop.width, crop.height, |x, y| {
        let (x, y) = (crop.left + x, crop.top + y);
        let level = |sample: u16| ((u32::from(sample) * 255 + 32767) / 65535) as u8;
        let [red, green, blue] = match picture {
            FullPixels::Rgba8(image) => {
                let [red, green, blue, _] = image.get_pixel(x, y).0;
                [red, green, blue]
            }
            FullPixels::Rgb16(image) => image.get_pixel(x, y).0.map(level),
            FullPixels::Rgba16(image) => {
                let [red, green, blue, _] = image.get_pixel(x, y).0.map(level);
                [red, green, blue]
            }
        };
        let tinted = tint.is_some_and(|mask| {
            let bounds = mask.bounds;
            (bounds.left..bounds.right()).contains(&x)
                && (bounds.top..bounds.bottom()).contains(&y)
                && mask.inside[((y - bounds.top) * bounds.width + x - bounds.left) as usize]
        });
        if tinted {
            Rgb([red / 2 + 127, green / 2, blue / 2 + 127])
        } else {
            Rgb([red, green, blue])
        }
    })
}

/// The part `crop` of `image`, a fill's picture, as 8-bit RGB, within it.
fn rgb_of_filled(image: &fill::Image, crop: Rect) -> RgbImage {
    let right = crop.right().min(image.width as u32);
    let bottom = crop.bottom().min(image.height as u32);
    let (width, height) = (
        right.saturating_sub(crop.left),
        bottom.saturating_sub(crop.top),
    );
    RgbImage::from_fn(width.max(1), height.max(1), |x, y| {
        let at = ((crop.top + y).min(bottom.saturating_sub(1)) as usize * image.width
            + (crop.left + x).min(right.saturating_sub(1)) as usize)
            * image.channels;
        let pixel = &image.samples[at..at + 3];
        Rgb([0, 1, 2].map(|channel| pixel[channel].round().clamp(0.0, 255.0) as u8))
    })
}

/// Saves `image` as a JPEG at `path`, to look at.
fn keep_jpeg(image: &RgbImage, path: &Path) {
    let file = BufWriter::new(File::create(path).unwrap());
    JpegEncoder::new_with_quality(file, 92)
        .encode_image(image)
        .unwrap();
}

/// Fills `mask`'s hole in `picture`, the photo at `path`, on every core and on 8 threads, timing
/// the size a 2560x1440 screen shows first, its picture made, and the full size, and checking the
/// two fills are the same. Keeps 100% crops of the photo before, with the hole tinted, and after,
/// what the screen would show first, and the whole photo after shrunk to 2560 pixels, as JPEGs
/// named `prefix` and what each is.
fn fill_and_keep(path: &Path, picture: &FullPixels, name: &str, mask: &Mask, prefix: &str) {
    let size = picture.dimensions();
    let window = fill::window(mask, size);
    let region = Region::of(picture, window, mask);
    let screen = screen_halvings(size);
    let cancel = AtomicBool::new(false);
    let mut runs: Vec<(usize, Duration, Duration)> = Vec::new();
    let mut fills = Vec::new();
    let mut shown_first: Option<(u32, fill::Image)> = None;
    let mut sizes = 0;
    for threads in [PatchMatch::default().threads, 8] {
        let started = Instant::now();
        let mut screen_at = None;
        sizes = 0;
        let filled = PatchMatch { threads }
            .fill(&region, FILL_SEED, &cancel, &mut |level| {
                sizes += 1;
                if screen_at.is_none() && level.halvings() <= screen {
                    let picture = level.picture();
                    screen_at = Some(started.elapsed());
                    shown_first.get_or_insert((level.halvings(), picture));
                }
            })
            .unwrap();
        runs.push((threads, screen_at.unwrap(), started.elapsed()));
        fills.push(filled);
    }
    assert!(
        fills[0] == fills[1],
        "{}: the {name} fill differs on 8 threads",
        path.display()
    );
    let pixels = mask.inside.iter().filter(|&&inside| inside).count();
    let share = 100.0 * pixels as f64 / (f64::from(size.0) * f64::from(size.1));
    let (halvings, first) = shown_first.unwrap();
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    eprintln!(
        "{}: {name}, {}x{} with {pixels} pixels in the hole ({share:.2}%), from {}x{}, {sizes} \
         sizes: at 1/{} size in {:.0} ms and full in {:.0} ms on {} threads; {:.0} and {:.0} ms on \
         {}",
        path.display(),
        mask.bounds.width,
        mask.bounds.height,
        window.width,
        window.height,
        1 << halvings,
        ms(runs[0].1),
        ms(runs[0].2),
        runs[0].0,
        ms(runs[1].1),
        ms(runs[1].2),
        runs[1].0,
    );

    let crop = crop_around(mask.bounds, size);
    let mut after = picture.clone();
    fill::put(&mut after, window, &region, &fills[0]);
    keep_jpeg(
        &rgb_of(picture, crop, None),
        Path::new(&format!("{prefix}-1-before.jpg")),
    );
    keep_jpeg(
        &rgb_of(picture, crop, Some(mask)),
        Path::new(&format!("{prefix}-2-hole.jpg")),
    );
    keep_jpeg(
        &rgb_of(&after, crop, None),
        Path::new(&format!("{prefix}-3-after.jpg")),
    );
    let scaled = |at: u32, from: u32| at.saturating_sub(from) >> halvings;
    let first_crop = Rect {
        left: scaled(crop.left, window.left),
        top: scaled(crop.top, window.top),
        width: crop.width >> halvings,
        height: crop.height >> halvings,
    };
    keep_jpeg(
        &rgb_of_filled(&first, first_crop),
        Path::new(&format!("{prefix}-4-first.jpg")),
    );
    // Each size on the way, to see how the fill came to be.
    PatchMatch::default()
        .fill(&region, FILL_SEED, &cancel, &mut |level| {
            let halvings = level.halvings();
            let scaled = |at: u32, from: u32| at.saturating_sub(from) >> halvings;
            let crop = Rect {
                left: scaled(crop.left, window.left),
                top: scaled(crop.top, window.top),
                width: (crop.width >> halvings).max(1),
                height: (crop.height >> halvings).max(1),
            };
            let picture = rgb_of_filled(&level.picture(), crop);
            let enlarged = imageops::resize(
                &picture,
                picture.width() << halvings,
                picture.height() << halvings,
                FilterType::Nearest,
            );
            keep_jpeg(
                &enlarged,
                Path::new(&format!("{prefix}-6-size-{halvings}.jpg")),
            );
        })
        .unwrap();
    let whole = Rect {
        left: 0,
        top: 0,
        width: size.0,
        height: size.1,
    };
    let long = size.0.max(size.1);
    let shrunk = imageops::resize(
        &rgb_of(&after, whole, None),
        size.0 * 2560 / long,
        size.1 * 2560 / long,
        FilterType::Triangle,
    );
    keep_jpeg(&shrunk, Path::new(&format!("{prefix}-5-whole.jpg")));
}

/// Fills holes in each photo in `samples/` with the content-aware fill: an ellipse in the middle
/// 5% of the long side across, one a third of the way in about 1% of the photo, a large one 20%
/// across, a wire across the photo, and those the masks in `samples/masks/`, or the folder
/// `IMANGOE_FILL_MASKS` names, draw, white where the hole is, each PNG whose name starts with the
/// photo's. Each is filled on every core and on 8 threads, timed and checked to come out the
/// same, and kept to look at in a folder it prints, as [`fill_and_keep`] says.
#[test]
#[ignore = "needs full-size photos in samples/"]
fn fills_holes_in_the_sample_photos() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let entries = fs::read_dir(&folder).unwrap_or_else(|error| {
        panic!("{}: {error}; put full-size photos there", folder.display())
    });
    let mut paths: Vec<PathBuf> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| ImageFormat::from_path(path).is_some())
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "{} has no photo", folder.display());
    let kept = tempfile::Builder::new()
        .prefix("imangoe-fill-")
        .tempdir()
        .unwrap()
        .keep();
    for path in paths {
        let picture = timed(&path, "the full picture at its precision", || {
            full_picture(&path)
        })
        .pixels;
        let size = picture.dimensions();
        let mut holes = vec![
            (
                "centre".to_string(),
                ellipse(size, (0.5, 0.5), (0.05, 0.07)),
            ),
            (
                "third".to_string(),
                ellipse(size, (1.0 / 3.0, 1.0 / 3.0), (0.08, 0.09)),
            ),
            ("large".to_string(), ellipse(size, (0.6, 0.55), (0.2, 0.16))),
            (
                "wire".to_string(),
                wire(size, (0.08, 0.22), (0.92, 0.3), 0.06, 0.004),
            ),
        ];
        holes.extend(masks_of(&path, size));
        let photo = path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .replace('.', "-");
        for (name, mask) in &holes {
            let prefix = kept.join(format!("{photo}-{name}"));
            fill_and_keep(&path, &picture, name, mask, &prefix.to_string_lossy());
        }
        let prefix = kept.join(format!("{photo}-retouched"));
        retouch_and_keep(&path, &picture, &prefix.to_string_lossy());
    }
    eprintln!("The fills are in {}", kept.display());
}

/// Picks parts of each photo in `samples/` with the wand, as the viewer does, from a picture of
/// it [`WAND_MOST`] pixels long: clicked in its middle, a third of the way in and near its top, at
/// Tolerances of 10 and 30, contiguous, and 30 not, each timed, and drawn at the full size and on
/// a picture 2560 pixels long, as on a screen, timed. Keeps the wand's picture with what each
/// picked tinted red in a folder it prints.
#[test]
#[ignore = "needs full-size photos in samples/"]
fn picks_parts_of_the_sample_photos_with_the_wand() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let entries = fs::read_dir(&folder).unwrap_or_else(|error| {
        panic!("{}: {error}; put full-size photos there", folder.display())
    });
    let mut paths: Vec<PathBuf> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| ImageFormat::from_path(path).is_some())
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "{} has no photo", folder.display());
    let kept = tempfile::Builder::new()
        .prefix("imangoe-wand-")
        .tempdir()
        .unwrap()
        .keep();
    for path in paths {
        let source = timed(&path, "the wand's picture", || thumbnail(&path, WAND_MOST));
        let picture = &source.image;
        let full = (source.full_width, source.full_height);
        let long = full.0.max(full.1);
        let screen = (full.0 * 2560 / long, full.1 * 2560 / long);
        let photo = path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .replace('.', "-");
        let clicks = [
            ("middle", [0.5, 0.5]),
            ("third", [1.0 / 3.0, 1.0 / 3.0]),
            ("top", [0.5, 0.08]),
        ];
        for (name, at) in clicks {
            for (tolerance, contiguous) in [(10.0, true), (30.0, true), (30.0, false)] {
                let started = Instant::now();
                let picked = wand(picture, at, tolerance, contiguous).unwrap();
                let picking = started.elapsed();
                let area = Area {
                    shapes: vec![(Op::Add, picked)],
                    feather: 0.0,
                };
                let started = Instant::now();
                area.mask(full.0, full.1).unwrap();
                let at_full = started.elapsed();
                let started = Instant::now();
                let shown = area.mask(screen.0, screen.1).unwrap();
                let on_screen = started.elapsed();
                let how = if contiguous { "" } else { " anywhere" };
                eprintln!(
                    "{}: the wand at the {name}, {tolerance}{how}, picked {:.1}% in {:.0} ms, \
                     drawn at the full size in {:.0} ms and {}x{} in {:.1} ms",
                    path.display(),
                    shown.share_of(screen) * 100.0,
                    picking.as_secs_f64() * 1000.0,
                    at_full.as_secs_f64() * 1000.0,
                    screen.0,
                    screen.1,
                    on_screen.as_secs_f64() * 1000.0,
                );
                let (width, height) = picture.dimensions();
                let coverage = area.mask(width, height).unwrap();
                let tinted = RgbImage::from_fn(width, height, |x, y| {
                    let [red, green, blue, _] = picture.get_pixel(x, y).0;
                    let covered = coverage.at(x, y);
                    let tint = |level: u8, to: f32| {
                        (f32::from(level) + (to - f32::from(level)) * covered * 0.6).round() as u8
                    };
                    Rgb([tint(red, 255.0), tint(green, 0.0), tint(blue, 0.0)])
                });
                let all = if contiguous { "" } else { "-anywhere" };
                let file = format!("{photo}-{name}-{tolerance}{all}.jpg");
                keep_jpeg(&tinted, &kept.join(file));
            }
        }
    }
    eprintln!("What the wand picked is in {}", kept.display());
}

/// A lasso round an ellipse in a photo `size`, with its middle at `middle`, parts of the photo's
/// width and height, `axes` parts of its long side across and down, of 96 points.
fn ellipse_lasso(size: (u32, u32), middle: (f64, f64), axes: (f64, f64)) -> Area {
    let long = f64::from(size.0.max(size.1));
    let points = (0..96).map(|step| {
        let angle = std::f64::consts::TAU * f64::from(step) / 96.0;
        let x = middle.0 + angle.cos() * axes.0 * long / 2.0 / f64::from(size.0);
        let y = middle.1 + angle.sin() * axes.1 * long / 2.0 / f64::from(size.1);
        [x as f32, y as f32]
    });
    Area::lasso(points)
}

/// Retouches `picture`, the photo at `path`, as an edit would: a Blur, a Pixelate and a Remove,
/// each alone, at the full size (`apply`), timed, and on a picture of it 2560 pixels long, as on
/// a screen (`apply_scaled`), timed, the Remove from the patch the full size kept. Keeps a crop of
/// each at the full size, as `prefix` and the retouch.
fn retouch_and_keep(path: &Path, picture: &FullPixels, prefix: &str) {
    let size = picture.dimensions();
    let photo = PhotoKey::of(path).unwrap();
    let patches = Patches::default();
    let engines = Engines::default();
    let long = size.0.max(size.1);
    let whole = Rect {
        left: 0,
        top: 0,
        width: size.0,
        height: size.1,
    };
    let shown = image::DynamicImage::ImageRgb8(rgb_of(picture, whole, None)).to_rgba8();
    let (screen_width, screen_height) = (size.0 * 2560 / long, size.1 * 2560 / long);
    let screen = imageops::resize(&shown, screen_width, screen_height, FilterType::Triangle);
    drop(shown);
    let mut feathered = ellipse_lasso(size, (0.3, 0.62), (0.16, 0.12));
    feathered.feather = 0.002;
    let retouches = [
        ("blur", Kind::Blur { amount: 100.0 }, feathered),
        (
            "pixelate",
            Kind::Pixelate { size: 20.0 },
            ellipse_lasso(size, (0.72, 0.4), (0.12, 0.12)),
        ),
        (
            "remove",
            Kind::Remove {
                seed: FILL_SEED,
                engine: FillEngine::BuiltIn,
            },
            ellipse_lasso(size, (0.5, 0.5), (0.05, 0.07)),
        ),
    ];
    for (name, kind, area) in retouches {
        let bounds = area.mask(size.0, size.1).unwrap().bounds;
        let retouch = [Retouch { id: 1, kind, area }];
        let mut full = picture.clone();
        let started = Instant::now();
        apply(&mut full, &retouch, Some(&patches), &engines, &photo);
        let at_full = started.elapsed();
        let mut pixels = screen.as_raw().clone();
        let started = Instant::now();
        apply_scaled(
            &mut pixels,
            (screen_width, screen_height),
            ChannelOrder::Rgba,
            size,
            &retouch,
            &patches,
            &photo,
            &HashMap::new(),
        );
        let on_screen = started.elapsed();
        assert!(
            pixels != *screen.as_raw(),
            "{name} changed the screen's picture"
        );
        eprintln!(
            "{}: {name} of {}x{} pixels in {:.0} ms at the full size, {:.1} ms on a \
             {screen_width}x{screen_height} picture",
            path.display(),
            bounds.width,
            bounds.height,
            at_full.as_secs_f64() * 1000.0,
            on_screen.as_secs_f64() * 1000.0,
        );
        let crop = crop_around(bounds, size);
        keep_jpeg(
            &rgb_of(&full, crop, None),
            Path::new(&format!("{prefix}-{name}.jpg")),
        );
    }
}
