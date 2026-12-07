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
use image::imageops::{self, FilterType};
use imangoe_core::clipboard::{MadeOf, jpeg_for};
use imangoe_core::details::photo_details;
use imangoe_core::export::{Exported, Job, Outcome, export_embedded_jpeg};
use imangoe_core::format::ImageFormat;
use imangoe_core::geometry::{Crop, Geometry, Turn};
use imangoe_core::grade::{
    ChannelOrder, Edit, Grade, Grain, Pipeline, Vignette, edit_name_in, looks, save_jpeg,
};
use imangoe_core::info::{DateTaken, ImageInfo, image_info};
use imangoe_core::thumbnail::{
    Thumbnail, ThumbnailCache, ThumbnailRequest, full_picture, preview, thumbnail,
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
        save_jpeg(path, &edit, &output)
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
    save_jpeg(path, &Edit::default(), &unedited).unwrap();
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
