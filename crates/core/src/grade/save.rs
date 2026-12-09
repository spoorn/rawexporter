//! Saving an edit: the photo's full picture graded, each pixel exactly, as a JPEG with its EXIF,
//! under a name of its own beside it, never over anything.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};

use super::{Edit, Pipeline};
use crate::details::exif_data;
use crate::fileops::{self, Written};
use crate::format::open_image;
use crate::jpeg::{self, Layout};
use crate::metadata;
use crate::retouch::{self, Engines, Patches, PhotoKey};
use crate::thumbnail::{FullPicture, full_picture};

/// How many numbered names are tried for an edit before giving up.
const MAX_NAMES: u32 = 1000;

/// The name Save as JPEG suggests for an edit of the photo at `path`: beside it, as
/// `DSC01234 edit.jpg`, or while that's taken, `DSC01234 edit (2).jpg` and so on. Anything at a
/// name, a file, a folder or a link, takes it.
pub fn edit_name(path: &Path) -> Result<PathBuf> {
    let folder = path
        .parent()
        .ok_or_else(|| anyhow!("{} isn't in a folder", path.display()))?;
    edit_name_in(folder, path)
}

/// As [`edit_name`], for a JPEG of the photo at `path` in `folder`.
pub fn edit_name_in(folder: &Path, path: &Path) -> Result<PathBuf> {
    let stem = path
        .file_stem()
        .ok_or_else(|| anyhow!("{} has no name", path.display()))?;
    for number in 1..=MAX_NAMES {
        let mut name = stem.to_os_string();
        name.push(" edit");
        if number > 1 {
            name.push(format!(" ({number})"));
        }
        name.push(".jpg");
        let candidate = folder.join(name);
        if fs::symlink_metadata(&candidate).is_err() {
            return Ok(candidate);
        }
    }
    bail!("no name is free for the edit in {}", folder.display())
}

/// A JPEG of the photo at `path` as `edit` grades it, at the app's JPEG quality: its full picture,
/// the right way up, its retouches made of it in turn, a Remove's patch as `patches` keeps it or
/// filled now by the fill `engines` gives for it, and kept there ([`retouch::apply`]), then
/// turned, mirrored and cropped as the edit's
/// geometry says, from every bit the file has, 16 for a HIF's 10, each pixel's color worked out
/// exactly, then the vignette and grain, measured from that frame, then over white where it's
/// transparent, as a PNG can be, rounded to 8 bits once, at the end, as [`Pipeline::render`] makes
/// it. It has the photo's standard EXIF, GPS included, with Orientation 1 and the JPEG's size,
/// when that can be read; without, it has none; turned or cropped, without the subject's place,
/// which is in the stored picture's pixels. A JPEG or PNG's colour profile goes with it. Reads and
/// grades the whole photo, a second or two for a full-size one, and more for a Remove to fill, so
/// call it off the UI thread.
pub fn edited_jpeg(
    path: &Path,
    edit: &Edit,
    patches: Option<&Patches>,
    engines: &Engines,
) -> Result<Vec<u8>> {
    let FullPicture { mut pixels, icc } = full_picture(path)?;
    if !edit.retouches.is_empty() {
        let photo = PhotoKey::of(path)?;
        retouch::apply(&mut pixels, &edit.retouches, patches, engines, &photo);
    }
    let (width, height) = edit.geometry.frame(pixels.dimensions());
    let graded = Pipeline::new(edit).render(&pixels, &edit.geometry);
    drop(pixels);
    let exif = exif_for(path, width, height, !edit.geometry.is_identity());
    jpeg::encode(
        &graded,
        (width, height),
        Layout::Rgb,
        jpeg::QUALITY,
        exif.as_deref(),
        icc.as_deref(),
    )
}

/// The standard EXIF of the photo at `path`, for a JPEG of its picture that's `width` by
/// `height` and the right way up, and with `edited`, cropped, turned or mirrored too, or `None`
/// when it has none that can be read.
fn exif_for(path: &Path, width: u32, height: u32, edited: bool) -> Option<Vec<u8>> {
    let (format, mut reader) = open_image(path).ok()?;
    let raw = exif_data(format, &mut reader).ok()??;
    let encoded = if edited {
        metadata::encode_edited_exif(raw, width, height)
    } else {
        metadata::encode_upright_exif(raw, width, height)
    };
    Some(encoded.ok()?.tiff)
}

/// Saves the photo at `path` as `edit` grades it, as [`edited_jpeg`] makes it with `patches` and
/// `engines`, to a new file at `output`, in a folder that's there, with the photo's modified time.
/// It never replaces anything: a file of that name, even one made while the JPEG is made, fails it
/// and stays. Reads and grades the whole photo, so call it off the UI thread.
pub fn save_jpeg(
    path: &Path,
    edit: &Edit,
    output: &Path,
    patches: Option<&Patches>,
    engines: &Engines,
) -> Result<()> {
    let saved = (|| -> Result<()> {
        if fs::symlink_metadata(output).is_ok() {
            bail!("a file of that name is there already");
        }
        let jpeg = edited_jpeg(path, edit, patches, engines)?;
        let modified = fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .ok();
        match fileops::write_new(output, &jpeg, modified)? {
            Written::New => Ok(()),
            Written::NameTaken => bail!("a file of that name was made meanwhile"),
        }
    })();
    saved.with_context(|| format!("unable to save {}", output.display()))
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::BufReader;

    use exif::{In, Reader, Tag};
    use image::codecs::jpeg::JpegEncoder;
    use image::{ImageBuffer, Rgb};

    use super::*;
    use crate::grade::{Grade, looks};

    /// A JPEG photo of a gradient, `width` by `height`, with an EXIF that says to turn it a
    /// quarter clockwise, and the modified time of an old photo.
    fn photo(dir: &Path, width: u32, height: u32) -> PathBuf {
        let picture = ImageBuffer::from_fn(width, height, |x, y| {
            Rgb([(x * 255 / width) as u8, (y * 255 / height) as u8, 90])
        });
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 95)
            .encode_image(&picture)
            .unwrap();
        let exif = crate::info::tests::exif(6, b"2026:03:13 20:52:10");
        let bytes = jpeg::inject_exif(&bytes, &exif).unwrap();
        let path = dir.join("DSC00273.JPG");
        fs::write(&path, bytes).unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(old))
            .unwrap();
        path
    }

    fn exif_of(path: &Path) -> exif::Exif {
        Reader::new()
            .read_from_container(&mut BufReader::new(File::open(path).unwrap()))
            .unwrap()
    }

    #[test]
    fn suggests_a_name_beside_the_photo_that_nothing_has() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("DSC01234.ARW");
        assert_eq!(
            edit_name(&photo).unwrap(),
            dir.path().join("DSC01234 edit.jpg")
        );
        fs::write(dir.path().join("DSC01234 edit.jpg"), "taken").unwrap();
        fs::create_dir(dir.path().join("DSC01234 edit (2).jpg")).unwrap();
        assert_eq!(
            edit_name(&photo).unwrap(),
            dir.path().join("DSC01234 edit (3).jpg")
        );
        let elsewhere = dir.path().join("shared");
        assert_eq!(
            edit_name_in(&elsewhere, &photo).unwrap(),
            elsewhere.join("DSC01234 edit.jpg")
        );
    }

    #[test]
    fn saves_the_graded_photo_upright_with_its_exif_and_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = photo(dir.path(), 64, 48);
        let output = edit_name(&path).unwrap();
        let look = looks().iter().find(|look| look.name == "Mono").unwrap();

        save_jpeg(
            &path,
            &Edit::look(look.grade.clone()),
            &output,
            None,
            &Engines::default(),
        )
        .unwrap();

        let saved = image::open(&output).unwrap().to_rgb8();
        // Turned by its EXIF, the photo is 48 wide and 64 high, and graded, it's grey.
        assert_eq!(saved.dimensions(), (48, 64));
        assert!(saved.pixels().all(|pixel| {
            let [r, g, b] = pixel.0;
            r.abs_diff(g) <= 3 && g.abs_diff(b) <= 3
        }));
        let exif = exif_of(&output);
        let number = |tag| {
            exif.get_field(tag, In::PRIMARY)
                .and_then(|field| field.value.get_uint(0))
        };
        assert_eq!(number(Tag::Orientation), Some(1));
        assert_eq!(number(Tag::PixelXDimension), Some(48));
        assert_eq!(number(Tag::PixelYDimension), Some(64));
        assert!(exif.get_field(Tag::DateTimeOriginal, In::PRIMARY).is_some());
        assert_eq!(
            fs::metadata(&output).unwrap().modified().unwrap(),
            fs::metadata(&path).unwrap().modified().unwrap()
        );
        // Only the photo and the edit: the temp file took the name.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn saves_the_photo_turned_and_cropped_with_the_size_in_its_exif() {
        use crate::geometry::{Crop, Geometry, Turn};

        let dir = tempfile::tempdir().unwrap();
        // 64 by 48 as stored, which its EXIF turns upright to 48 by 64.
        let path = photo(dir.path(), 64, 48);
        let output = edit_name(&path).unwrap();
        // Upright, turned a quarter anticlockwise, which shows it 64 wide, and cropped to its
        // right half's top three quarters.
        let geometry = Geometry {
            turn: Turn::new(3, false),
            crop: Crop::of_pixels([32, 0, 64, 36], (64, 48)),
        };
        let edit = Edit {
            geometry,
            ..Edit::default()
        };

        save_jpeg(&path, &edit, &output, None, &Engines::default()).unwrap();

        let saved = image::open(&output).unwrap().to_rgb8();
        assert_eq!(saved.dimensions(), (32, 36));
        // The stored picture's red rises to its right and its green down it. Turned upright, a
        // quarter clockwise, then back a quarter: as stored, so the crop's right half is red.
        let [r, g, _] = saved.get_pixel(28, 2).0;
        assert!(r > 220 && g < 30, "the stored top right: {r} {g}");
        let [r, g, _] = saved.get_pixel(2, 33).0;
        assert!(
            r > 120 && r < 140 && g > 170 && g < 200,
            "lower down: {r} {g}"
        );
        let exif = exif_of(&output);
        let number = |tag| {
            exif.get_field(tag, In::PRIMARY)
                .and_then(|field| field.value.get_uint(0))
        };
        assert_eq!(number(Tag::Orientation), Some(1));
        assert_eq!(number(Tag::PixelXDimension), Some(32));
        assert_eq!(number(Tag::PixelYDimension), Some(36));
    }

    #[test]
    fn a_crop_leaves_out_the_subjects_place_in_the_photos_pixels() {
        use exif::{Field, Value};

        use crate::geometry::{Crop, Geometry, Turn};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("phone.jpg");
        let pixels = [120_u8, 80, 40].repeat(64 * 48);
        let bytes = jpeg::encode(&pixels, (64, 48), Layout::Rgb, 90, None, None).unwrap();
        let fields = [
            Field {
                tag: Tag::Orientation,
                ifd_num: In::PRIMARY,
                value: Value::Short(vec![1]),
            },
            Field {
                tag: Tag::SubjectArea,
                ifd_num: In::PRIMARY,
                value: Value::Short(vec![50, 10, 8, 6]),
            },
        ];
        let exif = metadata::write_fields(&fields, true).unwrap();
        fs::write(&path, jpeg::inject_exif(&bytes, &exif).unwrap()).unwrap();
        let subject = |jpeg: &[u8]| {
            Reader::new()
                .read_from_container(&mut std::io::Cursor::new(jpeg))
                .unwrap()
                .get_field(Tag::SubjectArea, In::PRIMARY)
                .is_some()
        };

        assert!(subject(
            &edited_jpeg(&path, &Edit::default(), None, &Engines::default()).unwrap()
        ));
        let cropped = Edit {
            geometry: Geometry {
                turn: Turn::default(),
                crop: Crop::of_pixels([0, 0, 32, 48], (64, 48)),
            },
            ..Edit::default()
        };
        assert!(!subject(
            &edited_jpeg(&path, &cropped, None, &Engines::default()).unwrap()
        ));
    }

    #[test]
    fn saves_the_photo_with_what_was_removed_gone_turned_and_cropped_too() {
        use crate::geometry::{Crop, Geometry, Turn};
        use crate::retouch::{Area, Kind, Retouch};

        let dir = tempfile::tempdir().unwrap();
        // A grey photo 120 by 80 with a red square from (50, 30) to (70, 50), upright.
        let pixels: Vec<u8> = (0..80)
            .flat_map(|y| {
                (0..120).flat_map(move |x| {
                    if (50..70).contains(&x) && (30..50).contains(&y) {
                        [220, 30, 30]
                    } else {
                        [128, 128, 128]
                    }
                })
            })
            .collect();
        let exif = crate::info::tests::exif(1, b"2026:03:13 20:52:10");
        let bytes = jpeg::encode(&pixels, (120, 80), Layout::Rgb, 95, Some(&exif), None).unwrap();
        let path = dir.path().join("DSC00274.JPG");
        fs::write(&path, bytes).unwrap();
        // A lasso round it, wide of the JPEG's ringing.
        let (left, top, right, bottom) = (40.0 / 120.0, 20.0 / 80.0, 80.0 / 120.0, 60.0 / 80.0);
        let remove = Retouch {
            id: 1,
            kind: Kind::Remove {
                seed: 3,
                engine: retouch::FillEngine::BuiltIn,
            },
            area: Area::lasso([[left, top], [right, top], [right, bottom], [left, bottom]]),
        };
        let edit = Edit {
            retouches: vec![remove],
            ..Edit::default()
        };
        let reddish = |image: &image::RgbImage| {
            image.pixels().any(|pixel| {
                let [r, g, _] = pixel.0;
                r > g.saturating_add(40)
            })
        };

        let jpeg = edited_jpeg(&path, &edit, None, &Engines::default()).unwrap();

        let saved = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert_eq!(saved.dimensions(), (120, 80));
        assert!(!reddish(&saved), "the square is gone");
        let [r, g, b] = saved.get_pixel(60, 40).0;
        assert!(r.abs_diff(128) <= 4 && g.abs_diff(128) <= 4 && b.abs_diff(128) <= 4);
        let exif = Reader::new()
            .read_from_container(&mut std::io::Cursor::new(&jpeg))
            .unwrap();
        assert!(exif.get_field(Tag::DateTimeOriginal, In::PRIMARY).is_some());

        // Turned a quarter clockwise, 80 by 120, and cropped to 60 by 80 of it: gone there too.
        let turned = Edit {
            geometry: Geometry {
                turn: Turn::new(1, false),
                crop: Crop::of_pixels([10, 20, 70, 100], (80, 120)),
            },
            ..edit
        };
        let saved = image::load_from_memory(
            &edited_jpeg(&path, &turned, None, &Engines::default()).unwrap(),
        )
        .unwrap()
        .to_rgb8();
        assert_eq!(saved.dimensions(), (60, 80));
        assert!(!reddish(&saved), "gone, turned and cropped");
        // Where the square was: turned, it's from (30, 50) to (50, 70), and cropped, 10 left and
        // 20 up of that.
        let [r, g, b] = saved.get_pixel(30, 40).0;
        assert!(r.abs_diff(128) <= 4 && g.abs_diff(128) <= 4 && b.abs_diff(128) <= 4);
    }

    #[test]
    fn never_saves_over_anything() {
        let dir = tempfile::tempdir().unwrap();
        let path = photo(dir.path(), 32, 32);
        let output = dir.path().join("taken.jpg");
        fs::write(&output, "a file of its own").unwrap();

        let error =
            save_jpeg(&path, &Edit::default(), &output, None, &Engines::default()).unwrap_err();

        assert!(format!("{error:#}").contains("there already"), "{error:#}");
        assert_eq!(fs::read_to_string(&output).unwrap(), "a file of its own");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_photo_without_exif_still_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plain.png");
        ImageBuffer::from_pixel(20, 10, Rgb([200_u8, 100, 50]))
            .save(&path)
            .unwrap();
        let warmer = Edit {
            settings: Grade {
                temperature: 50.0,
                ..Grade::default()
            },
            ..Edit::default()
        };

        let jpeg = edited_jpeg(&path, &warmer, None, &Engines::default()).unwrap();

        let saved = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert_eq!(saved.dimensions(), (20, 10));
        let [r, _, b] = saved.get_pixel(10, 5).0;
        assert!(r > 200 && b < 50, "warmer: {r} {b}");
    }

    #[test]
    fn a_hifs_edit_is_its_picture_graded_with_its_exif() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("DSC00273.HIF");
        let exif = crate::info::tests::exif(1, b"2026:03:13 20:52:10");
        fs::write(&path, crate::heif::tests::decodable(Some(&exif))).unwrap();

        let unedited = edited_jpeg(&path, &Edit::default(), None, &Engines::default()).unwrap();

        // Unedited, it's the HIF's picture, rounded once.
        let saved = image::load_from_memory(&unedited).unwrap().to_rgb8();
        let shown = crate::thumbnail::thumbnail(&path, u32::MAX).unwrap().image;
        assert_eq!(saved.dimensions(), (320, 212));
        let mean = saved
            .pixels()
            .zip(shown.pixels())
            .flat_map(|(a, b)| (0..3).map(move |c| f64::from(a[c].abs_diff(b[c]))))
            .sum::<f64>()
            / (320.0 * 212.0 * 3.0);
        assert!(mean < 1.5, "{mean} levels apart on average");
        let read = Reader::new()
            .read_from_container(&mut std::io::Cursor::new(&unedited))
            .unwrap();
        assert!(read.get_field(Tag::DateTimeOriginal, In::PRIMARY).is_some());
    }

    #[test]
    fn a_jpegs_colour_profile_goes_with_its_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.jpg");
        // A profile of RGB colours, as its header says at bytes 16 to 20.
        let mut profile: Vec<u8> = (0..2000).map(|i| (i % 241) as u8).collect();
        profile[16..20].copy_from_slice(b"RGB ");
        let pixels = [150_u8, 90, 40].repeat(16 * 16);
        let bytes = jpeg::encode(&pixels, (16, 16), Layout::Rgb, 90, None, Some(&profile)).unwrap();
        fs::write(&path, bytes).unwrap();
        let warmer = Edit {
            settings: Grade {
                temperature: 30.0,
                ..Grade::default()
            },
            ..Edit::default()
        };

        let saved = edited_jpeg(&path, &warmer, None, &Engines::default()).unwrap();

        let mut decoder = jpeg_decoder::Decoder::new(&saved[..]);
        decoder.read_info().unwrap();
        assert_eq!(decoder.icc_profile(), Some(profile));
    }

    #[test]
    fn what_a_png_hides_under_its_transparency_stays_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cutout.png");
        // Red under no opacity at the left, black half seen through at the right.
        let picture = ImageBuffer::from_fn(32, 16, |x, _| {
            if x < 16 {
                image::Rgba([255_u8, 0, 0, 0])
            } else {
                image::Rgba([0, 0, 0, 128])
            }
        });
        picture.save(&path).unwrap();

        let jpeg = edited_jpeg(&path, &Edit::default(), None, &Engines::default()).unwrap();

        let saved = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        let [r, g, b] = saved.get_pixel(4, 8).0;
        assert!(r > 245 && g > 245 && b > 245, "white, not red: {r} {g} {b}");
        let [r, g, b] = saved.get_pixel(28, 8).0;
        for channel in [r, g, b] {
            assert!(channel.abs_diff(127) <= 6, "grey: {r} {g} {b}");
        }
    }
}
