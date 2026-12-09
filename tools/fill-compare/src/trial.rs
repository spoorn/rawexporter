//! Step 11 of the plan for the retouch tools: LaMa run by rten, as the app will run it, before the
//! app runs it. Its fp16 file against its fp32 one, on LaMa's example and on the sample holes; the
//! same output every time and on any number of threads; a square the photo's edges cut, stretched
//! or padded; and variants of the square for Fill again. `trial-memory` measures one model's
//! memory in a process of its own, as each process keeps the most it ever had.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use image::RgbImage;
use image::imageops::{self, FilterType};
use imangoe_core::retouch::fill::{Mask, Rect};
use imangoe_core::thumbnail::full_picture;

use crate::engines::{LamaOptions, RtenLama, SIDE, lama_with, rgb_of};
use crate::holes::{has, holes_of, stem_of};
use crate::page::{Stacked, crop_around, detail_of, keep_stacks, tinted, write_stacked};

/// How many times a run is timed, after one to get ready: the median counts.
const RUNS: usize = 3;

/// `trial`: as the module says, writing `trial.md` and `trial.html` in `folder`.
pub fn run(repo: &Path, folder: &Path) -> Result<()> {
    let models = repo.join("models");
    let mut report = String::from("# LaMa in rten\n\n");
    let (fp32, fp32_load) = RtenLama::load(&models.join("lama_fp32.onnx"), false)?;
    let (mut fp16, fp16_load) = RtenLama::load(&models.join("lama_fp16.onnx"), false)?;
    let (prepacked, prepacked_load) = RtenLama::load(&models.join("lama_fp16.onnx"), true)?;
    let (image, mask, card) = example(&models)?;
    let (fp32_out, fp32_run) = timed(&fp32, &image, &mask)?;
    let (fp16_out, fp16_run) = timed(&fp16, &image, &mask)?;
    let (prepacked_out, prepacked_run) = timed(&prepacked, &image, &mask)?;
    let holes: Vec<bool> = mask.iter().map(|&hole| hole > 0.5).collect();
    let _ = writeln!(
        report,
        "## LaMa's example, at {SIDE} by {SIDE}\n\n| Model | Loads in | Runs in | Against fp32 | In the \
         hole | Against the card |\n|---|---|---|---|---|---|"
    );
    for (name, load, run, output) in [
        ("fp32", fp32_load, fp32_run, &fp32_out),
        ("fp16", fp16_load, fp16_run, &fp16_out),
        (
            "fp16, prepacked",
            prepacked_load,
            prepacked_run,
            &prepacked_out,
        ),
    ] {
        let _ = writeln!(
            report,
            "| {name} | {:.2} s | {:.2} s | {} | {} | {:.1} dB |",
            load.as_secs_f64(),
            run.as_secs_f64(),
            decibels(psnr(output, &fp32_out, None)),
            decibels(psnr(output, &fp32_out, Some(&holes))),
            psnr(output, &planar_of(&card), None),
        );
    }
    drop(prepacked);
    println!("{report}");

    // The same bytes every time, and on any number of threads.
    let _ = writeln!(
        report,
        "\n## fp16, again and on other numbers of threads\n\n| Threads | Runs in | The same as \
         the first |\n|---|---|---|"
    );
    let again = fp16.run(image.clone(), mask.clone())?;
    let _ = writeln!(
        report,
        "| rten's own (one a physical core: {}) | {:.2} s | {} |",
        num_cpus::get_physical(),
        fp16_run.as_secs_f64(),
        same(&again, &fp16_out)
    );
    for threads in [2, 7, 14, 28] {
        fp16.on_threads(Some(threads));
        let (output, run) = timed(&fp16, &image, &mask)?;
        let _ = writeln!(
            report,
            "| {threads} | {:.2} s | {} |",
            run.as_secs_f64(),
            same(&output, &fp16_out)
        );
        println!("{threads} threads: {:.2} s", run.as_secs_f64());
    }
    fp16.on_threads(None);

    // The sample holes, fp32 and fp16, then the variants Fill again could pick.
    let padded = LamaOptions {
        pad_edges: true,
        ..LamaOptions::default()
    };
    let variants = [
        (
            "Mirrored",
            LamaOptions {
                mirror: true,
                ..padded
            },
        ),
        (
            "Square 1.5×",
            LamaOptions {
                scale: 1.5,
                ..padded
            },
        ),
        (
            "Both",
            LamaOptions {
                mirror: true,
                scale: 1.5,
                ..padded
            },
        ),
    ];
    let photo = repo.join("samples").join("DSC00273.ARW");
    let picture = full_picture(&photo)?.pixels;
    let size = picture.dimensions();
    let rgb = rgb_of(&picture);
    let _ = writeln!(
        report,
        "\n## The sample holes in {}\n\nfp16 against fp32 inside the hole, and how far each \
         variant is from the fill as it is inside the hole, in levels of 255 on average.\n\n| Hole \
         | fp32 | fp16 | fp16 against fp32 | Mirrored | Square 1.5× | Both |\n|---|---|---|---|---|\
         ---|---|",
        stem_of(&photo)
    );
    let mut entries = Vec::new();
    for hole in holes_of(&photo, size)? {
        let mask = &hole.mask;
        let (with_fp32, fp32_took) = lama_with(
            &mut |image, mask| fp32.run(image, mask),
            &rgb,
            mask,
            &padded,
        )?;
        let (with_fp16, fp16_took) = lama_with(
            &mut |image, mask| fp16.run(image, mask),
            &rgb,
            mask,
            &padded,
        )?;
        let against = psnr_inside(&with_fp16, &with_fp32, mask);
        let mut row = format!(
            "| {} | {:.2} s | {:.2} s | {} |",
            hole.name,
            fp32_took.total.as_secs_f64(),
            fp16_took.total.as_secs_f64(),
            decibels(against)
        );
        let crop = crop_around(mask.bounds, size);
        let detail = detail_of(mask, crop);
        let before = tinted(&rgb, mask, crop);
        let mut labels = vec!["Hole".to_owned(), "fp32".to_owned(), "fp16".to_owned()];
        let mut made = vec![with_fp32, with_fp16];
        // The wire, in eleven pieces, would take a minute a variant.
        if hole.name != "wire" {
            for (label, options) in &variants {
                let (variant, _) = lama_with(
                    &mut |image, mask| fp16.run(image, mask),
                    &rgb,
                    mask,
                    options,
                )?;
                let _ = write!(row, " {:.1} |", mean_inside(&variant, &made[1], mask));
                labels.push((*label).to_owned());
                made.push(variant);
            }
        } else {
            row.push_str(" | | |");
        }
        println!("{row}");
        let _ = writeln!(report, "{row}");
        let mut pictures = vec![&before];
        pictures.extend(made.iter());
        let prefix = format!("trial-{}", hole.name);
        let stacks = keep_stacks(folder, &prefix, &pictures, crop, detail)?;
        entries.push(Stacked {
            name: title(&hole.name),
            caption: format!(
                "{} by {} pixels, {} in the hole",
                mask.bounds.width,
                mask.bounds.height,
                hole.pixels()
            ),
            labels,
            stacks,
        });
    }

    // A square the photo's edges cut: a strip across the photo a quarter as large, and a hole
    // nearly as tall as it, whose square is far taller.
    let quarter = imageops::resize(&rgb, size.0 / 4, size.1 / 4, FilterType::Triangle);
    let small = imageops::crop_imm(&quarter, 0, 380, quarter.width(), 520).to_image();
    let small_size = small.dimensions();
    let tall = ellipse_of(small_size, (0.45, 0.5), (80.0, 220.0));
    let stretched = LamaOptions::default();
    let (cut, _) = lama_with(
        &mut |image, mask| fp16.run(image, mask),
        &small,
        &tall,
        &stretched,
    )?;
    let (kept, _) = lama_with(
        &mut |image, mask| fp16.run(image, mask),
        &small,
        &tall,
        &padded,
    )?;
    let crop = crop_around(tall.bounds, small_size);
    let detail = detail_of(&tall, crop);
    let before = tinted(&small, &tall, crop);
    let stacks = keep_stacks(folder, "trial-edges", &[&before, &cut, &kept], crop, detail)?;
    let _ = writeln!(
        report,
        "\n## A square the photo's edges cut\n\nA strip across the photo a quarter as large, {} \
         by {}, with a hole {} by {}: its square, {} pixels, is taller than the strip. Stretched \
         and padded differ by {:.1} levels on average inside the hole.",
        small_size.0,
        small_size.1,
        tall.bounds.width,
        tall.bounds.height,
        (tall.bounds.height + 256).max(SIDE),
        mean_inside(&cut, &kept, &tall)
    );
    entries.push(Stacked {
        name: "Edges".to_owned(),
        caption: format!(
            "a strip of the photo a quarter as large, a hole {} by {} whose square is taller than \
             it",
            tall.bounds.width, tall.bounds.height
        ),
        labels: vec![
            "Hole".to_owned(),
            "Stretched".to_owned(),
            "Padded".to_owned(),
        ],
        stacks,
    });

    let path = folder.join("trial.md");
    fs::write(&path, &report)?;
    let page = write_stacked(folder, "trial.html", &entries)?;
    println!("{report}\nIn {} and {}", path.display(), page.display());
    Ok(())
}

/// `trial-edges`: the holes in the sample photo shrunk to a tenth, 619 by 412, which is less than
/// LaMa's square high, so every square is cut by its edges: each filled with the square stretched
/// to LaMa's, and padded by reflection. Writes `trial-edges.md` and `trial-edges.html` in
/// `folder`.
pub fn edges(repo: &Path, folder: &Path) -> Result<()> {
    let models = repo.join("models");
    let (lama, _) = RtenLama::load(&models.join("lama_fp16.onnx"), false)?;
    let photo = repo.join("samples").join("DSC00273.ARW");
    let picture = full_picture(&photo)?.pixels;
    let rgb = rgb_of(&picture);
    let size = (rgb.width() / 10, rgb.height() / 10);
    let small = imageops::resize(&rgb, size.0, size.1, FilterType::Triangle);
    let stretched = LamaOptions::default();
    let padded = LamaOptions {
        pad_edges: true,
        ..LamaOptions::default()
    };
    let mut report = format!(
        "# A square the photo's edges cut\n\n{} shrunk to {} by {}, less than LaMa's square \
         high: how far the fill padded is from the fill stretched inside the hole, in levels of 255 \
         on average.\n\n| Hole | Size | Apart |\n|---|---|---|\n",
        stem_of(&photo),
        size.0,
        size.1
    );
    let mut entries = Vec::new();
    for hole in holes_of(&photo, size)? {
        let mask = &hole.mask;
        let (cut, _) = lama_with(
            &mut |image, mask| lama.run(image, mask),
            &small,
            mask,
            &stretched,
        )?;
        let (kept, _) = lama_with(
            &mut |image, mask| lama.run(image, mask),
            &small,
            mask,
            &padded,
        )?;
        let apart = mean_inside(&cut, &kept, mask);
        let _ = writeln!(
            report,
            "| {} | {} by {} | {apart:.1} |",
            hole.name, mask.bounds.width, mask.bounds.height
        );
        let crop = crop_around(mask.bounds, size);
        let detail = detail_of(mask, crop);
        let before = tinted(&small, mask, crop);
        let prefix = format!("trial-edges-{}", hole.name);
        let stacks = keep_stacks(folder, &prefix, &[&before, &cut, &kept], crop, detail)?;
        entries.push(Stacked {
            name: title(&hole.name),
            caption: format!(
                "{} by {} pixels of a photo {} by {}",
                mask.bounds.width, mask.bounds.height, size.0, size.1
            ),
            labels: vec![
                "Hole".to_owned(),
                "Stretched".to_owned(),
                "Padded".to_owned(),
            ],
            stacks,
        });
    }
    let path = folder.join("trial-edges.md");
    fs::write(&path, &report)?;
    let page = write_stacked(folder, "trial-edges.html", &entries)?;
    println!("{report}\nIn {} and {}", path.display(), page.display());
    Ok(())
}

/// `trial-threads N...`: how long LaMa's fp16 file takes on its example on each number of threads
/// given, the median of [`RUNS`] after one to get ready, and whether it gives the same bytes.
pub fn threads(repo: &Path, args: &[String]) -> Result<()> {
    let counts: Vec<usize> = args
        .iter()
        .map(|arg| {
            arg.parse()
                .with_context(|| format!("{arg} isn't a number of threads"))
        })
        .collect::<Result<_>>()?;
    if counts.is_empty() {
        bail!("trial-threads N...");
    }
    let models = repo.join("models");
    let (mut lama, _) = RtenLama::load(&models.join("lama_fp16.onnx"), false)?;
    let (image, mask, _) = example(&models)?;
    let (first, run) = timed(&lama, &image, &mask)?;
    println!(
        "rten's own ({}): {:.2} s",
        num_cpus::get_physical(),
        run.as_secs_f64()
    );
    for threads in counts {
        lama.on_threads(Some(threads));
        let (output, run) = timed(&lama, &image, &mask)?;
        println!(
            "{threads}: {:.2} s, {}",
            run.as_secs_f64(),
            same(&output, &first)
        );
    }
    Ok(())
}

/// `trial-memory MODEL [--prepack]`: loads the model named in `models/`, runs it once on LaMa's
/// example, and lets go of it, saying how much memory the process had at each point and the most
/// it had, from Linux's `/proc/self/status`.
pub fn memory(repo: &Path, args: &[String]) -> Result<()> {
    let Some(name) = args.first() else {
        bail!("trial-memory MODEL [--prepack]");
    };
    let prepack = args.iter().any(|arg| arg == "--prepack");
    let models = repo.join("models");
    let (image, mask, _) = example(&models)?;
    let start = status("VmRSS")?;
    let (lama, _) = RtenLama::load(&models.join(name), prepack)?;
    let loaded = (status("VmRSS")?, status("VmHWM")?);
    lama.run(image, mask)?;
    let ran = (status("VmRSS")?, status("VmHWM")?);
    drop(lama);
    let gone = status("VmRSS")?;
    let megabytes = |kilobytes: u64| kilobytes as f64 / 1024.0;
    println!(
        "{name}{}: {:.0} MB at the start; loaded {:.0} MB (most {:.0}); after a run {:.0} MB (most \
         {:.0}); let go of {:.0} MB",
        if prepack { ", prepacked" } else { "" },
        megabytes(start),
        megabytes(loaded.0),
        megabytes(loaded.1),
        megabytes(ran.0),
        megabytes(ran.1),
        megabytes(gone),
    );
    Ok(())
}

/// The line `key` of `/proc/self/status`, in kilobytes.
fn status(key: &str) -> Result<u64> {
    let text = fs::read_to_string("/proc/self/status")?;
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|value| value.trim().trim_end_matches(" kB").trim().parse().ok())
        .with_context(|| format!("no {key} in /proc/self/status"))
}

/// LaMa's example from its card, as the card made it: its image from 0 to 1 and its mask, at
/// [`SIDE`], the hole wherever the mask has any of it, and the card's output.
fn example(models: &Path) -> Result<(Vec<f32>, Vec<f32>, RgbImage)> {
    let folder = models.join("lama-example");
    let image = image::open(folder.join("image.jpg"))
        .context("unable to read LaMa's example")?
        .to_rgb8();
    let image = imageops::resize(&image, SIDE, SIDE, FilterType::CatmullRom);
    let mask = image::open(folder.join("mask.png"))?.to_luma8();
    let mask = imageops::resize(&mask, SIDE, SIDE, FilterType::CatmullRom);
    let card = image::open(folder.join("output_onnx_fp32.png"))?.to_rgb8();
    let plane = (SIDE * SIDE) as usize;
    let mut floats = vec![0.0_f32; 3 * plane];
    let mut holes = vec![0.0_f32; plane];
    for (at, (pixel, hole)) in image.pixels().zip(mask.pixels()).enumerate() {
        if hole.0[0] > 0 {
            holes[at] = 1.0;
            continue;
        }
        for (channel, &sample) in pixel.0.iter().enumerate() {
            floats[channel * plane + at] = f32::from(sample) / 255.0;
        }
    }
    Ok((floats, holes, card))
}

/// What `lama` gives for `image` and `mask`, and how long it takes: once to get ready, then the
/// median of [`RUNS`].
fn timed(lama: &RtenLama, image: &[f32], mask: &[f32]) -> Result<(Vec<f32>, Duration)> {
    let output = lama.run(image.to_vec(), mask.to_vec())?;
    let mut times = Vec::new();
    for _ in 0..RUNS {
        let started = Instant::now();
        lama.run(image.to_vec(), mask.to_vec())?;
        times.push(started.elapsed());
    }
    times.sort();
    Ok((output, times[RUNS / 2]))
}

/// Whether two outputs are the same bytes, or else how far apart they are.
fn same(a: &[f32], b: &[f32]) -> String {
    if a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits()) {
        "the same bytes".to_owned()
    } else {
        format!("no: {}", decibels(psnr(a, b, None)))
    }
}

/// The PSNR between two outputs of LaMa's, from 0 to 255, its colors one after the other, over
/// the pixels `within` says, or all.
fn psnr(a: &[f32], b: &[f32], within: Option<&[bool]>) -> f64 {
    let plane = (SIDE * SIDE) as usize;
    let (mut squares, mut count) = (0.0_f64, 0_usize);
    for (at, (a, b)) in a.iter().zip(b).enumerate() {
        if within.is_some_and(|within| !within[at % plane]) {
            continue;
        }
        let difference = f64::from(a.clamp(0.0, 255.0) - b.clamp(0.0, 255.0));
        squares += difference * difference;
        count += 1;
    }
    10.0 * (255.0 * 255.0 / (squares / count.max(1) as f64).max(1e-12)).log10()
}

/// A PSNR as a table says it: identical past 100 dB.
fn decibels(psnr: f64) -> String {
    if psnr >= 100.0 {
        "identical".to_owned()
    } else {
        format!("{psnr:.1} dB")
    }
}

/// A picture, its colors one after the other, as LaMa's outputs are.
fn planar_of(picture: &RgbImage) -> Vec<f32> {
    let plane = (picture.width() * picture.height()) as usize;
    let mut levels = vec![0.0_f32; 3 * plane];
    for (at, pixel) in picture.pixels().enumerate() {
        for (channel, &sample) in pixel.0.iter().enumerate() {
            levels[channel * plane + at] = f32::from(sample);
        }
    }
    levels
}

/// The PSNR between two pictures over the pixels of `hole`.
fn psnr_inside(a: &RgbImage, b: &RgbImage, hole: &Mask) -> f64 {
    let (squares, count) = differences_inside(a, b, hole, |difference| difference * difference);
    10.0 * (255.0 * 255.0 / (squares / count.max(1) as f64).max(1e-12)).log10()
}

/// How far apart two pictures are over the pixels of `hole`, in levels on average.
fn mean_inside(a: &RgbImage, b: &RgbImage, hole: &Mask) -> f64 {
    let (sum, count) = differences_inside(a, b, hole, f64::abs);
    sum / count.max(1) as f64
}

/// The sum of `of` each difference of a sample of `a` and `b` over the pixels of `hole`, and how
/// many samples it sums.
fn differences_inside(
    a: &RgbImage,
    b: &RgbImage,
    hole: &Mask,
    of: impl Fn(f64) -> f64,
) -> (f64, usize) {
    let bounds = hole.bounds;
    let (mut sum, mut count) = (0.0, 0);
    for y in bounds.top..bounds.bottom() {
        for x in bounds.left..bounds.right() {
            if !has(hole, x, y) {
                continue;
            }
            for (a, b) in a.get_pixel(x, y).0.iter().zip(b.get_pixel(x, y).0) {
                sum += of(f64::from(*a) - f64::from(b));
                count += 1;
            }
        }
    }
    (sum, count)
}

/// An ellipse in a picture `size`, its middle at `middle`, parts of its width and height, and
/// `radii` pixels across and down.
fn ellipse_of(size: (u32, u32), middle: (f64, f64), radii: (f64, f64)) -> Mask {
    let (middle_x, middle_y) = (middle.0 * f64::from(size.0), middle.1 * f64::from(size.1));
    let left = (middle_x - radii.0).floor().max(0.0) as u32;
    let top = (middle_y - radii.1).floor().max(0.0) as u32;
    let right = ((middle_x + radii.0).ceil() as u32 + 1).min(size.0);
    let bottom = ((middle_y + radii.1).ceil() as u32 + 1).min(size.1);
    let (width, height) = (right - left, bottom - top);
    let inside = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| {
            let across = (f64::from(left + x) + 0.5 - middle_x) / radii.0;
            let down = (f64::from(top + y) + 0.5 - middle_y) / radii.1;
            across * across + down * down <= 1.0
        })
        .collect();
    Mask {
        bounds: Rect {
            left,
            top,
            width,
            height,
        },
        inside,
    }
}

/// A hole's name, capitalized.
fn title(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}
