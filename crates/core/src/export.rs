//! Writes the camera-rendered JPEG embedded in an ARW to a file of its own.
//!
//! The JPEG is copied byte-for-byte, optionally with the ARW's standard EXIF fields added. It is
//! written to a temporary file in the destination folder and renamed into place, so a failed
//! export never leaves a partial file behind.

use std::fs::{self, FileTimes, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use crate::{arw, jpeg, metadata};

/// An ARW to read, and the path to write its embedded JPEG to.
#[derive(Debug)]
pub struct Job {
    pub source: PathBuf,
    pub output: PathBuf,
}

/// What an export wrote.
#[derive(Debug)]
pub struct Exported {
    pub width: u32,
    pub height: u32,
    /// Size of the written file in bytes.
    pub jpeg_bytes: usize,
    /// The ARW's TIFF directory that held the JPEG.
    pub ifd_index: usize,
    /// Problems reading the ARW's metadata that didn't stop the export.
    pub warnings: Vec<String>,
}

/// The result of an export that didn't fail.
#[derive(Debug)]
pub enum Outcome {
    Exported(Exported),
    /// The output already existed and `overwrite` was off.
    Skipped,
}

/// Writes the largest JPEG embedded in `job.source` to `job.output`.
///
/// With `preserve_metadata`, the ARW's standard EXIF fields (orientation, capture time, exposure,
/// lens, GPS and so on) are added to the JPEG; Sony MakerNotes are not. Without it, the output is
/// exactly the bytes stored in the ARW. The output gets the source's modified time. An existing
/// output is replaced only when `overwrite` is set.
pub fn export_embedded_jpeg(
    job: &Job,
    overwrite: bool,
    preserve_metadata: bool,
) -> Result<Outcome> {
    if job.output.exists() && !overwrite {
        return Ok(Outcome::Skipped);
    }

    let raw = fs::read(&job.source)
        .with_context(|| format!("unable to read {}", job.source.display()))?;
    let candidate = arw::find_camera_jpeg(&raw)?;
    let range = usize::try_from(candidate.range.start)?..usize::try_from(candidate.range.end)?;
    let camera_jpeg = raw
        .get(range)
        .ok_or_else(|| anyhow::anyhow!("embedded JPEG outside the file"))?
        .to_vec();

    let (output_bytes, warnings) = if preserve_metadata {
        let encoded = metadata::encode_standard_exif(raw, candidate.width, candidate.height)?;
        (
            jpeg::inject_exif(&camera_jpeg, &encoded.tiff)?,
            encoded.warnings,
        )
    } else {
        (camera_jpeg, Vec::new())
    };

    let parent = job
        .output
        .parent()
        .ok_or_else(|| anyhow::anyhow!("output path has no parent directory"))?;
    fs::create_dir_all(parent).with_context(|| format!("unable to create {}", parent.display()))?;
    if job.output.is_dir() {
        bail!("output path is a directory: {}", job.output.display());
    }

    let name = job
        .output
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("imangoe-output");
    let mut attempt = 0_u32;
    let (temporary_path, mut temporary) = loop {
        if attempt == 1000 {
            bail!("unable to allocate a temporary output name");
        }
        let path = parent.join(format!(
            ".{name}.imangoe-{}-{attempt}.tmp",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => break (path, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => attempt += 1,
            Err(error) => return Err(error).context("unable to create temporary output"),
        }
    };

    let write_result = (|| -> Result<()> {
        temporary.write_all(&output_bytes)?;
        temporary.flush()?;
        if let Ok(modified) = fs::metadata(&job.source).and_then(|metadata| metadata.modified()) {
            temporary.set_times(FileTimes::new().set_modified(modified))?;
        }
        temporary.sync_all()?;
        Ok(())
    })();
    drop(temporary);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temporary_path);
        return Err(error).context("unable to write temporary output");
    }

    if job.output.exists() {
        if !overwrite {
            let _ = fs::remove_file(&temporary_path);
            return Ok(Outcome::Skipped);
        }
        fs::remove_file(&job.output)
            .with_context(|| format!("unable to replace {}", job.output.display()))?;
    }
    if let Err(error) = fs::rename(&temporary_path, &job.output) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error).with_context(|| format!("unable to finalize {}", job.output.display()));
    }

    Ok(Outcome::Exported(Exported {
        width: candidate.width,
        height: candidate.height,
        jpeg_bytes: output_bytes.len(),
        ifd_index: candidate.ifd_index,
        warnings,
    }))
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File, FileTimes};
    use std::time::{Duration, SystemTime};

    use tempfile::TempDir;

    use super::*;
    use crate::arw::tests::{fake_arw, fake_jpeg};

    /// A temp folder holding a fake ARW with a thumbnail, an HD preview and a full-size JPEG.
    struct Fixture {
        dir: TempDir,
        job: Job,
        full_jpeg: Vec<u8>,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let full_jpeg = fake_jpeg(6192, 4128);
        let source = dir.path().join("DSC00001.ARW");
        let arw = fake_arw(&[&fake_jpeg(1616, 1080), &fake_jpeg(160, 120), &full_jpeg]);
        fs::write(&source, arw).unwrap();
        let job = Job {
            output: source.with_extension("jpg"),
            source,
        };
        Fixture {
            dir,
            job,
            full_jpeg,
        }
    }

    #[test]
    fn writes_the_full_size_jpeg_with_standard_exif() {
        let fixture = fixture();
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        File::options()
            .write(true)
            .open(&fixture.job.source)
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();

        let Outcome::Exported(exported) = export_embedded_jpeg(&fixture.job, false, true).unwrap()
        else {
            panic!("expected the JPEG to be exported");
        };

        assert_eq!((exported.width, exported.height), (6192, 4128));
        assert_eq!(exported.ifd_index, 2);
        let output = fs::read(&fixture.job.output).unwrap();
        assert_eq!(exported.jpeg_bytes, output.len());
        assert_eq!(&output[..4], &[0xff, 0xd8, 0xff, 0xe1]);
        assert_eq!(&output[6..12], b"Exif\0\0");
        assert!(output.ends_with(&fixture.full_jpeg[2..]));
        let output_modified = fs::metadata(&fixture.job.output)
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(output_modified, modified);
        // Only the source and the output remain: the temporary file was renamed into place.
        assert_eq!(fs::read_dir(fixture.dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn writes_the_exact_embedded_bytes_without_metadata() {
        let fixture = fixture();

        export_embedded_jpeg(&fixture.job, false, false).unwrap();

        assert_eq!(fs::read(&fixture.job.output).unwrap(), fixture.full_jpeg);
    }

    #[test]
    fn replaces_an_existing_output_only_when_asked() {
        let fixture = fixture();
        fs::write(&fixture.job.output, b"existing").unwrap();

        let skipped = export_embedded_jpeg(&fixture.job, false, false).unwrap();
        assert!(matches!(skipped, Outcome::Skipped));
        assert_eq!(fs::read(&fixture.job.output).unwrap(), b"existing");

        let replaced = export_embedded_jpeg(&fixture.job, true, false).unwrap();
        assert!(matches!(replaced, Outcome::Exported(_)));
        assert_eq!(fs::read(&fixture.job.output).unwrap(), fixture.full_jpeg);
    }
}
