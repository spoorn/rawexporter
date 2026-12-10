//! The content-aware fill: a hole in a picture filled from the pixels around it, as removing
//! something from a photo does.
//!
//! The fill built in, [`PatchMatch`], works as Photoshop's first Content-Aware Fill did (Wexler,
//! Shechtman and Irani, 2007, with the PatchMatch of Barnes and others, 2009): it copies patches,
//! squares of the picture 7 pixels across, from around the hole into it, each where it fits best
//! with what's around it.
//!
//! It works up from a small copy of the window it takes its sources from: the window is halved
//! until the hole is about two patches thick, and the hole is started off there ring by ring in
//! from its edge, each pixel copied from the patch most like what's around it (`peel`). At each
//! size the fill takes a few rounds of finding, for each patch over the hole, the patch outside it
//! most like it (`search`), then making each pixel of the hole the mean of what the patches over
//! it say it is, those most like their sources counting most, as do those nearer the hole's edge.
//! The matches found at one size start the next, twice as large, and the smaller sizes compare
//! how busy the full size is there too (`texture_of`). The picture a size gives has each pixel of
//! the hole copied from where the best patch over it copies it from, which keeps the picture's
//! grain where a mean would blur it. Where the places it's copied from meet, the cut is moved to
//! where they're most alike (`recut`), and they're blended over a pixel or two (`said_by`), so
//! the fill has no steps inside it; then the light is evened out where it meets the rest
//! (`blend`).
//!
//! It comes out the same, byte for byte, on any number of threads: its random numbers come from
//! the seed it's given, and its work is shared out in bands of rows the picture's size fixes, each
//! reading what the bands beside it found the round before.
//!
//! [`Lama`] fills with an AI model instead, which makes out what's behind what's taken out.

mod blend;
mod lama;
mod search;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) use self::lama::reads as lama_reads;
pub use self::lama::{Inpaint, Lama, LamaModel, SIDE as LAMA_SIDE};
use self::search::Match;
pub use super::Rect;
use crate::parallel;
use crate::thumbnail::FullPixels;

/// How far a patch reaches from its middle pixel each way: patches are 7 pixels across.
const RADIUS: usize = 3;
/// How many pixels across a patch is.
const SIDE: usize = 2 * RADIUS + 1;
/// The least room, in pixels, the fill takes its sources from on each side of the hole.
const LEAST_MARGIN: u32 = 128;
/// How much room the fill takes its sources from on each side of the hole, in the hole's
/// thickness.
const MARGIN: f64 = 1.5;
/// How far the hole may reach in from its edge, in pixels, at the size the fill starts at: the
/// hole is then about two patches thick.
const START_REACH: f32 = 7.0;
/// The shortest the window's shorter side is halved to, in pixels.
const LEAST_SIDE: usize = 48;
/// How many times more a patch counts in a vote for each pixel its middle is nearer the hole's
/// edge, as one with more of the picture in it is surer: Wexler's γ.
const NEARER: f32 = 1.3;
/// How deep into the hole, in pixels, being nearer its edge counts: deeper, patches count alike,
/// and their weights stay large enough to add up.
const NEARER_WITHIN: f32 = 24.0;
/// How many rows of targets a band has. A sweep's work is shared out in bands, so their number is
/// the picture's to fix, not the threads'.
const BAND_ROWS: usize = 16;
/// How many rounds the size the fill starts at takes at most, where the hole's shape settles,
/// and how many when it's large, as for a long thin hole that's halved little, if at all.
const START_ROUNDS: usize = 12;
const LARGE_START_ROUNDS: usize = 6;
/// How many targets make the size the fill starts at large.
const LARGE_START: usize = 16_384;
/// How many sweeps the first round at the start takes, as its matches start from the peel's.
const START_SWEEPS: usize = 4;
/// How many sweeps the first round at a larger size takes, as its matches start from the size
/// half as large.
const FIRST_SWEEPS: usize = 2;
/// How little, in levels of 255, the hole's samples move on average in a round for a size to need
/// no more.
const SETTLED: f64 = 0.1;
/// How many times a hole's pixels are smoothed after they're started off with no sources, at the
/// size the fill starts at.
const SMOOTHINGS: usize = 6;
/// How many sources a pixel tries at random as the hole is peeled, besides those of its
/// neighbors and those nearer and nearer the best.
const PEEL_TRIES: usize = 32;
/// The least spread of the patches' costs the votes are weighed against, in squared levels a
/// sample, so that patches all alike don't make the weights infinite.
const LEAST_SPREAD: f32 = 0.5;
/// How much a patch's texture counts against its colors, as [`texture_of`] measures it, in
/// levels for each level of change: compared, the differences of its two samples are squared and
/// added to its colors'.
const TEXTURE: f32 = 2.5;
/// The most samples a pixel of a stage has: red, green, blue, alpha and the texture's two.
const MOST_SAMPLES: usize = 6;
/// How many targets, or pixels, are worth a thread of their own.
const PER_THREAD: usize = 4096;
/// The most parts a hole is filled in, one after the other: past it, those nearest each other are
/// filled together, as each of LaMa's takes a second or more.
const MOST_PARTS: usize = 12;
/// The most pieces of a hole told apart one by one: past it, those whose middles lie in one square
/// of the picture are put together first, the squares larger and larger, so a hole of thousands of
/// specks, as the wand can pick, is split quickly.
const MOST_APART: usize = 256;
/// The side, in pixels, of the first squares pieces past [`MOST_APART`] are put together in.
const FIRST_SQUARE: u32 = 64;

/// A hole in a picture: the rectangle it lies in, and for each pixel of that, row by row, whether
/// it's in the hole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    pub bounds: Rect,
    pub inside: Vec<bool>,
}

impl Mask {
    /// Whether the pixel `(x, y)` of `bounds`, from its top left, is in the hole.
    fn has(&self, x: usize, y: usize) -> bool {
        let width = self.bounds.width as usize;
        x < width && self.inside.get(y * width + x).copied().unwrap_or_default()
    }

    /// The mask cut down to the rectangle its hole's pixels lie in, or `None` when it has none.
    pub fn trimmed(self) -> Option<Self> {
        let (width, height) = (self.bounds.width as usize, self.bounds.height as usize);
        let mut span: Option<Span> = None;
        for y in 0..height {
            for x in (0..width).filter(|&x| self.has(x, y)) {
                span = Some(match span {
                    None => Span {
                        left: x,
                        top: y,
                        right: x + 1,
                        bottom: y + 1,
                    },
                    Some(span) => Span {
                        left: span.left.min(x),
                        top: span.top,
                        right: span.right.max(x + 1),
                        bottom: y + 1,
                    },
                });
            }
        }
        let span = span?;
        let inside = (span.top..span.bottom)
            .flat_map(|y| (span.left..span.right).map(move |x| (x, y)))
            .map(|(x, y)| self.has(x, y))
            .collect();
        Some(Self {
            bounds: Rect {
                left: self.bounds.left + span.left as u32,
                top: self.bounds.top + span.top as u32,
                width: span.width() as u32,
                height: span.height() as u32,
            },
            inside,
        })
    }

    /// How thick the hole is, in pixels: twice the furthest any of its pixels is from one outside
    /// it, as near as a chamfer distance says.
    pub fn thickness(&self) -> f64 {
        let (width, height) = (self.bounds.width as usize, self.bounds.height as usize);
        let inside: Vec<bool> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| self.has(x, y))
            .collect();
        let whole = Span {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        let reach = distances_in(&inside, width, whole, true)
            .into_iter()
            .fold(0.0, f32::max);
        2.0 * f64::from(reach)
    }
}

/// The window of a picture `size` a fill of `mask`'s hole takes its sources from: the hole's
/// rectangle with 1.5 times its thickness around it, and at least 128 pixels, within the
/// picture.
pub fn window(mask: &Mask, size: (u32, u32)) -> Rect {
    let margin = ((mask.thickness() * MARGIN).ceil() as u32).max(LEAST_MARGIN);
    mask.bounds.grown(margin, size)
}

/// A rectangle of a picture `size` that holds the [`window`] of any hole within `bounds`, worked
/// out without the hole: a hole is no thicker than its rectangle's shorter side and 2, as its
/// thickness counts a pixel's steps to the nearest outside it.
pub(super) fn window_reads(bounds: Rect, size: (u32, u32)) -> Rect {
    let thickest = f64::from(bounds.width.min(bounds.height) + 2);
    let margin = ((thickest * MARGIN).ceil() as u32).max(LEAST_MARGIN);
    bounds.grown(margin, size)
}

/// `hole` split into the parts a fill fills one after the other, each on its own: its pieces that
/// don't touch, across or at a corner, each put together with those its fill would take from or
/// whose fill would take from it, as `reads` gives the most of the picture a fill of a hole within
/// a rectangle takes from ([`Fill::reads`]), so each part is filled from the picture as it is,
/// with nothing of what's taken out of another. At most [`MOST_PARTS`], those nearest each other
/// put together past that. In turn from the top, then from the left. A hole all of a piece is one
/// part, itself.
pub fn parts(hole: &Mask, reads: impl Fn(Rect) -> Rect) -> Vec<Mask> {
    let runs = runs_of(hole);
    let mut groups = pieces_of(hole, &runs);
    if groups.len() <= 1 {
        return vec![hole.clone()];
    }
    let mut square = FIRST_SQUARE;
    while groups.len() > MOST_APART {
        groups = by_square(groups, square);
        square = square.saturating_mul(2);
    }
    settle(&mut groups, &reads);
    while groups.len() > MOST_PARTS {
        join_nearest(&mut groups);
        settle(&mut groups, &reads);
    }
    groups.sort_by_key(|group| (group.bounds.top, group.bounds.left));
    groups.iter().map(|group| group.mask(hole, &runs)).collect()
}

/// A run of a hole's pixels along a row of its rectangle: the row, and its first pixel and the one
/// past its last, from the rectangle's top left.
#[derive(Debug, Clone, Copy)]
struct Run {
    y: u32,
    from: u32,
    to: u32,
}

/// The runs of `hole`'s pixels, row by row, from the left.
fn runs_of(hole: &Mask) -> Vec<Run> {
    let width = hole.bounds.width as usize;
    let mut runs = Vec::new();
    if width == 0 {
        return runs;
    }
    for (y, row) in hole.inside.chunks_exact(width).enumerate() {
        let mut x = 0;
        while x < width {
            if !row[x] {
                x += 1;
                continue;
            }
            let from = x;
            while x < width && row[x] {
                x += 1;
            }
            runs.push(Run {
                y: y as u32,
                from: from as u32,
                to: x as u32,
            });
        }
    }
    runs
}

/// Pieces of a hole put together, to fill as one: the rectangle of the picture they lie in, and
/// their runs, by their places among the hole's.
#[derive(Debug, Clone)]
struct Group {
    bounds: Rect,
    runs: Vec<usize>,
}

impl Group {
    /// Takes in `other`.
    fn join(&mut self, other: Self) {
        self.bounds = self.bounds.union(other.bounds);
        self.runs.extend(other.runs);
    }

    /// Its pixels of `hole`, whose runs are `runs`, as a mask of the rectangle they lie in.
    fn mask(&self, hole: &Mask, runs: &[Run]) -> Mask {
        let bounds = self.bounds;
        let width = bounds.width as usize;
        let mut inside = vec![false; width * bounds.height as usize];
        for run in self.runs.iter().map(|&at| runs[at]) {
            let y = (hole.bounds.top + run.y - bounds.top) as usize;
            let from = (hole.bounds.left + run.from - bounds.left) as usize;
            let to = (hole.bounds.left + run.to - bounds.left) as usize;
            inside[y * width + from..y * width + to].fill(true);
        }
        Mask { bounds, inside }
    }
}

/// Which of a number of things are joined, as each one's parent, the first of those joined
/// their root.
struct Joins {
    parent: Vec<usize>,
}

impl Joins {
    fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
        }
    }

    /// The first of those `at` is joined with.
    fn root(&mut self, mut at: usize) -> usize {
        while self.parent[at] != at {
            self.parent[at] = self.parent[self.parent[at]];
            at = self.parent[at];
        }
        at
    }

    /// Joins `one` and `other`, saying whether they weren't joined yet.
    fn join(&mut self, one: usize, other: usize) -> bool {
        let (one, other) = (self.root(one), self.root(other));
        if one == other {
            return false;
        }
        self.parent[one.max(other)] = one.min(other);
        true
    }
}

/// The pieces of `hole`, whose runs are `runs`: runs in rows next to each other that touch, across
/// or at a corner, together. In turn as their first runs are.
fn pieces_of(hole: &Mask, runs: &[Run]) -> Vec<Group> {
    let mut joins = Joins::new(runs.len());
    // The runs of the row before this one, as places among `runs`.
    let mut before = 0..0;
    let mut at = 0;
    while at < runs.len() {
        let y = runs[at].y;
        let row = at..at + runs[at..].iter().take_while(|run| run.y == y).count();
        if !before.is_empty() && runs[before.start].y + 1 == y {
            let mut first = before.start;
            for here in row.clone() {
                let run = runs[here];
                // A run that ends before this one starts, a pixel off at a corner, touches none
                // of those after this one either.
                while first < before.end && runs[first].to < run.from {
                    first += 1;
                }
                let touching = runs[first..before.end]
                    .iter()
                    .take_while(|above| above.from <= run.to)
                    .count();
                for above in first..first + touching {
                    joins.join(here, above);
                }
            }
        }
        before = row.clone();
        at = row.end;
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut group_of: HashMap<usize, usize> = HashMap::new();
    for (at, run) in runs.iter().enumerate() {
        let rect = Rect {
            left: hole.bounds.left + run.from,
            top: hole.bounds.top + run.y,
            width: run.to - run.from,
            height: 1,
        };
        let root = joins.root(at);
        match group_of.get(&root) {
            Some(&group) => groups[group].join(Group {
                bounds: rect,
                runs: vec![at],
            }),
            None => {
                group_of.insert(root, groups.len());
                groups.push(Group {
                    bounds: rect,
                    runs: vec![at],
                });
            }
        }
    }
    groups
}

/// `groups` put together by the square of the picture `side` pixels across each one's middle lies
/// in, in turn as the first in each.
fn by_square(groups: Vec<Group>, side: u32) -> Vec<Group> {
    let side = side.max(1);
    let mut joined: Vec<Group> = Vec::new();
    let mut in_square: HashMap<(u32, u32), usize> = HashMap::new();
    for group in groups {
        let bounds = group.bounds;
        let middle = (
            bounds.left + bounds.width / 2,
            bounds.top + bounds.height / 2,
        );
        let square = (middle.0 / side, middle.1 / side);
        match in_square.get(&square) {
            Some(&at) => joined[at].join(group),
            None => {
                in_square.insert(square, joined.len());
                joined.push(group);
            }
        }
    }
    joined
}

/// Puts together the groups of `groups` of which a fill of one would take from another, as `reads`
/// says, again and again, as those put together reach further, until none would.
fn settle(groups: &mut Vec<Group>, reads: &impl Fn(Rect) -> Rect) {
    loop {
        let reach: Vec<Rect> = groups.iter().map(|group| reads(group.bounds)).collect();
        let mut joins = Joins::new(groups.len());
        let mut joined = false;
        for one in 0..groups.len() {
            for other in one + 1..groups.len() {
                if reach[one].overlaps(&groups[other].bounds)
                    || reach[other].overlaps(&groups[one].bounds)
                {
                    joined |= joins.join(one, other);
                }
            }
        }
        if !joined {
            return;
        }
        let mut gathered: Vec<Group> = Vec::new();
        let mut at_root: HashMap<usize, usize> = HashMap::new();
        for (at, group) in std::mem::take(groups).into_iter().enumerate() {
            let root = joins.root(at);
            match at_root.get(&root) {
                Some(&into) => gathered[into].join(group),
                None => {
                    at_root.insert(root, gathered.len());
                    gathered.push(group);
                }
            }
        }
        *groups = gathered;
    }
}

/// Puts together the two of `groups` whose rectangles are nearest each other, the first such.
fn join_nearest(groups: &mut Vec<Group>) {
    // The square of how far apart two rectangles are: 0 where they meet.
    let apart = |one: Rect, other: Rect| {
        let gap = |start: u32, end: u32, from: u32, to: u32| {
            u64::from(from.saturating_sub(end).max(start.saturating_sub(to)))
        };
        let across = gap(one.left, one.right(), other.left, other.right());
        let down = gap(one.top, one.bottom(), other.top, other.bottom());
        across * across + down * down
    };
    let mut nearest: Option<(u64, usize, usize)> = None;
    for one in 0..groups.len() {
        for other in one + 1..groups.len() {
            let distance = apart(groups[one].bounds, groups[other].bounds);
            if nearest.is_none_or(|(least, _, _)| distance < least) {
                nearest = Some((distance, one, other));
            }
        }
    }
    if let Some((_, one, other)) = nearest {
        let other = groups.remove(other);
        groups[one].join(other);
    }
}

/// A picture as a fill works on it: `channels` samples a pixel, red, green and blue, then alpha
/// when there are 4, row by row, each from 0 to 255 as the picture shows it, a 16-bit picture's
/// with the fractions between.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub samples: Vec<f32>,
}

impl Image {
    /// The part of it `width` by `height` from `(left, top)`, within it.
    pub fn part(&self, left: u32, top: u32, width: u32, height: u32) -> Self {
        let (left, top) = (left as usize, top as usize);
        let width = (width as usize).min(self.width.saturating_sub(left));
        let height = (height as usize).min(self.height.saturating_sub(top));
        let samples = (top..top + height)
            .flat_map(|y| {
                let at = (y * self.width + left) * self.channels;
                self.samples[at..at + width * self.channels].iter().copied()
            })
            .collect();
        Self {
            width,
            height,
            channels: self.channels,
            samples,
        }
    }
}

/// What a fill fills: a picture, and which of its pixels are in the hole.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub image: Image,
    /// For each pixel of the picture, row by row, whether it's in the hole.
    pub hole: Vec<bool>,
}

impl Region {
    /// The part `window` of `picture`, with `mask`'s hole in it, to fill: its red, green and
    /// blue, and its alpha too where it has some that isn't opaque.
    pub fn of(picture: &FullPixels, window: Rect, mask: &Mask) -> Self {
        let (picture_width, picture_height) = picture.dimensions();
        let left = window.left.min(picture_width) as usize;
        let top = window.top.min(picture_height) as usize;
        let width = window.right().min(picture_width) as usize - left;
        let height = window.bottom().min(picture_height) as usize - top;
        let channels = if is_transparent(picture, left, top, width, height) {
            4
        } else {
            3
        };
        let mut samples = vec![0.0; width * height * channels];
        let row = width * channels;
        if row > 0 {
            let bytes = samples.len() * size_of::<f32>();
            let threads = parallel::threads(bytes, parallel::BYTES_PER_COPY, parallel::COPYING);
            parallel::in_parallel(&mut samples, row, threads, |first, rows| {
                for (y, out) in (top + first..).zip(rows.chunks_exact_mut(row)) {
                    read_row(picture, left, y, out, channels);
                }
            });
        }
        let mut hole = vec![false; width * height];
        let bounds = mask.bounds;
        for y in 0..bounds.height as usize {
            for x in (0..bounds.width as usize).filter(|&x| mask.has(x, y)) {
                let (x, y) = (bounds.left as usize + x, bounds.top as usize + y);
                if (left..left + width).contains(&x) && (top..top + height).contains(&y) {
                    hole[(y - top) * width + x - left] = true;
                }
            }
        }
        Self {
            image: Image {
                width,
                height,
                channels,
                samples,
            },
            hole,
        }
    }
}

/// Whether any pixel of the part of `picture` `width` by `height` from `(left, top)` isn't
/// opaque.
fn is_transparent(
    picture: &FullPixels,
    left: usize,
    top: usize,
    width: usize,
    height: usize,
) -> bool {
    match picture {
        FullPixels::Rgba8(image) => {
            let stride = image.width() as usize * 4;
            (top..top + height).any(|y| {
                image.as_raw()[y * stride + left * 4..][..width * 4]
                    .chunks_exact(4)
                    .any(|pixel| pixel[3] < u8::MAX)
            })
        }
        FullPixels::Rgb16(_) => false,
        FullPixels::Rgba16(image) => {
            let stride = image.width() as usize * 4;
            (top..top + height).any(|y| {
                image.as_raw()[y * stride + left * 4..][..width * 4]
                    .chunks_exact(4)
                    .any(|pixel| pixel[3] < u16::MAX)
            })
        }
    }
}

/// The samples of `out`'s length from the row `y` of `picture`, from its pixel `left`, as an
/// [`Image`] has them, `channels` a pixel.
fn read_row(picture: &FullPixels, left: usize, y: usize, out: &mut [f32], channels: usize) {
    let pixels = out.chunks_exact_mut(channels);
    match picture {
        FullPixels::Rgba8(image) => {
            let start = (y * image.width() as usize + left) * 4;
            for (out, pixel) in pixels.zip(image.as_raw()[start..].chunks_exact(4)) {
                for (out, &sample) in out.iter_mut().zip(pixel) {
                    *out = f32::from(sample);
                }
            }
        }
        FullPixels::Rgb16(image) => {
            let start = (y * image.width() as usize + left) * 3;
            for (out, pixel) in pixels.zip(image.as_raw()[start..].chunks_exact(3)) {
                for (out, &sample) in out.iter_mut().zip(pixel) {
                    *out = f32::from(sample) / 257.0;
                }
            }
        }
        FullPixels::Rgba16(image) => {
            let start = (y * image.width() as usize + left) * 4;
            for (out, pixel) in pixels.zip(image.as_raw()[start..].chunks_exact(4)) {
                for (out, &sample) in out.iter_mut().zip(pixel) {
                    *out = f32::from(sample) / 257.0;
                }
            }
        }
    }
}

/// Puts the pixels of `region`'s hole, as `filled` has them, into `picture` at `window`, the part
/// of it `region` was made of, rounded to the picture's precision. Its other pixels stay as they
/// are, and so does its alpha where `filled` has none.
pub fn put(picture: &mut FullPixels, window: Rect, region: &Region, filled: &Image) {
    let Image {
        width,
        height,
        channels,
        ..
    } = region.image;
    if (filled.width, filled.height, filled.channels) != (width, height, channels)
        || filled.samples.len() != width * height * channels
    {
        return;
    }
    let (picture_width, picture_height) = picture.dimensions();
    for (at, _) in region
        .hole
        .iter()
        .enumerate()
        .filter(|(_, inside)| **inside)
    {
        let x = window.left + (at % width) as u32;
        let y = window.top + (at / width) as u32;
        if x >= picture_width || y >= picture_height {
            continue;
        }
        let samples = &filled.samples[at * channels..][..channels];
        let level = |sample: f32| (sample.round().clamp(0.0, 255.0)) as u8;
        let deep = |sample: f32| ((sample * 257.0).round().clamp(0.0, 65535.0)) as u16;
        match picture {
            FullPixels::Rgba8(image) => {
                for (out, &sample) in image.get_pixel_mut(x, y).0.iter_mut().zip(samples) {
                    *out = level(sample);
                }
            }
            FullPixels::Rgb16(image) => {
                for (out, &sample) in image.get_pixel_mut(x, y).0.iter_mut().zip(samples) {
                    *out = deep(sample);
                }
            }
            FullPixels::Rgba16(image) => {
                for (out, &sample) in image.get_pixel_mut(x, y).0.iter_mut().zip(samples) {
                    *out = deep(sample);
                }
            }
        }
    }
}

/// A way of filling a hole.
pub trait Fill {
    /// The part of a picture `size` a fill of `mask`'s hole from `seed` takes its sources from,
    /// which [`Region::of`] makes the region it's given of: the fill built in takes [`window`]'s.
    fn window(&self, mask: &Mask, size: (u32, u32), _seed: u64) -> Rect {
        window(mask, size)
    }

    /// A rectangle of a picture `size` that holds the [`Fill::window`] for `seed` of any hole
    /// within `bounds`, worked out from `bounds` alone, so quickly, as [`parts`] splits a hole by
    /// it: the fill built in's is [`window_reads`].
    fn reads(&self, bounds: Rect, size: (u32, u32), _seed: u64) -> Rect {
        window_reads(bounds, size)
    }

    /// `region`'s picture with its hole filled from the rest of it, the same every time for the
    /// same `seed`. `level` is told of each size the hole has been filled at, from the smallest,
    /// and can ask for the picture at that size, as a screen shows the fill sooner. `None` once
    /// `cancel` is set, which the fill looks at between its rounds.
    fn fill(
        &self,
        region: &Region,
        seed: u64,
        cancel: &AtomicBool,
        level: &mut dyn FnMut(&Level<'_>),
    ) -> Option<Image>;
}

/// A size the fill has filled the hole at, on its way up to the picture's own.
pub struct Level<'a> {
    halvings: u32,
    stage: &'a Stage,
    threads: usize,
}

impl Level<'_> {
    /// How many times the picture was halved for this size: 0 at its own.
    pub fn halvings(&self) -> u32 {
        self.halvings
    }

    /// The picture's width and height at this size.
    pub fn size(&self) -> (usize, usize) {
        (self.stage.width, self.stage.height)
    }

    /// The picture at this size with the hole filled as the fill gives it at the full size: each
    /// pixel of the hole copied as the best patch over it says, the places it's copied from
    /// meeting where they're most alike, blended there, the light evened out at its edge.
    pub fn picture(&self) -> Image {
        finish(self.stage, self.threads)
    }
}

/// The fill built in, as the module says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatchMatch {
    /// How many threads it works on at most: it comes out the same on any number.
    pub threads: usize,
}

impl Default for PatchMatch {
    /// As many threads as the computer has cores.
    fn default() -> Self {
        Self {
            threads: std::thread::available_parallelism().map_or(1, |cores| cores.get()),
        }
    }
}

impl Fill for PatchMatch {
    fn fill(
        &self,
        region: &Region,
        seed: u64,
        cancel: &AtomicBool,
        level: &mut dyn FnMut(&Level<'_>),
    ) -> Option<Image> {
        let threads = self.threads.max(1);
        let Image {
            width,
            height,
            channels,
            ref samples,
        } = region.image;
        let whole = width * height;
        if region.hole.len() != whole
            || samples.len() != whole * channels
            || !(1..=4).contains(&channels)
            || !region.hole.contains(&true)
        {
            return Some(region.image.clone());
        }
        let first = Stage::new(
            width,
            height,
            channels,
            samples.clone(),
            region.hole.clone(),
        );
        let mut stages = vec![first];
        while let Some(last) = stages.last()
            && last.reach > START_REACH
            && last.width.min(last.height) / 2 >= LEAST_SIDE
        {
            let halved = last.halved(threads);
            stages.push(halved);
        }
        let mut coarser: Option<Stage> = None;
        while let Some(mut stage) = stages.pop() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let halvings = stages.len();
            let starting = coarser.is_none();
            match coarser.take() {
                None if stage.has_sources() => {
                    let seed = mix(seed, &[halvings as u64]);
                    let taken = peel(&mut stage, seed, threads);
                    search::start_at(&mut stage, &taken, seed, threads);
                }
                None => start_hole(&mut stage),
                Some(coarse) => {
                    start_from(&mut stage, &coarse);
                    if stage.has_sources() {
                        let seed = mix(seed, &[halvings as u64]);
                        if coarse.has_sources() {
                            search::upsample(&mut stage, &coarse, seed, threads);
                        } else {
                            search::scatter(&mut stage, seed, threads);
                        }
                        drop(coarse);
                        vote(&mut stage, threads);
                        search::refresh(&mut stage, threads);
                    }
                }
            }
            if stage.has_sources() {
                let targets = || {
                    stage
                        .boosts
                        .iter()
                        .filter(|boost| boost.is_finite())
                        .count()
                };
                let rounds = match starting {
                    true if targets() > LARGE_START => LARGE_START_ROUNDS,
                    true => START_ROUNDS,
                    false => (3 + halvings).min(6),
                };
                for round in 0..rounds {
                    if cancel.load(Ordering::Relaxed) {
                        return None;
                    }
                    let sweeps = match (round, starting) {
                        (0, true) => START_SWEEPS,
                        (0, false) => FIRST_SWEEPS,
                        _ => 1,
                    };
                    for sweep in 0..sweeps {
                        let seed = mix(seed, &[halvings as u64, round as u64, sweep as u64]);
                        let forward = (round + sweep) % 2 == 0;
                        search::sweep(&mut stage, seed, forward, threads);
                    }
                    let moved = vote(&mut stage, threads);
                    search::refresh(&mut stage, threads);
                    if moved < SETTLED {
                        break;
                    }
                }
            }
            level(&Level {
                halvings: halvings as u32,
                stage: &stage,
                threads,
            });
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            coarser = Some(stage);
        }
        coarser.map(|finest| finish(&finest, threads))
    }
}

/// A rectangle of a stage: from `left` and `top` up to `right` and `bottom`, which it doesn't
/// take in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Span {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Span {
    fn width(&self) -> usize {
        self.right.saturating_sub(self.left)
    }

    fn height(&self) -> usize {
        self.bottom.saturating_sub(self.top)
    }

    fn area(&self) -> usize {
        self.width() * self.height()
    }

    fn contains(&self, x: usize, y: usize) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }

    /// Where its pixel `(x, y)` is among its pixels, row by row.
    fn index(&self, x: usize, y: usize) -> usize {
        (y - self.top) * self.width() + x - self.left
    }

    /// It grown by `by` each way, within a picture `width` by `height`. An empty span stays
    /// empty.
    fn grown(&self, by: usize, width: usize, height: usize) -> Self {
        if self.area() == 0 {
            return *self;
        }
        Self {
            left: self.left.saturating_sub(by),
            top: self.top.saturating_sub(by),
            right: (self.right + by).min(width),
            bottom: (self.bottom + by).min(height),
        }
    }
}

/// The window at one of the sizes the fill works at.
struct Stage {
    width: usize,
    height: usize,
    /// How many samples a pixel has: its colors', then its texture's, if any.
    channels: usize,
    /// How many of them are its colors'.
    colors: usize,
    /// Its pixels: outside the hole as the picture has them at this size, in it as filled so far.
    samples: Vec<f32>,
    hole: Vec<bool>,
    /// Where the hole is.
    hole_span: Span,
    /// The pixels a patch over the hole can have its middle at: the hole's span grown by a
    /// patch's reach.
    near: Span,
    /// For each pixel of `near`, how many of the hole's pixels a patch with its middle there has.
    counts: Vec<u8>,
    /// Where the targets are: the pixels of `near` a whole patch fits around.
    targets: Span,
    /// For each pixel of `targets`, how much more the patch with its middle there counts for being
    /// near the hole's edge, as the logarithm of its weight, or minus infinity when it has none of
    /// the hole: it's no target.
    boosts: Vec<f32>,
    /// How far the hole reaches in from its edge, in pixels.
    reach: f32,
    /// The first source, row by row, for a target that finds none at random.
    first_source: Option<(usize, usize)>,
    /// For each pixel of `targets`, the source found most like the patch with its middle there.
    matches: Vec<Match>,
}

impl Stage {
    /// The stage of a window `width` by `height` with `samples`, `colors` a pixel and any more of
    /// its texture after them, and `hole`.
    fn new(width: usize, height: usize, colors: usize, samples: Vec<f32>, hole: Vec<bool>) -> Self {
        let channels = samples.len() / (width * height).max(1);
        let hole_span = span_of(&hole, width, height);
        let near = hole_span.grown(RADIUS, width, height);
        let counts = counts_in(&hole, width, height, near);
        let targets = Span {
            left: near.left.max(RADIUS),
            top: near.top.max(RADIUS),
            right: near.right.min(width.saturating_sub(RADIUS)),
            bottom: near.bottom.min(height.saturating_sub(RADIUS)),
        };
        let around = hole_span.grown(RADIUS + 1, width, height);
        let distances = distances_in(&hole, width, around, false);
        let reach = distances.iter().copied().fold(0.0, f32::max);
        let mut boosts = vec![f32::NEG_INFINITY; targets.area()];
        for y in targets.top..targets.bottom {
            for x in targets.left..targets.right {
                if counts[near.index(x, y)] > 0 {
                    let distance = distances[around.index(x, y)].min(NEARER_WITHIN);
                    boosts[targets.index(x, y)] = -distance * NEARER.ln();
                }
            }
        }
        let matches = vec![Match::default(); targets.area()];
        let mut stage = Self {
            width,
            height,
            channels,
            colors,
            samples,
            hole,
            hole_span,
            near,
            counts,
            targets,
            boosts,
            reach,
            first_source: None,
            matches,
        };
        stage.first_source = (RADIUS..height.saturating_sub(RADIUS))
            .flat_map(|y| (RADIUS..width.saturating_sub(RADIUS)).map(move |x| (x, y)))
            .find(|&(x, y)| stage.is_source(x, y));
        stage
    }

    /// The stage halved: each pixel the mean of the four under it that are outside the hole, and
    /// in the hole where they all are. Its pixels have a texture after their colors, as
    /// [`texture_of`] measures it from the full size, which halving the stage at the full size
    /// adds and halving one smaller averages.
    fn halved(&self, threads: usize) -> Self {
        let (width, height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let colors = self.colors;
        let channels = colors + 2;
        let under = |x: usize, y: usize| {
            [(0, 0), (1, 0), (0, 1), (1, 1)]
                .into_iter()
                .map(move |(dx, dy)| (2 * x + dx, 2 * y + dy))
                .filter(|&(x, y)| x < self.width && y < self.height)
                .map(|(x, y)| y * self.width + x)
        };
        let mut samples = vec![0.0; width * height * channels];
        let row = width * channels;
        let threads = parallel::threads(width * height, PER_THREAD, threads);
        parallel::in_parallel(&mut samples, row, threads, |first, rows| {
            let mut columns = Vec::new();
            for (y, out) in (first..).zip(rows.chunks_exact_mut(row)) {
                let texture = (self.channels == colors).then(|| texture_of(self, y, &mut columns));
                for (x, pixel) in out.chunks_exact_mut(channels).enumerate() {
                    let mut known = 0_u8;
                    for at in under(x, y).filter(|&at| !self.hole[at]) {
                        known += 1;
                        let samples = &self.samples[at * self.channels..][..self.channels];
                        for (out, sample) in pixel.iter_mut().zip(samples) {
                            *out += sample;
                        }
                    }
                    if known > 0 {
                        for out in &mut pixel[..self.channels] {
                            *out /= f32::from(known);
                        }
                    }
                    if let Some(texture) = &texture {
                        pixel[colors..].copy_from_slice(&texture[x]);
                    }
                }
            }
        });
        let hole = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| under(x, y).all(|at| self.hole[at]))
            .collect();
        Self::new(width, height, self.colors, samples, hole)
    }

    fn has_sources(&self) -> bool {
        self.first_source.is_some()
    }

    /// Whether a patch with its middle at `(x, y)` lies wholly in the window and outside the hole:
    /// a source to copy from.
    fn is_source(&self, x: usize, y: usize) -> bool {
        x >= RADIUS
            && y >= RADIUS
            && x + RADIUS < self.width
            && y + RADIUS < self.height
            && (!self.near.contains(x, y) || self.counts[self.near.index(x, y)] == 0)
    }

    /// Whether the pixel of `targets` at `column` and `row` from its top left is a target.
    fn is_target(&self, column: usize, row: usize) -> bool {
        self.boosts[row * self.targets.width() + column].is_finite()
    }

    /// How unlike the patches with their middles at `target` and `source` are: the sum of the
    /// squares of the differences between their samples, or once that reaches `limit`, as much of
    /// it as was added up by then.
    fn cost(&self, target: (usize, usize), source: (usize, usize), limit: f32) -> f32 {
        let channels = self.channels;
        let stride = self.width * channels;
        let length = SIDE * channels;
        let mut a = ((target.1 - RADIUS) * self.width + target.0 - RADIUS) * channels;
        let mut b = ((source.1 - RADIUS) * self.width + source.0 - RADIUS) * channels;
        let mut total = 0.0;
        for _ in 0..SIDE {
            total += row_cost(&self.samples[a..a + length], &self.samples[b..b + length]);
            if total >= limit {
                break;
            }
            a += stride;
            b += stride;
        }
        total
    }

    /// A source at random, or the first one when a few tries find none; `None` without any.
    fn random_source(&self, random: &mut Random) -> Option<(usize, usize)> {
        let (right, bottom) = (
            self.width.checked_sub(RADIUS + 1)?,
            self.height.checked_sub(RADIUS + 1)?,
        );
        if right < RADIUS || bottom < RADIUS {
            return None;
        }
        (0..32)
            .map(|_| {
                (
                    random.between(RADIUS, right),
                    random.between(RADIUS, bottom),
                )
            })
            .find(|&(x, y)| self.is_source(x, y))
            .or(self.first_source)
    }
}

/// The sum of the squares of the differences between `a`'s samples and `b`'s, in four sums kept
/// apart so that each addition needn't wait for the one before, added up the same way every time.
fn row_cost(a: &[f32], b: &[f32]) -> f32 {
    let (a_fours, a_rest) = a.as_chunks::<4>();
    let (b_fours, b_rest) = b.as_chunks::<4>();
    let mut sums = [0.0_f32; 4];
    for (a, b) in a_fours.iter().zip(b_fours) {
        for ((sum, a), b) in sums.iter_mut().zip(a).zip(b) {
            let difference = a - b;
            *sum += difference * difference;
        }
    }
    for ((sum, a), b) in sums.iter_mut().zip(a_rest).zip(b_rest) {
        let difference = a - b;
        *sum += difference * difference;
    }
    (sums[0] + sums[1]) + (sums[2] + sums[3])
}

/// The rectangle the hole's pixels lie in, of a picture `width` by `height`.
fn span_of(hole: &[bool], width: usize, height: usize) -> Span {
    let mut span: Option<Span> = None;
    for y in 0..height {
        let row = &hole[y * width..][..width];
        let (Some(left), Some(right)) = (
            row.iter().position(|&inside| inside),
            row.iter().rposition(|&inside| inside),
        ) else {
            continue;
        };
        span = Some(match span {
            None => Span {
                left,
                top: y,
                right: right + 1,
                bottom: y + 1,
            },
            Some(span) => Span {
                left: span.left.min(left),
                top: span.top,
                right: span.right.max(right + 1),
                bottom: y + 1,
            },
        });
    }
    span.unwrap_or_default()
}

/// For each pixel of `span`, how many of the hole's pixels a patch with its middle there has, of
/// those within the picture, `width` by `height`.
fn counts_in(hole: &[bool], width: usize, height: usize, span: Span) -> Vec<u8> {
    let outer = span.grown(RADIUS, width, height);
    let stride = outer.width() + 1;
    // How many of the hole's pixels each rectangle of `outer` from its top left has, one row and
    // column larger, so that the first are 0.
    let mut sums = vec![0_u32; stride * (outer.height() + 1)];
    for y in 0..outer.height() {
        let mut row = 0;
        for x in 0..outer.width() {
            row += u32::from(hole[(outer.top + y) * width + outer.left + x]);
            sums[(y + 1) * stride + x + 1] = sums[y * stride + x + 1] + row;
        }
    }
    let mut counts = vec![0; span.area()];
    for y in span.top..span.bottom {
        let (top, bottom) = (
            y.saturating_sub(RADIUS).max(outer.top) - outer.top,
            (y + RADIUS + 1).min(outer.bottom) - outer.top,
        );
        for x in span.left..span.right {
            let (left, right) = (
                x.saturating_sub(RADIUS).max(outer.left) - outer.left,
                (x + RADIUS + 1).min(outer.right) - outer.left,
            );
            let count = sums[bottom * stride + right] + sums[top * stride + left]
                - sums[top * stride + right]
                - sums[bottom * stride + left];
            counts[span.index(x, y)] = count as u8;
        }
    }
    counts
}

/// How far each pixel of `span` is from the nearest pixel outside the hole, in pixels, as a
/// chamfer distance measures it (3 for a step across, 4 for one corner to corner): 0 outside the
/// hole. A pixel beyond the span counts as outside the hole with `beyond_outside`, and as not
/// there at all without.
fn distances_in(hole: &[bool], width: usize, span: Span, beyond_outside: bool) -> Vec<f32> {
    const ACROSS: u32 = 3;
    const CORNER: u32 = 4;
    const FAR: u32 = u32::MAX / 2;
    let (across, down) = (span.width(), span.height());
    let beyond = if beyond_outside { 0 } else { FAR };
    let mut distances: Vec<u32> = (span.top..span.bottom)
        .flat_map(|y| (span.left..span.right).map(move |x| y * width + x))
        .map(|at| if hole[at] { FAR } else { 0 })
        .collect();
    let at = |distances: &[u32], x: usize, y: usize, dx: isize, dy: isize| match (
        x.checked_add_signed(dx),
        y.checked_add_signed(dy),
    ) {
        (Some(x), Some(y)) if x < across && y < down => distances[y * across + x],
        _ => beyond,
    };
    for y in 0..down {
        for x in 0..across {
            let here = distances[y * across + x];
            if here == 0 {
                continue;
            }
            let nearest = [
                at(&distances, x, y, -1, 0) + ACROSS,
                at(&distances, x, y, 0, -1) + ACROSS,
                at(&distances, x, y, -1, -1) + CORNER,
                at(&distances, x, y, 1, -1) + CORNER,
            ]
            .into_iter()
            .fold(here, u32::min);
            distances[y * across + x] = nearest;
        }
    }
    for y in (0..down).rev() {
        for x in (0..across).rev() {
            let here = distances[y * across + x];
            if here == 0 {
                continue;
            }
            let nearest = [
                at(&distances, x, y, 1, 0) + ACROSS,
                at(&distances, x, y, 0, 1) + ACROSS,
                at(&distances, x, y, 1, 1) + CORNER,
                at(&distances, x, y, -1, 1) + CORNER,
            ]
            .into_iter()
            .fold(here, u32::min);
            distances[y * across + x] = nearest;
        }
    }
    distances
        .into_iter()
        .map(|distance| distance as f32 / ACROSS as f32)
        .collect()
}

/// The pixels around `(x, y)`, its eight neighbors, by their places in a picture `width` by
/// `height`.
fn around(x: usize, y: usize, width: usize, height: usize) -> impl Iterator<Item = usize> {
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ]
    .into_iter()
    .filter_map(move |(dx, dy)| {
        let x = x.checked_add_signed(dx).filter(|&x| x < width)?;
        let y = y.checked_add_signed(dy).filter(|&y| y < height)?;
        Some(y * width + x)
    })
}

/// The hole's pixels in rings in from its edge, as an onion's peeled: first those beside a pixel
/// outside the hole, then those beside the first, and so on, by their places in the stage, each
/// ring in rows from the top. Calls `fill` with each ring and whether each pixel is outside the
/// hole or in a ring before it, then counts its pixels as done.
fn by_rings(stage: &mut Stage, mut fill: impl FnMut(&mut Stage, &[usize], &[bool])) {
    let (width, height) = (stage.width, stage.height);
    let span = stage.hole_span;
    let mut done: Vec<bool> = stage.hole.iter().map(|&inside| !inside).collect();
    let mut queued = done.clone();
    let mut ring = Vec::new();
    for y in span.top..span.bottom {
        for x in span.left..span.right {
            let at = y * width + x;
            if !done[at] && around(x, y, width, height).any(|near| done[near]) {
                ring.push(at);
                queued[at] = true;
            }
        }
    }
    while !ring.is_empty() {
        fill(stage, &ring, &done);
        let mut next = Vec::new();
        for &at in &ring {
            done[at] = true;
            for near in around(at % width, at / width, width, height) {
                if !queued[near] {
                    queued[near] = true;
                    next.push(near);
                }
            }
        }
        next.sort_unstable();
        ring = next;
    }
}

/// Starts the hole off at the size the fill starts at, ring by ring in from its edge, as an
/// onion's peeled: each pixel takes the middle of the source whose patch is most like its own
/// where that's outside the hole or started before it, as Criminisi, Pérez and Toyama (2004) and
/// Newson and others (2017) start a hole, which carries edges and stripes on into it. A pixel
/// tries the sources its neighbors took, moved by a pixel, as the search does, some at random,
/// and some nearer and nearer the best, each from a seed of its own from `seed`. Gives the source
/// each pixel of the hole's span took, row by row: none outside the hole, nor for a pixel with
/// nothing to go by, which takes the mean of those around it.
fn peel(stage: &mut Stage, seed: u64, threads: usize) -> Vec<Option<(usize, usize)>> {
    let (width, channels) = (stage.width, stage.channels);
    let span = stage.hole_span;
    let mut taken: Vec<Option<(usize, usize)>> = vec![None; span.area()];
    let mut number = 0_u64;
    by_rings(stage, |stage, ring, done| {
        let mut picks: Vec<Option<(usize, usize)>> = vec![None; ring.len()];
        let view: &Stage = stage;
        let taken_before = &taken;
        let threads = parallel::threads(ring.len(), PER_THREAD / 64, threads);
        parallel::in_parallel(&mut picks, 1, threads, |first, run| {
            for (at, pick) in ring[first..].iter().zip(run) {
                let mut random = Random::new(mix(seed, &[number, *at as u64]));
                *pick = peeled(view, done, taken_before, *at, &mut random);
            }
        });
        for (&at, pick) in ring.iter().zip(picks) {
            let (x, y) = (at % width, at / width);
            match pick {
                Some((source_x, source_y)) => {
                    let source = source_y * width + source_x;
                    stage
                        .samples
                        .copy_within(source * channels..(source + 1) * channels, at * channels);
                    taken[span.index(x, y)] = Some((source_x, source_y));
                }
                None => {
                    let mean = mean_around(stage, &stage.samples, x, y, |near| done[near]);
                    stage.samples[at * channels..][..channels].copy_from_slice(&mean[..channels]);
                }
            }
        }
        number += 1;
    });
    taken
}

/// The source whose patch is most like the patch around the pixel `at` of the hole, where that's
/// `done`, outside the hole or started before it, on average over those pixels: tried from the
/// sources its neighbors in the hole `taken` moved by a pixel, at `random`, and nearer and nearer
/// the best. `None` without sources, or with nothing done around it.
fn peeled(
    stage: &Stage,
    done: &[bool],
    taken: &[Option<(usize, usize)>],
    at: usize,
    random: &mut Random,
) -> Option<(usize, usize)> {
    let (width, height, channels) = (stage.width, stage.height, stage.channels);
    let (x, y) = (at % width, at / width);
    // The pixels of the patch around it that are done, by how far from its middle they are.
    let mut compared = [(0_isize, 0_isize); SIDE * SIDE];
    let mut count = 0;
    for dy in -(RADIUS as isize)..=RADIUS as isize {
        for dx in -(RADIUS as isize)..=RADIUS as isize {
            let (Some(near_x), Some(near_y)) = (x.checked_add_signed(dx), y.checked_add_signed(dy))
            else {
                continue;
            };
            if near_x < width && near_y < height && done[near_y * width + near_x] {
                compared[count] = (dx, dy);
                count += 1;
            }
        }
    }
    let compared = &compared[..count];
    if compared.is_empty() || !stage.has_sources() {
        return None;
    }
    // The sum of the squares of the differences over the pixels compared, or as much of it as
    // reaches `limit`.
    let cost = |(source_x, source_y): (usize, usize), limit: f32| {
        let mut total = 0.0;
        for &(dx, dy) in compared {
            let here = (y.wrapping_add_signed(dy) * width + x.wrapping_add_signed(dx)) * channels;
            let there = (source_y.wrapping_add_signed(dy) * width
                + source_x.wrapping_add_signed(dx))
                * channels;
            total += row_cost(
                &stage.samples[here..here + channels],
                &stage.samples[there..there + channels],
            );
            if total >= limit {
                break;
            }
        }
        total
    };
    let mut best: Option<((usize, usize), f32)> = None;
    let try_source = |candidate: (isize, isize), best: &mut Option<((usize, usize), f32)>| {
        let (Ok(source_x), Ok(source_y)) =
            (usize::try_from(candidate.0), usize::try_from(candidate.1))
        else {
            return;
        };
        if !stage.is_source(source_x, source_y)
            || best.is_some_and(|(source, _)| source == (source_x, source_y))
        {
            return;
        }
        let limit = best.map_or(f32::INFINITY, |(_, cost)| cost);
        let cost = cost((source_x, source_y), limit);
        if cost < limit {
            *best = Some(((source_x, source_y), cost));
        }
    };
    let span = stage.hole_span;
    for near in around(x, y, width, height) {
        let (near_x, near_y) = (near % width, near / width);
        if stage.hole[near]
            && done[near]
            && let Some((source_x, source_y)) = taken[span.index(near_x, near_y)]
        {
            let candidate = (
                (source_x + x) as isize - near_x as isize,
                (source_y + y) as isize - near_y as isize,
            );
            try_source(candidate, &mut best);
        }
    }
    for _ in 0..PEEL_TRIES {
        if let Some((source_x, source_y)) = stage.random_source(random) {
            try_source((source_x as isize, source_y as isize), &mut best);
        }
    }
    let (right, bottom) = (width - 1 - RADIUS, height - 1 - RADIUS);
    let mut reach = width.max(height);
    while reach >= 1 {
        if let Some(((source_x, source_y), _)) = best {
            let candidate = (
                random.between(
                    source_x.saturating_sub(reach).max(RADIUS),
                    (source_x + reach).min(right),
                ),
                random.between(
                    source_y.saturating_sub(reach).max(RADIUS),
                    (source_y + reach).min(bottom),
                ),
            );
            try_source((candidate.0 as isize, candidate.1 as isize), &mut best);
        }
        reach /= 2;
    }
    best.map(|(source, _)| source)
}

/// Starts the hole off at the size the fill starts at when there's nothing to copy from: ring by
/// ring in from its edge, each pixel the mean of those around it that are outside the hole or
/// started before it, then smoothed. A hole with nothing around it stays black.
fn start_hole(stage: &mut Stage) {
    let (width, channels) = (stage.width, stage.channels);
    let span = stage.hole_span;
    by_rings(stage, |stage, ring, done| {
        for &at in ring {
            let mean = mean_around(stage, &stage.samples, at % width, at / width, |near| {
                done[near]
            });
            stage.samples[at * channels..][..channels].copy_from_slice(&mean[..channels]);
        }
    });
    for _ in 0..SMOOTHINGS {
        let before = stage.samples.clone();
        for y in span.top..span.bottom {
            for x in span.left..span.right {
                let at = y * width + x;
                if stage.hole[at] {
                    let mean = mean_around(stage, &before, x, y, |_| true);
                    stage.samples[at * channels..][..channels].copy_from_slice(&mean[..channels]);
                }
            }
        }
    }
}

/// The mean of `samples`, the stage's pixels, around `(x, y)`, of those that `counts` takes by
/// their places, or black when there are none.
fn mean_around(
    stage: &Stage,
    samples: &[f32],
    x: usize,
    y: usize,
    counts: impl Fn(usize) -> bool,
) -> [f32; MOST_SAMPLES] {
    let channels = stage.channels;
    let mut sum = [0.0_f32; MOST_SAMPLES];
    let mut count = 0_u8;
    for near in around(x, y, stage.width, stage.height).filter(|&near| counts(near)) {
        count += 1;
        for (sum, sample) in sum.iter_mut().zip(&samples[near * channels..][..channels]) {
            *sum += sample;
        }
    }
    sum.map(|sum| sum / f32::from(count.max(1)))
}

/// Starts the hole off at a size from the size half as large, `coarse`: each pixel of it as the
/// pixel over it there is, its texture too, if it has one here.
fn start_from(stage: &mut Stage, coarse: &Stage) {
    let channels = stage.channels;
    let span = stage.hole_span;
    for y in span.top..span.bottom {
        for x in span.left..span.right {
            let at = y * stage.width + x;
            if !stage.hole[at] {
                continue;
            }
            let over =
                (y / 2).min(coarse.height - 1) * coarse.width + (x / 2).min(coarse.width - 1);
            stage.samples[at * channels..][..channels]
                .copy_from_slice(&coarse.samples[over * coarse.channels..][..channels]);
        }
    }
}

/// How much each target's patch counts in a vote, as the logarithm of its weight: less the less
/// it's like its source, against how alike the targets and their sources are on the whole, as the
/// cost three in four of them are within says, and more near the hole's edge. Minus infinity for
/// a pixel of `targets` that isn't one.
fn scores(stage: &Stage) -> Vec<f32> {
    let per_patch = (SIDE * SIDE * stage.channels) as f32;
    let mut costs: Vec<f32> = stage
        .matches
        .iter()
        .zip(&stage.boosts)
        .filter(|(_, boost)| boost.is_finite())
        .map(|(found, _)| found.cost / per_patch)
        .collect();
    let spread = match costs.len() {
        0 => LEAST_SPREAD,
        count => {
            *costs
                .select_nth_unstable_by(count * 3 / 4, f32::total_cmp)
                .1
        }
    }
    .max(LEAST_SPREAD);
    stage
        .matches
        .iter()
        .zip(&stage.boosts)
        .map(|(found, &boost)| boost - found.cost / per_patch / (2.0 * spread))
        .collect()
}

/// Calls `each` with each target whose patch is over the pixel `(x, y)`, by its place among the
/// stage's targets, and the pixel of its source that's where the patch has `(x, y)`, by its place
/// in the stage, in the same order every time.
fn over(stage: &Stage, x: usize, y: usize, mut each: impl FnMut(usize, usize)) {
    let targets = stage.targets;
    for row in 0..SIDE {
        let Some(middle_y) = (y + RADIUS).checked_sub(row) else {
            continue;
        };
        if !(targets.top..targets.bottom).contains(&middle_y) {
            continue;
        }
        for column in 0..SIDE {
            let Some(middle_x) = (x + RADIUS).checked_sub(column) else {
                continue;
            };
            if !(targets.left..targets.right).contains(&middle_x) {
                continue;
            }
            let target = targets.index(middle_x, middle_y);
            if !stage.boosts[target].is_finite() {
                continue;
            }
            // The patch has (x, y) at `column` and `row` from its top left, and so does its source.
            let source = stage.matches[target];
            let source_x = source.x as usize + column - RADIUS;
            let source_y = source.y as usize + row - RADIUS;
            each(target, source_y * stage.width + source_x);
        }
    }
}

/// Makes each pixel of the hole the mean of what the patches over it say it is, each counting as
/// [`scores`] says, or as the one it puts first says where none counts at all. Gives how far the
/// colors of the hole's pixels moved, on average, in levels.
fn vote(stage: &mut Stage, threads: usize) -> f64 {
    let scores = scores(stage);
    let weights: Vec<f32> = scores.iter().map(|score| score.exp()).collect();
    let (span, channels, colors) = (stage.hole_span, stage.channels, stage.colors);
    let row = span.width() * channels;
    if row == 0 {
        return 0.0;
    }
    let mut fresh = vec![0.0; span.height() * row];
    let view: &Stage = stage;
    let threads = parallel::threads(span.area(), PER_THREAD, threads);
    let moved = parallel::in_parallel(&mut fresh, row, threads, |first, rows| {
        let mut moved = Vec::new();
        for (y, out) in (span.top + first..).zip(rows.chunks_exact_mut(row)) {
            let (mut distance, mut count) = (0.0_f64, 0_usize);
            for (x, pixel) in (span.left..).zip(out.chunks_exact_mut(channels)) {
                let at = y * view.width + x;
                if !view.hole[at] {
                    continue;
                }
                let mut total = 0.0;
                let mut best: Option<(f32, usize)> = None;
                over(view, x, y, |target, source| {
                    let weight = weights[target];
                    let samples = &view.samples[source * channels..][..channels];
                    for (out, sample) in pixel.iter_mut().zip(samples) {
                        *out += weight * sample;
                    }
                    total += weight;
                    if best.is_none_or(|(score, _)| scores[target] > score) {
                        best = Some((scores[target], source));
                    }
                });
                if total > 0.0 {
                    for out in pixel.iter_mut() {
                        *out /= total;
                    }
                } else if let Some((_, source)) = best {
                    pixel.copy_from_slice(&view.samples[source * channels..][..channels]);
                }
                let was = &view.samples[at * channels..][..colors];
                distance += pixel[..colors]
                    .iter()
                    .zip(was)
                    .map(|(now, was)| f64::from((now - was).abs()))
                    .sum::<f64>();
                count += 1;
            }
            moved.push((distance, count));
        }
        moved
    });
    let (distance, count) = moved
        .into_iter()
        .flatten()
        .fold((0.0, 0), |(distance, count), (row_distance, row_count)| {
            (distance + row_distance, count + row_count)
        });
    for (y, fresh) in (span.top..).zip(fresh.chunks_exact(row)) {
        for (x, pixel) in (span.left..).zip(fresh.chunks_exact(channels)) {
            let at = y * stage.width + x;
            if stage.hole[at] {
                stage.samples[at * channels..][..channels].copy_from_slice(pixel);
            }
        }
    }
    if count == 0 {
        0.0
    } else {
        distance / (count * colors) as f64
    }
}

/// The stage's picture with the hole as the fill gives it: each pixel of it copied from where the
/// best patch over it, as [`scores`] has them, copies it from ([`best_offsets`]), the places
/// meeting where they're most alike ([`recut`]) and blended there ([`said_by`]), then with the
/// light evened out where it meets the rest. Its colors alone, without the texture.
fn finish(stage: &Stage, threads: usize) -> Image {
    let (width, height, channels, colors) =
        (stage.width, stage.height, stage.channels, stage.colors);
    let mut samples = stage.samples.clone();
    if stage.has_sources() {
        let scores = scores(stage);
        let covered = stage.targets.grown(RADIUS, width, height);
        let mut offsets = best_offsets(stage, &scores, covered, threads);
        recut(stage, &mut offsets, covered, threads);
        let said = said_by(stage, &offsets, covered, threads);
        let span = stage.hole_span;
        for y in span.top..span.bottom {
            for x in span.left..span.right {
                let at = y * width + x;
                if stage.hole[at] {
                    samples[at * channels..][..channels]
                        .copy_from_slice(&said[covered.index(x, y) * channels..][..channels]);
                }
            }
        }
        blend::even(stage, &mut samples, &said, covered, threads);
        for y in span.top..span.bottom {
            for x in span.left..span.right {
                let at = y * width + x;
                if stage.hole[at] {
                    for sample in &mut samples[at * channels..][..colors] {
                        *sample = sample.clamp(0.0, 255.0);
                    }
                }
            }
        }
    }
    if colors != channels {
        // Without the texture: each pixel's colors moved down over it, in place.
        for at in 0..width * height {
            samples.copy_within(at * channels..at * channels + colors, at * colors);
        }
        samples.truncate(width * height * colors);
    }
    Image {
        width,
        height,
        channels: colors,
        samples,
    }
}

/// The texture of each pixel of the row `y` of `stage` halved, from `stage`'s colors: how much the
/// lightness changes from one pixel to the next, across and down, on average over the pixels
/// within a patch's reach of the four under it, where both pixels are outside the hole, times
/// [`TEXTURE`]. Compared with the colors at the smaller sizes, as Newson and others (2017)
/// compare it, it keeps a busy part of the picture from being filled from a smooth part, whose
/// colors a blurred start there is more like; halving the stage again averages it, so it's always
/// how busy the full size is. `columns` is room to work in.
fn texture_of(stage: &Stage, y: usize, columns: &mut Vec<[f32; 4]>) -> Vec<[f32; 2]> {
    let (width, height, channels) = (stage.width, stage.height, stage.channels);
    let colors = stage.colors.min(3);
    let lightness =
        |at: usize| stage.samples[at * channels..][..colors].iter().sum::<f32>() / colors as f32;
    // How much the lightness changes to the next pixel across and down, and whether each counts.
    let change = |x: usize, y: usize| -> [f32; 4] {
        let at = y * width + x;
        let mut change = [0.0; 4];
        if stage.hole[at] {
            return change;
        }
        if x + 1 < width && !stage.hole[at + 1] {
            change[0] = (lightness(at + 1) - lightness(at)).abs();
            change[2] = 1.0;
        }
        if y + 1 < height && !stage.hole[at + width] {
            change[1] = (lightness(at + width) - lightness(at)).abs();
            change[3] = 1.0;
        }
        change
    };
    columns.clear();
    columns.resize(width, [0.0; 4]);
    for under_y in (2 * y).saturating_sub(RADIUS)..(2 * y + 2 + RADIUS).min(height) {
        for (x, column) in columns.iter_mut().enumerate() {
            for (sum, change) in column.iter_mut().zip(change(x, under_y)) {
                *sum += change;
            }
        }
    }
    (0..width.div_ceil(2))
        .map(|x| {
            let mut sums = [0.0_f32; 4];
            for column in &columns[(2 * x).saturating_sub(RADIUS)..(2 * x + 2 + RADIUS).min(width)]
            {
                for (sum, value) in sums.iter_mut().zip(column) {
                    *sum += value;
                }
            }
            [
                TEXTURE * sums[0] / sums[2].max(1.0),
                TEXTURE * sums[1] / sums[3].max(1.0),
            ]
        })
        .collect()
}

/// No offset: a pixel no patch is over.
const NO_OFFSET: [i32; 2] = [i32::MIN; 2];

/// Where each pixel of `covered` within a patch's reach of the hole is copied from, row by row, as
/// how far from it that is, across and down: the place the best patch over it, as `scores` puts
/// them, has where it has that pixel, or [`NO_OFFSET`] where none is over it, or it's further.
fn best_offsets(stage: &Stage, scores: &[f32], covered: Span, threads: usize) -> Vec<[i32; 2]> {
    let row = covered.width();
    let mut offsets = vec![NO_OFFSET; covered.area()];
    if row == 0 {
        return offsets;
    }
    let near = stage.near;
    let width = stage.width;
    let threads = parallel::threads(covered.area(), PER_THREAD, threads);
    parallel::in_parallel(&mut offsets, row, threads, |first, rows| {
        for (y, out) in (covered.top + first..).zip(rows.chunks_exact_mut(row)) {
            for (x, offset) in (covered.left..).zip(out.iter_mut()) {
                if !near.contains(x, y) || stage.counts[near.index(x, y)] == 0 {
                    continue;
                }
                let mut best: Option<(f32, usize)> = None;
                over(stage, x, y, |target, from| {
                    if best.is_none_or(|(score, _)| scores[target] > score) {
                        best = Some((scores[target], from));
                    }
                });
                if let Some((_, from)) = best {
                    let (from_x, from_y) = (from % width, from / width);
                    *offset = [from_x as i32 - x as i32, from_y as i32 - y as i32];
                }
            }
        }
    });
    offsets
}

/// The pixel of `stage` at `(x, y)`, by its place, if it's in the stage and outside the hole.
fn known_at(stage: &Stage, x: i32, y: i32) -> Option<usize> {
    if x < 0 || y < 0 || x as usize >= stage.width || y as usize >= stage.height {
        return None;
    }
    let at = y as usize * stage.width + x as usize;
    (!stage.hole[at]).then_some(at)
}

/// How many times at most the pixels where the places a fill copies from meet are each
/// reconsidered.
const RECUTS: usize = 24;
/// How unlike two places are taken to be at a pixel where either has nothing, in levels summed
/// over the colors: as unlike as places 16 levels apart in each of three.
const UNSEEN: f32 = 48.0;

/// Moves where the places the hole's pixels are copied from meet to where they're most alike, as
/// Kwatra and others' (2003) cost of a seam has it: how unlike the two places are at both pixels
/// beside it, summed over the colors. Each pixel of the hole beside a pixel copied from another
/// place takes that place, carried on to it, instead of its own where the seams it's on then cost
/// less, half of them at a time as on a chessboard, each half as the other left them, so a pixel
/// is never reconsidered with one beside it, until none does or [`RECUTS`] times. The pixels
/// beside the hole are as the picture has them. `offsets` are where each pixel of `covered` is
/// copied from, as [`best_offsets`] gives them.
fn recut(stage: &Stage, offsets: &mut [[i32; 2]], covered: Span, threads: usize) {
    let width = stage.width;
    let (channels, colors) = (stage.channels, stage.colors);
    let row = covered.width();
    if row == 0 {
        return;
    }
    // How unlike the places `a` and `b` are from `(x, y)` on.
    let unlike = |x: i32, y: i32, a: [i32; 2], b: [i32; 2]| -> f32 {
        match (
            known_at(stage, x + a[0], y + a[1]),
            known_at(stage, x + b[0], y + b[1]),
        ) {
            (Some(a), Some(b)) => stage.samples[a * channels..][..colors]
                .iter()
                .zip(&stage.samples[b * channels..][..colors])
                .map(|(a, b)| (a - b).abs())
                .sum(),
            _ => UNSEEN,
        }
    };
    // Where each row of `covered` has pixels of the hole, from its left.
    let hole_in_row: Vec<Range<usize>> = (covered.top..covered.bottom)
        .map(|y| {
            let row = &stage.hole[y * width + covered.left..y * width + covered.right];
            match (
                row.iter().position(|&inside| inside),
                row.iter().rposition(|&inside| inside),
            ) {
                (Some(first), Some(last)) => first..last + 1,
                _ => 0..0,
            }
        })
        .collect();
    let threads = parallel::threads(stage.hole_span.area(), PER_THREAD, threads);
    // What the pixels of each row take instead, by their places in `covered`.
    let mut changes: Vec<Vec<(usize, [i32; 2])>> = vec![Vec::new(); covered.height()];
    for _ in 0..RECUTS {
        let mut moved = false;
        for color in 0..2 {
            let now = &*offsets;
            parallel::in_parallel(&mut changes, 1, threads, |first, rows| {
                for (row_at, changes) in (first..).zip(rows.iter_mut()) {
                    changes.clear();
                    let y = covered.top + row_at;
                    for x in hole_in_row[row_at].clone().map(|x| covered.left + x) {
                        let at = covered.index(x, y);
                        let own = now[at];
                        if (x + y) % 2 != color || own == NO_OFFSET || !stage.hole[y * width + x] {
                            continue;
                        }
                        if let Some(better) = better_cut(stage, now, covered, (x, y), &unlike) {
                            changes.push((at, better));
                        }
                    }
                }
            });
            for &(at, offset) in changes.iter().flatten() {
                offsets[at] = offset;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// The place the pixel `(x, y)` of the hole would better be copied from, of those the pixels
/// beside it are copied from, as [`recut`] says, carried on to it; none where its own is best.
/// `unlike` is how unlike two places are from a pixel on.
fn better_cut(
    stage: &Stage,
    offsets: &[[i32; 2]],
    covered: Span,
    (x, y): (usize, usize),
    unlike: &impl Fn(i32, i32, [i32; 2], [i32; 2]) -> f32,
) -> Option<[i32; 2]> {
    let own = offsets[covered.index(x, y)];
    // The pixels beside it, with how far from them the places they're copied from are: a pixel
    // outside the hole is as the picture has it.
    let mut beside = [([0_i32; 2], NO_OFFSET); 4];
    let mut count = 0;
    let mut alike = true;
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        let (near_x, near_y) = (x as i32 + dx, y as i32 + dy);
        let (Ok(near_x), Ok(near_y)) = (usize::try_from(near_x), usize::try_from(near_y)) else {
            continue;
        };
        if !covered.contains(near_x, near_y) {
            continue;
        }
        let other = if stage.hole[near_y * stage.width + near_x] {
            offsets[covered.index(near_x, near_y)]
        } else {
            [0, 0]
        };
        if other == NO_OFFSET {
            continue;
        }
        alike &= other == own;
        beside[count] = ([near_x as i32, near_y as i32], other);
        count += 1;
    }
    if alike {
        return None;
    }
    let beside = &beside[..count];
    let (x, y) = (x as i32, y as i32);
    let cost = |offset: [i32; 2]| -> f32 {
        beside
            .iter()
            .filter(|&&(_, other)| other != offset)
            .map(|&([near_x, near_y], other)| {
                unlike(x, y, offset, other) + unlike(near_x, near_y, offset, other)
            })
            .sum()
    };
    let mut best = (cost(own), own);
    for &(_, other) in beside {
        // A pixel outside the hole is copied from itself, which the hole can't be.
        if other == own || other == [0, 0] || known_at(stage, x + other[0], y + other[1]).is_none()
        {
            continue;
        }
        let cost = cost(other);
        if cost < best.0 {
            best = (cost, other);
        }
    }
    (best.1 != own).then_some(best.1)
}

/// How far, in pixels, the places a fill copies from are blended where they meet: the σ of the
/// Gaussian each pixel takes in the places the pixels around it are copied from by, and how far
/// it reaches.
const FEATHER: f32 = 1.5;
const FEATHER_REACH: usize = 3;

/// What the fill says each pixel of `covered` within a patch's reach of the hole is, row by row,
/// or NaN where nothing does: as the place `offsets` says it's copied from has it, and where a
/// pixel within [`FEATHER_REACH`] is copied from another place, blended with what that place
/// has there, by a Gaussian of how far that pixel is, so the places meet without a step. A pixel
/// all of whose neighbors are copied from the same place as it, or from places alike there, is
/// that place's pixel exactly, its grain as it was.
fn said_by(stage: &Stage, offsets: &[[i32; 2]], covered: Span, threads: usize) -> Vec<f32> {
    let channels = stage.channels;
    let row = covered.width() * channels;
    let mut said = vec![f32::NAN; covered.height() * row];
    if row == 0 {
        return said;
    }
    let reach = FEATHER_REACH as i32;
    let weights: Vec<([i32; 2], f32)> = (-reach..=reach)
        .flat_map(|dy| (-reach..=reach).map(move |dx| [dx, dy]))
        .map(|[dx, dy]| {
            let distance = (dx * dx + dy * dy) as f32;
            ([dx, dy], (-distance / (2.0 * FEATHER * FEATHER)).exp())
        })
        .collect();
    let threads = parallel::threads(covered.area(), PER_THREAD, threads);
    parallel::in_parallel(&mut said, row, threads, |first, rows| {
        let mut sum = [0.0_f32; MOST_SAMPLES];
        for (y, out) in (covered.top + first..).zip(rows.chunks_exact_mut(row)) {
            for (x, pixel) in (covered.left..).zip(out.chunks_exact_mut(channels)) {
                let own = offsets[covered.index(x, y)];
                let (x, y) = (x as i32, y as i32);
                let Some(own_at) = (own != NO_OFFSET)
                    .then(|| known_at(stage, x + own[0], y + own[1]))
                    .flatten()
                else {
                    continue;
                };
                let own_samples = &stage.samples[own_at * channels..][..channels];
                let mut alike = true;
                let mut total = 0.0;
                sum.fill(0.0);
                for &([dx, dy], weight) in &weights {
                    let (near_x, near_y) = (x + dx, y + dy);
                    if near_x < covered.left as i32
                        || near_y < covered.top as i32
                        || near_x >= covered.right as i32
                        || near_y >= covered.bottom as i32
                    {
                        continue;
                    }
                    let other = offsets[covered.index(near_x as usize, near_y as usize)];
                    if other == NO_OFFSET {
                        continue;
                    }
                    alike &= other == own;
                    // What the place that pixel is copied from has where this one is.
                    let Some(from) = known_at(stage, x + other[0], y + other[1]) else {
                        continue;
                    };
                    // As much more or less than what its own place has, so that places alike
                    // give it exactly.
                    let sample = &stage.samples[from * channels..][..channels];
                    for ((sum, sample), own) in sum.iter_mut().zip(sample).zip(own_samples) {
                        *sum += weight * (sample - own);
                    }
                    total += weight;
                }
                if alike {
                    pixel.copy_from_slice(own_samples);
                } else {
                    for ((out, sum), own) in pixel.iter_mut().zip(&sum).zip(own_samples) {
                        *out = own + sum / total;
                    }
                }
            }
        }
    });
    said
}

/// Random numbers from a seed, by SplitMix64: quick, and plenty to choose where to look.
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// A number from `low` to `high`, both taken in.
    fn between(&mut self, low: usize, high: usize) -> usize {
        low + (self.next() % (high - low + 1) as u64) as usize
    }
}

/// A seed of its own from `seed` for what `parts` number, as a round and a band.
fn mix(seed: u64, parts: &[u64]) -> u64 {
    parts.iter().fold(Random::new(seed).next(), |mixed, &part| {
        Random::new(mixed ^ part).next()
    })
}

#[cfg(test)]
mod tests {
    use image::{Rgb, Rgba, RgbaImage};

    use super::*;
    use crate::thumbnail::{Rgb16Image, Rgba16Image};

    fn rect(left: u32, top: u32, width: u32, height: u32) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    /// A hole of the rectangles `holes`, within the rectangle they lie in.
    fn mask_of(holes: &[Rect]) -> Mask {
        let bounds = holes.iter().copied().reduce(Rect::union).unwrap();
        let width = bounds.width as usize;
        let mut inside = vec![false; width * bounds.height as usize];
        for hole in holes {
            for y in hole.top..hole.bottom() {
                for x in hole.left..hole.right() {
                    inside[(y - bounds.top) as usize * width + (x - bounds.left) as usize] = true;
                }
            }
        }
        Mask { bounds, inside }
    }

    /// The pixels of `mask`'s hole, in the picture, in turn.
    fn pixels_of(mask: &Mask) -> Vec<(u32, u32)> {
        let width = mask.bounds.width as usize;
        let mut pixels: Vec<(u32, u32)> = (mask.inside.iter().enumerate())
            .filter(|(_, inside)| **inside)
            .map(|(at, _)| {
                let x = mask.bounds.left + (at % width) as u32;
                (x, mask.bounds.top + (at / width) as u32)
            })
            .collect();
        pixels.sort_unstable();
        pixels
    }

    /// Checks that `parts` hold each of `hole`'s pixels once, and that none takes from another, as
    /// `reads` says.
    fn check_parts(hole: &Mask, parts: &[Mask], reads: impl Fn(Rect) -> Rect) {
        let mut all: Vec<(u32, u32)> = parts.iter().flat_map(pixels_of).collect();
        all.sort_unstable();
        assert_eq!(all, pixels_of(hole));
        for (at, one) in parts.iter().enumerate() {
            for other in &parts[at + 1..] {
                assert!(
                    !reads(one.bounds).overlaps(&other.bounds)
                        && !reads(other.bounds).overlaps(&one.bounds),
                    "{:?} and {:?} take from each other",
                    one.bounds,
                    other.bounds
                );
            }
        }
    }

    #[test]
    fn a_hole_splits_into_parts_far_enough_apart_to_fill_each_on_its_own() {
        let size = (4000, 3000);
        let reads = |bounds: Rect| window_reads(bounds, size);
        // Of a piece, it's one part, itself.
        let one = mask_of(&[rect(100, 100, 50, 50), rect(150, 120, 30, 10)]);
        assert_eq!(parts(&one, reads), std::slice::from_ref(&one));
        // Far apart, each square is a part, in turn from the top.
        let far = mask_of(&[rect(3000, 2000, 40, 40), rect(100, 100, 40, 40)]);
        let split = parts(&far, reads);
        let bounds: Vec<Rect> = split.iter().map(|part| part.bounds).collect();
        assert_eq!(bounds, [rect(100, 100, 40, 40), rect(3000, 2000, 40, 40)]);
        check_parts(&far, &split, reads);
        // Near, a fill of either would take from the other: one part.
        let near = mask_of(&[rect(100, 100, 40, 40), rect(200, 100, 40, 40)]);
        assert_eq!(parts(&near, reads).len(), 1);
        // Through one between them, those further apart are one part too.
        let chained = mask_of(&[
            rect(100, 100, 40, 40),
            rect(260, 100, 40, 40),
            rect(420, 100, 40, 40),
            rect(3000, 100, 40, 40),
        ]);
        let split = parts(&chained, reads);
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].bounds, rect(100, 100, 360, 40));
        check_parts(&chained, &split, reads);
    }

    #[test]
    fn pieces_touching_at_a_corner_are_one() {
        // Taking from nothing round a hole, only touching pieces are one part.
        let itself = |bounds: Rect| bounds;
        let corner = mask_of(&[rect(10, 10, 10, 10), rect(20, 20, 10, 10)]);
        assert_eq!(parts(&corner, itself).len(), 1);
        let apart = mask_of(&[rect(10, 10, 10, 10), rect(21, 20, 10, 10)]);
        let split = parts(&apart, itself);
        assert_eq!(split.len(), 2);
        check_parts(&apart, &split, itself);
    }

    #[test]
    fn many_specks_are_put_together_into_at_most_the_most_parts() {
        let itself = |bounds: Rect| bounds;
        // 70 specks far apart: the nearest are put together.
        let specks: Vec<Rect> = (0..7)
            .flat_map(|row| (0..10).map(move |column| rect(column * 400, row * 400, 3, 3)))
            .collect();
        let hole = mask_of(&specks);
        let split = parts(&hole, itself);
        // Those put together may then lie round another, which joins them.
        assert!((2..=MOST_PARTS).contains(&split.len()), "{}", split.len());
        check_parts(&hole, &split, itself);
        // Thousands, as the wand can pick: put together by where they lie first.
        let dust: Vec<Rect> = (0..50)
            .flat_map(|row| {
                (0..60).map(move |column| rect(column * 50 + row % 7, row * 50 + column % 5, 2, 2))
            })
            .collect();
        let hole = mask_of(&dust);
        let split = parts(&hole, itself);
        assert!((2..=MOST_PARTS).contains(&split.len()), "{}", split.len());
        check_parts(&hole, &split, itself);
        // A fill taking 128 pixels round each takes from them all: one part.
        let reads = |bounds: Rect| window_reads(bounds, (3000, 2500));
        assert_eq!(parts(&hole, reads).len(), 1);
    }

    /// A region `width` by `height` painted as `paint` says, with the hole `hole` says.
    fn region(
        width: usize,
        height: usize,
        paint: impl Fn(usize, usize) -> [f32; 3],
        hole: impl Fn(usize, usize) -> bool,
    ) -> Region {
        let mut samples = Vec::with_capacity(width * height * 3);
        let mut inside = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                samples.extend(paint(x, y));
                inside.push(hole(x, y));
            }
        }
        Region {
            image: Image {
                width,
                height,
                channels: 3,
                samples,
            },
            hole: inside,
        }
    }

    /// Whether `(x, y)` is in the disc around `middle` of `radius`.
    fn disc(middle: (f64, f64), radius: f64) -> impl Fn(usize, usize) -> bool {
        move |x, y| (x as f64 - middle.0).hypot(y as f64 - middle.1) <= radius
    }

    /// A texture with no two patches alike, the same every time.
    fn texture(x: usize, y: usize) -> [f32; 3] {
        let level = ((x * 7919 + y * 104_729 + (x * y) % 97) % 251) as f32;
        [level, (level * 3.0) % 255.0, 255.0 - level]
    }

    /// `region` filled by the fill built in on `threads`.
    fn filled(region: &Region, threads: usize) -> Image {
        PatchMatch { threads }
            .fill(region, 7, &AtomicBool::new(false), &mut |_| {})
            .unwrap()
    }

    /// The samples of `image`'s pixel `(x, y)`.
    fn pixel(image: &Image, x: usize, y: usize) -> &[f32] {
        &image.samples[(y * image.width + x) * image.channels..][..image.channels]
    }

    /// Whether every pixel of `filled`, a fill of `region`, is within `levels` of what `expected`
    /// says it is.
    fn is_near(filled: &Image, expected: impl Fn(usize, usize) -> [f32; 3], levels: f32) -> bool {
        (0..filled.height).all(|y| {
            (0..filled.width).all(|x| {
                let near = pixel(filled, x, y)
                    .iter()
                    .zip(expected(x, y))
                    .all(|(got, expected)| (got - expected).abs() <= levels);
                if !near {
                    eprintln!(
                        "({x}, {y}): {:?}, not {:?}",
                        pixel(filled, x, y),
                        expected(x, y)
                    );
                }
                near
            })
        })
    }

    #[test]
    fn a_hole_in_a_flat_color_comes_out_that_color() {
        let region = region(64, 48, |_, _| [120.0, 80.0, 40.0], disc((30.0, 22.0), 9.0));
        let filled = filled(&region, 4);
        assert!(is_near(&filled, |_, _| [120.0, 80.0, 40.0], 0.0));
    }

    #[test]
    fn stripes_carry_on_through_the_hole() {
        let stripe = |x: usize| {
            if (x / 5).is_multiple_of(2) {
                200.0
            } else {
                40.0
            }
        };
        let paint = |x: usize, _| [stripe(x), stripe(x) / 2.0, 90.0];
        let region = region(96, 72, paint, disc((47.0, 35.0), 10.0));
        let filled = filled(&region, 4);
        assert!(is_near(&filled, paint, 1.0));
    }

    #[test]
    fn a_smooth_gradient_has_no_seam() {
        // A sky lighter toward the bottom, with a hole in it.
        let paint = |_, y: usize| {
            let level = 60.0 + y as f32 * 1.5;
            [level, level * 0.9, 200.0]
        };
        let region = region(120, 90, paint, disc((60.0, 45.0), 14.0));
        let filled = filled(&region, 4);
        assert!(is_near(&filled, paint, 1.5));
    }

    #[test]
    fn a_hole_at_the_pictures_edge_fills() {
        // In the top left corner, and all along the right edge.
        let hole = |x: usize, y: usize| (x < 12 && y < 9) || x >= 70;
        let flat = region(80, 60, |_, _| [10.0, 200.0, 30.0], hole);
        assert!(is_near(&filled(&flat, 4), |_, _| [10.0, 200.0, 30.0], 0.0));
        // Stripes across, which carry on to the edges.
        let stripe = |y: usize| {
            if (y / 4).is_multiple_of(2) {
                220.0
            } else {
                30.0
            }
        };
        let paint = |_, y: usize| [stripe(y), 128.0, stripe(y)];
        let striped = region(80, 60, paint, hole);
        assert!(is_near(&filled(&striped, 4), paint, 1.0));
    }

    /// A stage `width` by `height` of three colors, each pixel a grey `paint` says, with the
    /// hole `hole` says, and its pixels within a patch's reach of the hole, each copied from
    /// nowhere yet.
    fn stage_of(
        width: usize,
        height: usize,
        paint: impl Fn(usize, usize) -> f32,
        hole: impl Fn(usize, usize) -> bool,
    ) -> (Stage, Span, Vec<[i32; 2]>) {
        let samples = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| [paint(x, y); 3])
            .collect();
        let hole = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| hole(x, y))
            .collect();
        let stage = Stage::new(width, height, 3, samples, hole);
        let covered = stage.targets.grown(RADIUS, width, height);
        let offsets = vec![NO_OFFSET; covered.area()];
        (stage, covered, offsets)
    }

    #[test]
    fn where_two_places_meet_they_blend_and_elsewhere_are_copied_exactly() {
        // A hole down the middle, its left half copied from a grey of 50 on the left, its right
        // half from one of 150 on the right.
        let paint = |x: usize, _| if x < 20 { 50.0 } else { 150.0 };
        let (stage, covered, mut offsets) = stage_of(40, 20, paint, |x, _| (15..25).contains(&x));
        for y in 0..20 {
            for x in 15..25 {
                offsets[covered.index(x, y)] = if x < 20 { [-12, 0] } else { [12, 0] };
            }
        }

        let said = said_by(&stage, &offsets, covered, 1);

        let level = |x: usize| said[covered.index(x, 10) * 3];
        // Beyond the blend's reach of where they meet, each is its place exactly.
        assert_eq!(level(16), 50.0);
        assert_eq!(level(23), 150.0);
        // Nearer, it goes from one to the other evenly, half way between them where they meet.
        let levels: Vec<f32> = (16..=23).map(level).collect();
        assert!(
            levels.windows(2).all(|pair| pair[0] < pair[1]),
            "{levels:?}"
        );
        assert!((level(19) + level(20) - 200.0).abs() < 1e-3, "{levels:?}");
        assert!(level(19) > 50.0 && level(19) < 100.0, "{levels:?}");

        // Places alike where they meet give each pixel exactly.
        let (stage, covered, _) = stage_of(40, 20, |_, _| 80.0, |x, _| (15..25).contains(&x));
        let said = said_by(&stage, &offsets, covered, 1);
        for x in 15..25 {
            assert_eq!(said[covered.index(x, 10) * 3], 80.0);
        }
    }

    #[test]
    fn a_cut_moves_to_where_the_places_on_either_side_are_most_alike() {
        // A hole down the middle, from 20 to 40 across, copied from a flat grey on the left or
        // from a grey on the right lighter the further from its 51st column: copied, the two
        // are alike only at the hole's 31st.
        let paint = |x: usize, _| match x {
            0..20 => 100.0,
            40.. => 100.0 + 8.0 * (x as f32 - 51.0).abs(),
            _ => 0.0,
        };
        let (stage, covered, mut offsets) = stage_of(60, 12, paint, |x, _| (20..40).contains(&x));
        let (left, right) = ([-20, 0], [20, 0]);
        // Where they meet starts as a step: at the 25th column in the top half, the 38th below.
        for y in 0..12 {
            let meet = if y < 6 { 25 } else { 38 };
            for x in 20..40 {
                offsets[covered.index(x, y)] = if x < meet { left } else { right };
            }
        }

        let start = offsets.clone();
        recut(&stage, &mut offsets, covered, 4);

        for y in 0..12 {
            let row: Vec<[i32; 2]> = (20..40).map(|x| offsets[covered.index(x, y)]).collect();
            let meet = 20 + row.iter().position(|&offset| offset == right).unwrap();
            assert!((30..=32).contains(&meet), "row {y} meets at {meet}");
            assert!(
                row[meet - 20..].iter().all(|&offset| offset == right),
                "row {y}"
            );
        }
        // The same on one thread; and with nothing left to move, nothing moves.
        let mut alone = start;
        recut(&stage, &mut alone, covered, 1);
        assert_eq!(alone, offsets);
        recut(&stage, &mut alone, covered, 4);
        assert_eq!(alone, offsets);
    }

    #[test]
    fn comes_out_the_same_on_any_number_of_threads_and_every_time() {
        let region = region(400, 300, texture, disc((200.0, 150.0), 50.0));
        let one = filled(&region, 1);
        assert!(one != region.image, "the hole is filled");
        assert!(one == filled(&region, 16), "on 16 threads");
        assert!(one == filled(&region, 1), "again");
        // Another seed, another fill.
        let other = PatchMatch { threads: 4 }
            .fill(&region, 8, &AtomicBool::new(false), &mut |_| {})
            .unwrap();
        assert!(one != other);
    }

    #[test]
    fn tells_of_each_size_from_the_smallest() {
        let region = region(400, 300, texture, disc((200.0, 150.0), 60.0));
        let mut sizes = Vec::new();
        let mut last = None;
        let filled = PatchMatch { threads: 4 }
            .fill(&region, 7, &AtomicBool::new(false), &mut |level| {
                let picture = level.picture();
                assert_eq!((picture.width, picture.height), level.size());
                sizes.push((level.halvings(), level.size()));
                last = Some(picture);
            })
            .unwrap();
        assert_eq!(sizes, [(2, (100, 75)), (1, (200, 150)), (0, (400, 300))]);
        assert!(last == Some(filled), "the full size's picture is the fill");
    }

    #[test]
    fn stops_once_cancelled() {
        let region = region(200, 150, texture, disc((100.0, 75.0), 30.0));
        let fill = PatchMatch { threads: 4 };
        assert!(
            fill.fill(&region, 7, &AtomicBool::new(true), &mut |_| {})
                .is_none()
        );
        // Cancelled once the first size is filled.
        let cancel = AtomicBool::new(false);
        let mut sizes = 0;
        let made = fill.fill(&region, 7, &cancel, &mut |_| {
            sizes += 1;
            cancel.store(true, Ordering::Relaxed);
        });
        assert!(made.is_none());
        assert_eq!(sizes, 1);
    }

    #[test]
    fn copes_with_no_hole_and_nothing_but_hole() {
        let picture = region(20, 10, texture, |_, _| false);
        assert!(filled(&picture, 2) == picture.image);
        // Nothing to copy from, and less than a patch: it fills, with something.
        let all = region(20, 10, texture, |_, _| true);
        assert_eq!(filled(&all, 2).samples.len(), 600);
        let thin = region(5, 40, texture, |_, y| y > 10);
        let filled = filled(&thin, 2);
        assert!(
            filled
                .samples
                .iter()
                .all(|sample| (0.0..=255.0).contains(sample))
        );
    }

    #[test]
    fn a_hole_is_as_thick_as_its_widest_part() {
        // A bar 9 pixels high, however long, and a disc 41 across, whose diagonals a chamfer
        // distance takes as a little shorter.
        let bar = Mask {
            bounds: Rect {
                left: 3,
                top: 4,
                width: 100,
                height: 9,
            },
            inside: vec![true; 900],
        };
        assert!(
            (9.0..=11.0).contains(&bar.thickness()),
            "{}",
            bar.thickness()
        );
        let round = disc((20.0, 20.0), 20.0);
        let disc = Mask {
            bounds: Rect {
                left: 0,
                top: 0,
                width: 41,
                height: 41,
            },
            inside: (0..41 * 41).map(|at| round(at % 41, at / 41)).collect(),
        };
        let thickness = disc.thickness();
        assert!((38.0..=43.0).contains(&thickness), "{thickness}");
    }

    #[test]
    fn the_window_is_around_the_hole_within_the_picture() {
        let square = |left, top, side: u32| Mask {
            bounds: Rect {
                left,
                top,
                width: side,
                height: side,
            },
            inside: vec![true; (side * side) as usize],
        };
        // 30 pixels thick wants 45 around it, but takes the least, 128.
        assert_eq!(
            window(&square(500, 300, 30), (2000, 1000)),
            Rect {
                left: 372,
                top: 172,
                width: 286,
                height: 286
            }
        );
        // 200 thick takes 300 around it, within the picture.
        assert_eq!(
            window(&square(100, 600, 200), (2000, 1000)),
            Rect {
                left: 0,
                top: 300,
                width: 600,
                height: 700
            }
        );
    }

    #[test]
    fn a_mask_is_trimmed_to_its_hole() {
        let mut inside = vec![false; 50];
        inside[2 * 10 + 3] = true;
        inside[3 * 10 + 6] = true;
        let mask = Mask {
            bounds: Rect {
                left: 100,
                top: 50,
                width: 10,
                height: 5,
            },
            inside,
        };
        let trimmed = mask.trimmed().unwrap();
        assert_eq!(
            trimmed.bounds,
            Rect {
                left: 103,
                top: 52,
                width: 4,
                height: 2
            }
        );
        assert_eq!(
            trimmed.inside,
            [true, false, false, false, false, false, false, true]
        );
        let empty = Mask {
            bounds: Rect::default(),
            inside: Vec::new(),
        };
        assert_eq!(empty.trimmed(), None);
    }

    #[test]
    fn a_region_goes_back_into_its_picture_at_its_precision() {
        let mask = Mask {
            bounds: Rect {
                left: 10,
                top: 5,
                width: 4,
                height: 3,
            },
            inside: vec![true; 12],
        };
        let window = Rect {
            left: 8,
            top: 4,
            width: 10,
            height: 6,
        };
        let opaque = RgbaImage::from_fn(40, 30, |x, y| Rgba([x as u8, y as u8, 7, 255]));
        let region = Region::of(&FullPixels::Rgba8(opaque.clone()), window, &mask);
        assert_eq!((region.image.width, region.image.height), (10, 6));
        assert_eq!(region.image.channels, 3, "no alpha");
        assert_eq!(pixel(&region.image, 2, 1), [10.0, 5.0, 7.0]);
        assert_eq!(region.hole.iter().filter(|&&inside| inside).count(), 12);
        assert!(region.hole[10 + 2] && !region.hole[10 + 1]);
        let mut filled = region.image.clone();
        filled.samples.fill(99.6);
        let mut picture = FullPixels::Rgba8(opaque);
        put(&mut picture, window, &region, &filled);
        let FullPixels::Rgba8(picture) = picture else {
            unreachable!()
        };
        assert_eq!(picture.get_pixel(10, 5).0, [100, 100, 100, 255]);
        assert_eq!(
            picture.get_pixel(9, 5).0,
            [9, 5, 7, 255],
            "outside the hole"
        );

        // A 16-bit picture keeps the levels between the 8-bit ones.
        let deep = Rgb16Image::from_fn(40, 30, |x, _| Rgb([1000 + x as u16, 0, 65535]));
        let region = Region::of(&FullPixels::Rgb16(deep.clone()), window, &mask);
        assert_eq!(pixel(&region.image, 0, 0)[0], 1008.0 / 257.0);
        let mut picture = FullPixels::Rgb16(deep);
        put(&mut picture, window, &region, &region.image);
        let FullPixels::Rgb16(picture) = picture else {
            unreachable!()
        };
        assert_eq!(picture.get_pixel(11, 6).0, [1011, 0, 65535], "as it was");

        // Alpha that isn't opaque is filled with the colors.
        let clear = Rgba16Image::from_fn(40, 30, |x, _| {
            Rgba([0, 0, 0, if x == 9 { 0 } else { 65535 }])
        });
        let region = Region::of(&FullPixels::Rgba16(clear.clone()), window, &mask);
        assert_eq!(region.image.channels, 4);
        let mut filled = region.image.clone();
        filled.samples.fill(255.0);
        let mut picture = FullPixels::Rgba16(clear);
        put(&mut picture, window, &region, &filled);
        let FullPixels::Rgba16(picture) = picture else {
            unreachable!()
        };
        assert_eq!(picture.get_pixel(12, 7).0, [65535; 4]);
    }
}
