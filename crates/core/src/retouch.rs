//! Retouching: changing part of a photo's pixels, before its colors are graded. A [`Retouch`] is
//! one change to an [`Area`] of the photo: a Remove fills it from the pixels around it, with the
//! content-aware fill ([`fill`]), a Blur blurs it, and a Pixelate makes it blocks of one color
//! each. An area is shapes, as lassos, added and taken away in turn, their points kept as parts of
//! the upright photo's width and height, so an area is the same part of any picture of the photo
//! and of every format of a shot; [`Area::mask`] draws it at a size, as a [`Coverage`]. What the
//! magic wand picks ([`wand`]) is a shape of pixels of a picture of the whole photo, drawn at any
//! size the same way.
//!
//! Retouches are made in turn on the whole photo, upright, each on what the ones before it made,
//! before the edit turns, mirrors and crops it and grades its colors: [`apply`] makes them on its
//! full picture, for a JPEG, and [`apply_scaled`] on a picture of it on screen. A Remove's fill
//! takes a second or more at the full size, so it's made once, as a [`Patch`], and kept in
//! [`Patches`], by the photo and what the retouches up to it make of it ([`chain`]): [`removed`]
//! makes one, telling of the sizes it fills on the way, which the screen can show first. A Remove
//! fills with the content-aware fill built in or with LaMa, an AI model, as its [`FillEngine`]
//! says, which [`Engines`] gives. A Remove's patch depends only on the retouches before it that
//! reach the part of the photo its fill reads, so changing one far from it fills nothing again.

mod blur;
mod engines;
pub mod fill;
mod mask;
mod patches;
mod pixelate;
mod pixels;
mod wand;

use std::collections::HashMap;
use std::fs;
use std::hash::{DefaultHasher, Hash as _, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

pub use self::engines::{Engines, FillEngine, Filler};
use self::fill::Fill;
pub use self::mask::Coverage;
pub use self::patches::{PATCHES_KEPT, Patch, PatchKey, Patches};
use self::pixels::Target;
pub use self::wand::{WAND_MOST, wand};
use crate::grade::{ChannelOrder, Grade};
use crate::thumbnail::FullPixels;

/// How far a Blur at 100 reaches, as a part of the photo's long side: its Gaussian's σ.
const BLUR_MOST: f64 = 0.02;
/// The side of a Pixelate's blocks at 0 and at 100, as parts of the photo's long side.
const BLOCK_LEAST: f64 = 0.005;
const BLOCK_MOST: f64 = 0.05;
/// How far a Remove's hole reaches past its area, as a part of the photo's long side, and at
/// least how many pixels: enough to take the soft edge of what's taken out with it, as a halo
/// left around it would show.
const WIDENING: f64 = 0.0004;
const LEAST_WIDENING: f64 = 2.0;

/// A rectangle of a picture, in pixels from its top left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn right(&self) -> u32 {
        self.left.saturating_add(self.width)
    }

    pub fn bottom(&self) -> u32 {
        self.top.saturating_add(self.height)
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// The rectangle both it and `other` lie in.
    pub fn union(self, other: Self) -> Self {
        let (left, top) = (self.left.min(other.left), self.top.min(other.top));
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        }
    }

    /// Whether it and `other` have a pixel in common.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.left < other.right()
            && other.left < self.right()
            && self.top < other.bottom()
            && other.top < self.bottom()
    }

    /// It grown by `by` pixels each way, within a picture `(width, height)`.
    pub fn grown(&self, by: u32, (width, height): (u32, u32)) -> Self {
        let left = self.left.saturating_sub(by).min(width);
        let top = self.top.saturating_sub(by).min(height);
        let right = self.right().saturating_add(by).min(width);
        let bottom = self.bottom().saturating_add(by).min(height);
        Self {
            left,
            top,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
        }
    }
}

/// A change to part of a photo, made before its colors are graded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Retouch {
    /// Its number among the edit's retouches, which stays as the edit changes.
    pub id: u64,
    pub kind: Kind,
    pub area: Area,
}

/// What a retouch does to its area.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    /// What's there taken out and filled from the pixels around it, by `engine`, the same every
    /// time for `seed`, and differently for another. Without an engine, as written before there
    /// was a choice, the fill built in.
    Remove {
        seed: u64,
        #[serde(default)]
        engine: FillEngine,
    },
    /// Blurred: `amount`, 0 to 100, reaching as far as 2% of the photo's long side.
    Blur { amount: f32 },
    /// Made blocks of one color each, on a grid from the photo's top left: `size`, 0 to 100, makes
    /// them from 0.5% of the photo's long side across to 5%.
    Pixelate { size: f32 },
    /// Light & Color of its own, as the panel's are: its colors are the edit's grades with this
    /// one after them, its Light & Color alone ([`Grade::light_and_color`]), mixed in while
    /// grading by how much of each pixel its area covers. It changes no pixel before the grade,
    /// so the retouches after it make what they would without it. Boxed, as a grade is far
    /// larger than the others.
    Adjust(Box<Grade>),
}

/// A part of a photo: shapes added to it and taken away from it in turn, its edge feathered.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub shapes: Vec<(Op, Shape)>,
    /// How soft its edge is: the σ of the Gaussian it's blurred by, as a part of the photo's long
    /// side.
    #[serde(default)]
    pub feather: f32,
}

/// Whether a shape is added to an area or taken away from what's added before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    Add,
    Subtract,
}

/// A shape of an area, its points as parts of the upright photo's width and height from its top
/// left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    /// The inside of a lasso through its points, closed from the last back to the first: where it
    /// crosses itself, every loop of it.
    Lasso(Arc<[[f32; 2]]>),
    /// What a round brush `radius` across, a part of the photo's long side, paints through its
    /// points, one after the other: a disc for a point alone.
    Stroke {
        points: Arc<[[f32; 2]]>,
        radius: f32,
    },
    /// The pixels a picture of the whole photo, upright, `width` by `height`, has picked, as the
    /// wand picks them: runs of them, each a row and its first pixel and the one past its last.
    /// Drawn larger, its edges are smoothed.
    Bitmap {
        width: u32,
        height: u32,
        runs: Arc<[[u32; 3]]>,
    },
    /// Shapes added to and taken away from each other in turn, as an area's are, taken as one
    /// shape: a selection with parts of its own taken away, added to an area or taken from it
    /// whole, which a flat list of shapes couldn't say.
    Group(Arc<[(Op, Shape)]>),
}

impl Shape {
    /// Its points, as parts of the upright photo's width and height: none for a bitmap or a
    /// group, whose shapes have their own.
    pub fn points(&self) -> &[[f32; 2]] {
        match self {
            Self::Lasso(points) | Self::Stroke { points, .. } => points,
            Self::Bitmap { .. } | Self::Group(_) => &[],
        }
    }

    /// The shapes it's made of that aren't groups, in turn: itself, or a group's, and theirs.
    pub fn leaves(&self) -> Vec<&Shape> {
        match self {
            Self::Group(shapes) => shapes
                .iter()
                .flat_map(|(_, shape)| shape.leaves())
                .collect(),
            leaf => vec![leaf],
        }
    }

    /// The rectangle a bitmap's pixels lie in, as parts of the upright photo's width and height:
    /// its left, top, right and bottom; none for another shape, or a bitmap of none.
    pub fn bitmap_bounds(&self) -> Option<[f32; 4]> {
        let Self::Bitmap {
            width,
            height,
            runs,
        } = self
        else {
            return None;
        };
        let (mut least, mut most) = ((u32::MAX, u32::MAX), (0, 0));
        for &[row, start, end] in runs.iter() {
            let end = end.min(*width);
            if row < *height && start < end {
                least = (least.0.min(start), least.1.min(row));
                most = (most.0.max(end), most.1.max(row + 1));
            }
        }
        let (across, down) = ((*width).max(1) as f32, (*height).max(1) as f32);
        (least.0 < most.0).then(|| {
            [
                least.0 as f32 / across,
                least.1 as f32 / down,
                most.0 as f32 / across,
                most.1 as f32 / down,
            ]
        })
    }
}

impl Area {
    /// The rectangle what's added to it lies in, on a photo `size`, upright, as parts of its
    /// width and height, within it: its left, top, right and bottom, a stroke's as wide as its
    /// brush. None when nothing added lies on the photo. What's taken away is left out: it can
    /// only make the area smaller.
    pub fn extent(&self, size: (u32, u32)) -> Option<[f32; 4]> {
        let extent = shapes_extent(&self.shapes, size)?;
        let [left, top, right, bottom] = extent.map(|at| at.clamp(0.0, 1.0));
        (left < right && top < bottom).then_some([left, top, right, bottom])
    }

    /// The inside of a lasso through `points`, parts of the photo's width and height, alone.
    pub fn lasso(points: impl IntoIterator<Item = [f32; 2]>) -> Self {
        Self {
            shapes: vec![(Op::Add, Shape::Lasso(points.into_iter().collect()))],
            feather: 0.0,
        }
    }

    /// What a round brush `radius` across, a part of the photo's long side, paints through
    /// `points`, alone.
    pub fn stroke(points: impl IntoIterator<Item = [f32; 2]>, radius: f32) -> Self {
        let points = points.into_iter().collect();
        Self {
            shapes: vec![(Op::Add, Shape::Stroke { points, radius })],
            feather: 0.0,
        }
    }
}

impl Retouch {
    /// Whether it changes the photo's pixels before the grade, as all but a local adjustment do.
    pub fn changes_pixels(&self) -> bool {
        !matches!(self.kind, Kind::Adjust(_))
    }

    /// Adds what it makes of a photo to `hasher`: its kind and area, not its number.
    fn feed(&self, hasher: &mut impl Hasher) {
        match &self.kind {
            Kind::Remove { seed, engine } => {
                0_u8.hash(hasher);
                seed.hash(hasher);
                engine.hash(hasher);
            }
            Kind::Blur { amount } => {
                1_u8.hash(hasher);
                amount.to_bits().hash(hasher);
            }
            Kind::Pixelate { size } => {
                2_u8.hash(hasher);
                size.to_bits().hash(hasher);
            }
            // Made of no pixels: see `chain`.
            Kind::Adjust(_) => 3_u8.hash(hasher),
        }
        self.area.feather.to_bits().hash(hasher);
        feed_shapes(&self.area.shapes, hasher);
    }
}

/// The rectangle the shapes added of `shapes` lie in, on a photo `size`, upright, as parts of its
/// width and height, unclamped: left, top, right and bottom; none when none is added.
fn shapes_extent(shapes: &[(Op, Shape)], size: (u32, u32)) -> Option<[f32; 4]> {
    let long = size.0.max(size.1).max(1) as f32;
    let across = long / size.0.max(1) as f32;
    let down = long / size.1.max(1) as f32;
    let mut extent: Option<[f32; 4]> = None;
    let mut take = |[left, top, right, bottom]: [f32; 4]| {
        extent = Some(match extent {
            None => [left, top, right, bottom],
            Some(was) => [
                was[0].min(left),
                was[1].min(top),
                was[2].max(right),
                was[3].max(bottom),
            ],
        });
    };
    for (_, shape) in shapes.iter().filter(|(op, _)| *op == Op::Add) {
        match shape {
            Shape::Lasso(points) | Shape::Stroke { points, .. } => {
                let reach = match shape {
                    Shape::Stroke { radius, .. } => *radius,
                    _ => 0.0,
                };
                for &[x, y] in points
                    .iter()
                    .filter(|[x, y]| x.is_finite() && y.is_finite())
                {
                    let (wide, high) = (reach * across, reach * down);
                    take([x - wide, y - high, x + wide, y + high]);
                }
            }
            Shape::Bitmap { .. } => {
                if let Some(bounds) = shape.bitmap_bounds() {
                    take(bounds);
                }
            }
            Shape::Group(shapes) => {
                if let Some(group) = shapes_extent(shapes, size) {
                    take(group);
                }
            }
        }
    }
    extent
}

/// Adds `shapes`, each added or taken away, to `hasher`: what they cover, a group's by its own.
fn feed_shapes(shapes: &[(Op, Shape)], hasher: &mut impl Hasher) {
    shapes.len().hash(hasher);
    for (op, shape) in shapes {
        (*op == Op::Add).hash(hasher);
        match shape {
            Shape::Lasso(_) => 0_u8.hash(hasher),
            Shape::Stroke { radius, .. } => {
                1_u8.hash(hasher);
                radius.to_bits().hash(hasher);
            }
            Shape::Bitmap {
                width,
                height,
                runs,
            } => {
                2_u8.hash(hasher);
                (width, height).hash(hasher);
                runs.hash(hasher);
            }
            Shape::Group(shapes) => {
                3_u8.hash(hasher);
                feed_shapes(shapes, hasher);
            }
        }
        let points = shape.points();
        points.len().hash(hasher);
        for [x, y] in points {
            x.to_bits().hash(hasher);
            y.to_bits().hash(hasher);
        }
    }
}

/// For each of `retouches`, a number for what it makes of a photo `size`, upright, from what the
/// retouches before it that reach the part of the photo it reads make of it, which a Remove's
/// patch is kept by: a retouch before it that changes only pixels it doesn't read, as one round
/// another person across the photo, changes nothing of its number, so its patch stays. The same
/// retouches in the same order give the same numbers, whatever their numbers among the edit's.
/// A local adjustment makes nothing of the pixels, so it reaches none.
pub fn chain(retouches: &[Retouch], size: (u32, u32)) -> Vec<u64> {
    let mut made: Vec<(u64, Option<Rect>)> = Vec::with_capacity(retouches.len());
    for retouch in retouches {
        let mut hasher = DefaultHasher::new();
        retouch.feed(&mut hasher);
        let reach = if retouch.changes_pixels() {
            reaches(retouch, size)
        } else {
            None
        };
        if let Some((_, reads)) = reach {
            for (number, changes) in &made {
                if changes.is_some_and(|changes| changes.overlaps(&reads)) {
                    number.hash(&mut hasher);
                }
            }
        }
        made.push((hasher.finish(), reach.map(|(changes, _)| changes)));
    }
    made.into_iter().map(|(number, _)| number).collect()
}

/// How far, in pixels of a photo `size`, a bitmap added among `shapes` is drawn past the
/// rectangle of its pixels picked: half a pixel of its own, as its edge is smoothed.
fn bitmap_reach(shapes: &[(Op, Shape)], size: (u32, u32)) -> u32 {
    shapes
        .iter()
        .filter(|(op, _)| *op == Op::Add)
        .map(|(_, shape)| match shape {
            Shape::Bitmap { width, height, .. } => {
                let across = f64::from(size.0) / f64::from((*width).max(1));
                let down = f64::from(size.1) / f64::from((*height).max(1));
                (across.max(down) / 2.0).ceil() as u32
            }
            Shape::Group(shapes) => bitmap_reach(shapes, size),
            Shape::Lasso(_) | Shape::Stroke { .. } => 0,
        })
        .max()
        .unwrap_or(0)
}

/// A number for what all of `retouches` together make of a photo, as a picture of it with them
/// made is kept by: the same retouches in the same order give the same number. A local
/// adjustment makes nothing of the pixels, so it changes nothing of it.
pub fn made_by(retouches: &[Retouch]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for retouch in retouches.iter().filter(|retouch| retouch.changes_pixels()) {
        retouch.feed(&mut hasher);
    }
    hasher.finish()
}

/// The rectangles of a photo `size`, upright, that `retouch` can change, and that what it makes
/// is read from, each holding at least that: its area's extent, a few pixels more for an edge
/// smoothed, as far as its feather blurs it; for a Remove, its hole widened, and round it the part
/// either fill takes its sources from, as one asking for LaMa without its model takes the fill
/// built in's; for a Blur, as far as it blurs; for a Pixelate, a block more. Worked out from the
/// shapes' points without drawing the area, so quick, and never smaller than what's drawn. None
/// for one that lies on none of the photo.
fn reaches(retouch: &Retouch, size: (u32, u32)) -> Option<(Rect, Rect)> {
    let [left, top, right, bottom] = retouch.area.extent(size)?;
    let edge = |part: f32, length: u32, up: bool| {
        let at = f64::from(part) * f64::from(length);
        let at = if up { at.ceil() } else { at.floor() };
        at.clamp(0.0, f64::from(length)) as u32
    };
    let (left, top) = (edge(left, size.0, false), edge(top, size.1, false));
    let (right, bottom) = (edge(right, size.0, true), edge(bottom, size.1, true));
    let shapes = Rect {
        left,
        top,
        width: right.saturating_sub(left),
        height: bottom.saturating_sub(top),
    };
    let smoothed = 3 + bitmap_reach(&retouch.area.shapes, size);
    let covered = shapes.grown(retouch.area.feather_reach(size.0, size.1) + smoothed, size);
    let long = size.0.max(size.1);
    match retouch.kind {
        Kind::Remove { seed, engine } => {
            let widening = (WIDENING * f64::from(long)).max(LEAST_WIDENING);
            let hole = covered.grown(widening.ceil() as u32 + 1, size);
            let built_in = fill::window_reads(hole, size);
            let reads = match engine {
                FillEngine::BuiltIn => built_in,
                FillEngine::Lama => fill::lama_reads(hole, size, seed).union(built_in),
            };
            Some((hole, reads))
        }
        Kind::Blur { amount } => {
            let reach = blur::reach(blur::boxes(blur_sigma(amount, long))) as u32;
            Some((covered, covered.grown(reach, size)))
        }
        Kind::Pixelate { size: block } => {
            let side = block_side(block, long);
            Some((covered, covered.grown(side, size)))
        }
        Kind::Adjust(_) => None,
    }
}

/// Which photo, as its file is now: its path, length and modified time, so a photo that's changed
/// is another.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PhotoKey {
    pub path: PathBuf,
    pub length: u64,
    pub modified: Option<SystemTime>,
}

impl PhotoKey {
    /// The photo at `path`, as its file is now.
    pub fn of(path: &Path) -> Result<Self> {
        let metadata = fs::metadata(path)
            .with_context(|| format!("unable to read the details of {}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// The σ of a Blur of `amount`, 0 to 100, in pixels of a photo whose long side is `long`.
pub fn blur_sigma(amount: f32, long: u32) -> f64 {
    let amount = if amount.is_finite() { amount } else { 0.0 };
    f64::from(amount.clamp(0.0, 100.0)) / 100.0 * BLUR_MOST * f64::from(long)
}

/// The side of a Pixelate of `size`'s blocks, 0 to 100, in whole pixels of a photo whose long side
/// is `long`.
pub fn block_side(size: f32, long: u32) -> u32 {
    let size = if size.is_finite() { size } else { 0.0 };
    let part = BLOCK_LEAST + (BLOCK_MOST - BLOCK_LEAST) * f64::from(size.clamp(0.0, 100.0)) / 100.0;
    ((part * f64::from(long)).round() as u32).max(1)
}

/// Makes `retouches` of `picture`, the full picture of `photo`, upright, in turn, each on what
/// the ones before it made: a Remove's patch as `patches` keeps it, or else filled now, as it
/// would have been, by the fill `engines` gives for it, and kept there; a Blur and a Pixelate as
/// their areas say at the full size. A Remove filled here takes a second or more, so call it off
/// the UI thread.
pub fn apply(
    picture: &mut FullPixels,
    retouches: &[Retouch],
    patches: Option<&Patches>,
    engines: &Engines,
    photo: &PhotoKey,
) {
    let cancel = AtomicBool::new(false);
    apply_until_cancelled(picture, retouches, patches, engines, photo, &cancel);
}

/// Makes `retouches` of `picture` as [`apply`] does, stopping once `cancel` is set, as a fill no
/// longer wanted does, before a retouch or while a Remove is filled. Says whether it made them
/// all; stopped, `picture` has those made before it stopped.
pub fn apply_until_cancelled(
    picture: &mut FullPixels,
    retouches: &[Retouch],
    patches: Option<&Patches>,
    engines: &Engines,
    photo: &PhotoKey,
    cancel: &AtomicBool,
) -> bool {
    let size = picture.dimensions();
    let long = size.0.max(size.1);
    let cancelled = || cancel.load(Ordering::Relaxed);
    for (retouch, made) in retouches.iter().zip(chain(retouches, size)) {
        if cancelled() {
            return false;
        }
        match retouch.kind {
            Kind::Remove { seed, engine } => {
                let key = PatchKey {
                    photo: photo.clone(),
                    made,
                };
                let kept = patches
                    .and_then(|patches| patches.full(&key))
                    .filter(|patch| patch.photo == size);
                let patch = match kept {
                    Some(patch) => patch,
                    None => {
                        let fill = engines.fill(engine);
                        let made =
                            removed(picture, &retouch.area, seed, &fill, cancel, &mut |_| {});
                        let Some(patch) = made else {
                            // Cancelled, or with no part of the picture to fill.
                            continue;
                        };
                        match patches {
                            Some(patches) => patches.keep(key, patch),
                            None => Arc::new(patch),
                        }
                    }
                };
                pixels::put(&mut Target::Full(picture), size, &patch);
            }
            Kind::Blur { amount } => {
                if let Some(coverage) = retouch.area.mask(size.0, size.1) {
                    blur::blur(
                        &mut Target::Full(picture),
                        &coverage,
                        blur_sigma(amount, long),
                    );
                }
            }
            Kind::Pixelate { size: block } => {
                if let Some(coverage) = retouch.area.mask(size.0, size.1) {
                    let side = f64::from(block_side(block, long));
                    pixelate::pixelate(&mut Target::Full(picture), &coverage, (side, side));
                }
            }
            // Mixed in while grading.
            Kind::Adjust(_) => {}
        }
    }
    !cancelled()
}

/// Makes `retouches` of `pixels`, a picture `size` of the whole photo `photo`, upright, which is
/// `full` at its full size, with its samples in `order`, for the screen, each in turn: a Remove's
/// patch as `patches` keeps it, at the full size or on the way to it, scaled to this picture, or
/// until one's made, the patch it had last, as `landed` says by its number the `made` of each
/// Remove's patch that landed last, so a Remove changed, or one under it, doesn't show what it
/// took out meanwhile, or else nothing; a Blur and a Pixelate as they'd be at the full size,
/// scaled.
#[allow(clippy::too_many_arguments)]
pub fn apply_scaled(
    pixels: &mut [u8],
    size: (u32, u32),
    order: ChannelOrder,
    full: (u32, u32),
    retouches: &[Retouch],
    patches: &Patches,
    photo: &PhotoKey,
    landed: &HashMap<u64, u64>,
) {
    let long = full.0.max(full.1);
    let (across, down) = (
        f64::from(size.0) / f64::from(full.0.max(1)),
        f64::from(size.1) / f64::from(full.1.max(1)),
    );
    let mut target = Target::Screen {
        pixels,
        width: size.0,
        height: size.1,
        order,
    };
    for (retouch, made) in retouches.iter().zip(chain(retouches, full)) {
        match retouch.kind {
            Kind::Remove { .. } => {
                let shown = |made| {
                    let key = PatchKey {
                        photo: photo.clone(),
                        made,
                    };
                    patches.shown(&key).filter(|patch| patch.photo == full)
                };
                let last = || landed.get(&retouch.id).and_then(|&made| shown(made));
                if let Some(patch) = shown(made).or_else(last) {
                    pixels::put(&mut target, full, &patch);
                }
            }
            Kind::Blur { amount } => {
                if let Some(coverage) = retouch.area.mask(size.0, size.1) {
                    blur::blur(&mut target, &coverage, blur_sigma(amount, long) * across);
                }
            }
            Kind::Pixelate { size: block } => {
                if let Some(coverage) = retouch.area.mask(size.0, size.1) {
                    let side = f64::from(block_side(block, long));
                    pixelate::pixelate(&mut target, &coverage, (side * across, side * down));
                }
            }
            Kind::Adjust(_) => {}
        }
    }
}

/// What a Remove of `area` fills in `picture`, the full picture of a photo, upright, as `fill`
/// fills it from `seed`: the hole the area leaves, grown by `WIDENING` to take the soft edge of
/// what's in it, filled from the part of the picture around it the fill takes. `on_way` is told of each size the hole is filled at on the
/// way to the full size, and can ask for its patch, to show first. `None` once `cancel` is set, or
/// when the area covers none of the picture. Fills the hole at the full size, so call it off the
/// UI thread.
pub fn removed(
    picture: &FullPixels,
    area: &Area,
    seed: u64,
    fill: &dyn Fill,
    cancel: &AtomicBool,
    on_way: &mut dyn FnMut(&OnTheWay<'_>),
) -> Option<Patch> {
    let size = picture.dimensions();
    let long = f64::from(size.0.max(size.1));
    let widening = (WIDENING * long).max(LEAST_WIDENING);
    let hole = area.mask(size.0, size.1)?.hole(widening, size)?;
    let window = fill.window(&hole, size, seed);
    let region = fill::Region::of(picture, window, &hole);
    let filled = fill.fill(&region, seed, cancel, &mut |level| {
        on_way(&OnTheWay {
            level,
            window,
            hole: &hole,
            photo: size,
        });
    })?;
    Some(Patch::filled(picture, &filled, window, &hole))
}

/// A size a Remove's hole has been filled at, on the way to the full size.
pub struct OnTheWay<'a> {
    level: &'a fill::Level<'a>,
    window: Rect,
    hole: &'a fill::Mask,
    photo: (u32, u32),
}

impl OnTheWay<'_> {
    /// How many times the photo was halved for this size: 0 at the full size.
    pub fn halvings(&self) -> u32 {
        self.level.halvings()
    }

    /// The patch of this size, 8 bits a sample, made on asking: its pixels as the fill gives
    /// them at this size, and how much of the hole each covers.
    pub fn patch(&self) -> Patch {
        Patch::on_the_way(
            &self.level.picture(),
            self.level.halvings(),
            self.window,
            self.hole,
            self.photo,
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use image::{Rgba, RgbaImage};

    use super::fill::PatchMatch;
    use super::*;

    /// A square lasso from `(left, top)` to `(right, bottom)`, parts of the photo's width and
    /// height.
    pub(crate) fn square(left: f32, top: f32, right: f32, bottom: f32) -> Area {
        Area::lasso([[left, top], [right, top], [right, bottom], [left, bottom]])
    }

    /// A bitmap 40 by 30 with `runs` picked.
    pub(crate) fn bitmap(runs: &[[u32; 3]]) -> Shape {
        Shape::Bitmap {
            width: 40,
            height: 30,
            runs: runs.into(),
        }
    }

    /// A group of a square with a lasso taken away from it and a bitmap added.
    pub(crate) fn group() -> Shape {
        Shape::Group(
            vec![
                (Op::Add, square(0.5, 0.5, 0.9, 0.9).shapes[0].1.clone()),
                (Op::Subtract, square(0.6, 0.6, 0.7, 0.7).shapes[0].1.clone()),
                (Op::Add, bitmap(&[[2, 1, 4]])),
            ]
            .into(),
        )
    }

    #[test]
    fn an_areas_extent_is_what_it_adds_a_strokes_as_wide_as_its_brush() {
        // A lasso, and a stroke 10% of the long side round on a photo twice as wide as high.
        let mut area = square(0.2, 0.3, 0.4, 0.5);
        area.shapes
            .push((Op::Add, Area::stroke([[0.6, 0.5]], 0.1).shapes[0].1.clone()));
        let [left, top, right, bottom] = area.extent((2000, 1000)).unwrap();
        assert_eq!([left, top], [0.2, 0.3]);
        assert!((right - 0.7).abs() < 1e-6, "{right}");
        assert!((bottom - 0.7).abs() < 1e-6, "{bottom}");
        // What's taken away leaves it as it is; a group counts what it adds.
        area.shapes
            .push((Op::Subtract, square(0.0, 0.0, 1.0, 1.0).shapes[0].1.clone()));
        area.shapes.push((Op::Add, group()));
        let [_, _, right, bottom] = area.extent((2000, 1000)).unwrap();
        assert!((right - 0.9).abs() < 1e-6 && (bottom - 0.9).abs() < 1e-6);
        // Within the photo, and none off it.
        assert_eq!(
            square(-0.5, 0.5, 0.5, 1.5).extent((100, 100)),
            Some([0.0, 0.5, 0.5, 1.0])
        );
        assert_eq!(square(1.2, 0.2, 1.5, 0.4).extent((100, 100)), None);
        assert_eq!(Area::default().extent((100, 100)), None);
    }

    #[test]
    fn a_groups_leaves_are_its_shapes_and_theirs_in_turn() {
        let nested = Shape::Group(vec![(Op::Add, group()), (Op::Add, bitmap(&[[5, 1, 2]]))].into());

        let leaves = nested.leaves();

        assert_eq!(leaves.len(), 4);
        assert!(matches!(leaves[0], Shape::Lasso(_)) && matches!(leaves[2], Shape::Bitmap { .. }));
        assert!(nested.points().is_empty());
        let lasso = &square(0.0, 0.0, 1.0, 1.0).shapes[0].1;
        assert_eq!(lasso.leaves(), [lasso]);
    }

    #[test]
    fn a_bitmap_lies_in_the_rectangle_of_its_runs() {
        let picked = bitmap(&[[3, 10, 20], [6, 4, 12], [9, 7, 7]]);
        let [left, top, right, bottom] = picked.bitmap_bounds().unwrap();
        assert_eq!([left, right], [4.0 / 40.0, 20.0 / 40.0]);
        assert_eq!([top, bottom], [3.0 / 30.0, 7.0 / 30.0]);
        assert!(picked.points().is_empty());
        assert_eq!(bitmap(&[[2, 5, 5]]).bitmap_bounds(), None);
        assert_eq!(square(0.0, 0.0, 1.0, 1.0).shapes[0].1.bitmap_bounds(), None);
    }

    /// [`chain`]'s numbers for `retouches` on a photo 100 pixels square, where every retouch
    /// reaches every other.
    fn numbers(retouches: &[Retouch]) -> Vec<u64> {
        chain(retouches, (100, 100))
    }

    /// A key for a photo at `name` that isn't on disk.
    pub(crate) fn photo(name: &str) -> PhotoKey {
        PhotoKey {
            path: PathBuf::from(name),
            length: 1234,
            modified: None,
        }
    }

    /// A grey picture `width` by `height` with a red square in it from `(left, top)` to
    /// `(right, bottom)`, in pixels.
    pub(crate) fn grey_with_red(
        width: u32,
        height: u32,
        (left, top, right, bottom): (u32, u32, u32, u32),
    ) -> FullPixels {
        FullPixels::Rgba8(RgbaImage::from_fn(width, height, |x, y| {
            if (left..right).contains(&x) && (top..bottom).contains(&y) {
                Rgba([220, 30, 30, 255])
            } else {
                Rgba([128, 128, 128, 255])
            }
        }))
    }

    #[test]
    fn a_retouch_reads_back_from_its_json_as_it_was() {
        let retouches = [
            Retouch {
                id: 3,
                kind: Kind::Remove {
                    seed: 77,
                    engine: FillEngine::BuiltIn,
                },
                area: Area {
                    shapes: vec![
                        (
                            Op::Add,
                            Shape::Lasso(vec![[0.1, 0.2], [0.5, 0.25], [0.3, 0.6]].into()),
                        ),
                        (
                            Op::Subtract,
                            Shape::Lasso(vec![[0.2, 0.3], [0.3, 0.3], [0.25, 0.4]].into()),
                        ),
                    ],
                    feather: 0.004,
                },
            },
            Retouch {
                id: 4,
                kind: Kind::Blur { amount: 40.0 },
                area: square(0.0, 0.0, 1.0, 1.0),
            },
            Retouch {
                id: 5,
                kind: Kind::Pixelate { size: 12.5 },
                area: square(0.5, 0.5, 0.6, 0.7),
            },
            Retouch {
                id: 6,
                kind: Kind::Remove {
                    seed: 2,
                    engine: FillEngine::BuiltIn,
                },
                area: Area::stroke([[0.4, 0.4], [0.45, 0.42]], 0.003),
            },
            Retouch {
                id: 7,
                kind: Kind::Adjust(Box::new(Grade {
                    exposure: 0.5,
                    saturation: -20.0,
                    ..Grade::default()
                })),
                area: square(0.1, 0.1, 0.3, 0.3),
            },
            Retouch {
                id: 8,
                kind: Kind::Adjust(Box::default()),
                area: Area {
                    shapes: vec![(Op::Add, bitmap(&[[3, 10, 20], [4, 12, 18]]))],
                    feather: 0.001,
                },
            },
            Retouch {
                id: 9,
                kind: Kind::Blur { amount: 20.0 },
                area: Area {
                    shapes: vec![
                        (Op::Add, square(0.1, 0.1, 0.4, 0.4).shapes[0].1.clone()),
                        (Op::Subtract, group()),
                    ],
                    feather: 0.0,
                },
            },
        ];
        let json = serde_json::to_string(&retouches).unwrap();
        let read: Vec<Retouch> = serde_json::from_str(&json).unwrap();
        assert_eq!(read, retouches);
    }

    #[test]
    fn the_chain_tells_retouches_apart_by_what_they_make() {
        let remove = |seed| Retouch {
            id: 1,
            kind: Kind::Remove {
                seed,
                engine: FillEngine::BuiltIn,
            },
            area: square(0.1, 0.1, 0.2, 0.2),
        };
        let blur = Retouch {
            id: 2,
            kind: Kind::Blur { amount: 30.0 },
            area: square(0.4, 0.4, 0.6, 0.6),
        };
        let first = numbers(&[blur.clone(), remove(1)]);
        // The same retouches, under other numbers, make the same.
        let renumbered = Retouch {
            id: 9,
            ..blur.clone()
        };
        assert_eq!(numbers(&[renumbered, remove(1)]), first);
        // Another seed, or another retouch before it, makes another.
        assert_ne!(numbers(&[blur.clone(), remove(2)])[1], first[1]);
        assert_ne!(numbers(&[remove(1)])[0], first[1]);
        assert_ne!(numbers(&[remove(1), blur])[0], first[1]);
        // A stroke's width tells it apart too, and a stroke from a lasso through its points.
        let stroke = |radius| Retouch {
            id: 1,
            kind: Kind::Remove {
                seed: 1,
                engine: FillEngine::BuiltIn,
            },
            area: Area::stroke([[0.1, 0.1], [0.2, 0.2], [0.1, 0.2]], radius),
        };
        let lasso = Retouch {
            area: Area::lasso([[0.1, 0.1], [0.2, 0.2], [0.1, 0.2]]),
            ..stroke(0.01)
        };
        assert_ne!(numbers(&[stroke(0.01)]), numbers(&[stroke(0.02)]));
        assert_ne!(numbers(&[stroke(0.01)]), numbers(&[lasso]));
        // A bitmap by its pixels.
        let picked = |runs: &[[u32; 3]]| Retouch {
            area: Area {
                shapes: vec![(Op::Add, bitmap(runs))],
                feather: 0.0,
            },
            ..stroke(0.01)
        };
        let one = numbers(&[picked(&[[3, 10, 20]])]);
        assert_eq!(numbers(&[picked(&[[3, 10, 20]])]), one);
        assert_ne!(numbers(&[picked(&[[3, 10, 21]])]), one);
        assert_ne!(numbers(&[picked(&[[3, 10, 20], [4, 10, 20]])]), one);
        // A group from the same shapes laid flat, as they cover otherwise.
        let shaped = |shapes: Vec<(Op, Shape)>| Retouch {
            area: Area {
                shapes,
                feather: 0.0,
            },
            ..stroke(0.01)
        };
        let Shape::Group(inner) = group() else {
            unreachable!()
        };
        let grouped = numbers(&[shaped(vec![(Op::Subtract, group())])]);
        assert_eq!(numbers(&[shaped(vec![(Op::Subtract, group())])]), grouped);
        assert_ne!(numbers(&[shaped(inner.to_vec())]), grouped);
        // A local adjustment makes nothing of the pixels: a Remove after it makes the same.
        let adjust = Retouch {
            id: 3,
            kind: Kind::Adjust(Box::new(Grade {
                exposure: 1.0,
                ..Grade::default()
            })),
            area: square(0.0, 0.0, 1.0, 1.0),
        };
        assert_eq!(
            numbers(&[adjust.clone(), remove(1)])[1],
            numbers(&[remove(1)])[0]
        );
        assert!(!adjust.changes_pixels() && remove(1).changes_pixels());
    }

    #[test]
    fn a_remove_keeps_its_number_when_a_change_lies_wholly_elsewhere() {
        // A 6000 by 4000 photo: a Remove in its top left corner reads up to about 1350 across.
        let size = (6000, 4000);
        let remove = |seed, engine| Retouch {
            id: 1,
            kind: Kind::Remove { seed, engine },
            area: square(0.1, 0.1, 0.15, 0.15),
        };
        let blur = |area| Retouch {
            id: 2,
            kind: Kind::Blur { amount: 40.0 },
            area,
        };
        let far = blur(square(0.8, 0.8, 0.9, 0.9));
        let near = blur(square(0.18, 0.1, 0.25, 0.15));
        let alone = chain(&[remove(1, FillEngine::Lama)], size)[0];

        assert_eq!(
            chain(&[far.clone(), remove(1, FillEngine::Lama)], size)[1],
            alone
        );
        assert_ne!(chain(&[near, remove(1, FillEngine::Lama)], size)[1], alone);
        // Another Remove far below it, filled another way, as switched to the fill built in.
        let other = |engine| Retouch {
            id: 3,
            ..remove(1, engine)
        };
        let moved = |retouch: Retouch| Retouch {
            area: square(0.7, 0.6, 0.8, 0.7),
            ..retouch
        };
        let below = |engine| chain(&[moved(other(engine)), remove(1, FillEngine::Lama)], size)[1];
        assert_eq!(below(FillEngine::BuiltIn), below(FillEngine::Lama));
        // Through one in between that reaches both, a change far off reaches it.
        let between = blur(square(0.2, 0.1, 0.52, 0.15));
        let farther = |amount| Retouch {
            id: 4,
            kind: Kind::Blur { amount },
            area: square(0.5, 0.1, 0.55, 0.15),
        };
        let through = |amount| {
            chain(
                &[
                    farther(amount),
                    between.clone(),
                    remove(1, FillEngine::Lama),
                ],
                size,
            )[2]
        };
        assert_ne!(through(20.0), through(60.0));
        assert_eq!(
            chain(&[farther(20.0), remove(1, FillEngine::Lama)], size)[1],
            alone,
            "not reached without it"
        );
        // The whole stack's number takes in every one.
        assert_ne!(
            made_by(&[far, remove(1, FillEngine::Lama)]),
            made_by(&[remove(1, FillEngine::Lama)])
        );
    }

    /// A model that fills nothing, for LaMa's window, which runs none.
    struct Unused;

    impl fill::Inpaint for Unused {
        fn inpaint(&self, _: Vec<f32>, _: Vec<f32>) -> Result<Vec<f32>> {
            anyhow::bail!("not run")
        }
    }

    #[test]
    fn what_a_retouch_reaches_holds_what_it_changes_and_reads() {
        let inside = |outer: Rect, inner: Rect, what: &str| {
            assert!(
                outer.left <= inner.left
                    && outer.top <= inner.top
                    && inner.right() <= outer.right()
                    && inner.bottom() <= outer.bottom(),
                "{what}: {inner:?} isn't within {outer:?}"
            );
        };
        let lama = fill::Lama::new(Arc::new(Unused));
        let mut feathered = square(0.2, 0.3, 0.35, 0.6);
        feathered.feather = 0.004;
        let areas = [
            square(0.2, 0.3, 0.35, 0.6),
            feathered,
            Area::stroke([[0.4, 0.4], [0.6, 0.45], [0.62, 0.7]], 0.01),
            Area {
                shapes: vec![(Op::Add, bitmap(&[[3, 10, 20], [4, 12, 18]]))],
                feather: 0.001,
            },
            Area {
                shapes: vec![(Op::Add, group())],
                feather: 0.0,
            },
            square(0.0, 0.9, 0.1, 1.0),
            square(-0.1, -0.1, 0.12, 0.08),
            square(0.3, 0.2, 0.9, 0.95),
            Area::stroke([[0.05, 0.5], [0.95, 0.52]], 0.004),
        ];
        let kinds = [
            Kind::Remove {
                seed: 1,
                engine: FillEngine::BuiltIn,
            },
            Kind::Remove {
                seed: 1,
                engine: FillEngine::Lama,
            },
            Kind::Remove {
                seed: 4,
                engine: FillEngine::Lama,
            },
            Kind::Blur { amount: 100.0 },
            Kind::Pixelate { size: 100.0 },
        ];
        for size in [(300, 200), (1200, 800), (6192, 4128)] {
            let long = size.0.max(size.1);
            for area in &areas {
                let Some(coverage) = area.mask(size.0, size.1) else {
                    continue;
                };
                for kind in &kinds {
                    let retouch = Retouch {
                        id: 1,
                        kind: kind.clone(),
                        area: area.clone(),
                    };
                    let (changes, reads) = reaches(&retouch, size).expect("it lies on the photo");
                    match kind {
                        Kind::Remove { seed, engine } => {
                            let widening = (WIDENING * f64::from(long)).max(LEAST_WIDENING);
                            let hole = coverage.hole(widening, size).unwrap();
                            inside(changes, hole.bounds, "the hole");
                            inside(
                                reads,
                                fill::window(&hole, size),
                                "the fill built in's window",
                            );
                            if *engine == FillEngine::Lama {
                                inside(reads, lama.window(&hole, size, *seed), "LaMa's window");
                            }
                        }
                        Kind::Blur { amount } => {
                            inside(changes, coverage.bounds, "a blur's area");
                            let sigma = blur_sigma(*amount, long);
                            let reach = blur::reach(blur::boxes(sigma)) as u32;
                            inside(
                                reads,
                                coverage.bounds.grown(reach, size),
                                "what a blur reads",
                            );
                        }
                        Kind::Pixelate { size: block } => {
                            inside(changes, coverage.bounds, "a pixelate's area");
                            let side = block_side(*block, long);
                            inside(
                                reads,
                                coverage.bounds.grown(side, size),
                                "a pixelate's blocks",
                            );
                        }
                        Kind::Adjust(_) => {}
                    }
                }
            }
        }
    }

    #[test]
    fn a_remove_says_which_fill_it_takes_the_fill_built_in_if_it_says_none() {
        let read: Kind = serde_json::from_str(r#"{"Remove":{"seed":4}}"#).unwrap();
        assert_eq!(
            read,
            Kind::Remove {
                seed: 4,
                engine: FillEngine::BuiltIn
            }
        );
        let lama = Kind::Remove {
            seed: 4,
            engine: FillEngine::Lama,
        };
        let json = serde_json::to_string(&lama).unwrap();
        assert!(json.contains(r#""engine":"lama""#), "{json}");
        assert_eq!(serde_json::from_str::<Kind>(&json).unwrap(), lama);
        // Each fill's patches are kept apart.
        let remove = |engine| Retouch {
            id: 1,
            kind: Kind::Remove { seed: 4, engine },
            area: square(0.1, 0.1, 0.2, 0.2),
        };
        assert_ne!(
            numbers(&[remove(FillEngine::BuiltIn)]),
            numbers(&[remove(FillEngine::Lama)])
        );
    }

    /// A model that fills its hole with the mean color of the rest of its picture.
    struct Mean;

    impl fill::Inpaint for Mean {
        fn inpaint(&self, image: Vec<f32>, hole: Vec<f32>) -> Result<Vec<f32>> {
            let plane = hole.len();
            let known: Vec<usize> = (0..plane).filter(|&at| hole[at] < 0.5).collect();
            let means: Vec<f32> = (0..3)
                .map(|channel| {
                    let sum: f64 = known
                        .iter()
                        .map(|&at| f64::from(image[channel * plane + at]))
                        .sum();
                    (sum / known.len().max(1) as f64 * 255.0) as f32
                })
                .collect();
            Ok((0..3 * plane)
                .map(|at| {
                    if hole[at % plane] > 0.5 {
                        means[at / plane]
                    } else {
                        image[at] * 255.0
                    }
                })
                .collect())
        }
    }

    #[test]
    fn a_remove_by_lama_fills_with_its_model_and_keeps_its_patch_apart() {
        let original = grey_with_red(100, 80, (40, 30, 60, 50));
        let remove = |engine| Retouch {
            id: 1,
            kind: Kind::Remove { seed: 1, engine },
            area: square(0.38, 0.35, 0.62, 0.65),
        };
        let patches = Patches::default();
        let key = photo("grey.png");
        let engines = Engines::with_lama(Arc::new(Mean));

        let mut picture = original;
        apply(
            &mut picture,
            &[remove(FillEngine::Lama)],
            Some(&patches),
            &engines,
            &key,
        );

        let FullPixels::Rgba8(made) = &picture else {
            unreachable!()
        };
        assert!(made.pixels().all(|pixel| pixel.0 == [128, 128, 128, 255]));
        assert!(engines.is_loaded());
        let kept = |engine| {
            let made = chain(&[remove(engine)], (100, 80))[0];
            let key = PatchKey {
                photo: key.clone(),
                made,
            };
            patches.full(&key).is_some()
        };
        assert!(kept(FillEngine::Lama) && !kept(FillEngine::BuiltIn));
    }

    #[test]
    fn removing_a_square_from_grey_leaves_grey_the_same_each_time() {
        let red = (40, 30, 60, 50);
        let original = grey_with_red(100, 80, red);
        let remove = Retouch {
            id: 1,
            kind: Kind::Remove {
                seed: 5,
                engine: FillEngine::BuiltIn,
            },
            area: square(0.38, 0.35, 0.62, 0.65),
        };
        let patches = Patches::default();
        let key = photo("grey.png");

        let engines = Engines::default();
        let mut picture = original.clone();
        apply(
            &mut picture,
            std::slice::from_ref(&remove),
            Some(&patches),
            &engines,
            &key,
        );

        let FullPixels::Rgba8(made) = &picture else {
            unreachable!()
        };
        assert!(made.pixels().all(|pixel| pixel.0 == [128, 128, 128, 255]));
        // From the patch kept, and filled again without, the same bytes.
        let mut again = original.clone();
        apply(
            &mut again,
            std::slice::from_ref(&remove),
            Some(&patches),
            &engines,
            &key,
        );
        let mut anew = original;
        apply(
            &mut anew,
            std::slice::from_ref(&remove),
            None,
            &engines,
            &key,
        );
        let bytes = |picture: &FullPixels| match picture {
            FullPixels::Rgba8(image) => image.as_raw().clone(),
            _ => unreachable!(),
        };
        assert_eq!(bytes(&again), bytes(&picture));
        assert_eq!(bytes(&anew), bytes(&picture));
        let kept = patches
            .full(&PatchKey {
                photo: key,
                made: chain(std::slice::from_ref(&remove), (100, 80))[0],
            })
            .unwrap();
        assert_eq!(kept.halvings, 0);
    }

    #[test]
    fn cancelled_it_stops_before_the_next_retouch_and_keeps_nothing_unfinished() {
        let original = grey_with_red(100, 80, (40, 30, 60, 50));
        let retouches = [
            Retouch {
                id: 1,
                kind: Kind::Pixelate { size: 50.0 },
                area: square(0.0, 0.0, 0.3, 0.3),
            },
            Retouch {
                id: 2,
                kind: Kind::Remove {
                    seed: 5,
                    engine: FillEngine::BuiltIn,
                },
                area: square(0.38, 0.35, 0.62, 0.65),
            },
        ];
        let patches = Patches::default();
        let key = photo("grey.png");
        let cancel = AtomicBool::new(true);

        let engines = Engines::default();
        let mut picture = original.clone();
        let made = apply_until_cancelled(
            &mut picture,
            &retouches,
            Some(&patches),
            &engines,
            &key,
            &cancel,
        );

        assert!(!made);
        let bytes = |picture: &FullPixels| match picture {
            FullPixels::Rgba8(image) => image.as_raw().clone(),
            _ => unreachable!(),
        };
        assert_eq!(bytes(&picture), bytes(&original), "nothing was made");
        assert_eq!(patches.bytes(), 0, "no patch was kept");
        // Not cancelled, it makes them all.
        cancel.store(false, Ordering::Relaxed);
        assert!(apply_until_cancelled(
            &mut picture,
            &retouches,
            Some(&patches),
            &engines,
            &key,
            &cancel
        ));
        assert!(patches.bytes() > 0);
    }

    #[test]
    fn a_patch_shows_on_screen_scaled_and_on_the_way_first() {
        let original = grey_with_red(400, 300, (180, 130, 220, 170));
        let remove = Retouch {
            id: 1,
            kind: Kind::Remove {
                seed: 5,
                engine: FillEngine::BuiltIn,
            },
            area: square(0.44, 0.42, 0.56, 0.58),
        };
        let key = photo("grey.png");
        let made = chain(std::slice::from_ref(&remove), (400, 300))[0];
        let patches = Patches::default();
        // On screen at a quarter of the size, red where it's not yet filled.
        let FullPixels::Rgba8(full) = &original else {
            unreachable!()
        };
        let quarter = image::imageops::thumbnail(full, 100, 75);
        let shown = |patches: &Patches| {
            let mut pixels = quarter.as_raw().clone();
            apply_scaled(
                &mut pixels,
                (100, 75),
                ChannelOrder::Rgba,
                (400, 300),
                std::slice::from_ref(&remove),
                patches,
                &key,
                &HashMap::new(),
            );
            RgbaImage::from_raw(100, 75, pixels).unwrap()
        };
        assert_eq!(shown(&patches).get_pixel(50, 37).0, [220, 30, 30, 255]);

        // The patch of the first size on the way, then the full size's.
        let mut on_way = None;
        let patch = removed(
            &original,
            &remove.area,
            5,
            &PatchMatch::default(),
            &AtomicBool::new(false),
            &mut |level| {
                on_way.get_or_insert_with(|| level.patch());
            },
        )
        .unwrap();
        let on_way = on_way.unwrap();
        assert!(on_way.halvings > 0);
        patches.keep(
            PatchKey {
                photo: key.clone(),
                made,
            },
            on_way,
        );
        let first = shown(&patches);
        patches.keep(
            PatchKey {
                photo: key.clone(),
                made,
            },
            patch,
        );
        let last = shown(&patches);
        for picture in [first, last] {
            let [r, g, b, _] = picture.get_pixel(50, 37).0;
            assert!(r.abs_diff(128) <= 2 && g.abs_diff(128) <= 2 && b.abs_diff(128) <= 2);
        }
    }

    #[test]
    fn a_remove_changed_shows_its_last_patch_on_screen_until_its_own_lands() {
        let original = grey_with_red(400, 300, (180, 130, 220, 170));
        let remove = |seed| Retouch {
            id: 7,
            kind: Kind::Remove {
                seed,
                engine: FillEngine::BuiltIn,
            },
            area: square(0.44, 0.42, 0.56, 0.58),
        };
        let key = photo("grey.png");
        let patches = Patches::default();
        let made = chain(&[remove(5)], (400, 300))[0];
        let patch = removed(
            &original,
            &remove(5).area,
            5,
            &PatchMatch::default(),
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();
        patches.keep(
            PatchKey {
                photo: key.clone(),
                made,
            },
            patch,
        );
        let FullPixels::Rgba8(full) = &original else {
            unreachable!()
        };
        let quarter = image::imageops::thumbnail(full, 100, 75);
        let shown = |retouch: Retouch, landed: &HashMap<u64, u64>| {
            let mut pixels = quarter.as_raw().clone();
            apply_scaled(
                &mut pixels,
                (100, 75),
                ChannelOrder::Rgba,
                (400, 300),
                &[retouch],
                &patches,
                &key,
                landed,
            );
            RgbaImage::from_raw(100, 75, pixels)
                .unwrap()
                .get_pixel(50, 37)
                .0
        };
        let is_grey = |[r, g, b, _]: [u8; 4]| {
            r.abs_diff(128) <= 2 && g.abs_diff(128) <= 2 && b.abs_diff(128) <= 2
        };

        // Filled again from another seed, it has no patch of its own yet: without its last, the
        // red it took out shows.
        assert_eq!(shown(remove(6), &HashMap::new()), [220, 30, 30, 255]);
        let landed = HashMap::from([(7, made)]);
        assert!(is_grey(shown(remove(6), &landed)));
        // Another Remove's last patch isn't its.
        let other = HashMap::from([(8, made)]);
        assert_eq!(shown(remove(6), &other), [220, 30, 30, 255]);
    }
}
