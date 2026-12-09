//! Compares imangoe's content-aware fill with the MI-GAN and LaMa inpainting models, run by ONNX
//! Runtime, on holes in the photos in `samples/`, and tries each model in tract and rten, the
//! runtimes written in Rust alone: step 10 of the plan for the retouch tools. See the README.

mod engines;
mod holes;
mod page;
mod runtimes;
mod trial;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs};

use anyhow::{Context, Result, anyhow, bail};
use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};
use imangoe_core::retouch::fill::{Mask, Rect};
use imangoe_core::thumbnail::{FullPixels, full_picture};

use crate::engines::{Models, Took, built_in, rgb_of};
use crate::holes::{draw_mask, holes_of, stem_of};
use crate::page::{Shown, crop_around, detail_of, keep, seconds, tinted};

const USAGE: &str = "\
fill-compare compare [PHOTO]... [--hole NAME]... [--out FOLDER]
    Fills holes in the photos in samples/ (or those named) with the built-in fill, MI-GAN and
    LaMa, and keeps the pictures and a page of them in FOLDER, or a temp folder.
fill-compare runtimes [--out FOLDER]
    Runs each model in ONNX Runtime, tract and rten, and says how each went.
fill-compare draw-mask PHOTO NAME X,Y,RX,RY...
    Draws a mask of ellipses, by their middles and radii in the photo's pixels, as
    samples/masks/<photo>-NAME.png.
fill-compare overview PHOTO OUT.png
    Saves the photo a quarter as large, with a line every 250 pixels, to find places in it.
fill-compare region PHOTO X Y WIDTH HEIGHT OUT.png
    Saves a part of the photo at 100%, with a line every 50 pixels.
fill-compare trial [--out FOLDER]
    Runs LaMa in rten as the app will: fp16 against fp32, the same output every time and on any
    number of threads, a square the photo's edges cut, and variants for Fill again.
fill-compare trial-edges [--out FOLDER]
    Fills the holes in the sample photo shrunk to a tenth, its squares cut by its edges, with
    each square stretched to LaMa's and padded by reflection.
fill-compare trial-threads N...
    Times LaMa's fp16 file in rten on its example on each number of threads given.
fill-compare trial-memory MODEL [--prepack]
    Loads the model named in models/ in rten, runs it once and lets it go, saying the memory.";

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    match args.split_first() {
        Some((command, rest)) if command == "compare" => compare(&repo, rest),
        Some((command, rest)) if command == "runtimes" => runtimes::run(&repo, &out_folder(rest)?),
        Some((command, rest)) if command == "draw-mask" => draw(&repo, rest),
        Some((command, rest)) if command == "overview" => overview(&repo, rest),
        Some((command, rest)) if command == "region" => region(&repo, rest),
        Some((command, rest)) if command == "trial" => trial::run(&repo, &out_folder(rest)?),
        Some((command, rest)) if command == "trial-memory" => trial::memory(&repo, rest),
        Some((command, rest)) if command == "trial-threads" => trial::threads(&repo, rest),
        Some((command, rest)) if command == "trial-edges" => {
            trial::edges(&repo, &out_folder(rest)?)
        }
        _ => {
            eprintln!("{USAGE}");
            bail!("no command given");
        }
    }
}

/// The folder `--out` names in `args`, or a new one in the temp folder.
fn out_folder(args: &[String]) -> Result<PathBuf> {
    let named = args
        .iter()
        .position(|arg| arg == "--out")
        .and_then(|at| args.get(at + 1))
        .map(PathBuf::from);
    let folder = match named {
        Some(folder) => folder,
        None => {
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            env::temp_dir().join(format!("imangoe-fill-compare-{stamp}"))
        }
    };
    fs::create_dir_all(&folder).with_context(|| format!("unable to make {}", folder.display()))?;
    Ok(folder)
}

/// The photo `name` in `samples/`, or each photo there, by name, without any named.
fn photos(repo: &Path, names: &[String]) -> Result<Vec<PathBuf>> {
    let folder = repo.join("samples");
    if !names.is_empty() {
        return Ok(names.iter().map(|name| folder.join(name)).collect());
    }
    let mut photos: Vec<PathBuf> = fs::read_dir(&folder)
        .with_context(|| format!("unable to read {}", folder.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension().is_some_and(|extension| {
                let extension = extension.to_string_lossy().to_lowercase();
                ["arw", "hif", "heif", "heic", "jpg", "jpeg", "png"].contains(&extension.as_str())
            })
        })
        .collect();
    photos.sort();
    Ok(photos)
}

/// `compare`: as [`USAGE`] says.
fn compare(repo: &Path, args: &[String]) -> Result<()> {
    let (mut names, mut wanted) = (Vec::new(), Vec::new());
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--hole" => wanted.extend(rest.next().cloned()),
            "--out" => {
                rest.next();
            }
            _ => names.push(arg.clone()),
        }
    }
    let folder = out_folder(args)?;
    let env = ort::init()
        .with_name("fill-compare")
        .with_telemetry(false)
        .build()
        .map_err(|error| anyhow!("{error}"))?;
    let threads = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    let (mut models, loaded) = Models::load(&env, &repo.join("models"), threads)?;
    println!(
        "Loaded MI-GAN in {:.2} s and LaMa in {:.2} s, each on {threads} threads",
        loaded.migan.as_secs_f64(),
        loaded.lama.as_secs_f64()
    );
    warm_up(&mut models)?;
    let mut shown = Vec::new();
    let mut table =
        String::from("| Photo | Hole | Built-in | MI-GAN | LaMa |\n|---|---|---|---|---|\n");
    for photo in photos(repo, &names)? {
        let picture = full_picture(&photo)?.pixels;
        let size = picture.dimensions();
        let rgb = rgb_of(&picture);
        let name = photo
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        for hole in holes_of(&photo, size)? {
            if !wanted.is_empty() && !wanted.contains(&hole.name) {
                continue;
            }
            let (built, built_took) = built_in(&picture, &hole.mask)?;
            let (migan, migan_took) = models.migan(&rgb, &hole.mask)?;
            let (lama, lama_took) = models.lama(&picture, &hole.mask)?;
            let crop = crop_around(hole.mask.bounds, size);
            let detail = detail_of(&hole.mask, crop);
            let before = tinted(&rgb, &hole.mask, crop);
            let prefix = format!("{}-{}", stem_of(&photo), hole.name);
            let (overviews, details) = keep(
                &folder,
                &prefix,
                &[&before, &built, &migan, &lama],
                crop,
                detail,
            )?;
            let took = [None, Some(built_took), Some(migan_took), Some(lama_took)];
            println!(
                "{name} {}: built-in {}, MI-GAN {} ({}), LaMa {} ({})",
                hole.name,
                seconds(&built_took),
                seconds(&migan_took),
                model_part(&migan_took),
                seconds(&lama_took),
                model_part(&lama_took),
            );
            table.push_str(&format!(
                "| {name} | {} | {} | {} | {} |\n",
                hole.name,
                seconds(&built_took),
                seconds(&migan_took),
                seconds(&lama_took)
            ));
            shown.push(Shown {
                photo: name.clone(),
                hole: hole.name.clone(),
                bounds: hole.mask.bounds,
                pixels: hole.pixels(),
                overviews,
                details,
                took: took.to_vec(),
            });
        }
    }
    fs::write(folder.join("times.md"), &table)?;
    let page = page::write(&folder, &shown)?;
    println!(
        "The pictures are in {}, the page {}",
        folder.display(),
        page.display()
    );
    Ok(())
}

/// How much of `took` its model took, and in how many pieces.
fn model_part(took: &Took) -> String {
    let pieces = if took.pieces > 1 {
        format!(", {} pieces", took.pieces)
    } else {
        String::new()
    };
    format!("model {:.2} s{pieces}", took.model.as_secs_f64())
}

/// Runs each model once on a small square with a small hole, so the first hole's times don't
/// count ONNX Runtime and rten getting ready.
fn warm_up(models: &mut Models) -> Result<()> {
    let photo = RgbImage::from_pixel(640, 640, Rgb([120, 130, 140]));
    let picture = FullPixels::Rgba8(image::DynamicImage::ImageRgb8(photo.clone()).to_rgba8());
    let side = 32;
    let hole = Mask {
        bounds: Rect {
            left: 300,
            top: 300,
            width: side,
            height: side,
        },
        inside: vec![true; (side * side) as usize],
    };
    models.migan(&photo, &hole)?;
    models.lama(&picture, &hole)?;
    Ok(())
}

/// `draw-mask`: as [`USAGE`] says.
fn draw(repo: &Path, args: &[String]) -> Result<()> {
    let [photo, name, ellipses @ ..] = args else {
        bail!("draw-mask PHOTO NAME X,Y,RX,RY...");
    };
    let path = repo.join("samples").join(photo);
    let ellipses = ellipses
        .iter()
        .map(|ellipse| {
            let numbers: Vec<f64> = ellipse
                .split(',')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .with_context(|| format!("{ellipse} isn't X,Y,RX,RY"))?;
            <[f64; 4]>::try_from(numbers).map_err(|_| anyhow!("{ellipse} isn't X,Y,RX,RY"))
        })
        .collect::<Result<Vec<_>>>()?;
    let size = full_picture(&path)?.pixels.dimensions();
    let file = draw_mask(&path, size, name, &ellipses)?;
    println!("{}", file.display());
    Ok(())
}

/// `overview`: as [`USAGE`] says.
fn overview(repo: &Path, args: &[String]) -> Result<()> {
    let [photo, out] = args else {
        bail!("overview PHOTO OUT.png");
    };
    let rgb = rgb_of(&full_picture(&repo.join("samples").join(photo))?.pixels);
    let (width, height) = (rgb.width() / 4, rgb.height() / 4);
    let mut small = imageops::resize(&rgb, width, height, FilterType::Triangle);
    for (x, y, pixel) in small.enumerate_pixels_mut() {
        let (at_x, at_y) = (x * 4, y * 4);
        let line = |at: u32, every: u32| at % every < 4;
        if line(at_x, 1000) || line(at_y, 1000) {
            *pixel = Rgb([255, 0, 0]);
        } else if line(at_x, 250) || line(at_y, 250) {
            *pixel = Rgb([255, 255, 0]);
        }
    }
    small.save(out)?;
    Ok(())
}

/// `region`: as [`USAGE`] says.
fn region(repo: &Path, args: &[String]) -> Result<()> {
    let [photo, x, y, width, height, out] = args else {
        bail!("region PHOTO X Y WIDTH HEIGHT OUT.png");
    };
    let [x, y, width, height]: [u32; 4] =
        [x, y, width, height].map(|number| number.parse().unwrap_or(0));
    let rgb = rgb_of(&full_picture(&repo.join("samples").join(photo))?.pixels);
    let mut part = imageops::crop_imm(&rgb, x, y, width, height).to_image();
    for (at_x, at_y, pixel) in part.enumerate_pixels_mut() {
        if (x + at_x) % 50 == 0 || (y + at_y) % 50 == 0 {
            *pixel = Rgb([255, 255, 0]);
        }
    }
    part.save(out)?;
    Ok(())
}
