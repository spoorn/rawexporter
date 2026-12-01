//! Saving an edit: the photo's full picture graded, each pixel exactly, as a JPEG with its EXIF,
//! under a name of its own beside it, never over anything.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use image::RgbImage;
use image::codecs::jpeg::JpegEncoder;

use super::{ChannelOrder, Edit, Pipeline};
use crate::details::exif_data;
use crate::fileops::{self, Written};
use crate::format::open_image;
use crate::thumbnail::thumbnail;
use crate::{jpeg, metadata};

/// The quality Save as JPEG writes at: an edit is kept as close to what's on screen as a JPEG
/// gets without growing much.
pub const SAVE_QUALITY: u8 = 95;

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

/// A JPEG of the photo at `path` as `edit` grades it: its full picture, the right way up, each
/// pixel's color worked out exactly, then the vignette and grain, at `quality`, over white where
/// it's transparent, as a PNG can be. It has the photo's standard EXIF, GPS included, with
/// Orientation 1 and the JPEG's size, when that can be read; without, it has none. Reads and
/// grades the whole photo, a second or more for a full-size one, so call it off the UI thread.
pub fn edited_jpeg(path: &Path, edit: &Edit, quality: u8) -> Result<Vec<u8>> {
    let picture = thumbnail(path, u32::MAX)?.image;
    let (width, height) = picture.dimensions();
    let pipeline = Pipeline::new(edit);
    let mut pixels = picture.into_raw();
    pipeline.grade_pixels(&mut pixels, ChannelOrder::Rgba);
    pipeline.add_effects(
        &mut pixels,
        width as usize,
        height as usize,
        ChannelOrder::Rgba,
        1.0,
    );
    let graded = RgbImage::from_raw(width, height, over_white(pixels))
        .ok_or_else(|| anyhow!("the picture of {} came out the wrong size", path.display()))?;
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, quality)
        .encode_image(&graded)
        .context("unable to make the JPEG")?;
    drop(graded);
    Ok(match exif_for(path, width, height) {
        Some(tiff) => jpeg::inject_exif(&jpeg, &tiff)?,
        None => jpeg,
    })
}

/// `pixels`, RGBA with straight alpha, as RGB over white, in the same memory: a JPEG has no
/// transparency, and the colors a PNG hides under it aren't to show.
fn over_white(mut pixels: Vec<u8>) -> Vec<u8> {
    let count = pixels.len() / 4;
    // Each pixel's three bytes go before its four were, once those are read.
    for at in 0..count {
        let alpha = u16::from(pixels[at * 4 + 3]);
        for channel in 0..3 {
            let value = u16::from(pixels[at * 4 + channel]);
            pixels[at * 3 + channel] = ((value * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        }
    }
    pixels.truncate(count * 3);
    pixels
}

/// The standard EXIF of the photo at `path`, for a JPEG of its picture that's `width` by
/// `height` and the right way up, or `None` when it has none that can be read.
fn exif_for(path: &Path, width: u32, height: u32) -> Option<Vec<u8>> {
    let (format, mut reader) = open_image(path).ok()?;
    let raw = exif_data(format, &mut reader).ok()??;
    Some(metadata::encode_upright_exif(raw, width, height).ok()?.tiff)
}

/// Saves the photo at `path` as `edit` grades it, as [`edited_jpeg`] makes it at `quality`, to a
/// new file at `output`, in a folder that's there, with the photo's modified time. It never
/// replaces anything: a file of that name, even one made while the JPEG is made, fails it and
/// stays. Reads and grades the whole photo, so call it off the UI thread.
pub fn save_jpeg(path: &Path, edit: &Edit, output: &Path, quality: u8) -> Result<()> {
    let saved = (|| -> Result<()> {
        if fs::symlink_metadata(output).is_ok() {
            bail!("a file of that name is there already");
        }
        let jpeg = edited_jpeg(path, edit, quality)?;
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
            SAVE_QUALITY,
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
    fn never_saves_over_anything() {
        let dir = tempfile::tempdir().unwrap();
        let path = photo(dir.path(), 32, 32);
        let output = dir.path().join("taken.jpg");
        fs::write(&output, "a file of its own").unwrap();

        let error = save_jpeg(&path, &Edit::default(), &output, SAVE_QUALITY).unwrap_err();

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

        let jpeg = edited_jpeg(&path, &warmer, SAVE_QUALITY).unwrap();

        let saved = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert_eq!(saved.dimensions(), (20, 10));
        let [r, _, b] = saved.get_pixel(10, 5).0;
        assert!(r > 200 && b < 50, "warmer: {r} {b}");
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

        let jpeg = edited_jpeg(&path, &Edit::default(), SAVE_QUALITY).unwrap();

        let saved = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        let [r, g, b] = saved.get_pixel(4, 8).0;
        assert!(r > 245 && g > 245 && b > 245, "white, not red: {r} {g} {b}");
        let [r, g, b] = saved.get_pixel(28, 8).0;
        for channel in [r, g, b] {
            assert!(channel.abs_diff(127) <= 6, "grey: {r} {g} {b}");
        }
    }

    #[test]
    fn puts_pixels_over_white_in_place() {
        let pixels = vec![10, 20, 30, 255, 255, 0, 0, 0, 0, 0, 0, 128];

        assert_eq!(
            over_white(pixels),
            [10, 20, 30, 255, 255, 255, 127, 127, 127]
        );
    }
}
