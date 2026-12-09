//! Files on Windows' clipboard, a photo's picture promised there with them, and JPEGs of photos
//! to share.
//!
//! Files go on as `CF_HDROP`, the list of paths Explorer's Copy and Cut put there, with the
//! registered "Preferred DropEffect" saying which of the two it was: a paste moves files cut.
//!
//! A photo copied alone takes its picture along, for the programs that paste pictures rather than
//! files, as Paint does. The picture is promised rather than made: Windows asks for it only once a
//! program pastes it (delayed rendering), so a copy is instant, and the photo is decoded then, at
//! full size and the right way up. It's a `CF_DIB`, the bitmap Paint, browsers and Office all
//! read, whose 24-bit pixels have no transparency, so a pixel that isn't opaque is shown over
//! white. A PNG photo is promised as the registered "PNG" too, which keeps it. GPUI's own
//! clipboard writes only "PNG", which many programs don't read, and no files.
//!
//! Copy as JPEG makes a JPEG of each photo to share ([`jpegs_for`]): a chat app can't show an ARW
//! or a HIF, and makes a PNG of a picture pasted into it, too large to send for a full-size photo.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result, anyhow, bail};
#[cfg(any(windows, test))]
use image::RgbaImage;
#[cfg(any(windows, test))]
use image::codecs::png::{CompressionType, FilterType, PngEncoder};

use crate::browse::shot_key;
use crate::export::{self, Job, export_embedded_jpeg};
use crate::fileops::{self, Written};
use crate::format::{ImageFormat, open_image};
use crate::grade::{self, Edit};
use crate::jpeg::{self, Layout};
use crate::retouch::{Engines, Patches};
use crate::thumbnail::thumbnail;
use crate::{heif, metadata};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as system;

/// Elsewhere than on Windows there's no clipboard: putting files on it or reading them from it
/// fails, and it never holds any.
#[cfg(not(windows))]
mod system {
    use std::path::Path;

    use anyhow::{Result, bail};

    use super::ClipboardFiles;

    pub(super) fn put_files(_list: Vec<u8>, _effect: u32, _picture: Option<&Path>) -> Result<u32> {
        bail!("the clipboard only works on Windows")
    }

    pub(super) fn files() -> Result<Option<ClipboardFiles>> {
        bail!("the clipboard only works on Windows")
    }

    pub(super) fn clear_files(_files: &ClipboardFiles) -> Result<()> {
        bail!("the clipboard only works on Windows")
    }

    pub(super) fn has_files() -> bool {
        false
    }

    pub(super) fn sequence_number() -> u32 {
        0
    }

    pub(super) fn shutdown() {}
}

/// The length of a `DROPFILES`, which `CF_HDROP` starts with.
const DROPFILES_LEN: usize = 20;

/// The "Preferred DropEffect" of files copied: a paste copies them.
const DROPEFFECT_COPY: u32 = 1;

/// The "Preferred DropEffect" of files cut: a paste moves them.
const DROPEFFECT_MOVE: u32 = 2;

/// The length of a `BITMAPINFOHEADER`, which a DIB starts with.
#[cfg(any(windows, test))]
const HEADER_LEN: usize = 40;

/// 72 dpi in pixels per metre, the resolution a picture without one of its own usually gets.
#[cfg(any(windows, test))]
const PIXELS_PER_METRE: i32 = 2835;

/// How many of the JPEGs made to share stay in their folder, the newest, besides those of the last
/// Copy as JPEG.
pub const JPEGS_KEPT: usize = 10;

/// What the clipboard holds as files, as Explorer's Copy and Cut put them there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFiles {
    /// The files, and any folders, in the clipboard's order.
    pub paths: Vec<PathBuf>,
    /// They were cut: a paste moves them.
    pub cut: bool,
}

/// Puts `paths` on the clipboard as files, in place of what's there, as Explorer's Copy does, or
/// with `cut`, marked as its Cut marks them, for a paste to move them. With `picture`, a photo
/// among them, its picture is promised too, and made only once a program asks for it; a cut takes
/// none. Returns the clipboard's sequence number once they're there: while it's the same, they
/// still are. While another program has the clipboard open, it tries again for about 200 ms.
/// Elsewhere than on Windows it gives an error.
pub fn put_files(paths: &[PathBuf], cut: bool, picture: Option<&Path>) -> Result<u32> {
    let (verb, effect) = if cut {
        ("cut", DROPEFFECT_MOVE)
    } else {
        ("copy", DROPEFFECT_COPY)
    };
    let put = || system::put_files(file_list(paths)?, effect, picture.filter(|_| !cut));
    put().with_context(|| format!("unable to {verb} {}", names_of(paths)))
}

/// The files on the clipboard, in its order, and whether they were cut, as Explorer's Copy and
/// Cut or [`put_files`] put them there. Files without a "Preferred DropEffect" were copied. `None`
/// when the clipboard holds no files, or a list of none. While another program has the clipboard
/// open, it tries again for about 200 ms. Elsewhere than on Windows it gives an error.
pub fn files() -> Result<Option<ClipboardFiles>> {
    system::files().context("unable to read the files on the clipboard")
}

/// Whether the clipboard holds files. It's asked without opening the clipboard, so it's quick
/// enough to ask whenever Paste is shown. Elsewhere than on Windows it never does.
pub fn has_files() -> bool {
    system::has_files()
}

/// The clipboard's sequence number, which changes whenever anything is put on it, by this program
/// or another. Elsewhere than on Windows it's always 0.
pub fn sequence_number() -> u32 {
    system::sequence_number()
}

/// Empties the clipboard, but only while it still holds exactly `files`: the same paths in the
/// same order, cut or copied alike. Anything else is left as it is, as are files that can't be
/// read. For once files cut have been pasted, as Explorer empties the clipboard then. Elsewhere
/// than on Windows it gives an error.
pub fn clear_files(files: &ClipboardFiles) -> Result<()> {
    system::clear_files(files)
}

/// Makes the picture still promised on the clipboard, if one is, then stops the window and thread
/// that promised it, as the app quits, so the picture can still be pasted after. It waits while
/// the picture is made, about a second for a full-size photo. It's quick when nothing was put on
/// the clipboard or nothing is promised, and called again it does nothing. Elsewhere than on
/// Windows it does nothing.
pub fn shutdown() {
    system::shutdown();
}

/// A JPEG Copy as JPEG gives for a photo, to share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shared {
    /// The JPEG: the photo itself, or one made in the folder given.
    pub jpeg: PathBuf,
    /// What its picture is.
    pub made_of: MadeOf,
}

/// What the picture of a JPEG to share is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MadeOf {
    /// The photo, a JPEG or PNG, as it is.
    Photo,
    /// The JPEG the camera put in the ARW, which has no HIF of its shot beside it.
    CameraJpeg,
    /// The picture of the HIF at this path: the photo itself, or the HIF of an ARW's shot.
    Heif(PathBuf),
    /// The JPEG the camera put in the ARW, as the HIF of its shot beside it, at `heif`, couldn't
    /// be read, for `reason`, the error's words.
    CameraJpegInstead { heif: PathBuf, reason: String },
}

/// Copy as JPEG's file of the photo at `path`, to share. By the file's first bytes:
///
/// - a HIF gives its main picture at full size and the right way up, as a JPEG of quality 95,
///   with the HIF's standard EXIF, GPS included, its Orientation 1, as the pixels are turned
///   already, and the JPEG's size. A HIF whose EXIF can't be read gives a JPEG without;
/// - an ARW with the HIF of its shot beside it, a HEIF file of the same name by any case, gives
///   that HIF's JPEG, which holds far more of the camera's picture than the JPEG the camera
///   puts in the ARW. Without one, or if it can't be read, it gives the camera's full-size JPEG,
///   with the ARW's standard EXIF, as [`export_embedded_jpeg`] writes it;
/// - a JPEG or PNG is the photo itself, and nothing is written.
///
/// A JPEG made goes in `folder`, made if it's missing, under the name of what it's made of with
/// `.JPG`, as `DSC00273.JPG`, numbered while that's taken, as `DSC00273 (2).JPG`, through a temp
/// file renamed into place, with the modified time of what it's made of. A photo copied again
/// gets the JPEG made of it before, found by its name and modified time, and told from the
/// camera's JPEG of an ARW of the same name and time, by the JFIF segment a JPEG made here has.
/// When one is made, only the newest [`JPEGS_KEPT`] stay, the new one among them, as a chat app
/// may read a file pasted into it only once the message is sent; nothing goes from a folder the
/// photo itself is in. Reads the whole photo, and a full-size HIF takes a second or more, so call
/// it off the UI thread.
pub fn jpeg_for(path: &Path, folder: &Path) -> Result<Shared> {
    JpegBatch::in_folder(folder).make_one(path, true)
}

/// [`jpeg_for`] for each of `paths`, in order: a photo that fails gives its error, which names it,
/// and the others go on, as a [`JpegBatch`] makes them.
pub fn jpegs_for(paths: &[PathBuf], folder: &Path) -> Vec<Result<Shared>> {
    let mut batch = JpegBatch::new(paths, folder);
    paths.iter().map(|path| batch.make(path)).collect()
}

/// Copy as JPEG's JPEGs of a few photos, made one at a time, so a caller can say how far it's got
/// and stop between them.
pub struct JpegBatch {
    folder: PathBuf,
    /// The JPEGs given so far, by the file each was made of, or the photo, for a JPEG or PNG: the
    /// same file gets the same JPEG, and no other gets it.
    made: Vec<(PathBuf, PathBuf)>,
    /// The HEIF files of each folder an ARW was in, by the key of their shot.
    heifs: HashMap<PathBuf, HashMap<String, PathBuf>>,
}

impl JpegBatch {
    /// Starts on the JPEGs of `paths` in `folder`. Room is made once, now, keeping the newest
    /// [`JPEGS_KEPT`] there, unless one of the photos is in it, so every JPEG of these stays,
    /// however many there are. That reads the folder, so call it off the UI thread.
    pub fn new(paths: &[PathBuf], folder: &Path) -> Self {
        if !paths.iter().any(|path| is_in(path, folder)) {
            // What can't be removed now goes another time.
            let _ = keep_newest(folder, JPEGS_KEPT);
        }
        Self::in_folder(folder)
    }

    fn in_folder(folder: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
            made: Vec::new(),
            heifs: HashMap::new(),
        }
    }

    /// [`jpeg_for`] the photo at `path`, one of those the batch was started on, without making
    /// room. Two photos of the batch get one JPEG only when it's made of the same file, as an
    /// ARW and the HIF of its shot. A photo that fails gives its error, which names it. Slow for a
    /// HIF, so call it off the UI thread.
    pub fn make(&mut self, path: &Path) -> Result<Shared> {
        self.make_one(path, false)
    }

    /// [`JpegBatch::make`], making room first, before a JPEG is made, with `make_room`.
    fn make_one(&mut self, path: &Path, make_room: bool) -> Result<Shared> {
        self.shared(path, make_room)
            .with_context(|| format!("unable to make a JPEG of {}", name_of(path)))
    }

    fn shared(&mut self, path: &Path, make_room: bool) -> Result<Shared> {
        let (format, _) = open_image(path)?;
        let made_of = match format {
            ImageFormat::Jpeg | ImageFormat::Png => {
                return Ok(Shared {
                    jpeg: path.to_path_buf(),
                    made_of: MadeOf::Photo,
                });
            }
            ImageFormat::Heif => {
                let jpeg = self.jpeg_of(path, format, make_room)?;
                return Ok(Shared {
                    jpeg,
                    made_of: MadeOf::Heif(path.to_path_buf()),
                });
            }
            ImageFormat::Arw => match self.heif_of_shot(path) {
                Some(Ok(heif)) => match self.jpeg_of(&heif, ImageFormat::Heif, make_room) {
                    Ok(jpeg) => {
                        return Ok(Shared {
                            jpeg,
                            made_of: MadeOf::Heif(heif),
                        });
                    }
                    Err(error) => MadeOf::CameraJpegInstead {
                        heif,
                        reason: error.root_cause().to_string(),
                    },
                },
                Some(Err((heif, reason))) => MadeOf::CameraJpegInstead { heif, reason },
                None => MadeOf::CameraJpeg,
            },
        };
        let jpeg = self.jpeg_of(path, ImageFormat::Arw, make_room)?;
        Ok(Shared { jpeg, made_of })
    }

    /// The JPEG of `source`, a HIF or an ARW, as `format` says: the one given for it already in
    /// this batch, or one made of it before, or else one made now.
    fn jpeg_of(&mut self, source: &Path, format: ImageFormat, make_room: bool) -> Result<PathBuf> {
        if let Some((_, jpeg)) = self.made.iter().find(|(made_of, _)| made_of == source) {
            return Ok(jpeg.clone());
        }
        let folder = &self.folder;
        let stem = source
            .file_stem()
            .ok_or_else(|| anyhow!("{} has no name", source.display()))?;
        fs::create_dir_all(folder)
            .with_context(|| format!("unable to make {}", folder.display()))?;
        let taken: Vec<&Path> = self.made.iter().map(|(_, jpeg)| jpeg.as_path()).collect();
        let encoded_here = format == ImageFormat::Heif;
        let jpeg = match jpeg_made_of(source, encoded_here, folder, stem, &taken) {
            Some(made) => made,
            None => {
                if make_room && !is_in(source, folder) {
                    // What can't be removed now goes another time.
                    let _ = keep_newest(folder, JPEGS_KEPT - 1);
                }
                let output = jpeg_path(folder, stem)?;
                if encoded_here {
                    write_heif_jpeg(source, &output)?;
                } else {
                    let job = Job {
                        source: source.to_path_buf(),
                        output: output.clone(),
                    };
                    match export_embedded_jpeg(&job, true)? {
                        export::Outcome::Exported(_) => {}
                        export::Outcome::Skipped => {
                            bail!("{} was made meanwhile", output.display())
                        }
                    }
                }
                output
            }
        };
        self.made.push((source.to_path_buf(), jpeg.clone()));
        Ok(jpeg)
    }

    /// The HIF of the shot of the ARW at `arw`: a HEIF file beside it, by its extension and its
    /// first bytes, with the same name by any case. One of the name whose first bytes can't be
    /// read, as when another program has it open or it's cut short, comes with why, for the
    /// camera's JPEG to be said to stand in for it; one that's another format by them is none.
    /// Each folder is read once a batch.
    fn heif_of_shot(&mut self, arw: &Path) -> Option<Result<PathBuf, (PathBuf, String)>> {
        let folder = arw.parent()?;
        let heifs = self
            .heifs
            .entry(folder.to_path_buf())
            .or_insert_with(|| heifs_in(folder));
        let heif = heifs.get(&shot_key(arw))?;
        match open_image(heif) {
            Ok((ImageFormat::Heif, _)) => Some(Ok(heif.clone())),
            Ok(_) => None,
            Err(error) => Some(Err((heif.clone(), error.root_cause().to_string()))),
        }
    }
}

/// The files in `folder` whose extension says HEIF, by the key of their shot: where two have one
/// key, as `DSC00273.HIF` and `DSC00273.HEIC`, the first by name. None when it can't be read.
fn heifs_in(folder: &Path) -> HashMap<String, PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| ImageFormat::from_path(path) == Some(ImageFormat::Heif))
        .collect();
    found.sort();
    let mut by_shot = HashMap::new();
    for path in found {
        by_shot.entry(shot_key(&path)).or_insert(path);
    }
    by_shot
}

/// Copy as JPEG's file of the photo at `path` as `edit` grades it, to share: its full picture, the
/// right way up, retouched, a Remove's patch as `patches` keeps it or filled now by the fill
/// `engines` gives for it, then graded, at
/// quality 95, with the photo's standard EXIF, GPS included, Orientation 1 and the JPEG's size,
/// when it can be read. It goes in `folder`, made if it's missing, as `DSC00273 edit.jpg`,
/// numbered while that's taken, through a temp file renamed into place, with the photo's modified
/// time. Only the newest [`JPEGS_KEPT`] stay, the new one among them, unless the photo is in
/// `folder`. Reads and grades the whole photo, which takes a second or more, so call it off the UI
/// thread.
pub fn edited_jpeg_for(
    path: &Path,
    edit: &Edit,
    folder: &Path,
    patches: Option<&Patches>,
    engines: &Engines,
) -> Result<PathBuf> {
    let made = (|| -> Result<PathBuf> {
        fs::create_dir_all(folder)
            .with_context(|| format!("unable to make {}", folder.display()))?;
        if !is_in(path, folder) {
            // What can't be removed now goes another time.
            let _ = keep_newest(folder, JPEGS_KEPT - 1);
        }
        let jpeg = grade::edited_jpeg(path, edit, patches, engines)?;
        let output = grade::edit_name_in(folder, path)?;
        let modified = fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .ok();
        write_new(&output, &jpeg, modified)?;
        Ok(output)
    })();
    made.with_context(|| format!("unable to make a JPEG of {}", name_of(path)))
}

/// The folder [`jpeg_for`] puts the JPEGs it makes in: `%TEMP%\imangoe\clipboard`.
pub fn temp_folder() -> PathBuf {
    std::env::temp_dir().join("imangoe").join("clipboard")
}

/// Removes the files in `folder` last written longer than `age` ago, leaving folders, and files
/// that can't be removed, as one another program has open. A missing folder has nothing to
/// remove.
///
/// A JPEG [`jpeg_for`] makes has its photo's modified time, as a copy does, which can be years
/// ago. So on Windows, which keeps when each file was made, a file counts as written when it was
/// made, if that's later: a JPEG copied before a restart is still there to be pasted.
pub fn remove_old(folder: &Path, age: Duration) -> Result<()> {
    let now = SystemTime::now();
    let removed = remove_files(folder, |metadata| {
        last_written(metadata)
            .is_some_and(|written| now.duration_since(written).is_ok_and(|since| since > age))
    });
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed.with_context(|| format!("unable to read {}", folder.display())),
    }
}

/// A file's name, as errors give it.
fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// How errors name `paths`: one by its name, more by how many there are.
fn names_of(paths: &[PathBuf]) -> String {
    match paths {
        [path] => name_of(path),
        _ => format!("{} files", paths.len()),
    }
}

/// Writes a JPEG of the HIF at `path` to `output`: its main picture at full size, the right way
/// up, at the app's JPEG quality, with its EXIF for a picture that needs no turning, and the
/// HIF's modified time.
fn write_heif_jpeg(path: &Path, output: &Path) -> Result<()> {
    let image = thumbnail(path, u32::MAX)?.image;
    let (width, height) = image.dimensions();
    let exif = heif_exif(path, width, height);
    let jpeg = jpeg::encode(
        image.as_raw(),
        (width, height),
        Layout::Rgba,
        jpeg::QUALITY,
        exif.as_deref(),
        None,
    )?;
    drop(image);
    let modified = fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok();
    write_new(output, &jpeg, modified)
}

/// The standard EXIF of the HIF at `path`, for a JPEG of its main picture that's `width` by
/// `height` and the right way up, or `None` when it has none that can be read.
fn heif_exif(path: &Path, width: u32, height: u32) -> Option<Vec<u8>> {
    let mut reader = BufReader::new(File::open(path).ok()?);
    let raw = heif::read_heif(&mut reader).ok()?.exif(&mut reader)?;
    let encoded = metadata::encode_upright_exif(raw, width, height).ok()?;
    Some(encoded.tiff)
}

/// Writes `bytes` to `output`, whose name is free, through a temp file beside it that takes the
/// name without replacing anything, so a file cut short never has it, as [`export_embedded_jpeg`]
/// does. It gets `modified` as its modified time.
fn write_new(output: &Path, bytes: &[u8], modified: Option<SystemTime>) -> Result<()> {
    match fileops::write_new(output, bytes, modified)? {
        Written::New => Ok(()),
        Written::NameTaken => bail!("{} was made meanwhile", output.display()),
    }
}

/// Whether the file at `path` is in `folder` itself, as far as can be told. When either can't be
/// resolved, as on some network drives, they're compared as they're given.
fn is_in(path: &Path, folder: &Path) -> bool {
    match (fs::canonicalize(path), fs::canonicalize(folder)) {
        (Ok(path), Ok(folder)) => path.parent() == Some(folder.as_path()),
        _ => path.parent() == Some(folder),
    }
}

/// The JPEG [`jpeg_for`] made of the file at `path` before, if it's still in `folder` and not
/// `taken`: a file of its name, `stem`, or numbered, with its modified time, which it was given.
/// The ARW and HIF of a shot have the same name and modified time, so the JPEG has to be one made
/// the same way too: `encoded_here`, as a HIF's is, with a JFIF segment, or the camera's JPEG of
/// an ARW, which has none.
fn jpeg_made_of(
    path: &Path,
    encoded_here: bool,
    folder: &Path,
    stem: &OsStr,
    taken: &[&Path],
) -> Option<PathBuf> {
    let modified = fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()?;
    for number in 1..=100 {
        let candidate = numbered_jpeg(folder, stem, number);
        let metadata = fs::symlink_metadata(&candidate).ok()?;
        if metadata.is_file()
            && metadata.modified().ok() == Some(modified)
            && !taken.contains(&candidate.as_path())
            && jfif_in(&candidate) == Some(encoded_here)
        {
            return Some(candidate);
        }
    }
    None
}

/// Whether the JPEG at `path` has a JFIF segment before its picture data, as one encoded here
/// has, or `None` when it can't be read. The JPEGs an a6700 embeds in an ARW have none.
fn jfif_in(path: &Path) -> Option<bool> {
    let mut file = BufReader::new(File::open(path).ok()?);
    let mut start = [0; 2];
    file.read_exact(&mut start).ok()?;
    if start != [0xff, 0xd8] {
        return Some(false);
    }
    // There are only a few segments before the picture data.
    for _ in 0..16 {
        let mut header = [0; 4];
        file.read_exact(&mut header).ok()?;
        let [0xff, marker, high, low] = header else {
            return Some(false);
        };
        match marker {
            // The picture data starts, or the picture ends.
            0xda | 0xd9 => return Some(false),
            0xe0 => {
                let mut identifier = [0; 5];
                file.read_exact(&mut identifier).ok()?;
                return Some(&identifier == b"JFIF\0");
            }
            _ => {
                let length = u16::from_be_bytes([high, low]).checked_sub(2)?;
                file.seek_relative(i64::from(length)).ok()?;
            }
        }
    }
    Some(false)
}

/// Removes the files in `folder` but the `kept` newest, by when they were last written.
fn keep_newest(folder: &Path, kept: usize) -> io::Result<()> {
    let mut files: Vec<(Option<SystemTime>, PathBuf)> = fs::read_dir(folder)?
        .flatten()
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            (!metadata.is_dir()).then(|| (last_written(&metadata), entry.path()))
        })
        .collect();
    // Newest first; a file whose time can't be read counts as oldest.
    files.sort_by_key(|(written, _)| std::cmp::Reverse(*written));
    for (_, path) in files.into_iter().skip(kept) {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

/// The JPEG of a photo named `stem` in `folder`, numbered after the first: `stem.JPG`, then
/// `stem (2).JPG` and so on.
fn numbered_jpeg(folder: &Path, stem: &OsStr, number: u32) -> PathBuf {
    let mut name = stem.to_os_string();
    if number > 1 {
        name.push(format!(" ({number})"));
    }
    name.push(".JPG");
    folder.join(name)
}

/// Where the JPEG of a photo named `stem` goes in `folder`: `stem.JPG`, or while that's taken,
/// `stem (2).JPG` and so on.
fn jpeg_path(folder: &Path, stem: &OsStr) -> Result<PathBuf> {
    for number in 1..=100 {
        let path = numbered_jpeg(folder, stem, number);
        // Anything there, a file, a folder or a link, has the name.
        if fs::symlink_metadata(&path).is_err() {
            return Ok(path);
        }
    }
    bail!("no name is free for the JPEG in {}", folder.display())
}

/// Removes the files in `folder` that `remove` picks by their metadata, leaving folders, and
/// files that can't be removed. Fails only when the folder can't be read.
fn remove_files(folder: &Path, mut remove: impl FnMut(&fs::Metadata) -> bool) -> io::Result<()> {
    for entry in fs::read_dir(folder)?.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_dir() && remove(&metadata) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// When a file was last written: its modified time, or on Windows, when it was made, if that's
/// later.
fn last_written(metadata: &fs::Metadata) -> Option<SystemTime> {
    let made = if cfg!(windows) {
        metadata.created().ok()
    } else {
        None
    };
    metadata.modified().ok().max(made)
}

/// `paths` as `CF_HDROP` holds them: a `DROPFILES`, saying the names follow it in UTF-16, then
/// each path ending in a NUL, and one more NUL to end the list. An empty path or one with a NUL
/// in it would end the list early, so they're refused.
pub(crate) fn file_list<P: AsRef<Path>>(paths: &[P]) -> Result<Vec<u8>> {
    if paths.is_empty() {
        bail!("no files were given");
    }
    let mut list = Vec::with_capacity(DROPFILES_LEN + 2);
    list.extend_from_slice(&(DROPFILES_LEN as u32).to_le_bytes()); // pFiles: where the names start
    list.extend_from_slice(&0_i32.to_le_bytes()); // pt.x: no point dropped on
    list.extend_from_slice(&0_i32.to_le_bytes()); // pt.y
    list.extend_from_slice(&0_u32.to_le_bytes()); // fNC: not dropped on a window's frame either
    list.extend_from_slice(&1_u32.to_le_bytes()); // fWide: the names are UTF-16
    for path in paths {
        let path = path.as_ref();
        let name = wide(path);
        if name.is_empty() {
            bail!("an empty path can't be put on the clipboard");
        }
        if name.contains(&0) {
            bail!("{} has a NUL in it", path.display());
        }
        list.extend(name.iter().chain(&[0]).flat_map(|unit| unit.to_le_bytes()));
    }
    list.extend_from_slice(&[0, 0]);
    Ok(list)
}

/// A path in UTF-16, as Windows keeps it.
#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt as _;
    path.as_os_str().encode_wide().collect()
}

/// A path in UTF-16. Elsewhere a path is bytes, which are read as UTF-8, for the tests.
#[cfg(not(windows))]
fn wide(path: &Path) -> Vec<u16> {
    path.to_string_lossy().encode_utf16().collect()
}

// Lists of files are only read from Windows' clipboard, and in the tests.

/// What `list`, the clipboard's `CF_HDROP`, and `effect`, its "Preferred DropEffect" if it has
/// one, say: the files, and whether they were cut, which takes the effect's move bit. A list of
/// no files gives `None`.
#[cfg(any(windows, test))]
fn files_in(list: &[u8], effect: Option<&[u8]>) -> Result<Option<ClipboardFiles>> {
    let paths = paths_in(list)?;
    let cut = effect
        .and_then(|effect| dword_at(effect, 0))
        .is_some_and(|effect| effect & DROPEFFECT_MOVE != 0);
    Ok((!paths.is_empty()).then_some(ClipboardFiles { paths, cut }))
}

/// The paths in `list`, a `CF_HDROP`, in order. Every offset is checked as it's read, so a list
/// cut short or damaged is an error rather than a panic. Names in UTF-16 are taken as they are;
/// names in the ANSI code page, which some old programs write, are read in that code page, as
/// Windows has it.
#[cfg(any(windows, test))]
pub(crate) fn paths_in(list: &[u8]) -> Result<Vec<PathBuf>> {
    let cut_short = || anyhow!("the clipboard's list of files is cut short");
    let start = dword_at(list, 0).ok_or_else(cut_short)?;
    let is_wide = dword_at(list, 16).ok_or_else(cut_short)? != 0;
    let start = usize::try_from(start)
        .ok()
        .filter(|&start| start >= DROPFILES_LEN)
        .ok_or_else(|| anyhow!("the clipboard's list of files is damaged"))?;
    let names = list.get(start..).ok_or_else(cut_short)?;
    if is_wide {
        let units: Vec<u16> = names
            .chunks_exact(2)
            .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
            .collect();
        let names = names_in(&units).ok_or_else(cut_short)?;
        Ok(names.into_iter().map(path_from_wide).collect())
    } else {
        let names = names_in(names).ok_or_else(cut_short)?;
        Ok(names.into_iter().map(path_from_ansi).collect())
    }
}

/// A path from a name in the ANSI code page, as old programs put one in a list of files.
#[cfg(windows)]
fn path_from_ansi(name: &[u8]) -> PathBuf {
    windows::path_from_ansi(name)
}

/// Elsewhere, for the tests, a name is taken as UTF-8, any other byte becoming U+FFFD.
#[cfg(all(test, not(windows)))]
fn path_from_ansi(name: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(name).into_owned())
}

/// The names in `units`, each ending in a NUL, up to the empty one that ends the list, or `None`
/// when the units run out before it.
#[cfg(any(windows, test))]
fn names_in<T: Copy + Default + PartialEq>(mut units: &[T]) -> Option<Vec<&[T]>> {
    let mut names = Vec::new();
    loop {
        let end = units.iter().position(|&unit| unit == T::default())?;
        if end == 0 {
            return Some(names);
        }
        names.push(units.get(..end)?);
        units = units.get(end + 1..)?;
    }
}

/// A path from its UTF-16, as Windows keeps it.
#[cfg(windows)]
fn path_from_wide(units: &[u16]) -> PathBuf {
    use std::os::windows::ffi::OsStringExt as _;
    PathBuf::from(std::ffi::OsString::from_wide(units))
}

/// A path from its UTF-16, which elsewhere becomes UTF-8, for the tests.
#[cfg(all(test, not(windows)))]
fn path_from_wide(units: &[u16]) -> PathBuf {
    PathBuf::from(String::from_utf16_lossy(units))
}

/// The little-endian 32-bit number at `at` in `bytes`, if they're long enough.
#[cfg(any(windows, test))]
fn dword_at(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

// A promised picture is only made on Windows, and in the tests.

/// The photo at `path`, decoded at full size and the right way up, for its picture.
#[cfg(any(windows, test))]
fn decode(path: &Path) -> Result<RgbaImage> {
    Ok(thumbnail(path, u32::MAX)?.image)
}

/// How a picture is laid out as a packed DIB, as `CF_DIB` takes it: a `BITMAPINFOHEADER` for
/// 24-bit pixels, then the rows from the bottom up, each pixel as blue, green and red, and each
/// row padded with zeros to a multiple of 4 bytes.
#[cfg(any(windows, test))]
struct DibLayout {
    /// The `BITMAPINFOHEADER`.
    header: Vec<u8>,
    /// The length of a row, its padding included.
    row_len: usize,
    /// The length of the whole DIB.
    len: usize,
}

/// The layout of a `width` by `height` picture as a packed DIB.
#[cfg(any(windows, test))]
fn dib_layout(width: u32, height: u32) -> Result<DibLayout> {
    if width == 0 || height == 0 {
        bail!("the picture is empty");
    }
    let too_large = || anyhow!("a {width}x{height} picture is too large for the clipboard");
    let row_len = (width as usize)
        .checked_mul(3)
        .and_then(|len| len.checked_next_multiple_of(4))
        .ok_or_else(too_large)?;
    let pixels_len = row_len.checked_mul(height as usize).ok_or_else(too_large)?;
    let size_image = u32::try_from(pixels_len).map_err(|_| too_large())?;
    let dib_width = i32::try_from(width).map_err(|_| too_large())?;
    let dib_height = i32::try_from(height).map_err(|_| too_large())?;

    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(&(HEADER_LEN as u32).to_le_bytes()); // biSize
    header.extend_from_slice(&dib_width.to_le_bytes()); // biWidth
    header.extend_from_slice(&dib_height.to_le_bytes()); // biHeight, positive: bottom-up rows
    header.extend_from_slice(&1_u16.to_le_bytes()); // biPlanes
    header.extend_from_slice(&24_u16.to_le_bytes()); // biBitCount
    header.extend_from_slice(&0_u32.to_le_bytes()); // biCompression, BI_RGB: uncompressed
    header.extend_from_slice(&size_image.to_le_bytes()); // biSizeImage
    header.extend_from_slice(&PIXELS_PER_METRE.to_le_bytes()); // biXPelsPerMeter
    header.extend_from_slice(&PIXELS_PER_METRE.to_le_bytes()); // biYPelsPerMeter
    header.extend_from_slice(&0_u32.to_le_bytes()); // biClrUsed: no colour table
    header.extend_from_slice(&0_u32.to_le_bytes()); // biClrImportant
    Ok(DibLayout {
        header,
        row_len,
        len: HEADER_LEN + pixels_len,
    })
}

/// Writes `image` into `dib`, zeroed and as long as `layout` says, as a packed DIB, straight into
/// the clipboard's block. A pixel that isn't opaque is shown over white.
#[cfg(any(windows, test))]
fn fill_dib(image: &RgbaImage, layout: &DibLayout, dib: &mut [u8]) {
    let (header, pixels) = dib.split_at_mut(HEADER_LEN.min(dib.len()));
    header.copy_from_slice(&layout.header[..header.len()]);
    let width = image.width() as usize;
    if width == 0 || layout.row_len == 0 {
        return;
    }
    // The image's buffer can be longer than its pixels, so only its rows are taken.
    let rows = image
        .as_raw()
        .chunks_exact(width * 4)
        .take(image.height() as usize);
    for (target, source) in pixels.chunks_exact_mut(layout.row_len).zip(rows.rev()) {
        for (bgr, rgba) in target.chunks_exact_mut(3).zip(source.chunks_exact(4)) {
            let alpha = rgba[3];
            bgr[0] = over_white(rgba[2], alpha);
            bgr[1] = over_white(rgba[1], alpha);
            bgr[2] = over_white(rgba[0], alpha);
        }
    }
}

/// A colour channel of a pixel with `alpha`, as it shows over white, rounded.
#[cfg(any(windows, test))]
fn over_white(channel: u8, alpha: u8) -> u8 {
    if alpha == u8::MAX {
        return channel;
    }
    let (channel, alpha) = (u32::from(channel), u32::from(alpha));
    ((channel * alpha + 255 * (255 - alpha) + 127) / 255) as u8
}

/// `image` as a PNG, keeping the transparency the DIB loses. Compressed fast, as it's made while
/// a program waits to paste it, and only lives on the clipboard.
#[cfg(any(windows, test))]
fn png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    image
        .write_with_encoder(PngEncoder::new_with_quality(
            &mut png,
            CompressionType::Fast,
            FilterType::Adaptive,
        ))
        .context("unable to make a PNG of the picture")?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use std::fs::FileTimes;
    use std::io::Cursor;

    use exif::{Field, In, Tag, Value};
    use image::codecs::jpeg::JpegEncoder;
    use image::{Rgb, RgbImage, Rgba};

    use super::*;
    use crate::arw::tests::fake_arw;

    const RED: [u8; 3] = [220, 20, 20];
    const BLUE: [u8; 3] = [20, 20, 220];

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    fn jpeg(image: &RgbImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        image
            .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 90))
            .unwrap();
        bytes
    }

    fn png_file(image: &RgbaImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        image
            .write_with_encoder(PngEncoder::new(&mut bytes))
            .unwrap();
        bytes
    }

    /// A JPEG with EXIF holding only an orientation tag.
    fn with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        tiff.extend_from_slice(&1_u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
        tiff.extend_from_slice(&3_u16.to_le_bytes());
        tiff.extend_from_slice(&1_u32.to_le_bytes());
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        crate::jpeg::inject_exif(jpeg, &tiff).unwrap()
    }

    /// Writes `bytes` to `name` in a temp folder and decodes it, as for its picture.
    fn decoded(name: &str, bytes: &[u8]) -> Result<RgbaImage> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        decode(&path)
    }

    /// `image` as the clipboard's `CF_DIB`.
    fn dib(image: &RgbaImage) -> Result<Vec<u8>> {
        let layout = dib_layout(image.width(), image.height())?;
        let mut dib = vec![0; layout.len];
        fill_dib(image, &layout, &mut dib);
        Ok(dib)
    }

    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    fn i32_at(bytes: &[u8], at: usize) -> i32 {
        i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    /// The red, green and blue `dib`, of a `width` by `height` picture, holds for the pixel at
    /// `x`, `y` counted from the top.
    fn pixel(dib: &[u8], (width, height): (u32, u32), x: u32, y: u32) -> [u8; 3] {
        let row_len = (width as usize * 3).next_multiple_of(4);
        let at = HEADER_LEN + (height - 1 - y) as usize * row_len + x as usize * 3;
        let bgr = &dib[at..at + 3];
        [bgr[2], bgr[1], bgr[0]]
    }

    fn close_to(actual: [u8; 3], expected: [u8; 3]) -> bool {
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| actual.abs_diff(expected) <= 12)
    }

    /// The header of a list of files whose names follow it, in UTF-16 or else ANSI.
    fn header(wide: bool) -> Vec<u8> {
        let mut header = vec![0; DROPFILES_LEN];
        header[0] = DROPFILES_LEN as u8;
        header[16] = u8::from(wide);
        header
    }

    /// Paths with names that aren't ASCII: É and é take one UTF-16 unit each, and so do the two
    /// characters for photograph, but the blossom, past U+FFFF, takes two.
    fn paths() -> Vec<PathBuf> {
        vec![
            PathBuf::from("C:\\\u{c9}t\u{e9}.ARW"),
            PathBuf::from("D:\\\u{5199}\u{771f}\u{1f338}.HIF"),
        ]
    }

    /// The committed a6700 ARW, which ends after its 1616x1080 preview.
    fn fixture() -> &'static Path {
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/a6700.arw"
        ))
    }

    /// A copy of the fixture named `name` in `folder`.
    fn arw_in(folder: &Path, name: &str) -> PathBuf {
        let path = folder.join(name);
        fs::copy(fixture(), &path).unwrap();
        path
    }

    /// The committed a6700 HIF, made into one whose 320x212 main picture can be decoded, as
    /// `name` in `folder`, with `exif` in its Exif item, as [`crate::heif::tests::decodable`]
    /// makes it.
    fn hif_in(folder: &Path, name: &str, exif: Option<&[u8]>) -> PathBuf {
        let path = folder.join(name);
        fs::write(&path, crate::heif::tests::decodable(exif)).unwrap();
        path
    }

    /// The EXIF a camera might write: what's kept, a MakerNote, which goes, and an orientation
    /// that turns the picture, which a HIF doesn't heed.
    fn camera_exif() -> Vec<u8> {
        let field = |tag, value| Field {
            tag,
            ifd_num: In::PRIMARY,
            value,
        };
        let ascii = |text: &str| Value::Ascii(vec![text.as_bytes().to_vec()]);
        let fields = [
            field(Tag::Make, ascii("SONY")),
            field(Tag::Model, ascii("ILCE-6700")),
            field(Tag::Orientation, Value::Short(vec![6])),
            field(Tag::DateTimeOriginal, ascii("2026:08:02 16:10:52")),
            field(Tag::PixelXDimension, Value::Long(vec![6192])),
            field(Tag::GPSLatitudeRef, ascii("N")),
            field(
                Tag::GPSLatitude,
                Value::Rational(vec![(1, 1).into(), (2, 1).into(), (3, 1).into()]),
            ),
            field(Tag::MakerNote, Value::Undefined(vec![1, 2, 3, 4], 0)),
        ];
        let mut writer = exif::experimental::Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut tiff = Cursor::new(Vec::new());
        writer.write(&mut tiff, true).unwrap();
        tiff.into_inner()
    }

    fn exif_of(path: &Path) -> Result<exif::Exif, exif::Error> {
        exif::Reader::new().read_from_container(&mut BufReader::new(File::open(path).unwrap()))
    }

    /// The text EXIF shows for `tag`.
    fn text(exif: &exif::Exif, tag: Tag) -> String {
        exif.get_field(tag, In::PRIMARY)
            .unwrap_or_else(|| panic!("the JPEG has no {tag}"))
            .display_value()
            .to_string()
    }

    fn number(exif: &exif::Exif, tag: Tag) -> Option<u32> {
        exif.get_field(tag, In::PRIMARY)
            .and_then(|field| field.value.get_uint(0))
    }

    /// How far apart two pictures of the same size are, on average, in each colour channel.
    fn difference(a: &RgbaImage, b: &RgbaImage) -> f64 {
        assert_eq!(a.dimensions(), b.dimensions());
        let total: u64 = a
            .pixels()
            .zip(b.pixels())
            .flat_map(|(a, b)| {
                (0..3).map(move |channel| u64::from(a[channel].abs_diff(b[channel])))
            })
            .sum();
        total as f64 / (u64::from(a.width()) * u64::from(a.height()) * 3) as f64
    }

    /// The names in `folder`, sorted.
    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn modified(path: &Path) -> SystemTime {
        fs::metadata(path).unwrap().modified().unwrap()
    }

    fn set_modified(path: &Path, time: SystemTime) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(time))
            .unwrap();
    }

    /// Makes the file at `path` look as if it was last written `age` ago: its modified time, and
    /// on Windows the time it was made too.
    fn written_ago(path: &Path, age: Duration) {
        let time = SystemTime::now() - age;
        let times = FileTimes::new().set_modified(time);
        #[cfg(windows)]
        let times = std::os::windows::fs::FileTimesExt::set_created(times, time);
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(times)
            .unwrap();
    }

    #[test]
    fn makes_a_dib_of_bottom_up_rows_in_blue_green_red_over_white() {
        #[rustfmt::skip]
        let image = RgbaImage::from_raw(3, 2, vec![
            // Red, green and blue on top.
            255, 0, 0, 255,   0, 255, 0, 255,   0, 0, 255, 255,
            // Half-transparent red, transparent and an opaque grey-blue below.
            255, 0, 0, 128,   10, 20, 30, 0,    10, 20, 30, 255,
        ])
        .unwrap();

        let dib = dib(&image).unwrap();

        // Three pixels take 9 bytes, padded to 12.
        assert_eq!(dib.len(), HEADER_LEN + 2 * 12);
        assert_eq!(u32_at(&dib, 0), 40, "biSize");
        assert_eq!(i32_at(&dib, 4), 3, "biWidth");
        assert_eq!(i32_at(&dib, 8), 2, "biHeight, positive for bottom-up rows");
        assert_eq!(u16_at(&dib, 12), 1, "biPlanes");
        assert_eq!(u16_at(&dib, 14), 24, "biBitCount");
        assert_eq!(u32_at(&dib, 16), 0, "biCompression, BI_RGB");
        assert_eq!(u32_at(&dib, 20), 24, "biSizeImage");
        assert_eq!(i32_at(&dib, 24), 2835, "biXPelsPerMeter, 72 dpi");
        assert_eq!(i32_at(&dib, 28), 2835, "biYPelsPerMeter, 72 dpi");
        assert_eq!(u32_at(&dib, 32), 0, "biClrUsed");
        assert_eq!(u32_at(&dib, 36), 0, "biClrImportant");
        // The bottom row comes first.
        #[rustfmt::skip]
        assert_eq!(dib[HEADER_LEN..], [
            127, 127, 255,   255, 255, 255,   30, 20, 10,   0, 0, 0,
            0, 0, 255,       0, 255, 0,       255, 0, 0,    0, 0, 0,
        ]);
    }

    #[test]
    fn pads_each_row_to_a_multiple_of_four_bytes() {
        for (width, row_len) in [(1, 4), (2, 8), (3, 12), (4, 12), (5, 16), (6192, 18576)] {
            let image = RgbaImage::from_pixel(width, 3, Rgba([1, 2, 3, 255]));

            let dib = dib(&image).unwrap();

            assert_eq!(dib.len(), HEADER_LEN + row_len * 3, "{width}");
            assert_eq!(u32_at(&dib, 20) as usize, row_len * 3, "{width}");
            for row in dib[HEADER_LEN..].chunks_exact(row_len) {
                assert!(row[width as usize * 3..].iter().all(|&byte| byte == 0));
            }
        }
    }

    #[test]
    fn an_empty_picture_is_an_error() {
        assert!(dib_layout(0, 0).is_err());
        assert!(dib_layout(5, 0).is_err());
    }

    #[test]
    fn decodes_a_photo_at_full_size_for_its_picture() {
        let photo = jpeg(&RgbImage::from_pixel(900, 600, Rgb(RED)));

        let image = decoded("DSC00001.JPG", &photo).unwrap();

        assert_eq!(image.dimensions(), (900, 600));
        let dib = dib(&image).unwrap();
        assert_eq!((i32_at(&dib, 4), i32_at(&dib, 8)), (900, 600));
        assert_eq!(dib.len(), HEADER_LEN + 2700 * 600);
        assert!(close_to(pixel(&dib, (900, 600), 450, 300), RED));
    }

    #[test]
    fn a_png_photos_picture_keeps_its_transparency_as_a_png() {
        let mut clear = RgbaImage::from_pixel(30, 20, Rgba([20, 20, 220, 255]));
        clear.put_pixel(4, 3, Rgba([20, 20, 220, 100]));

        let image = decoded("clear.png", &png_file(&clear)).unwrap();

        let kept = image::load_from_memory(&png(&image).unwrap()).unwrap();
        assert_eq!(kept.into_rgba8().into_raw(), clear.into_raw());
        // The DIB shows it over white.
        let dib = dib(&image).unwrap();
        assert_eq!(pixel(&dib, (30, 20), 4, 3), [163, 163, 241]);
        assert_eq!(pixel(&dib, (30, 20), 5, 3), [20, 20, 220]);
    }

    #[test]
    fn turns_a_photo_the_right_way_up_for_its_picture() {
        // Red on the left and blue on the right. Orientation 6 turns it a quarter turn clockwise
        // to show it, which puts red on top.
        let stored = RgbImage::from_fn(40, 20, |x, _| Rgb(if x < 20 { RED } else { BLUE }));
        let photo = with_orientation(&jpeg(&stored), 6);

        let image = decoded("portrait.jpg", &photo).unwrap();

        assert_eq!(image.dimensions(), (20, 40));
        let dib = dib(&image).unwrap();
        assert!(close_to(pixel(&dib, (20, 40), 10, 5), RED));
        assert!(close_to(pixel(&dib, (20, 40), 10, 35), BLUE));
    }

    #[test]
    fn a_photo_that_cannot_be_decoded_has_no_picture() {
        assert!(decoded("DSC00001.ARW", b"not a photo").is_err());
    }

    #[test]
    fn lists_files_as_cf_hdrop_holds_them() {
        let list = file_list(&paths()).unwrap();

        #[rustfmt::skip]
        assert_eq!(list[..DROPFILES_LEN], [
            20, 0, 0, 0,             // pFiles: the names start after the header
            0, 0, 0, 0,  0, 0, 0, 0, // pt
            0, 0, 0, 0,              // fNC
            1, 0, 0, 0,              // fWide: UTF-16
        ]);
        let units: Vec<u16> = list[DROPFILES_LEN..]
            .chunks_exact(2)
            .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
            .collect();
        #[rustfmt::skip]
        assert_eq!(units, [
            // C:\Été.ARW
            0x43, 0x3a, 0x5c, 0xc9, 0x74, 0xe9, 0x2e, 0x41, 0x52, 0x57, 0,
            // D:\写真🌸.HIF, the blossom as a surrogate pair
            0x44, 0x3a, 0x5c, 0x5199, 0x771f, 0xd83c, 0xdf38, 0x2e, 0x48, 0x49, 0x46, 0,
            // The end of the list.
            0,
        ]);
        assert_eq!(list.len(), DROPFILES_LEN + units.len() * 2);
    }

    #[test]
    fn reads_a_list_of_files_back() {
        let mut list = file_list(&paths()).unwrap();

        assert_eq!(paths_in(&list).unwrap(), paths());

        // The clipboard's block can be longer than the list put in it.
        list.extend_from_slice(&[0xab; 7]);
        assert_eq!(paths_in(&list).unwrap(), paths());
    }

    #[test]
    fn files_were_cut_when_their_effect_says_move() {
        let list = file_list(&paths()).unwrap();
        let cut = |effect: Option<&[u8]>| files_in(&list, effect).unwrap().unwrap().cut;

        assert!(cut(Some(&[2, 0, 0, 0])), "Explorer's Cut, DROPEFFECT_MOVE");
        assert!(cut(Some(&[2, 0, 0, 0, 0xab, 0xab])), "in a longer block");
        assert!(!cut(Some(&[1, 0, 0, 0])), "DROPEFFECT_COPY");
        assert!(
            !cut(Some(&[5, 0, 0, 0])),
            "Explorer's Copy, which allows a link too"
        );
        assert!(!cut(None), "no effect: copied");
        assert!(!cut(Some(&[2, 0])), "an effect too short to read");
        assert_eq!(files_in(&list, None).unwrap().unwrap().paths, paths());
    }

    #[test]
    fn a_list_cut_short_or_damaged_is_an_error() {
        let list = file_list(&paths()).unwrap();

        for len in 0..list.len() {
            assert!(paths_in(&list[..len]).is_err(), "{len} bytes");
        }

        // Names said to start in the header, at the end or past it.
        let len = u32::try_from(list.len()).unwrap();
        for start in [0, 4, 19, len, len + 1, u32::MAX] {
            let mut damaged = list.clone();
            damaged[..4].copy_from_slice(&start.to_le_bytes());
            assert!(paths_in(&damaged).is_err(), "names at {start}");
        }

        // A name that never ends.
        let mut endless = header(true);
        endless.extend_from_slice(&[0x41, 0, 0x42, 0]);
        assert!(paths_in(&endless).is_err());
    }

    #[test]
    fn reads_a_list_in_the_ansi_code_page() {
        let mut list = header(false);
        list.extend_from_slice(b"C:\\DCIM\\DSC00001.ARW\0C:\\DCIM\\caf\xe9.JPG\0\0");

        let paths = paths_in(&list).unwrap();

        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], PathBuf::from("C:\\DCIM\\DSC00001.ARW"));
        // Windows reads it in its ANSI code page: é in Windows-1252, as Western systems have.
        #[cfg(windows)]
        if windows::ansi_code_page() == 1252 {
            assert_eq!(paths[1], PathBuf::from("C:\\DCIM\\caf\u{e9}.JPG"));
        }
        // Elsewhere, for the tests, a byte that isn't UTF-8 becomes U+FFFD.
        #[cfg(not(windows))]
        assert_eq!(paths[1], PathBuf::from("C:\\DCIM\\caf\u{fffd}.JPG"));
        assert!(paths_in(&list[..list.len() - 1]).is_err());
    }

    #[test]
    fn a_list_of_no_files_holds_none() {
        let mut wide = header(true);
        wide.extend_from_slice(&[0, 0]);
        let mut ansi = header(false);
        ansi.push(0);

        assert_eq!(paths_in(&wide).unwrap(), Vec::<PathBuf>::new());
        assert_eq!(paths_in(&ansi).unwrap(), Vec::<PathBuf>::new());
        assert_eq!(files_in(&wide, Some(&[2, 0, 0, 0])).unwrap(), None);
    }

    #[test]
    fn lists_only_paths_that_end_where_they_should() {
        assert!(file_list::<&str>(&[]).is_err(), "no paths");
        assert!(file_list(&[""]).is_err(), "an empty path");
        assert!(
            file_list(&["C:\\DCIM", ""]).is_err(),
            "an empty path after another"
        );
        assert!(file_list(&["C:\\DCIM\\DSC\0.ARW"]).is_err(), "a NUL");
    }

    #[test]
    fn the_jpeg_of_a_jpeg_or_png_is_the_photo_itself() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("clipboard");
        let photo = jpeg(&RgbImage::from_pixel(8, 8, Rgb(RED)));
        let photos = [
            ("DSC00001.JPG", photo.clone()),
            ("Screenshot.png", png_file(&RgbaImage::new(8, 8))),
            // Its first bytes say it's a JPEG, whatever its name says.
            ("renamed.ARW", photo),
        ];

        for (name, bytes) in photos {
            let path = dir.path().join(name);
            fs::write(&path, bytes).unwrap();

            let shared = jpeg_for(&path, &folder).unwrap();

            assert_eq!(
                shared,
                Shared {
                    jpeg: path,
                    made_of: MadeOf::Photo
                },
                "{name}"
            );
        }
        assert!(!folder.exists(), "nothing is written");
    }

    #[test]
    fn the_jpeg_of_an_arw_is_the_cameras_with_its_exif() {
        let dir = tempfile::tempdir().unwrap();
        let arw = arw_in(dir.path(), "DSC00273.ARW");
        let folder = dir.path().join("clipboard");
        fs::create_dir(&folder).unwrap();
        // What copies before left: a JPEG, another photo's of the same name and a temp file cut
        // short. They stay, few as they are.
        fs::write(folder.join("DSC00100.JPG"), b"the last one").unwrap();
        let same_name = folder.join("DSC00273.JPG");
        fs::write(&same_name, b"another photo's, of this name").unwrap();
        written_ago(&same_name, Duration::from_secs(2 * 60 * 60));
        fs::write(folder.join(".DSC00099.JPG.imangoe-1-0.tmp"), b"cut short").unwrap();

        let shared = jpeg_for(&arw, &folder).unwrap();

        assert_eq!(shared.made_of, MadeOf::CameraJpeg, "no HIF beside it");
        let jpeg = shared.jpeg;
        assert_eq!(jpeg, folder.join("DSC00273 (2).JPG"));
        assert_eq!(
            names(&folder),
            [
                ".DSC00099.JPG.imangoe-1-0.tmp",
                "DSC00100.JPG",
                "DSC00273 (2).JPG",
                "DSC00273.JPG"
            ]
        );
        assert_eq!(
            fs::read(&same_name).unwrap(),
            b"another photo's, of this name"
        );
        // The fixture ends before the full-size JPEG, so its preview is the largest.
        assert_eq!(image::image_dimensions(&jpeg).unwrap(), (1616, 1080));
        let exif = exif_of(&jpeg).unwrap();
        assert_eq!(text(&exif, Tag::Make), "\"SONY\"");
        assert_eq!(text(&exif, Tag::Model), "\"ILCE-6700\"");
        assert_eq!(text(&exif, Tag::DateTimeOriginal), "2026-08-02 16:10:52");
        // It has the photo's modified time, as a copy does, and the photo is as it was.
        assert_eq!(modified(&jpeg), modified(&arw));
        assert_eq!(fs::read(&arw).unwrap(), fs::read(fixture()).unwrap());
    }

    #[test]
    fn the_jpeg_of_a_hif_is_its_picture_upright_with_its_exif() {
        let dir = tempfile::tempdir().unwrap();
        let hif = hif_in(dir.path(), "DSC00273.HIF", Some(&camera_exif()));
        let folder = dir.path().join("clipboard");

        let shared = jpeg_for(&hif, &folder).unwrap();

        assert_eq!(shared.made_of, MadeOf::Heif(hif.clone()));
        let jpeg = shared.jpeg;
        assert_eq!(jpeg, folder.join("DSC00273.JPG"));
        assert_eq!(names(&folder), ["DSC00273.JPG"]);
        // The HIF's picture, as the app shows it, at quality 95.
        let made = image::open(&jpeg).unwrap().into_rgba8();
        assert_eq!(made.dimensions(), (320, 212));
        let difference = difference(&made, &decode(&hif).unwrap());
        assert!(difference < 3.0, "{difference}");
        // Its EXIF says it needs no turning, and gives its size, and the rest stays but the
        // MakerNote.
        let exif = exif_of(&jpeg).unwrap();
        assert_eq!(number(&exif, Tag::Orientation), Some(1));
        assert_eq!(number(&exif, Tag::PixelXDimension), Some(320));
        assert_eq!(number(&exif, Tag::PixelYDimension), Some(212));
        assert_eq!(text(&exif, Tag::Make), "\"SONY\"");
        assert_eq!(text(&exif, Tag::Model), "\"ILCE-6700\"");
        assert_eq!(text(&exif, Tag::DateTimeOriginal), "2026-08-02 16:10:52");
        assert!(exif.get_field(Tag::GPSLatitude, In::PRIMARY).is_some());
        assert!(exif.get_field(Tag::MakerNote, In::PRIMARY).is_none());
        assert_eq!(modified(&jpeg), modified(&hif));

        // Copied again, it gets the JPEG made before, which isn't made again.
        let made_before = self::jpeg(&RgbImage::from_pixel(8, 8, Rgb(BLUE)));
        fs::write(&jpeg, &made_before).unwrap();
        set_modified(&jpeg, modified(&hif));
        assert_eq!(jpeg_for(&hif, &folder).unwrap().jpeg, jpeg);
        assert_eq!(fs::read(&jpeg).unwrap(), made_before);
    }

    #[test]
    fn a_hif_without_exif_still_gives_a_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let hif = hif_in(dir.path(), "DSC00273.HIF", None);
        let folder = dir.path().join("clipboard");

        let jpeg = jpeg_for(&hif, &folder).unwrap().jpeg;

        assert_eq!(image::image_dimensions(&jpeg).unwrap(), (320, 212));
        assert!(exif_of(&jpeg).is_err());
        assert_eq!(modified(&jpeg), modified(&hif));
    }

    #[test]
    fn the_jpeg_of_an_edit_is_the_graded_picture_with_its_exif() {
        let dir = tempfile::tempdir().unwrap();
        let arw = arw_in(dir.path(), "DSC00273.ARW");
        let folder = dir.path().join("clipboard");
        let mono = grade::looks()
            .iter()
            .find(|look| look.name == "Mono")
            .unwrap();
        let edit = Edit::look(mono.grade.clone());

        let engines = Engines::default();
        let jpeg = edited_jpeg_for(&arw, &edit, &folder, None, &engines).unwrap();
        let again = edited_jpeg_for(&arw, &edit, &folder, None, &engines).unwrap();

        assert_eq!(jpeg, folder.join("DSC00273 edit.jpg"));
        assert_eq!(
            again,
            folder.join("DSC00273 edit (2).jpg"),
            "never over the last"
        );
        // The fixture ends before the full-size JPEG, so its preview is the full picture.
        let made = image::open(&jpeg).unwrap().into_rgb8();
        assert_eq!(made.dimensions(), (1616, 1080));
        assert!(
            made.pixels().all(|pixel| {
                let [r, g, b] = pixel.0;
                r.abs_diff(g) <= 4 && g.abs_diff(b) <= 4
            }),
            "black and white"
        );
        let exif = exif_of(&jpeg).unwrap();
        assert_eq!(number(&exif, Tag::Orientation), Some(1));
        assert_eq!(number(&exif, Tag::PixelXDimension), Some(1616));
        assert_eq!(text(&exif, Tag::Model), "\"ILCE-6700\"");
        assert_eq!(text(&exif, Tag::DateTimeOriginal), "2026-08-02 16:10:52");
        assert_eq!(modified(&jpeg), modified(&arw));
    }

    #[test]
    fn keeps_the_jpegs_of_the_last_photos_copied() {
        let dir = tempfile::tempdir().unwrap();
        let first = arw_in(dir.path(), "DSC00273.ARW");
        let folder = dir.path().join("imangoe").join("clipboard");

        let jpeg = jpeg_for(&first, &folder).unwrap().jpeg;
        // Copied again: the JPEG made of it before.
        assert_eq!(jpeg_for(&first, &folder).unwrap().jpeg, jpeg);
        assert_eq!(names(&folder), ["DSC00273.JPG"]);
        written_ago(&jpeg, Duration::from_secs(60 * 60));

        // A chat may read a file pasted into it only once the message is sent: the newest stay,
        // as many as are kept, and the oldest goes.
        for number in 0..JPEGS_KEPT {
            let arw = arw_in(dir.path(), &format!("DSC1{number:04}.ARW"));
            jpeg_for(&arw, &folder).unwrap();
        }

        let kept = names(&folder);
        assert_eq!(kept.len(), JPEGS_KEPT, "{kept:?}");
        assert!(!kept.contains(&"DSC00273.JPG".to_owned()), "{kept:?}");
    }

    #[test]
    fn a_jpeg_whose_name_stays_taken_is_numbered() {
        let dir = tempfile::tempdir().unwrap();
        let arw = arw_in(dir.path(), "DSC00273.ARW");
        let folder = dir.path().join("clipboard");
        // A folder isn't removed, so its name stays taken.
        fs::create_dir_all(folder.join("DSC00273.JPG")).unwrap();

        let jpeg = jpeg_for(&arw, &folder).unwrap().jpeg;

        assert_eq!(jpeg, folder.join("DSC00273 (2).JPG"));
        assert!(jpeg.is_file());
        assert!(folder.join("DSC00273.JPG").is_dir());
    }

    #[test]
    fn never_removes_the_photo_being_copied() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("clipboard");
        fs::create_dir(&folder).unwrap();
        let arw = arw_in(&folder, "DSC00273.ARW");

        let jpeg = jpeg_for(&arw, &folder).unwrap().jpeg;

        assert_eq!(jpeg, folder.join("DSC00273.JPG"));
        assert_eq!(names(&folder), ["DSC00273.ARW", "DSC00273.JPG"]);
        assert_eq!(fs::read(&arw).unwrap(), fs::read(fixture()).unwrap());
    }

    #[test]
    fn an_error_making_a_jpeg_names_the_photo() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("clipboard");
        let notes = dir.path().join("notes.ARW");
        fs::write(&notes, b"not a photo").unwrap();
        let empty = dir.path().join("DSC00001.ARW");
        fs::write(&empty, fake_arw(&[b"not a JPEG"])).unwrap();
        let grid = dir.path().join("DSC00001.HIF");
        // The fixture as it is: its main picture's tiles were cut.
        fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/a6700.hif"),
            &grid,
        )
        .unwrap();

        for (path, name) in [
            (notes, "notes.ARW"),
            (empty, "DSC00001.ARW"),
            (grid, "DSC00001.HIF"),
            (dir.path().join("DSC00002.ARW"), "DSC00002.ARW"),
        ] {
            let message = format!("{:#}", jpeg_for(&path, &folder).unwrap_err());

            let start = format!("unable to make a JPEG of {name}: ");
            assert!(message.starts_with(&start), "{message}");
        }
        assert_eq!(names(&folder), Vec::<String>::new(), "nothing is left");
    }

    #[test]
    fn keeps_every_jpeg_of_a_batch() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("clipboard");
        let photos: Vec<PathBuf> = (0..JPEGS_KEPT + 2)
            .map(|number| arw_in(dir.path(), &format!("DSC1{number:04}.ARW")))
            .collect();

        let jpegs: Vec<PathBuf> = jpegs_for(&photos, &folder)
            .into_iter()
            .map(|shared| shared.unwrap().jpeg)
            .collect();

        let expected: Vec<PathBuf> = (0..JPEGS_KEPT + 2)
            .map(|number| folder.join(format!("DSC1{number:04}.JPG")))
            .collect();
        assert_eq!(jpegs, expected);
        assert_eq!(names(&folder).len(), JPEGS_KEPT + 2);
    }

    #[test]
    fn makes_room_once_before_a_batch() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("clipboard");
        fs::create_dir(&folder).unwrap();
        // The older the higher the number.
        for number in 0..JPEGS_KEPT + 3 {
            let old = folder.join(format!("old{number:02}.JPG"));
            fs::write(&old, b"pasted before").unwrap();
            written_ago(&old, Duration::from_secs(60 * (number as u64 + 1)));
        }
        let photos = [
            arw_in(dir.path(), "DSC00273.ARW"),
            arw_in(dir.path(), "DSC00274.ARW"),
        ];

        let jpegs = jpegs_for(&photos, &folder);

        assert!(jpegs.iter().all(Result::is_ok), "{jpegs:?}");
        let mut expected: Vec<String> = (0..JPEGS_KEPT)
            .map(|number| format!("old{number:02}.JPG"))
            .collect();
        expected.splice(0..0, ["DSC00273.JPG".to_owned(), "DSC00274.JPG".to_owned()]);
        assert_eq!(names(&folder), expected);

        // A photo in the folder itself makes no room there.
        let inside = arw_in(&folder, "DSC00275.ARW");
        assert!(jpegs_for(&[inside], &folder)[0].is_ok());
        assert_eq!(names(&folder).len(), JPEGS_KEPT + 4);
    }

    #[test]
    fn gives_both_formats_of_a_shot_the_jpeg_of_its_hif() {
        let dir = tempfile::tempdir().unwrap();
        let arw = arw_in(dir.path(), "DSC00273.ARW");
        let hif = hif_in(dir.path(), "DSC00273.HIF", Some(&camera_exif()));
        // The camera writes both at once.
        set_modified(&hif, modified(&arw));
        let folder = dir.path().join("clipboard");
        let photos = [arw, hif.clone()];

        let shared: Vec<Shared> = jpegs_for(&photos, &folder)
            .into_iter()
            .map(Result::unwrap)
            .collect();

        // One JPEG, made of the HIF: its 320x212 main picture, where the ARW's own is 1616x1080.
        let jpeg = folder.join("DSC00273.JPG");
        let of_hif = Shared {
            jpeg: jpeg.clone(),
            made_of: MadeOf::Heif(hif),
        };
        assert_eq!(shared, [of_hif.clone(), of_hif.clone()]);
        assert_eq!(image::image_dimensions(&jpeg).unwrap(), (320, 212));
        assert_eq!(names(&folder), ["DSC00273.JPG"]);
        // Copied again, together, they get it again.
        let again: Vec<Shared> = jpegs_for(&photos, &folder)
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(again, [of_hif.clone(), of_hif]);
        assert_eq!(names(&folder), ["DSC00273.JPG"]);
    }

    #[test]
    fn an_arw_copied_alone_gives_the_jpeg_of_its_hif() {
        let dir = tempfile::tempdir().unwrap();
        let arw = arw_in(dir.path(), "DSC00273.ARW");
        // Named by another case, and written a moment after the ARW.
        let hif = hif_in(dir.path(), "dsc00273.hif", Some(&camera_exif()));
        set_modified(&hif, modified(&arw) + Duration::from_secs(1));
        let folder = dir.path().join("clipboard");

        let of_arw = jpeg_for(&arw, &folder).unwrap();

        let jpeg = folder.join("dsc00273.JPG");
        assert_eq!(
            of_arw,
            Shared {
                jpeg: jpeg.clone(),
                made_of: MadeOf::Heif(hif.clone())
            }
        );
        assert_eq!(image::image_dimensions(&jpeg).unwrap(), (320, 212));
        // It's the HIF's, with its time: the HIF copied apart gets it too, and so does the ARW
        // again.
        assert_eq!(modified(&jpeg), modified(&hif));
        assert_eq!(jpeg_for(&hif, &folder).unwrap().jpeg, jpeg);
        assert_eq!(jpeg_for(&arw, &folder).unwrap().jpeg, jpeg);
        assert_eq!(names(&folder).len(), 1);
    }

    #[test]
    fn an_arw_whose_hif_cannot_be_read_gives_the_cameras_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let arw = arw_in(dir.path(), "DSC00273.ARW");
        // The fixture as it is: its main picture's tiles were cut.
        let hif = dir.path().join("DSC00273.HIF");
        fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/a6700.hif"),
            &hif,
        )
        .unwrap();
        // Named as a HIF of the shot, but a JPEG by its first bytes: no HIF.
        let other = arw_in(dir.path(), "DSC00274.ARW");
        fs::write(
            dir.path().join("DSC00274.HIF"),
            jpeg(&RgbImage::from_pixel(8, 8, Rgb(RED))),
        )
        .unwrap();
        // Cut short before its first bytes: a HIF that can't be read, not none.
        let short = arw_in(dir.path(), "DSC00275.ARW");
        let empty = dir.path().join("DSC00275.HIF");
        fs::write(&empty, b"").unwrap();
        let folder = dir.path().join("clipboard");

        let shared = jpegs_for(&[arw, other, short], &folder);

        let first = shared[0].as_ref().unwrap();
        assert_eq!(first.jpeg, folder.join("DSC00273.JPG"));
        assert_eq!(image::image_dimensions(&first.jpeg).unwrap(), (1616, 1080));
        let MadeOf::CameraJpegInstead { heif, reason } = &first.made_of else {
            panic!("{:?}", first.made_of);
        };
        assert_eq!(heif, &hif);
        assert!(reason.contains("runs past the end of the file"), "{reason}");
        let second = shared[1].as_ref().unwrap();
        assert_eq!(second.made_of, MadeOf::CameraJpeg);
        let third = shared[2].as_ref().unwrap();
        let MadeOf::CameraJpegInstead { heif, reason } = &third.made_of else {
            panic!("{:?}", third.made_of);
        };
        assert_eq!(heif, &empty);
        assert!(reason.contains("not a JPEG, PNG, HEIF or ARW"), "{reason}");
        assert_eq!(
            names(&folder),
            ["DSC00273.JPG", "DSC00274.JPG", "DSC00275.JPG"]
        );
    }

    #[test]
    fn tells_a_jpeg_encoded_here_by_its_jfif_segment() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("clipboard");
        let of_arw = jpeg_for(&arw_in(dir.path(), "DSC00273.ARW"), &folder)
            .unwrap()
            .jpeg;
        let hif = hif_in(dir.path(), "DSC00274.HIF", Some(&camera_exif()));
        let of_hif = jpeg_for(&hif, &folder).unwrap().jpeg;
        let without_exif = jpeg_for(&hif_in(dir.path(), "DSC00275.HIF", None), &folder)
            .unwrap()
            .jpeg;
        let other = dir.path().join("other.JPG");
        fs::write(&other, b"\xff\xd8\xff\xe0\x00\x10JFXX\0").unwrap();

        assert_eq!(jfif_in(&of_arw), Some(false));
        assert_eq!(jfif_in(&of_hif), Some(true));
        assert_eq!(jfif_in(&without_exif), Some(true));
        assert_eq!(jfif_in(&other), Some(false));
        fs::write(&other, b"\xff\xd8\xff\xe1\x00\x01").unwrap();
        assert_eq!(jfif_in(&other), None, "a segment shorter than its length");
        fs::write(&other, b"not a JPEG").unwrap();
        assert_eq!(jfif_in(&other), Some(false));
        assert_eq!(jfif_in(&dir.path().join("missing.JPG")), None);
    }

    #[test]
    fn a_photo_that_fails_leaves_the_others_of_a_batch() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("clipboard");
        let notes = dir.path().join("notes.ARW");
        fs::write(&notes, b"not a photo").unwrap();
        let photo = dir.path().join("DSC00001.JPG");
        fs::write(&photo, jpeg(&RgbImage::from_pixel(8, 8, Rgb(RED)))).unwrap();
        let photos = [arw_in(dir.path(), "DSC00273.ARW"), notes, photo.clone()];

        let jpegs = jpegs_for(&photos, &folder);

        assert_eq!(jpegs[0].as_ref().unwrap().jpeg, folder.join("DSC00273.JPG"));
        let message = format!("{:#}", jpegs[1].as_ref().unwrap_err());
        assert!(
            message.starts_with("unable to make a JPEG of notes.ARW: "),
            "{message}"
        );
        assert_eq!(jpegs[2].as_ref().unwrap().jpeg, photo);
    }

    #[test]
    fn removes_the_files_older_than_the_age() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        fs::write(folder.join("new.JPG"), b"new").unwrap();
        fs::write(folder.join("old.JPG"), b"old").unwrap();
        written_ago(&folder.join("old.JPG"), 2 * DAY);
        // Folders stay, with what's in them.
        fs::create_dir(folder.join("folder")).unwrap();
        fs::write(folder.join("folder").join("old.JPG"), b"old").unwrap();
        written_ago(&folder.join("folder").join("old.JPG"), 2 * DAY);

        remove_old(folder, DAY).unwrap();

        assert_eq!(names(folder), ["folder", "new.JPG"]);
        assert_eq!(names(&folder.join("folder")), ["old.JPG"]);
        remove_old(&folder.join("missing"), DAY).unwrap();
    }

    /// The JPEG has the photo's modified time, two days back, but was made just now.
    #[cfg(windows)]
    #[test]
    fn keeps_a_jpeg_made_today_of_an_older_photo() {
        let dir = tempfile::tempdir().unwrap();
        let arw = arw_in(dir.path(), "DSC00273.ARW");
        written_ago(&arw, 2 * DAY);
        let folder = dir.path().join("clipboard");
        let jpeg = jpeg_for(&arw, &folder).unwrap().jpeg;
        assert_eq!(modified(&jpeg), modified(&arw));

        remove_old(&folder, DAY).unwrap();

        assert!(jpeg.is_file());
    }

    #[cfg(not(windows))]
    #[test]
    fn elsewhere_there_is_no_clipboard() {
        let cut = ClipboardFiles {
            paths: paths(),
            cut: true,
        };

        let error = put_files(&cut.paths, true, None).unwrap_err();

        assert_eq!(
            format!("{error:#}"),
            "unable to cut 2 files: the clipboard only works on Windows"
        );
        assert!(put_files(&cut.paths[..1], false, Some(&cut.paths[0])).is_err());
        assert!(files().is_err());
        assert!(clear_files(&cut).is_err());
        assert!(!has_files());
        assert_eq!(sequence_number(), 0);
        shutdown();
    }
}
