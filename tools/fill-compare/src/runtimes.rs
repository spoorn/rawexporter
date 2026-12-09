//! Each model in tract and in rten, the runtimes written in Rust alone, against ONNX Runtime:
//! whether it loads, whether it runs, how far what it gives is from what ONNX Runtime gives, and
//! how long it takes. The input is LaMa's example from its model card, at 512 by 512, made as
//! the card made it: the picture and its mask shrunk by a cubic, and the hole wherever the mask
//! has any of it. That also checks that LaMa is given what it takes: ONNX Runtime's LaMa has to
//! give what the card shows. Taken only where the mask is over half, the hole leaves the soft edge
//! of the person it's of, and LaMa makes the person again from it.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use image::imageops::{self, FilterType};
use image::{GrayImage, RgbImage};
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;

use crate::engines::SIDE;

/// What a model is given: by input, its name, its shape and its samples, all of one type.
enum Given {
    Bytes(Vec<(&'static str, [usize; 4], Vec<u8>)>),
    Floats(Vec<(&'static str, [usize; 4], Vec<f32>)>),
}

/// How a runtime went with a model: how long it took to load, to run, and what it gave, as
/// levels from 0 to 255, or where it stopped and why.
struct Went {
    load: Duration,
    run: Duration,
    output: Vec<f32>,
}

/// `runtimes`: runs each model in each runtime and writes how they went in `folder`, as
/// `runtimes.md`.
pub fn run(repo: &Path, folder: &Path) -> Result<()> {
    let models = repo.join("models");
    let example = models.join("lama-example");
    let image = image::open(example.join("image.jpg"))
        .context("unable to read LaMa's example")?
        .to_rgb8();
    let image = imageops::resize(&image, SIDE, SIDE, FilterType::CatmullRom);
    let mask = image::open(example.join("mask.png"))?.to_luma8();
    let mask = imageops::resize(&mask, SIDE, SIDE, FilterType::CatmullRom);
    let threads = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    let env = ort::init()
        .with_name("fill-compare")
        .with_telemetry(false)
        .build()
        .map_err(|error| anyhow!("{error}"))?;
    tract_onnx::tract_core::tract_linalg::multithread::set_default_executor(
        tract_onnx::tract_core::tract_linalg::multithread::Executor::multithread(threads),
    );
    let mut report = format!(
        "Each model on LaMa's example at {SIDE} by {SIDE}, on {threads} threads. Differences are \
         from ONNX Runtime's output, in levels of 255.\n\n| Model | Runtime | Loads in | Runs in | \
         Mean difference | Largest | PSNR |\n|---|---|---|---|---|---|---|\n"
    );
    for (name, file, given) in [
        (
            "MI-GAN pipeline",
            "migan_pipeline_v2.onnx",
            migan_given(&image, &mask),
        ),
        ("LaMa", "lama_fp32.onnx", lama_given(&image, &mask)),
    ] {
        let path = models.join(file);
        let reference = with_ort(&env, &path, &given, threads)
            .with_context(|| format!("ONNX Runtime couldn't run {name}"))?;
        let _ = writeln!(
            report,
            "| {name} | ONNX Runtime | {:.2} s | {:.2} s | | | |",
            reference.load.as_secs_f64(),
            reference.run.as_secs_f64()
        );
        if file == "lama_fp32.onnx" {
            let card = image::open(example.join("output_onnx_fp32.png"))?.to_rgb8();
            let card = imageops::resize(&card, SIDE, SIDE, FilterType::Lanczos3);
            let ours = planar_to_rgb(&reference.output);
            println!(
                "LaMa in ONNX Runtime against the card's output: {:.1} dB",
                psnr_of(&ours, &card)
            );
            ours.save(folder.join("lama-example-ours.png"))?;
        }
        for (runtime, went) in [
            ("tract", with_tract(&path, &given)),
            ("rten", with_rten(&path, &given)),
        ] {
            let row = match went {
                Ok(went) => {
                    let (mean, largest, psnr) = differences(&went.output, &reference.output);
                    format!(
                        "| {name} | {runtime} | {:.2} s | {:.2} s | {mean:.3} | {largest:.1} | \
                         {psnr:.1} dB |",
                        went.load.as_secs_f64(),
                        went.run.as_secs_f64()
                    )
                }
                Err(error) => {
                    let why = format!("{error:#}").replace('|', "/").replace('\n', " ");
                    let why: String = why.chars().take(300).collect();
                    format!("| {name} | {runtime} | fails: {why} | | | | |")
                }
            };
            println!("{row}");
            let _ = writeln!(report, "{row}");
        }
    }
    let path = folder.join("runtimes.md");
    fs::write(&path, &report)?;
    println!("{report}\nIn {}", path.display());
    Ok(())
}

/// MI-GAN's pipeline's inputs: the image as bytes, its colors one after the other, and the mask,
/// 255 where the image is kept: where `mask` has none of the hole.
fn migan_given(image: &RgbImage, mask: &GrayImage) -> Given {
    let plane = (SIDE * SIDE) as usize;
    let mut bytes = vec![0_u8; 3 * plane];
    for (at, pixel) in image.pixels().enumerate() {
        for (channel, &sample) in pixel.0.iter().enumerate() {
            bytes[channel * plane + at] = sample;
        }
    }
    let kept = mask
        .pixels()
        .map(|pixel| if pixel.0[0] > 0 { 0 } else { 255 })
        .collect();
    let side = SIDE as usize;
    Given::Bytes(vec![
        ("image", [1, 3, side, side], bytes),
        ("mask", [1, 1, side, side], kept),
    ])
}

/// LaMa's inputs: the image from 0 to 1, black in the hole, its colors one after the other, and
/// the mask, 1 in the hole: wherever `mask` has any of it.
fn lama_given(image: &RgbImage, mask: &GrayImage) -> Given {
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
    let side = SIDE as usize;
    Given::Floats(vec![
        ("image", [1, 3, side, side], floats),
        ("mask", [1, 1, side, side], holes),
    ])
}

/// The model at `path` in ONNX Runtime, on `threads` threads: loaded, run once to get ready,
/// then timed.
fn with_ort(
    env: &ort::environment::Environment,
    path: &Path,
    given: &Given,
    threads: usize,
) -> Result<Went> {
    let started = Instant::now();
    let build = || -> ort::Result<Session> {
        Session::builder(env)?
            .with_optimization_level(GraphOptimizationLevel::All)?
            .with_intra_threads(threads)?
            .commit_from_file(path)
    };
    let mut session = build().map_err(|error| anyhow!("{error}"))?;
    let load = started.elapsed();
    let mut once = || -> Result<Vec<f32>> {
        let outputs = match given {
            Given::Bytes(inputs) => {
                let values = inputs
                    .iter()
                    .map(|(name, shape, data)| {
                        Ok((
                            *name,
                            Tensor::from_array((*shape, data.clone()))?.into_dyn(),
                        ))
                    })
                    .collect::<ort::Result<Vec<_>>>()?;
                let outputs = session.run(values)?;
                let (_, result) = outputs[0].try_extract_tensor::<u8>()?;
                result.iter().map(|&level| f32::from(level)).collect()
            }
            Given::Floats(inputs) => {
                let values = inputs
                    .iter()
                    .map(|(name, shape, data)| {
                        Ok((
                            *name,
                            Tensor::from_array((*shape, data.clone()))?.into_dyn(),
                        ))
                    })
                    .collect::<ort::Result<Vec<_>>>()?;
                let outputs = session.run(values)?;
                let (_, result) = outputs[0].try_extract_tensor::<f32>()?;
                result.to_vec()
            }
        };
        Ok(outputs)
    };
    once()?;
    let started = Instant::now();
    let output = once()?;
    Ok(Went {
        load,
        run: started.elapsed(),
        output,
    })
}

/// The model at `path` in tract: loaded with its inputs' types and shapes, optimized, run once
/// to get ready, then timed.
fn with_tract(path: &Path, given: &Given) -> Result<Went> {
    use tract_onnx::prelude::*;
    let started = Instant::now();
    let mut model = tract_onnx::onnx()
        .model_for_path(path)
        .map_err(|error| anyhow!("loading: {error}"))?;
    let tensors: Vec<Tensor> = match given {
        Given::Bytes(inputs) => inputs
            .iter()
            .map(|(_, shape, data)| Tensor::from_shape(shape, data))
            .collect::<TractResult<_>>()?,
        Given::Floats(inputs) => inputs
            .iter()
            .map(|(_, shape, data)| Tensor::from_shape(shape, data))
            .collect::<TractResult<_>>()?,
    };
    for (at, tensor) in tensors.iter().enumerate() {
        model = model
            .with_input_fact(at, InferenceFact::dt_shape_from_tensor(tensor))
            .map_err(|error| anyhow!("giving its inputs: {error}"))?;
    }
    let model = model
        .into_optimized()
        .map_err(|error| anyhow!("optimizing: {error:#}"))?
        .into_runnable()
        .map_err(|error| anyhow!("making it runnable: {error}"))?;
    let load = started.elapsed();
    let once = || -> Result<Vec<f32>> {
        let inputs: TVec<TValue> = tensors.iter().map(|tensor| tensor.clone().into()).collect();
        let outputs = model
            .run(inputs)
            .map_err(|error| anyhow!("running: {error:#}"))?;
        let output = &outputs[0];
        Ok(match output.datum_type() {
            DatumType::U8 => output
                .to_plain_array_view::<u8>()?
                .iter()
                .map(|&level| f32::from(level))
                .collect(),
            _ => output
                .cast_to::<f32>()?
                .to_plain_array_view::<f32>()?
                .iter()
                .copied()
                .collect(),
        })
    };
    once()?;
    let started = Instant::now();
    let output = once()?;
    Ok(Went {
        load,
        run: started.elapsed(),
        output,
    })
}

/// The model at `path` in rten: loaded, run once to get ready, then timed.
fn with_rten(path: &Path, given: &Given) -> Result<Went> {
    use rten::{Model, Value};
    use rten_tensor::Tensor;
    use rten_tensor::prelude::*;
    let started = Instant::now();
    let model = Model::load_file(path).map_err(|error| anyhow!("loading: {error}"))?;
    let load = started.elapsed();
    let output_id = *model.output_ids().first().context("no output")?;
    let once = || -> Result<Vec<f32>> {
        let inputs = match given {
            Given::Bytes(inputs) => inputs
                .iter()
                .map(|(name, shape, data)| {
                    let tensor = Tensor::from_data(shape.as_slice(), data.clone());
                    Ok((model.node_id(name)?, Value::from(tensor).into()))
                })
                .collect::<Result<Vec<_>>>()?,
            Given::Floats(inputs) => inputs
                .iter()
                .map(|(name, shape, data)| {
                    let tensor = Tensor::from_data(shape.as_slice(), data.clone());
                    Ok((model.node_id(name)?, Value::from(tensor).into()))
                })
                .collect::<Result<Vec<_>>>()?,
        };
        let mut outputs = model
            .run(inputs, &[output_id], None)
            .map_err(|error| anyhow!("running: {error}"))?;
        let output = outputs.remove(0);
        if let Ok(levels) = Tensor::<u8>::try_from(output.clone()) {
            return Ok(levels.to_vec().into_iter().map(f32::from).collect());
        }
        let floats = Tensor::<f32>::try_from(output).map_err(|error| anyhow!("{error}"))?;
        Ok(floats.to_vec())
    };
    once()?;
    let started = Instant::now();
    let output = once()?;
    Ok(Went {
        load,
        run: started.elapsed(),
        output,
    })
}

/// A picture of what a model gave, its colors one after the other, from 0 to 255.
fn planar_to_rgb(levels: &[f32]) -> RgbImage {
    let plane = (SIDE * SIDE) as usize;
    RgbImage::from_fn(SIDE, SIDE, |x, y| {
        let at = (y * SIDE + x) as usize;
        image::Rgb([0, 1, 2].map(|channel| {
            levels
                .get(channel * plane + at)
                .map_or(0, |level| level.round().clamp(0.0, 255.0) as u8)
        }))
    })
}

/// How far `got` is from `wanted`: the mean and the largest difference, in levels, and the PSNR.
fn differences(got: &[f32], wanted: &[f32]) -> (f64, f64, f64) {
    if got.len() != wanted.len() || got.is_empty() {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    let (mut sum, mut largest, mut squares) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (got, wanted) in got.iter().zip(wanted) {
        let difference = f64::from((got.clamp(0.0, 255.0) - wanted.clamp(0.0, 255.0)).abs());
        sum += difference;
        largest = largest.max(difference);
        squares += difference * difference;
    }
    let count = got.len() as f64;
    let psnr = 10.0 * (255.0 * 255.0 / (squares / count).max(1e-12)).log10();
    (sum / count, largest, psnr)
}

/// The PSNR between two pictures of one size.
fn psnr_of(a: &RgbImage, b: &RgbImage) -> f64 {
    let flatten = |picture: &RgbImage| -> Vec<f32> {
        picture
            .as_raw()
            .iter()
            .map(|&level| f32::from(level))
            .collect()
    };
    differences(&flatten(a), &flatten(b)).2
}
