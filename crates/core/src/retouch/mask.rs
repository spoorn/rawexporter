//! An area drawn at a size: how much of each pixel it covers, from 0 to 1. A lasso is filled as
//! the non-zero winding rule says, so every loop of one that crosses itself is inside, at four
//! rows of samples to a pixel's row, each taking in exactly as much of each pixel as its spans
//! cross; the shapes are added and taken away in turn, then the edge is feathered by blurring the
//! coverage. A Remove's hole is every pixel the area covers at all, grown by an exact Euclidean
//! distance (Felzenszwalb and Huttenlocher's).

use super::blur::{self, boxes};
use super::fill::{self, Image};
use super::{Area, Op, Rect, Shape};

/// How many rows of samples a row of pixels is covered by.
const SUBROWS: usize = 4;
/// The least σ, in pixels, a feather blurs the edge by: less does nothing worth seeing.
const LEAST_FEATHER: f64 = 0.3;

/// How much of each pixel of a rectangle of a picture an area covers, from 0 to 1, row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Coverage {
    pub bounds: Rect,
    pub alpha: Vec<f32>,
}

impl Area {
    /// How much of each pixel of a picture of the whole photo, upright, `width` by `height`, the
    /// area covers, within the rectangle it lies in, or `None` when it covers none of it.
    pub fn mask(&self, width: u32, height: u32) -> Option<Coverage> {
        let size = (f64::from(width), f64::from(height));
        let sigma = f64::from(self.feather.max(0.0)) * size.0.max(size.1);
        let feathered = sigma.is_finite() && sigma >= LEAST_FEATHER;
        let reach = if feathered {
            blur::reach(boxes(sigma)) as u32
        } else {
            0
        };
        let long = size.0.max(size.1);
        let shapes: Vec<(Op, InPixels)> = self
            .shapes
            .iter()
            .filter_map(|(op, shape)| Some((*op, InPixels::of(shape, size, long)?)))
            .collect();
        // Only what's added can make the area larger.
        let mut edges: Option<(f64, f64, f64, f64)> = None;
        for (_, shape) in shapes.iter().filter(|(op, _)| *op == Op::Add) {
            let (left, top, right, bottom) = shape.edges();
            edges = Some(match edges {
                None => (left, top, right, bottom),
                Some(edges) => (
                    edges.0.min(left),
                    edges.1.min(top),
                    edges.2.max(right),
                    edges.3.max(bottom),
                ),
            });
        }
        let (left, top, right, bottom) = edges?;
        let within = |at: f64, length: f64| at.clamp(0.0, length);
        let (left, top) = (within(left, size.0).floor(), within(top, size.1).floor());
        let (right, bottom) = (within(right, size.0).ceil(), within(bottom, size.1).ceil());
        let shapes_bounds = Rect {
            left: left as u32,
            top: top as u32,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        };
        let bounds = shapes_bounds.grown(reach + 1, (width, height));
        if bounds.is_empty() {
            return None;
        }
        let area = (bounds.width * bounds.height) as usize;
        let mut alpha = vec![0.0_f32; area];
        match shapes.as_slice() {
            // One shape added alone is its own coverage.
            [(Op::Add, shape)] => shape.fill(bounds, &mut alpha),
            _ => {
                let mut covering = vec![0.0_f32; area];
                for (op, shape) in &shapes {
                    covering.fill(0.0);
                    shape.fill(bounds, &mut covering);
                    for (alpha, covered) in alpha.iter_mut().zip(&covering) {
                        *alpha = match op {
                            Op::Add => alpha.max(*covered),
                            Op::Subtract => alpha.min(1.0 - covered),
                        };
                    }
                }
            }
        }
        if feathered {
            let mut image = Image {
                width: bounds.width as usize,
                height: bounds.height as usize,
                channels: 1,
                samples: alpha,
            };
            blur::blur_image(&mut image, boxes(sigma));
            alpha = image.samples;
        }
        for alpha in &mut alpha {
            *alpha = alpha.clamp(0.0, 1.0);
        }
        alpha
            .iter()
            .any(|&alpha| alpha > 0.0)
            .then_some(Coverage { bounds, alpha })
    }
}

/// A shape in pixels of the picture an area is drawn on.
enum InPixels {
    /// A lasso's points, three or more.
    Lasso(Vec<(f64, f64)>),
    /// A stroke's points, one or more, and how far round them it paints.
    Stroke(Vec<(f64, f64)>, f64),
}

impl InPixels {
    /// `shape` in pixels of a picture `size`, whose longer side is `long`, or `None` when it
    /// covers nothing: a lasso of fewer than three points, or a stroke of none or of no width.
    fn of(shape: &Shape, size: (f64, f64), long: f64) -> Option<Self> {
        let points: Vec<(f64, f64)> = shape
            .points()
            .iter()
            .map(|&[x, y]| (f64::from(x) * size.0, f64::from(y) * size.1))
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .collect();
        match shape {
            Shape::Lasso(_) => (points.len() >= 3).then_some(Self::Lasso(points)),
            Shape::Stroke { radius, .. } => {
                let radius = f64::from(*radius) * long;
                let paints = !points.is_empty() && radius.is_finite() && radius > 0.0;
                paints.then_some(Self::Stroke(points, radius))
            }
        }
    }

    /// The rectangle it lies in: its left, top, right and bottom.
    fn edges(&self) -> (f64, f64, f64, f64) {
        let (points, reach) = match self {
            Self::Lasso(points) => (points, 0.0),
            // A smoothed edge reaches half a pixel further.
            Self::Stroke(points, radius) => (points, radius + 0.5),
        };
        let mut edges = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y) in points {
            edges = (
                edges.0.min(x - reach),
                edges.1.min(y - reach),
                edges.2.max(x + reach),
                edges.3.max(y + reach),
            );
        }
        edges
    }

    /// Adds what it covers of each pixel of `bounds` to `covered`, row by row.
    fn fill(&self, bounds: Rect, covered: &mut [f32]) {
        match self {
            Self::Lasso(points) => fill_lasso(points, bounds, covered),
            Self::Stroke(points, radius) => fill_stroke(points, *radius, bounds, covered),
        }
    }
}

/// Adds what a round brush `radius` pixels across paints through `points`, in pixels, of each
/// pixel of `bounds` to `covered`, row by row: the capsules between its points, one after the
/// other, or a disc for a point alone, each pixel covered as far as its middle is inside, its
/// edge smoothed over a pixel.
fn fill_stroke(points: &[(f64, f64)], radius: f64, bounds: Rect, covered: &mut [f32]) {
    let reach = radius + 0.5;
    let width = bounds.width as usize;
    let segments: Vec<((f64, f64), (f64, f64))> = match points {
        [point] => vec![(*point, *point)],
        _ => points.windows(2).map(|pair| (pair[0], pair[1])).collect(),
    };
    let within =
        |at: f64, least: u32, most: u32| (at.max(f64::from(least)).min(f64::from(most))) as u32;
    for (from, to) in segments {
        let left = within(
            (from.0.min(to.0) - reach).floor(),
            bounds.left,
            bounds.right(),
        );
        let right = within(
            (from.0.max(to.0) + reach).ceil(),
            bounds.left,
            bounds.right(),
        );
        let top = within(
            (from.1.min(to.1) - reach).floor(),
            bounds.top,
            bounds.bottom(),
        );
        let bottom = within(
            (from.1.max(to.1) + reach).ceil(),
            bounds.top,
            bounds.bottom(),
        );
        for y in top..bottom {
            let row = (y - bounds.top) as usize * width;
            for x in left..right {
                let middle = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let inside = (reach - distance_to(middle, from, to)).clamp(0.0, 1.0) as f32;
                let pixel = &mut covered[row + (x - bounds.left) as usize];
                *pixel = pixel.max(inside);
            }
        }
    }
}

/// How far the point `at` is from the segment from `from` to `to`.
fn distance_to(at: (f64, f64), from: (f64, f64), to: (f64, f64)) -> f64 {
    let (across, down) = (to.0 - from.0, to.1 - from.1);
    let length = across * across + down * down;
    let along = if length > 0.0 {
        (((at.0 - from.0) * across + (at.1 - from.1) * down) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (at.0 - (from.0 + along * across)).hypot(at.1 - (from.1 + along * down))
}

/// An edge of a lasso that isn't level, in pixels: where it starts at its top, how far it goes
/// across for a pixel down, where it ends at its bottom, and which way round it goes.
struct Edge {
    top: f64,
    bottom: f64,
    x: f64,
    slope: f64,
    winding: i32,
}

/// Adds what the lasso through `points`, in pixels, covers of each pixel of `bounds` to `covered`,
/// row by row, as the non-zero winding rule fills it.
fn fill_lasso(points: &[(f64, f64)], bounds: Rect, covered: &mut [f32]) {
    let mut edges: Vec<Edge> = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .filter(|((_, from_y), (_, to_y))| from_y != to_y)
        .map(|(&(from_x, from_y), &(to_x, to_y))| {
            let (top, bottom, x) = if from_y < to_y {
                (from_y, to_y, from_x)
            } else {
                (to_y, from_y, to_x)
            };
            Edge {
                top,
                bottom,
                x,
                slope: (to_x - from_x) / (to_y - from_y),
                winding: if to_y > from_y { 1 } else { -1 },
            }
        })
        .collect();
    edges.sort_by(|a, b| a.top.total_cmp(&b.top));
    let (left, right) = (f64::from(bounds.left), f64::from(bounds.right()));
    let weight = 1.0 / SUBROWS as f64;
    let width = bounds.width as usize;
    let mut next = 0;
    let mut active: Vec<usize> = Vec::new();
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    let mut row = vec![0.0_f64; width];
    for y in bounds.top..bounds.bottom() {
        row.fill(0.0);
        for sample in 0..SUBROWS {
            let at = f64::from(y) + (sample as f64 + 0.5) * weight;
            while next < edges.len() && edges[next].top <= at {
                if edges[next].bottom > at {
                    active.push(next);
                }
                next += 1;
            }
            active.retain(|&edge| edges[edge].bottom > at);
            crossings.clear();
            crossings.extend(active.iter().map(|&edge| {
                let edge = &edges[edge];
                (edge.x + (at - edge.top) * edge.slope, edge.winding)
            }));
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            let mut start = 0.0;
            for &(x, turn) in &crossings {
                if winding == 0 {
                    start = x;
                }
                winding += turn;
                if winding == 0 {
                    cover(
                        &mut row,
                        start.max(left) - left,
                        x.min(right) - left,
                        weight,
                    );
                }
            }
        }
        let out = &mut covered[(y - bounds.top) as usize * width..][..width];
        for (out, covered) in out.iter_mut().zip(&row) {
            *out += *covered as f32;
        }
    }
}

/// Adds `weight` times how much of each pixel of `row` the span from `start` to `end` crosses.
fn cover(row: &mut [f64], start: f64, end: f64, weight: f64) {
    if end <= start {
        return;
    }
    let (first, last) = (start.floor() as usize, end.floor() as usize);
    if first == last {
        if let Some(pixel) = row.get_mut(first) {
            *pixel += (end - start) * weight;
        }
        return;
    }
    if let Some(pixel) = row.get_mut(first) {
        *pixel += (first as f64 + 1.0 - start) * weight;
    }
    for pixel in row.iter_mut().take(last).skip(first + 1) {
        *pixel += weight;
    }
    if let Some(pixel) = row.get_mut(last) {
        *pixel += (end - last as f64) * weight;
    }
}

impl Coverage {
    /// How much of the pixel `(x, y)` of the picture it covers: none outside its rectangle.
    pub fn at(&self, x: u32, y: u32) -> f32 {
        let bounds = self.bounds;
        let inside = (bounds.left..bounds.right()).contains(&x)
            && (bounds.top..bounds.bottom()).contains(&y);
        if !inside {
            return 0.0;
        }
        let at = (y - bounds.top) as usize * bounds.width as usize + (x - bounds.left) as usize;
        self.alpha.get(at).copied().unwrap_or(0.0)
    }

    /// A picture of it in one color, as a selection shows: four samples a pixel, `color`'s in the
    /// order given, row by row, the last, its alpha, as much less as the area covers less of the
    /// pixel.
    pub fn painted(&self, color: [u8; 4]) -> Vec<u8> {
        let [first, second, third, alpha] = color;
        let alpha = f32::from(alpha);
        self.alpha
            .iter()
            .flat_map(|&covered| {
                let level = (alpha * covered.clamp(0.0, 1.0)).round() as u8;
                [first, second, third, level]
            })
            .collect()
    }

    /// How much of a picture `size` it covers, from 0 to 1.
    pub fn share_of(&self, (width, height): (u32, u32)) -> f64 {
        let covered: f64 = self.alpha.iter().map(|&alpha| f64::from(alpha)).sum();
        covered / (f64::from(width) * f64::from(height)).max(1.0)
    }

    /// The pixels it covers at all, as a hole to fill, grown by `widening` pixels each way, a
    /// Euclidean distance, within a picture `size`, or `None` when it covers none.
    pub fn hole(&self, widening: f64, size: (u32, u32)) -> Option<fill::Mask> {
        let widening = if widening.is_finite() {
            widening.max(0.0)
        } else {
            0.0
        };
        let bounds = self.bounds.grown(widening.ceil() as u32, size);
        let (width, height) = (bounds.width as usize, bounds.height as usize);
        let inside = |x: usize, y: usize| {
            let (x, y) = (bounds.left as usize + x, bounds.top as usize + y);
            let (left, top) = (self.bounds.left as usize, self.bounds.top as usize);
            (left..self.bounds.right() as usize).contains(&x)
                && (top..self.bounds.bottom() as usize).contains(&y)
                && self.alpha[(y - top) * self.bounds.width as usize + x - left] > 0.0
        };
        // The square of each pixel's distance to the nearest covered: down each column, then
        // across each row from the columns'.
        let mut distances = vec![f64::INFINITY; width * height];
        let mut line = vec![0.0; width.max(height)];
        let mut out = vec![0.0; width.max(height)];
        for x in 0..width {
            for (y, value) in line[..height].iter_mut().enumerate() {
                *value = if inside(x, y) { 0.0 } else { f64::INFINITY };
            }
            squared_distances(&line[..height], &mut out[..height]);
            for (y, distance) in out[..height].iter().enumerate() {
                distances[y * width + x] = *distance;
            }
        }
        for y in 0..height {
            let row = &mut distances[y * width..][..width];
            squared_distances(row, &mut out[..width]);
            row.copy_from_slice(&out[..width]);
        }
        let reach = widening * widening;
        let inside = distances
            .iter()
            .map(|&distance| distance <= reach)
            .collect();
        fill::Mask { bounds, inside }.trimmed()
    }
}

/// The square of the distance from each place of a line to the nearest of its places, each
/// counted as `found` says, the square of its own distance off the line, or never where it's
/// infinite: the lower envelope of the parabolas from them, into `out`.
fn squared_distances(found: &[f64], out: &mut [f64]) {
    let length = found.len();
    // The places whose parabolas make the envelope, and where each starts to.
    let mut lowest: Vec<usize> = Vec::with_capacity(length);
    let mut from: Vec<f64> = Vec::with_capacity(length + 1);
    for place in (0..length).filter(|&place| found[place].is_finite()) {
        let here = place as f64;
        loop {
            let Some(&last) = lowest.last() else {
                lowest.push(place);
                from.clear();
                from.push(f64::NEG_INFINITY);
                break;
            };
            let there = last as f64;
            let meets = ((found[place] + here * here) - (found[last] + there * there))
                / (2.0 * (here - there));
            if meets <= from[from.len() - 1] {
                lowest.pop();
                from.pop();
                continue;
            }
            lowest.push(place);
            from.push(meets);
            break;
        }
    }
    if lowest.is_empty() {
        out.fill(f64::INFINITY);
        return;
    }
    let mut at = 0;
    for (place, out) in out.iter_mut().enumerate() {
        let here = place as f64;
        while at + 1 < lowest.len() && from[at + 1] < here {
            at += 1;
        }
        let nearest = lowest[at];
        let across = here - nearest as f64;
        *out = across * across + found[nearest];
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::square;
    use super::*;

    /// How much of the pixel `(x, y)` of a picture `coverage` covers.
    fn at(coverage: &Coverage, x: u32, y: u32) -> f32 {
        let bounds = coverage.bounds;
        if !(bounds.left..bounds.right()).contains(&x)
            || !(bounds.top..bounds.bottom()).contains(&y)
        {
            return 0.0;
        }
        coverage.alpha[((y - bounds.top) * bounds.width + x - bounds.left) as usize]
    }

    #[test]
    fn a_square_covers_its_pixels_and_part_of_those_its_edge_crosses() {
        // From 10.5 to 30.25 across and 20 to 40 down, in a picture 100 by 100.
        let area = square(0.105, 0.2, 0.3025, 0.4);
        let coverage = area.mask(100, 100).unwrap();
        assert_eq!(at(&coverage, 20, 30), 1.0);
        assert_eq!(at(&coverage, 11, 20), 1.0);
        assert!(
            (at(&coverage, 10, 30) - 0.5).abs() < 1e-6,
            "half the left edge's"
        );
        assert!(
            (at(&coverage, 30, 30) - 0.25).abs() < 1e-6,
            "a quarter of the right's"
        );
        assert_eq!(at(&coverage, 9, 30), 0.0);
        assert_eq!(
            at(&coverage, 20, 40),
            0.0,
            "the bottom edge is on a pixel's top"
        );
        assert_eq!(at(&coverage, 20, 19), 0.0);
        let total: f32 = coverage.alpha.iter().sum();
        assert!((total - 19.75 * 20.0).abs() < 1e-3, "{total}");
        // Wholly outside the picture, it covers none of it.
        assert_eq!(square(1.2, 0.2, 1.5, 0.4).mask(100, 100), None);
    }

    #[test]
    fn every_loop_of_a_lasso_that_crosses_itself_is_inside() {
        // A five-pointed star drawn in one stroke: its middle is inside, as non-zero winding has
        // it, where even-odd would leave it out.
        let star: Vec<[f32; 2]> = (0..5)
            .map(|point| {
                let angle = std::f32::consts::PI * (0.5 + 0.8 * point as f32);
                [0.5 + 0.4 * angle.cos(), 0.5 - 0.4 * angle.sin()]
            })
            .collect();
        let coverage = Area::lasso(star).mask(200, 200).unwrap();
        assert_eq!(at(&coverage, 100, 100), 1.0, "the middle");
        assert_eq!(at(&coverage, 100, 30), 1.0, "a point");
        assert_eq!(at(&coverage, 30, 30), 0.0, "between the points");
        // A bow tie, its two loops going round opposite ways: both are inside.
        let bow = Area::lasso([[0.1, 0.1], [0.9, 0.9], [0.9, 0.1], [0.1, 0.9]]);
        let coverage = bow.mask(100, 100).unwrap();
        assert_eq!(at(&coverage, 15, 50), 1.0);
        assert_eq!(at(&coverage, 85, 50), 1.0);
        assert_eq!(at(&coverage, 50, 15), 0.0);
    }

    #[test]
    fn a_shape_taken_away_leaves_a_hole_in_what_was_added() {
        let lasso = |left: f32, right: f32| {
            Shape::Lasso(vec![[left, left], [right, left], [right, right], [left, right]].into())
        };
        let mut area = square(0.1, 0.1, 0.9, 0.9);
        area.shapes.push((Op::Subtract, lasso(0.4, 0.6)));
        let coverage = area.mask(100, 100).unwrap();
        assert_eq!(at(&coverage, 20, 50), 1.0);
        assert_eq!(at(&coverage, 50, 50), 0.0);
        // Taking away all of it leaves nothing.
        let mut gone = square(0.4, 0.4, 0.6, 0.6);
        gone.shapes.push((Op::Subtract, lasso(0.3, 0.7)));
        assert_eq!(gone.mask(100, 100), None);
    }

    #[test]
    fn a_feather_softens_the_edge_evenly_both_ways() {
        let mut area = square(0.3, 0.0, 1.0, 1.0);
        // σ of 2% of the long side: 4 pixels of 200.
        area.feather = 0.02;
        let coverage = area.mask(200, 50).unwrap();
        let across: Vec<f32> = (40..80).map(|x| at(&coverage, x, 25)).collect();
        assert!(
            across.windows(2).all(|pair| pair[0] <= pair[1] + 1e-6),
            "{across:?}"
        );
        // Half at the edge, at 60, nearly none 10 pixels out and nearly all 10 in.
        let edge = (at(&coverage, 59, 25) + at(&coverage, 60, 25)) / 2.0;
        assert!((edge - 0.5).abs() < 0.07, "{edge}");
        assert!(at(&coverage, 50, 25) < 0.02);
        assert!(at(&coverage, 70, 25) > 0.98);
        // The same each way from the edge.
        for out in 1..12 {
            let (inside, outside) = (at(&coverage, 59 + out, 25), at(&coverage, 60 - out, 25));
            assert!(
                (inside + outside - 1.0).abs() < 0.03,
                "{out}: {inside} {outside}"
            );
        }
        // Up to the photo's edge it covers all, as the edge carries on past it.
        assert!(at(&coverage, 199, 0) > 0.999);
    }

    #[test]
    fn a_hole_takes_every_pixel_covered_at_all_widened_round() {
        // A single pixel's worth, at (50, 50).
        let area = square(0.501, 0.501, 0.509, 0.509);
        let coverage = area.mask(100, 100).unwrap();
        let narrow = coverage.hole(0.0, (100, 100)).unwrap();
        assert_eq!(
            narrow.bounds,
            Rect {
                left: 50,
                top: 50,
                width: 1,
                height: 1
            }
        );
        // Widened by 3: a disc of radius 3, Euclidean.
        let wide = coverage.hole(3.0, (100, 100)).unwrap();
        assert_eq!(
            wide.bounds,
            Rect {
                left: 47,
                top: 47,
                width: 7,
                height: 7
            }
        );
        let has = |x: u32, y: u32| wide.inside[((y - 47) * 7 + x - 47) as usize];
        assert!(has(50, 47) && has(47, 50) && has(52, 52), "within 3");
        assert!(!has(47, 47) && !has(53, 52), "corners further than 3");
        // At the picture's edge, it stays within it.
        let corner = square(0.0, 0.0, 0.02, 0.02).mask(100, 100).unwrap();
        let hole = corner.hole(4.0, (100, 100)).unwrap();
        assert_eq!((hole.bounds.left, hole.bounds.top), (0, 0));
        assert_eq!((hole.bounds.width, hole.bounds.height), (6, 6));
    }

    #[test]
    fn a_stroke_paints_round_its_points_its_ends_round_and_its_edge_smoothed() {
        // Across a picture 100 by 100 at 50.3 down, 10 pixels round it, from 20 to 80 across.
        let stroke = Area::stroke([[0.2, 0.503], [0.8, 0.503]], 0.1);

        let coverage = stroke.mask(100, 100).unwrap();

        assert_eq!(at(&coverage, 50, 50), 1.0);
        assert_eq!(at(&coverage, 50, 44), 1.0, "within its reach");
        let (below, above) = (at(&coverage, 50, 60), at(&coverage, 50, 40));
        assert!((below - 0.3).abs() < 1e-4, "its edge crosses: {below}");
        assert!((above - 0.7).abs() < 1e-4, "{above}");
        assert_eq!(at(&coverage, 50, 61), 0.0, "past it");
        // Round at its ends: beyond the end's middle, but within its reach of it.
        assert_eq!(at(&coverage, 11, 50), 1.0);
        assert_eq!(at(&coverage, 11, 42), 0.0, "the box's corner is past it");
        assert_eq!(at(&coverage, 19, 42), 1.0);
    }

    #[test]
    fn a_stroke_of_a_point_alone_is_a_disc() {
        let dot = Area::stroke([[0.5, 0.5]], 0.05);

        let coverage = dot.mask(100, 100).unwrap();

        assert_eq!(at(&coverage, 50, 50), 1.0);
        assert_eq!(at(&coverage, 56, 50), 0.0);
        let corner = at(&coverage, 53, 53);
        assert!(corner > 0.0 && corner < 1.0, "{corner}");
        // As much as a disc of 5 pixels covers.
        let covered: f32 = coverage.alpha.iter().sum();
        assert!((covered - 78.5).abs() < 3.0, "{covered}");
        // Of no width, it paints nothing.
        assert_eq!(Area::stroke([[0.5, 0.5]], 0.0).mask(100, 100), None);
    }

    #[test]
    fn a_stroke_taken_away_cuts_through_what_was_added() {
        let mut area = square(0.1, 0.1, 0.9, 0.9);
        let cut = Area::stroke([[0.0, 0.5], [1.0, 0.5]], 0.05);
        area.shapes.push((Op::Subtract, cut.shapes[0].1.clone()));

        let coverage = area.mask(100, 100).unwrap();

        assert_eq!(at(&coverage, 50, 20), 1.0);
        assert_eq!(at(&coverage, 50, 50), 0.0, "cut away");
        assert_eq!(at(&coverage, 50, 80), 1.0);
    }

    #[test]
    fn paints_itself_in_one_color_and_says_how_much_it_covers() {
        let coverage = square(0.0, 0.0, 0.5, 1.0).mask(10, 10).unwrap();

        let painted = coverage.painted([1, 2, 3, 200]);

        assert_eq!(painted.len(), coverage.alpha.len() * 4);
        assert_eq!(painted[..4], [1, 2, 3, 200]);
        assert!((coverage.share_of((10, 10)) - 0.5).abs() < 1e-6);
    }
}
