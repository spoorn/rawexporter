mod arw;
mod jpeg;
mod metadata;

use std::collections::{HashMap, HashSet};
use std::fs::{self, FileTimes, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;
use walkdir::WalkDir;

#[derive(Parser, Debug)]
#[command(
    version,
    about = "Extract camera-rendered JPEGs embedded in Sony ARW files",
    long_about = "Extracts the largest camera-rendered JPEG embedded in each Sony ARW file. \
                  No RAW development or JPEG recompression is performed."
)]
struct Cli {
    /// ARW files or folders to scan recursively
    #[arg(required = true, value_name = "INPUT")]
    inputs: Vec<PathBuf>,

    /// Write exports under this directory instead of beside each ARW
    #[arg(short, long, value_name = "DIR")]
    output_dir: Option<PathBuf>,

    /// Replace existing JPEG files
    #[arg(long)]
    overwrite: bool,

    /// Extract only the embedded JPEG bytes without adding EXIF metadata
    #[arg(long)]
    no_metadata: bool,
}

#[derive(Debug)]
struct Job {
    source: PathBuf,
    output: PathBuf,
}

#[derive(Debug)]
struct Exported {
    width: u32,
    height: u32,
    jpeg_bytes: usize,
    ifd_index: usize,
    warnings: Vec<String>,
}

enum Outcome {
    Exported(Exported),
    Skipped,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut jobs = Vec::new();
    let mut discovery_errors = Vec::new();
    let mut seen_sources = HashSet::new();

    for input in &cli.inputs {
        if input.is_file() {
            if !is_arw(input) {
                discovery_errors.push(format!("{} is not an ARW file", input.display()));
                continue;
            }
            add_job(
                input,
                input.file_name().map(PathBuf::from),
                cli.output_dir.as_deref(),
                &mut jobs,
                &mut seen_sources,
                &mut discovery_errors,
            );
        } else if input.is_dir() {
            for entry in WalkDir::new(input).follow_links(false) {
                match entry {
                    Ok(entry) if entry.file_type().is_file() && is_arw(entry.path()) => {
                        let relative = entry.path().strip_prefix(input).ok().map(PathBuf::from);
                        add_job(
                            entry.path(),
                            relative,
                            cli.output_dir.as_deref(),
                            &mut jobs,
                            &mut seen_sources,
                            &mut discovery_errors,
                        );
                    }
                    Ok(_) => {}
                    Err(error) => discovery_errors.push(error.to_string()),
                }
            }
        } else {
            discovery_errors.push(format!("{} does not exist", input.display()));
        }
    }

    jobs.sort_by(|left, right| left.source.cmp(&right.source));
    let mut outputs = HashMap::<PathBuf, PathBuf>::new();
    jobs.retain(|job| {
        if let Some(existing) = outputs.insert(job.output.clone(), job.source.clone()) {
            discovery_errors.push(format!(
                "{} and {} map to the same output {}",
                existing.display(),
                job.source.display(),
                job.output.display()
            ));
            false
        } else {
            true
        }
    });

    for error in &discovery_errors {
        eprintln!("error: {error}");
    }
    if jobs.is_empty() {
        if discovery_errors.is_empty() {
            eprintln!("error: no ARW files found");
        }
        return ExitCode::FAILURE;
    }

    let mut exported = 0usize;
    let mut skipped = 0usize;
    let mut failed = discovery_errors.len();
    for job in jobs {
        match export(&job, cli.overwrite, !cli.no_metadata) {
            Ok(Outcome::Exported(result)) => {
                exported += 1;
                let jpeg_size = if result.jpeg_bytes >= 1024 * 1024 {
                    format!("{:.1} MiB", result.jpeg_bytes as f64 / (1024.0 * 1024.0))
                } else if result.jpeg_bytes >= 1024 {
                    format!("{:.1} KiB", result.jpeg_bytes as f64 / 1024.0)
                } else {
                    format!("{} B", result.jpeg_bytes)
                };
                println!(
                    "exported {} -> {} ({}x{}, {}, IFD{})",
                    job.source.display(),
                    job.output.display(),
                    result.width,
                    result.height,
                    jpeg_size,
                    result.ifd_index
                );
                for warning in result.warnings {
                    eprintln!("warning: {}: {warning}", job.source.display());
                }
            }
            Ok(Outcome::Skipped) => {
                skipped += 1;
                println!("skipped {} (output exists)", job.output.display());
            }
            Err(error) => {
                failed += 1;
                eprintln!("error: {}: {error:#}", job.source.display());
            }
        }
    }

    println!("summary: {exported} exported, {skipped} skipped, {failed} failed");
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn export(job: &Job, overwrite: bool, preserve_metadata: bool) -> Result<Outcome> {
    if job.output.exists() && !overwrite {
        return Ok(Outcome::Skipped);
    }

    let raw = fs::read(&job.source)
        .with_context(|| format!("unable to read {}", job.source.display()))?;
    let candidate = arw::find_camera_jpeg(&raw)?;
    let camera_jpeg = raw[candidate.range.clone()].to_vec();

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
        .unwrap_or("rawexporter-output");
    let mut attempt = 0_u32;
    let (temporary_path, mut temporary) = loop {
        if attempt == 1000 {
            bail!("unable to allocate a temporary output name");
        }
        let path = parent.join(format!(
            ".{name}.rawexporter-{}-{attempt}.tmp",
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

fn add_job(
    source: &Path,
    relative: Option<PathBuf>,
    output_dir: Option<&Path>,
    jobs: &mut Vec<Job>,
    seen_sources: &mut HashSet<PathBuf>,
    errors: &mut Vec<String>,
) {
    let source_key = fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    if !seen_sources.insert(source_key) {
        return;
    }
    let mut output = if let Some(output_dir) = output_dir {
        let Some(relative) = relative else {
            errors.push(format!(
                "unable to determine output name for {}",
                source.display()
            ));
            return;
        };
        output_dir.join(relative)
    } else {
        source.to_path_buf()
    };
    output.set_extension("jpg");
    jobs.push(Job {
        source: source.to_path_buf(),
        output,
    });
}

fn is_arw(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("arw"))
}
