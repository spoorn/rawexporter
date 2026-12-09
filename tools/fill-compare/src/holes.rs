//! The holes the engines fill: the four the core's sample-photo test fills, and those the masks
//! beside the photos draw, in `samples/masks/`: `<photo>-<name>.png`, white where the hole is, or
//! `<photo>-<name>.json`, a retouch's area as core's `Area` has it.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use image::imageops::{self, FilterType};
use image::{GrayImage, Luma};
use imangoe_core::retouch::Area;
use imangoe_core::retouch::fill::{Mask, Rect};

/// A hole in a photo, by name.
pub struct Hole {
    pub name: String,
    pub mask: Mask,
}

impl Hole {
    /// How many pixels it has.
    pub fn pixels(&self) -> usize {
        self.mask.inside.iter().filter(|&&inside| inside).count()
    }
}

/// Whether the pixel `(x, y)` of the photo is in the hole `mask`.
pub fn has(mask: &Mask, x: u32, y: u32) -> bool {
    let bounds = mask.bounds;
    (bounds.left..bounds.right()).contains(&x)
        && (bounds.top..bounds.bottom()).contains(&y)
        && mask.inside[((y - bounds.top) * bounds.width + x - bounds.left) as usize]
}

/// The holes to fill in the photo at `path`, `size`: those the masks in `samples/masks/` draw, by
/// name, then those the core's test fills.
pub fn holes_of(path: &Path, size: (u32, u32)) -> Result<Vec<Hole>> {
    let mut holes = drawn_holes(path, size)?;
    for (name, mask) in [
        ("centre", ellipse(size, (0.5, 0.5), (0.05, 0.07))),
        ("third", ellipse(size, (1.0 / 3.0, 1.0 / 3.0), (0.08, 0.09))),
        ("large", ellipse(size, (0.6, 0.55), (0.2, 0.16))),
        ("wire", wire(size, (0.08, 0.22), (0.92, 0.3), 0.06, 0.004)),
    ] {
        if let Some(mask) = mask {
            holes.push(Hole {
                name: name.to_owned(),
                mask,
            });
        }
    }
    Ok(holes)
}

/// The holes the masks of the photo at `path` draw, by name.
fn drawn_holes(path: &Path, size: (u32, u32)) -> Result<Vec<Hole>> {
    let Some(folder) = path.parent().map(|folder| folder.join("masks")) else {
        return Ok(Vec::new());
    };
    let Ok(entries) = fs::read_dir(&folder) else {
        return Ok(Vec::new());
    };
    let stem = format!("{}-", stem_of(path).to_lowercase());
    let mut holes = Vec::new();
    for entry in entries {
        let file = entry?.path();
        let lower = stem_of(&file).to_lowercase();
        let Some(name) = lower.strip_prefix(&stem) else {
            continue;
        };
        let extension = file
            .extension()
            .map(|extension| extension.to_string_lossy().to_lowercase());
        let mask = match extension.as_deref() {
            Some("png") => mask_of_png(&file, size)?,
            Some("json") => mask_of_area(&file, size)?,
            _ => continue,
        };
        if let Some(mask) = mask {
            holes.push(Hole {
                name: name.to_owned(),
                mask,
            });
        }
    }
    holes.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(holes)
}

/// A file's name without its extension.
pub fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The hole a mask PNG draws, white where it is, scaled to the photo's `size`.
fn mask_of_png(path: &Path, size: (u32, u32)) -> Result<Option<Mask>> {
    let drawn = image::open(path)
        .with_context(|| format!("unable to read {}", path.display()))?
        .to_luma8();
    let drawn = if drawn.dimensions() == size {
        drawn
    } else {
        imageops::resize(&drawn, size.0, size.1, FilterType::Nearest)
    };
    let inside = drawn.pixels().map(|pixel| pixel.0[0] > 127).collect();
    Ok(Mask {
        bounds: whole(size),
        inside,
    }
    .trimmed())
}

/// The hole a retouch's area, as JSON, covers at all, as a Remove takes it.
fn mask_of_area(path: &Path, size: (u32, u32)) -> Result<Option<Mask>> {
    let text =
        fs::read_to_string(path).with_context(|| format!("unable to read {}", path.display()))?;
    let area: Area =
        serde_json::from_str(&text).with_context(|| format!("{} isn't an area", path.display()))?;
    let Some(coverage) = area.mask(size.0, size.1) else {
        return Ok(None);
    };
    let inside = coverage
        .alpha
        .iter()
        .map(|&covered| covered > 0.0)
        .collect();
    Ok(Mask {
        bounds: coverage.bounds,
        inside,
    }
    .trimmed())
}

/// The whole of a picture `size`.
fn whole((width, height): (u32, u32)) -> Rect {
    Rect {
        left: 0,
        top: 0,
        width,
        height,
    }
}

/// Writes a mask PNG for the photo at `path`, `size`, as `samples/masks/<photo>-<name>.png`, white
/// inside each of `ellipses`: their middles and their radii across and down, in the photo's
/// pixels.
pub fn draw_mask(
    path: &Path,
    size: (u32, u32),
    name: &str,
    ellipses: &[[f64; 4]],
) -> Result<std::path::PathBuf> {
    let folder = path
        .parent()
        .context("the photo has no folder")?
        .join("masks");
    fs::create_dir_all(&folder)?;
    let mut mask = GrayImage::new(size.0, size.1);
    for &[middle_x, middle_y, radius_x, radius_y] in ellipses {
        let left = (middle_x - radius_x).floor().max(0.0) as u32;
        let top = (middle_y - radius_y).floor().max(0.0) as u32;
        let right = ((middle_x + radius_x).ceil() as u32 + 1).min(size.0);
        let bottom = ((middle_y + radius_y).ceil() as u32 + 1).min(size.1);
        for y in top..bottom {
            for x in left..right {
                let across = (f64::from(x) + 0.5 - middle_x) / radius_x;
                let down = (f64::from(y) + 0.5 - middle_y) / radius_y;
                if across * across + down * down <= 1.0 {
                    mask.put_pixel(x, y, Luma([255]));
                }
            }
        }
    }
    let file = folder.join(format!("{}-{name}.png", stem_of(path)));
    mask.save(&file)
        .with_context(|| format!("unable to write {}", file.display()))?;
    Ok(file)
}

/// An ellipse with its middle at `middle`, parts of the photo's width and height, `axes` parts of
/// its long side across and down, as the core's test makes one.
fn ellipse(size: (u32, u32), middle: (f64, f64), axes: (f64, f64)) -> Option<Mask> {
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
    Mask {
        bounds: Rect {
            left,
            top,
            width,
            height,
        },
        inside,
    }
    .trimmed()
}

/// A wire across a photo `size`, as a power line: from `from` to `to`, parts of its width and
/// height, sagging by `sag` of its height in the middle, `thickness` parts of its long side
/// thick, as the core's test makes one.
fn wire(
    size: (u32, u32),
    from: (f64, f64),
    to: (f64, f64),
    sag: f64,
    thickness: f64,
) -> Option<Mask> {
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
    Mask {
        bounds: whole(size),
        inside,
    }
    .trimmed()
}
