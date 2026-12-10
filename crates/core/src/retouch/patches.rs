//! A Remove's fill kept as a patch: for each part of its hole filled on its own, the part of the
//! photo it covers, its pixels there and how much of each it covers; and the patches kept while
//! the app is open, by the photo and what the retouches up to each make of it, so the screen, a
//! save and a copy don't fill one hole twice.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use image::{Rgb, Rgba, RgbaImage};

use super::fill::{self, Image};
use super::{PhotoKey, Rect};
use crate::thumbnail::{FullPixels, Rgb16Image, Rgba16Image};

/// How many bytes of patches [`Patches`] keeps by default.
pub const PATCHES_KEPT: usize = 256 << 20;

/// A Remove's fill, at the full size or on the way to it: a [`Part`] for each part of its hole the
/// fill fills on its own ([`fill::parts`]), as far as it's got.
#[derive(Debug, Clone)]
pub struct Patch {
    /// The full size, upright, of the photo it's of.
    pub photo: (u32, u32),
    /// How many parts its hole is filled in.
    pub part_count: usize,
    /// The parts filled so far, in turn: at the full size, but for the last of a patch on the
    /// way, which may be on its way to it.
    pub parts: Vec<Arc<Part>>,
}

impl Patch {
    /// How many bytes it takes.
    pub fn bytes(&self) -> usize {
        self.parts.iter().map(|part| part.bytes()).sum()
    }

    /// Whether it's the fill at the full size: every part of the hole filled there.
    pub fn is_full(&self) -> bool {
        self.covers_all() && self.parts.iter().all(|part| part.halvings == 0)
    }

    /// Whether every part of the hole shows something, at the full size or on the way to it.
    pub fn covers_all(&self) -> bool {
        self.parts.len() >= self.part_count
    }

    /// How far it's got: how many parts are filled at the full size, then how little the one on
    /// its way is halved, if one is.
    fn progress(&self) -> (usize, Reverse<u32>) {
        let full = self.parts.iter().filter(|part| part.halvings == 0).count();
        let on_way = self
            .parts
            .iter()
            .map(|part| part.halvings)
            .filter(|&halvings| halvings > 0)
            .min()
            .unwrap_or(u32::MAX);
        (full, Reverse(on_way))
    }
}

/// A part of a Remove's fill: one part of its hole filled on its own, at the full size or on the
/// way to it.
#[derive(Debug, Clone)]
pub struct Part {
    /// The part of the photo its pixels cover, in pixels of the full size.
    pub bounds: Rect,
    /// How many times its pixels are halved from the full size's: at 0 each is a pixel of the
    /// photo, at 1 two across and two down, and so on.
    pub halvings: u32,
    /// Its pixels: at the full size, at the photo's precision, and on the way, 8 bits a sample.
    pub pixels: FullPixels,
    /// How much of each of its pixels it covers, from 0 to 255, row by row.
    pub alpha: Vec<u8>,
}

impl Part {
    /// How many bytes it takes.
    pub fn bytes(&self) -> usize {
        let samples = match &self.pixels {
            FullPixels::Rgba8(image) => image.as_raw().len(),
            FullPixels::Rgb16(image) => image.as_raw().len() * 2,
            FullPixels::Rgba16(image) => image.as_raw().len() * 2,
        };
        samples + self.alpha.len()
    }

    /// The part of `filled`, the fill of the part `window` of `picture`, a full picture, over
    /// `hole`'s rectangle, at the picture's precision: the hole's pixels as filled, covered in
    /// full, and the others as they were, not at all.
    pub(super) fn filled(
        picture: &FullPixels,
        filled: &Image,
        window: Rect,
        hole: &fill::Mask,
    ) -> Self {
        let bounds = hole.bounds;
        let channels = filled.channels;
        let sample = |x: u32, y: u32| {
            let at =
                ((y - window.top) as usize * filled.width + (x - window.left) as usize) * channels;
            &filled.samples[at..at + channels]
        };
        let (left, top) = (bounds.left, bounds.top);
        let level = |sample: f32| sample.round().clamp(0.0, 255.0) as u8;
        let deep = |sample: f32| (sample * 257.0).round().clamp(0.0, 65535.0) as u16;
        let alpha_of = |samples: &[f32], opaque| samples.get(3).copied().unwrap_or(opaque);
        let pixels = match picture {
            FullPixels::Rgba8(_) => {
                FullPixels::Rgba8(RgbaImage::from_fn(bounds.width, bounds.height, |x, y| {
                    let samples = sample(left + x, top + y);
                    let alpha = alpha_of(samples, 255.0);
                    Rgba([
                        level(samples[0]),
                        level(samples[1]),
                        level(samples[2]),
                        level(alpha),
                    ])
                }))
            }
            FullPixels::Rgb16(_) => {
                FullPixels::Rgb16(Rgb16Image::from_fn(bounds.width, bounds.height, |x, y| {
                    let samples = sample(left + x, top + y);
                    Rgb([deep(samples[0]), deep(samples[1]), deep(samples[2])])
                }))
            }
            FullPixels::Rgba16(_) => {
                FullPixels::Rgba16(Rgba16Image::from_fn(bounds.width, bounds.height, |x, y| {
                    let samples = sample(left + x, top + y);
                    let alpha = alpha_of(samples, 255.0);
                    Rgba([
                        deep(samples[0]),
                        deep(samples[1]),
                        deep(samples[2]),
                        deep(alpha),
                    ])
                }))
            }
        };
        let alpha = hole
            .inside
            .iter()
            .map(|&inside| if inside { 255 } else { 0 })
            .collect();
        Self {
            bounds,
            halvings: 0,
            pixels,
            alpha,
        }
    }

    /// The part of `picture`, the part `window` of a photo halved `halvings` times with `hole`
    /// filled, over the hole's rectangle, 8 bits a sample: each pixel covering as much as the
    /// hole has of those under it.
    pub(super) fn on_the_way(
        picture: &Image,
        halvings: u32,
        window: Rect,
        hole: &fill::Mask,
    ) -> Self {
        let step = 1_u32 << halvings.min(16);
        let bounds = hole.bounds;
        let (width, height) = (picture.width as u32, picture.height as u32);
        let left = ((bounds.left - window.left) / step).min(width);
        let top = ((bounds.top - window.top) / step).min(height);
        let right = (bounds.right() - window.left).div_ceil(step).min(width);
        let bottom = (bounds.bottom() - window.top).div_ceil(step).min(height);
        let channels = picture.channels;
        let level = |sample: f32| sample.round().clamp(0.0, 255.0) as u8;
        let pixels = RgbaImage::from_fn(right - left, bottom - top, |x, y| {
            let at = ((top + y) as usize * picture.width + (left + x) as usize) * channels;
            let samples = &picture.samples[at..at + channels];
            let alpha = samples.get(3).copied().unwrap_or(255.0);
            Rgba([
                level(samples[0]),
                level(samples[1]),
                level(samples[2]),
                level(alpha),
            ])
        });
        // The hole's pixels under each: those of the full size within its square.
        let mut alpha = Vec::with_capacity(((right - left) * (bottom - top)) as usize);
        for y in top..bottom {
            for x in left..right {
                let (from_x, from_y) = (window.left + x * step, window.top + y * step);
                let mut inside = 0_u32;
                for under_y in from_y..from_y + step {
                    for under_x in from_x..from_x + step {
                        let (Some(x), Some(y)) = (
                            under_x
                                .checked_sub(bounds.left)
                                .filter(|&x| x < bounds.width),
                            under_y
                                .checked_sub(bounds.top)
                                .filter(|&y| y < bounds.height),
                        ) else {
                            continue;
                        };
                        inside += u32::from(hole.inside[(y * bounds.width + x) as usize]);
                    }
                }
                alpha.push(((inside * 255 + step * step / 2) / (step * step)) as u8);
            }
        }
        Self {
            bounds: Rect {
                left: window.left + left * step,
                top: window.top + top * step,
                width: (right - left) * step,
                height: (bottom - top) * step,
            },
            halvings,
            pixels: FullPixels::Rgba8(pixels),
            alpha,
        }
    }
}

/// Which patch: of which photo, and what the retouches up to it make of it, as
/// [`super::chain`] numbers it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PatchKey {
    pub photo: PhotoKey,
    pub made: u64,
}

/// The patches Removes have filled, kept for whatever shows, saves or copies them, up to a number
/// of bytes, the patches used longest ago going first. Shared between threads.
pub struct Patches {
    budget: usize,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    patches: HashMap<PatchKey, Entry>,
    /// Counts each use, for telling which were used longest ago.
    clock: u64,
    bytes: usize,
}

/// The patches of a key: at the full size, and on the way to it, until that's in.
struct Entry {
    full: Option<Arc<Patch>>,
    on_way: Option<Arc<Patch>>,
    used: u64,
}

impl Entry {
    fn bytes(&self) -> usize {
        [&self.full, &self.on_way]
            .into_iter()
            .flatten()
            .map(|patch| patch.bytes())
            .sum()
    }
}

impl Default for Patches {
    /// Keeping up to [`PATCHES_KEPT`] bytes.
    fn default() -> Self {
        Self::new(PATCHES_KEPT)
    }
}

impl Patches {
    /// Keeping up to `budget` bytes of patches, besides the last kept, which stays whatever its
    /// size.
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            kept: Mutex::new(Kept::default()),
        }
    }

    /// The patch of `key` at the full size, if it's made.
    pub fn full(&self, key: &PatchKey) -> Option<Arc<Patch>> {
        self.used(key, |entry| entry.full.clone())
    }

    /// The patch of `key` to show: at the full size, or else the one on the way to it, if either
    /// is made.
    pub fn shown(&self, key: &PatchKey) -> Option<Arc<Patch>> {
        self.used(key, |entry| {
            entry.full.clone().or_else(|| entry.on_way.clone())
        })
    }

    /// What `take` makes of the entry of `key`, counting it as used if it's there.
    fn used(
        &self,
        key: &PatchKey,
        take: impl FnOnce(&Entry) -> Option<Arc<Patch>>,
    ) -> Option<Arc<Patch>> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.clock += 1;
        let clock = kept.clock;
        let entry = kept.patches.get_mut(key)?;
        entry.used = clock;
        take(entry)
    }

    /// Keeps `patch` of `key`, and gives it back to share: at the full size in place of the one
    /// on the way, which goes; on the way unless the full size's is in, or one further on is.
    /// Patches used longest ago go until those kept fit the budget, this one staying.
    pub fn keep(&self, key: PatchKey, patch: Patch) -> Arc<Patch> {
        let patch = Arc::new(patch);
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.clock += 1;
        let clock = kept.clock;
        let entry = kept.patches.entry(key.clone()).or_insert(Entry {
            full: None,
            on_way: None,
            used: clock,
        });
        let before = entry.bytes();
        entry.used = clock;
        if patch.is_full() {
            entry.full = Some(patch.clone());
            entry.on_way = None;
        } else if entry.full.is_none()
            && entry
                .on_way
                .as_ref()
                .is_none_or(|on_way| on_way.progress() <= patch.progress())
        {
            entry.on_way = Some(patch.clone());
        }
        let after = entry.bytes();
        kept.bytes = kept.bytes + after - before;
        while kept.bytes > self.budget {
            let oldest = kept
                .patches
                .iter()
                .filter(|(other, _)| **other != key)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(other, _)| other.clone());
            let Some(oldest) = oldest else {
                break;
            };
            if let Some(gone) = kept.patches.remove(&oldest) {
                kept.bytes -= gone.bytes();
            }
        }
        patch
    }

    /// How many bytes of patches it keeps.
    pub fn bytes(&self) -> usize {
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .bytes
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::photo;
    use super::*;

    /// A part 10 by 10 from `(left, 0)`, halved `halvings` times, 400 bytes of pixels and 100 of
    /// alpha, or a quarter as many for each halving.
    fn part(left: u32, halvings: u32) -> Arc<Part> {
        let side = 10 >> halvings;
        Arc::new(Part {
            bounds: Rect {
                left,
                top: 0,
                width: 10,
                height: 10,
            },
            halvings,
            pixels: FullPixels::Rgba8(RgbaImage::new(side, side)),
            alpha: vec![255; (side * side) as usize],
        })
    }

    /// A patch of a hole of one part, of a photo 100 by 100, halved `halvings` times.
    fn patch(halvings: u32) -> Patch {
        Patch {
            photo: (100, 100),
            part_count: 1,
            parts: vec![part(0, halvings)],
        }
    }

    fn key(made: u64) -> PatchKey {
        PatchKey {
            photo: photo("DSC00001.ARW"),
            made,
        }
    }

    #[test]
    fn shows_the_full_sizes_patch_or_else_the_one_on_the_way() {
        let patches = Patches::default();
        assert!(patches.shown(&key(1)).is_none());
        let halvings = |patches: &Patches| patches.shown(&key(1)).unwrap().parts[0].halvings;
        patches.keep(key(1), patch(2));
        assert_eq!(halvings(&patches), 2);
        assert!(patches.full(&key(1)).is_none());
        // One less halved takes its place; one more doesn't.
        patches.keep(key(1), patch(1));
        patches.keep(key(1), patch(2));
        assert_eq!(halvings(&patches), 1);
        // The full size's takes the place of the one on the way, which goes.
        patches.keep(key(1), patch(0));
        assert_eq!(halvings(&patches), 0);
        assert_eq!(patches.bytes(), 500);
        patches.keep(key(1), patch(1));
        assert_eq!(halvings(&patches), 0);
        assert_eq!(patches.bytes(), 500);
    }

    #[test]
    fn a_hole_of_parts_is_on_the_way_until_every_part_is_filled_at_the_full_size() {
        let patches = Patches::default();
        let of_two = |parts: Vec<Arc<Part>>| Patch {
            photo: (100, 100),
            part_count: 2,
            parts,
        };
        // The first part filled, the second not yet: on the way, not covering all.
        let first = of_two(vec![part(0, 0)]);
        assert!(!first.is_full() && !first.covers_all());
        patches.keep(key(1), first);
        assert!(patches.full(&key(1)).is_none());
        assert_eq!(patches.shown(&key(1)).unwrap().parts.len(), 1);
        // The second on its way takes its place, and one less far on doesn't.
        let second = of_two(vec![part(0, 0), part(50, 2)]);
        assert!(second.covers_all() && !second.is_full());
        patches.keep(key(1), second);
        patches.keep(key(1), of_two(vec![part(0, 0)]));
        patches.keep(key(1), of_two(vec![part(0, 0), part(50, 3)]));
        let shown = patches.shown(&key(1)).unwrap();
        assert_eq!(shown.parts.len(), 2);
        assert_eq!(shown.parts[1].halvings, 2);
        // Both at the full size, it's the fill.
        patches.keep(key(1), of_two(vec![part(0, 0), part(50, 0)]));
        assert!(patches.full(&key(1)).unwrap().is_full());
        assert_eq!(patches.bytes(), 1000);
    }

    #[test]
    fn lets_the_patches_used_longest_ago_go_past_its_budget() {
        // Room for two patches of 500 bytes.
        let patches = Patches::new(1000);
        patches.keep(key(1), patch(0));
        patches.keep(key(2), patch(0));
        patches.full(&key(1));
        patches.keep(key(3), patch(0));
        assert!(patches.full(&key(1)).is_some(), "used since");
        assert!(patches.full(&key(2)).is_none(), "used longest ago");
        assert!(patches.full(&key(3)).is_some());
        assert_eq!(patches.bytes(), 1000);
        // One larger than the budget stays alone.
        let small = Patches::new(100);
        small.keep(key(1), patch(0));
        small.keep(key(2), patch(0));
        assert!(small.full(&key(1)).is_none());
        assert!(small.full(&key(2)).is_some());
    }
}
