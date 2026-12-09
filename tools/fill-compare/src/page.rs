//! The comparison's pictures, kept in a folder, and a page of them to look at, which switches
//! between the holes, and for each between the engines, at the same place.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};
use imangoe_core::retouch::fill::{Mask, Rect};

use crate::engines::Took;
use crate::holes::has;

/// The engines compared, with what the hole alone is shown as first: by the name their pictures
/// take, and what the page calls them.
pub const SHOWN: [(&str, &str); 4] = [
    ("hole", "Hole"),
    ("built-in", "Built-in"),
    ("mi-gan", "MI-GAN"),
    ("lama", "LaMa"),
];

/// How wide a picture of the whole area around a hole is on the page, at most, in pixels.
const OVERVIEW_WIDTH: u32 = 1200;
/// How large the part of the middle of a hole shown at 100% is, across and down.
const DETAIL: (u32, u32) = (700, 420);

/// One hole's pictures: by engine, as [`SHOWN`] has them, the area around it on the page and
/// the part of its middle at 100%, with how long each engine took.
pub struct Shown {
    pub photo: String,
    pub hole: String,
    pub bounds: Rect,
    pub pixels: usize,
    pub overviews: Vec<PathBuf>,
    pub details: Vec<PathBuf>,
    pub took: Vec<Option<Took>>,
}

/// Around a hole in `bounds`, in a photo `size`, to look at it: with 40% of its larger side
/// around it, or 160 pixels, at most 2400 by 1800 about its middle, as the core's test crops.
pub fn crop_around(bounds: Rect, size: (u32, u32)) -> Rect {
    let margin = (bounds.width.max(bounds.height) * 2 / 5).max(160);
    let spread = |start: u32, end: u32, length: u32, most: u32| {
        let (mut start, mut end) = (start.saturating_sub(margin), (end + margin).min(length));
        if end - start > most {
            let middle = (start + end) / 2;
            (start, end) = (middle - most / 2, middle + most / 2);
        }
        (start, end)
    };
    let (left, right) = spread(bounds.left, bounds.right(), size.0, 2400);
    let (top, bottom) = spread(bounds.top, bounds.bottom(), size.1, 1800);
    Rect {
        left,
        top,
        width: right - left,
        height: bottom - top,
    }
}

/// The part of `hole`'s middle shown at 100%, within the area `crop` around it: [`DETAIL`], or
/// as much of it as `crop` has, about the hole's pixel nearest the middle of its rectangle.
pub fn detail_of(hole: &Mask, crop: Rect) -> Rect {
    let bounds = hole.bounds;
    let middle = (
        bounds.left + bounds.width / 2,
        bounds.top + bounds.height / 2,
    );
    let distance = |x: u32, y: u32| x.abs_diff(middle.0).pow(2) + y.abs_diff(middle.1).pow(2);
    let nearest = (bounds.top..bounds.bottom())
        .flat_map(|y| (bounds.left..bounds.right()).map(move |x| (x, y)))
        .filter(|&(x, y)| has(hole, x, y))
        .min_by_key(|&(x, y)| distance(x, y))
        .unwrap_or(middle);
    let (width, height) = (DETAIL.0.min(crop.width), DETAIL.1.min(crop.height));
    let place = |at: u32, start: u32, length: u32, room: u32| {
        at.saturating_sub(length / 2)
            .clamp(start, start + room - length)
    };
    Rect {
        left: place(nearest.0, crop.left, width, crop.width),
        top: place(nearest.1, crop.top, height, crop.height),
        width,
        height,
    }
}

/// `photo` with `hole` tinted magenta, within `crop`.
pub fn tinted(photo: &RgbImage, hole: &Mask, crop: Rect) -> RgbImage {
    RgbImage::from_fn(crop.width, crop.height, |x, y| {
        let (at_x, at_y) = (crop.left + x, crop.top + y);
        let [red, green, blue] = photo.get_pixel(at_x, at_y).0;
        if has(hole, at_x, at_y) {
            Rgb([red / 2 + 127, green / 2, blue / 2 + 127])
        } else {
            Rgb([red, green, blue])
        }
    })
}

/// Keeps the pictures of a hole, named `prefix` and what each is: of each of `pictures`, as
/// [`SHOWN`] names them, `crop` at 100% in `folder`, and for the page, `crop` shrunk to
/// [`OVERVIEW_WIDTH`] and `detail` at 100%, in its `page` folder. The first is already cropped,
/// the others whole photos. Gives the page's pictures.
pub fn keep(
    folder: &Path,
    prefix: &str,
    pictures: &[&RgbImage],
    crop: Rect,
    detail: Rect,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let page = folder.join("page");
    fs::create_dir_all(&page)?;
    let (mut overviews, mut details) = (Vec::new(), Vec::new());
    for (at, (&picture, (key, _))) in pictures.iter().zip(SHOWN).enumerate() {
        // The first is the area around the hole already.
        let (area, origin) = if at == 0 {
            (picture.clone(), (crop.left, crop.top))
        } else {
            let area = imageops::crop_imm(picture, crop.left, crop.top, crop.width, crop.height)
                .to_image();
            (area, (crop.left, crop.top))
        };
        save_jpeg(&area, &folder.join(format!("{prefix}-{key}.jpg")), 92)?;
        let overview = if area.width() > OVERVIEW_WIDTH {
            let height = (u64::from(area.height()) * u64::from(OVERVIEW_WIDTH)
                / u64::from(area.width())) as u32;
            imageops::resize(&area, OVERVIEW_WIDTH, height.max(1), FilterType::Lanczos3)
        } else {
            area.clone()
        };
        let overview_path = page.join(format!("{prefix}-{key}-overview.jpg"));
        save_jpeg(&overview, &overview_path, 84)?;
        let part = imageops::crop_imm(
            &area,
            detail.left - origin.0,
            detail.top - origin.1,
            detail.width,
            detail.height,
        )
        .to_image();
        let detail_path = page.join(format!("{prefix}-{key}-detail.jpg"));
        save_jpeg(&part, &detail_path, 90)?;
        overviews.push(overview_path);
        details.push(detail_path);
    }
    Ok((overviews, details))
}

/// Saves `picture` as a JPEG of `quality` at `path`.
fn save_jpeg(picture: &RgbImage, path: &Path, quality: u8) -> Result<()> {
    let file = File::create(path).with_context(|| format!("unable to write {}", path.display()))?;
    JpegEncoder::new_with_quality(BufWriter::new(file), quality)
        .encode_image(picture)
        .with_context(|| format!("unable to write {}", path.display()))
}

/// How long `took` was, as a page says it: `1.24 s`, or `0.38 s`.
pub fn seconds(took: &Took) -> String {
    format!("{:.2} s", took.total.as_secs_f64())
}

/// Writes the page of `shown` in `folder`, as `page.html`, and gives its path. Its pictures are
/// named by their full paths in its script, as the chat's page inlines them.
pub fn write(folder: &Path, shown: &[Shown]) -> Result<PathBuf> {
    let mut holes = String::new();
    for hole in shown {
        let mut engines = String::new();
        for (index, (key, label)) in SHOWN.iter().enumerate() {
            let took = hole.took[index].as_ref().map(seconds).unwrap_or_default();
            let pieces = hole.took[index]
                .filter(|took| took.pieces > 1)
                .map(|took| format!(", in {} pieces", took.pieces))
                .unwrap_or_default();
            let _ = write!(
                engines,
                "{{key:{key:?},label:{label:?},took:{took:?},pieces:{pieces:?},overview:{:?},detail:{:?}}},",
                hole.overviews[index].to_string_lossy(),
                hole.details[index].to_string_lossy(),
            );
        }
        let caption = format!(
            "{} · {} by {} pixels, {} of them in the hole",
            hole.photo, hole.bounds.width, hole.bounds.height, hole.pixels
        );
        let _ = writeln!(
            holes,
            "  {{name:{:?},caption:{caption:?},engines:[{engines}]}},",
            title_of(&hole.hole)
        );
    }
    let html = PAGE.replace("/*HOLES*/", &holes);
    let path = folder.join("page.html");
    fs::write(&path, html).with_context(|| format!("unable to write {}", path.display()))?;
    Ok(path)
}

/// What the page calls a hole: its name, capitalized.
fn title_of(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
        .replace('-', " ")
}

const PAGE: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><style>
.bar { display: flex; flex-wrap: wrap; gap: 0.5rem; margin-bottom: 0.6rem; }
.figure { margin: 0 0 0.9rem 0; }
.figure img { display: block; width: 100%; height: auto; border-radius: calc(var(--radius) * 0.5); cursor: pointer; }
.label { font-size: 0.8rem; margin: 0 0 0.3rem 0; }
.caption { font-size: 0.85rem; margin: 0 0 0.6rem 0; }
.oc-segmented button { font-variant-numeric: tabular-nums; }
</style></head><body>
<div class="bar"><div class="oc-segmented" id="holes"></div></div>
<div class="bar"><div class="oc-segmented" id="engines"></div></div>
<p class="caption oc-muted" id="caption"></p>
<div class="figure"><p class="label oc-muted">Around the hole</p><img id="overview" alt=""></div>
<div class="figure"><p class="label oc-muted">From its middle, at 100% · click a picture, or press 1 to 4, to switch</p><img id="detail" alt=""></div>
<script>
const holes = [
/*HOLES*/];
let hole = 0, engine = 1;
const holeBar = document.getElementById("holes"), engineBar = document.getElementById("engines");
function buttons(bar, items, pressed, choose) {
  bar.replaceChildren(...items.map((item, at) => {
    const button = document.createElement("button");
    button.textContent = item;
    button.setAttribute("aria-pressed", String(at === pressed));
    button.addEventListener("click", () => choose(at));
    return button;
  }));
}
function show() {
  const shown = holes[hole], current = shown.engines[engine];
  buttons(holeBar, holes.map(h => h.name), hole, at => { hole = at; show(); });
  buttons(engineBar, shown.engines.map(e => e.took ? `${e.label} · ${e.took}` : e.label), engine, at => { engine = at; show(); });
  document.getElementById("caption").textContent = shown.caption + (current.pieces ? ` · ${current.label}${current.pieces}` : "");
  document.getElementById("overview").src = current.overview;
  document.getElementById("detail").src = current.detail;
}
for (const id of ["overview", "detail"]) {
  document.getElementById(id).addEventListener("click", () => { engine = (engine + 1) % holes[hole].engines.length; show(); });
}
document.addEventListener("keydown", event => {
  const at = Number(event.key) - 1;
  if (at >= 0 && at < holes[hole].engines.length) { engine = at; show(); }
});
show();
</script>
</body></html>
"#;
