//! Evening out the light where a fill meets the rest of the picture, as a Poisson blend does
//! (Pérez, Gangnet and Blake, 2003). Around the hole, the picture and what the best patches over
//! it say it is differ by how much lighter or darker the places the fill was copied from are.
//! That difference, smoothed along the hole's edge, is spread across the hole as smoothly as it
//! can be, as Laplace's equation says, and added to the fill, which then meets the rest without a
//! step, its grain as it was.
//!
//! Laplace's equation is solved on the hole's pixels by multigrid: first on a grid half as large,
//! and so on down to a small one, each solution the start of the next, swept a few times
//! (Jacobi's method); then a few cycles correct it, each sweeping the grid, solving for what's
//! left to correct on the grid halved, and so on down, and adding that in. Each row of a grid is
//! worked on only where it has cells that take part, as a long thin hole, as a wire across a
//! photo, has few in a large rectangle.

use std::ops::Range;

use super::{PER_THREAD, RADIUS, Span, Stage, parallel};

/// A grid with a side this short, or this few cells to find, is solved as it is.
const SMALL_SIDE: usize = 8;
const FEW_CELLS: usize = 256;
/// How many times a grid is swept from the solution of the grid half as large.
const SWEEPS: usize = 8;
/// How many times the smallest grid is swept.
const LAST_SWEEPS: usize = 300;
/// How many cycles correct the first solution: two take a straight ramp across a grid 64 wide
/// to within half a level, where one leaves it nearly a level off.
const CYCLES: usize = 2;
/// How many times a cycle sweeps a grid before it's corrected from the grid halved, and after.
const CYCLE_SWEEPS: usize = 2;
/// How far a sweep takes each cell toward what its neighbors say it is: a little short of it, so
/// cells that differ from one neighbor to the next settle rather than swap.
const DAMPING: f32 = 0.8;
/// How large a difference at the hole's edge, in levels, is taken as a difference of light, which
/// the blend evens out in full. A larger one is mostly the fill not carrying on something at the
/// edge, as a dark doorway it stops short of, and spread across the hole it would cloud it: it's
/// evened out less the larger it is, by the square of how much larger.
const LIGHT: f32 = 16.0;

/// Evens out the light where the hole's pixels in `samples`, the stage's picture filled as
/// `said` says, meet the rest: `said` is what the best patch over each pixel of `covered` says it
/// is, row by row, or NaN where none is over it. Only the colors are evened out.
pub(super) fn even(
    stage: &Stage,
    samples: &mut [f32],
    said: &[f32],
    covered: Span,
    threads: usize,
) {
    let (width, height, channels, colors) =
        (stage.width, stage.height, stage.channels, stage.colors);
    let span = stage.hole_span.grown(1, width, height);
    let mut cells = vec![Cell::Outside; span.area()];
    let mut values = vec![0.0; span.area() * colors];
    for y in span.top..span.bottom {
        // The hole's pixels in this row and those beside them are within a pixel of where it has
        // any in this row and those above and below.
        let rows = y.saturating_sub(1)..(y + 2).min(height);
        let Some(across) = rows
            .filter_map(|row| hole_within(stage, row, span))
            .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
        else {
            continue;
        };
        for x in across.start.saturating_sub(1).max(span.left)..(across.end + 1).min(span.right) {
            let cell = span.index(x, y);
            if stage.hole[y * width + x] {
                cells[cell] = Cell::Unknown;
            } else if beside(x, y, width, height).any(|at| stage.hole[at]) {
                cells[cell] = Cell::Fixed;
                let difference = difference_around(stage, samples, said, covered, (x, y));
                values[cell * colors..][..colors].copy_from_slice(&difference[..colors]);
            }
        }
    }
    let mut grid = Grid::new(span.width(), span.height(), colors, cells, values);
    solve(&mut grid, threads);
    for y in span.top..span.bottom {
        for x in grid.rows[y - span.top].clone() {
            let at = y * width + x + span.left;
            if stage.hole[at] {
                let cell = span.index(x + span.left, y);
                for (sample, change) in samples[at * channels..][..colors]
                    .iter_mut()
                    .zip(&grid.values[cell * colors..][..colors])
                {
                    *sample += change;
                }
            }
        }
    }
}

/// Where the row `y` of the stage has pixels of the hole, within `span`.
fn hole_within(stage: &Stage, y: usize, span: Span) -> Option<Range<usize>> {
    let row = &stage.hole[y * stage.width + span.left..y * stage.width + span.right];
    let first = row.iter().position(|&inside| inside)?;
    let last = row.iter().rposition(|&inside| inside)?;
    Some(span.left + first..span.left + last + 1)
}

/// The pixels beside `(x, y)`, left, right, above and below, by their places in a picture
/// `width` by `height`.
fn beside(x: usize, y: usize, width: usize, height: usize) -> impl Iterator<Item = usize> {
    [
        (x.wrapping_sub(1), y),
        (x + 1, y),
        (x, y.wrapping_sub(1)),
        (x, y + 1),
    ]
    .into_iter()
    .filter(move |&(x, y)| x < width && y < height)
    .map(move |(x, y)| y * width + x)
}

/// How much lighter or darker the picture is than the fill says around `pixel`, beside the hole:
/// the mean, over the pixels within a patch's reach of it that are outside the hole and have a
/// patch over them, of what the picture has less what the best patch over it says, less where
/// it's more than [`LIGHT`].
fn difference_around(
    stage: &Stage,
    samples: &[f32],
    said: &[f32],
    covered: Span,
    (x, y): (usize, usize),
) -> [f32; 4] {
    let (channels, colors) = (stage.channels, stage.colors);
    let mut sum = [0.0_f32; 4];
    let mut count = 0_u32;
    for near_y in y.saturating_sub(RADIUS)..(y + RADIUS + 1).min(stage.height) {
        for near_x in x.saturating_sub(RADIUS)..(x + RADIUS + 1).min(stage.width) {
            let at = near_y * stage.width + near_x;
            if stage.hole[at] || !covered.contains(near_x, near_y) {
                continue;
            }
            let says = &said[covered.index(near_x, near_y) * channels..][..colors];
            if says[0].is_nan() {
                continue;
            }
            for ((sum, sample), says) in sum
                .iter_mut()
                .zip(&samples[at * channels..][..colors])
                .zip(says)
            {
                *sum += sample - says;
            }
            count += 1;
        }
    }
    if count == 0 {
        return [0.0; 4];
    }
    let mean = sum.map(|sum| sum / count as f32);
    let largest = mean[..colors]
        .iter()
        .fold(0.0_f32, |largest, difference| largest.max(difference.abs()));
    if largest <= LIGHT {
        return mean;
    }
    let less = (LIGHT / largest).powi(2);
    mean.map(|difference| difference * less)
}

/// What a cell of a [`Grid`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    /// Its value is to be found.
    Unknown,
    /// Its value is given, at the hole's edge.
    Fixed,
    /// It takes no part.
    Outside,
}

/// Cells to solve an equation on, row by row, each with `channels` values: for each unknown
/// cell, the sum over its neighbors that take part of how much larger their values are than its
/// own is the cell's share of a given amount, as Laplace's equation has it with 0, the cells
/// given edging the rest.
struct Grid {
    width: usize,
    height: usize,
    channels: usize,
    cells: Vec<Cell>,
    values: Vec<f32>,
    /// The values a sweep writes into, as `values` has them but for the unknown cells.
    spare: Vec<f32>,
    /// For each row, the columns its cells that take part are within.
    rows: Vec<Range<usize>>,
    /// How many cells are to be found.
    unknown: usize,
}

/// Solves Laplace's equation on `grid`, as the module says.
fn solve(grid: &mut Grid, threads: usize) {
    if grid.unknown == 0 {
        return;
    }
    start(grid, threads);
    if !grid.is_small() {
        let nothing = vec![0.0; grid.values.len()];
        for _ in 0..CYCLES {
            cycle(grid, &nothing, threads);
        }
    }
}

/// The first solution of Laplace's equation on `grid`: on a small grid, by sweeping it many
/// times; on a larger one, by sweeping a few times from the first solution on the grid halved.
fn start(grid: &mut Grid, threads: usize) {
    if grid.is_small() {
        grid.sweep(None, LAST_SWEEPS, threads);
        return;
    }
    let mut halved = grid.halved(true);
    start(&mut halved, threads);
    grid.take(&halved, false);
    grid.sweep(None, SWEEPS, threads);
}

/// Corrects `grid`'s solution of its equation with `amounts` for its cells, row by row: sweeps it
/// a few times, finds what's left to correct on the grid halved, the same way, adds that in, and
/// sweeps it again. A small grid is just swept many times.
fn cycle(grid: &mut Grid, amounts: &[f32], threads: usize) {
    if grid.is_small() {
        grid.sweep(Some(amounts), LAST_SWEEPS, threads);
        return;
    }
    grid.sweep(Some(amounts), CYCLE_SWEEPS, threads);
    let mut halved = grid.halved(false);
    let left = halved.left_by(grid, amounts);
    cycle(&mut halved, &left, threads);
    grid.take(&halved, true);
    grid.sweep(Some(amounts), CYCLE_SWEEPS, threads);
}

impl Grid {
    /// A grid `width` by `height` of `cells` with `channels` `values` each.
    fn new(
        width: usize,
        height: usize,
        channels: usize,
        cells: Vec<Cell>,
        values: Vec<f32>,
    ) -> Self {
        let rows = (0..height)
            .map(|y| {
                let row = &cells[y * width..][..width];
                match (
                    row.iter().position(|&cell| cell != Cell::Outside),
                    row.iter().rposition(|&cell| cell != Cell::Outside),
                ) {
                    (Some(first), Some(last)) => first..last + 1,
                    _ => 0..0,
                }
            })
            .collect();
        let unknown = cells.iter().filter(|&&cell| cell == Cell::Unknown).count();
        Self {
            width,
            height,
            channels,
            spare: values.clone(),
            values,
            cells,
            rows,
            unknown,
        }
    }

    /// Whether it's small enough to be solved as it is.
    fn is_small(&self) -> bool {
        self.width.min(self.height) <= SMALL_SIDE || self.unknown <= FEW_CELLS
    }

    /// The cells under the cell `(x, y)` of the grid halved, by their places in this grid.
    fn under(&self, x: usize, y: usize) -> impl Iterator<Item = usize> + use<> {
        let (width, height) = (self.width, self.height);
        [(0, 0), (1, 0), (0, 1), (1, 1)]
            .into_iter()
            .map(move |(dx, dy)| (2 * x + dx, 2 * y + dy))
            .filter(move |&(x, y)| x < width && y < height)
            .map(move |(x, y)| y * width + x)
    }

    /// The grid halved: a cell is given where any of the four under it is, else to be found
    /// where any is, else outside. Given, its values are the mean of those under it given, with
    /// `values`, else 0, as for a correction, which there is none of at the hole's edge.
    fn halved(&self, values: bool) -> Self {
        let (width, height, channels) = (
            self.width.div_ceil(2),
            self.height.div_ceil(2),
            self.channels,
        );
        let mut cells = vec![Cell::Outside; width * height];
        let mut halved_values = vec![0.0; width * height * channels];
        for y in 0..height {
            let under_rows = (2 * y..(2 * y + 2).min(self.height)).map(|row| &self.rows[row]);
            let Some(across) = under_rows
                .filter(|range| !range.is_empty())
                .cloned()
                .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
            else {
                continue;
            };
            for x in across.start / 2..across.end.div_ceil(2) {
                let mut sum = [0.0_f32; 4];
                let (mut fixed, mut unknown) = (0_u8, false);
                for under in self.under(x, y) {
                    match self.cells[under] {
                        Cell::Fixed => {
                            fixed += 1;
                            for (sum, value) in sum
                                .iter_mut()
                                .zip(&self.values[under * channels..][..channels])
                            {
                                *sum += value;
                            }
                        }
                        Cell::Unknown => unknown = true,
                        Cell::Outside => {}
                    }
                }
                let at = y * width + x;
                if fixed > 0 {
                    cells[at] = Cell::Fixed;
                    if values {
                        for (value, sum) in halved_values[at * channels..][..channels]
                            .iter_mut()
                            .zip(sum)
                        {
                            *value = sum / f32::from(fixed);
                        }
                    }
                } else if unknown {
                    cells[at] = Cell::Unknown;
                }
            }
        }
        Self::new(width, height, channels, cells, halved_values)
    }

    /// What `finer`, the grid this one halves, has left to correct with `amounts` for its cells,
    /// as amounts for this grid's: for each of its unknown cells, the sum of what's left at the
    /// unknown cells under it. Laplace's equation on a grid half as fine asks four times as much
    /// of a cell, which the sum of four gives.
    fn left_by(&self, finer: &Grid, amounts: &[f32]) -> Vec<f32> {
        let channels = self.channels;
        let left = finer.left(amounts);
        let mut halved = vec![0.0; self.values.len()];
        for y in 0..self.height {
            for x in self.rows[y].clone() {
                let at = y * self.width + x;
                if self.cells[at] != Cell::Unknown {
                    continue;
                }
                for under in finer.under(x, y) {
                    if finer.cells[under] == Cell::Unknown {
                        for (sum, left) in halved[at * channels..][..channels]
                            .iter_mut()
                            .zip(&left[under * channels..][..channels])
                        {
                            *sum += left;
                        }
                    }
                }
            }
        }
        halved
    }

    /// What's left to correct of the solution with `amounts`, for each unknown cell: its amount
    /// less the sum of how much larger its neighbors' values are than its own.
    fn left(&self, amounts: &[f32]) -> Vec<f32> {
        let (width, height, channels) = (self.width, self.height, self.channels);
        let mut left = vec![0.0; self.values.len()];
        for y in 0..height {
            for x in self.rows[y].clone() {
                let at = y * width + x;
                if self.cells[at] != Cell::Unknown {
                    continue;
                }
                let own = &self.values[at * channels..][..channels];
                let out = &mut left[at * channels..][..channels];
                out.copy_from_slice(&amounts[at * channels..][..channels]);
                for near in beside(x, y, width, height) {
                    if self.cells[near] == Cell::Outside {
                        continue;
                    }
                    for ((out, value), own) in out
                        .iter_mut()
                        .zip(&self.values[near * channels..][..channels])
                        .zip(own)
                    {
                        *out -= value - own;
                    }
                }
            }
        }
        left
    }

    /// Takes `halved`'s values, between its four cells nearest each unknown cell that take part,
    /// as this grid's, or with `add`, adds them to its own, as a correction.
    fn take(&mut self, halved: &Grid, add: bool) {
        let channels = self.channels;
        for y in 0..self.height {
            for x in self.rows[y].clone() {
                let at = y * self.width + x;
                if self.cells[at] != Cell::Unknown {
                    continue;
                }
                let (across, down) = ((x as f32 + 0.5) / 2.0 - 0.5, (y as f32 + 0.5) / 2.0 - 0.5);
                let (left, top) = (across.floor(), down.floor());
                let (right_part, lower_part) = (across - left, down - top);
                let mut sum = [0.0_f32; 4];
                let mut total = 0.0;
                for (dx, dy, weight) in [
                    (0, 0, (1.0 - right_part) * (1.0 - lower_part)),
                    (1, 0, right_part * (1.0 - lower_part)),
                    (0, 1, (1.0 - right_part) * lower_part),
                    (1, 1, right_part * lower_part),
                ] {
                    let (x, y) = (left as isize + dx, top as isize + dy);
                    let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
                        continue;
                    };
                    if x >= halved.width || y >= halved.height || weight <= 0.0 {
                        continue;
                    }
                    let cell = y * halved.width + x;
                    if halved.cells[cell] == Cell::Outside {
                        continue;
                    }
                    for (sum, value) in sum
                        .iter_mut()
                        .zip(&halved.values[cell * channels..][..channels])
                    {
                        *sum += weight * value;
                    }
                    total += weight;
                }
                if total > 0.0 {
                    for (value, sum) in self.values[at * channels..][..channels].iter_mut().zip(sum)
                    {
                        let taken = sum / total;
                        *value = if add { *value + taken } else { taken };
                    }
                }
            }
        }
    }

    /// Sweeps the grid `sweeps` times, each taking every unknown cell toward what its neighbors
    /// that take part, as they were before the sweep, and its share of `amounts`, 0 without, say
    /// it is.
    fn sweep(&mut self, amounts: Option<&[f32]>, sweeps: usize, threads: usize) {
        let (width, height, channels) = (self.width, self.height, self.channels);
        let row = width * channels;
        let threads = parallel::threads(self.unknown, PER_THREAD, threads);
        for _ in 0..sweeps {
            let (cells, now, rows) = (&self.cells, &self.values, &self.rows);
            parallel::in_parallel(&mut self.spare, row, threads, |first, run| {
                for (y, out) in (first..).zip(run.chunks_exact_mut(row)) {
                    for x in rows[y].clone() {
                        let at = y * width + x;
                        if cells[at] != Cell::Unknown {
                            continue;
                        }
                        let mut sum = [0.0_f32; 4];
                        if let Some(amounts) = amounts {
                            for (sum, amount) in
                                sum.iter_mut().zip(&amounts[at * channels..][..channels])
                            {
                                *sum -= amount;
                            }
                        }
                        let mut count = 0.0_f32;
                        for near in beside(x, y, width, height) {
                            if cells[near] == Cell::Outside {
                                continue;
                            }
                            for (sum, value) in
                                sum.iter_mut().zip(&now[near * channels..][..channels])
                            {
                                *sum += value;
                            }
                            count += 1.0;
                        }
                        let was = &now[at * channels..][..channels];
                        let out = &mut out[x * channels..][..channels];
                        if count > 0.0 {
                            for ((out, sum), was) in out.iter_mut().zip(sum).zip(was) {
                                *out = was + DAMPING * (sum / count - was);
                            }
                        } else {
                            out.copy_from_slice(was);
                        }
                    }
                }
            });
            std::mem::swap(&mut self.values, &mut self.spare);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Image, Region};
    use super::*;

    /// A gradient across a picture 90 by 60 with a hole 30 across in its middle, filled as if
    /// copied from where it's `lighter`, its pixels evened out: with how far each pixel of the
    /// hole is from the gradient, and whether those outside the hole stayed as they were.
    fn evened(lighter: f32) -> (Vec<f32>, bool) {
        let (width, height) = (90, 60);
        let level = |x: usize, y: usize| 40.0 + x as f32 + 0.5 * y as f32;
        let hole: Vec<bool> = (0..width * height)
            .map(|at| ((at % width) as f32 - 45.0).hypot((at / width) as f32 - 30.0) < 15.0)
            .collect();
        let samples: Vec<f32> = (0..width * height)
            .flat_map(|at| [level(at % width, at / width); 3])
            .collect();
        let region = Region {
            image: Image {
                width,
                height,
                channels: 3,
                samples: samples.clone(),
            },
            hole: hole.clone(),
        };
        let stage = Stage::new(width, height, 3, region.image.samples, region.hole);
        let covered = stage.targets.grown(RADIUS, width, height);
        let said: Vec<f32> = (covered.top..covered.bottom)
            .flat_map(|y| (covered.left..covered.right).map(move |x| (x, y)))
            .flat_map(|(x, y)| [level(x, y) + lighter; 3])
            .collect();
        let mut filled = samples.clone();
        for (at, _) in hole.iter().enumerate().filter(|(_, inside)| **inside) {
            filled[at * 3..][..3].fill(level(at % width, at / width) + lighter);
        }

        even(&stage, &mut filled, &said, covered, 4);

        let off = hole
            .iter()
            .enumerate()
            .filter(|(_, inside)| **inside)
            .flat_map(|(at, _)| {
                let expected = level(at % width, at / width);
                filled[at * 3..][..3]
                    .iter()
                    .map(move |sample| sample - expected)
                    .collect::<Vec<f32>>()
            })
            .collect();
        let kept = hole
            .iter()
            .enumerate()
            .filter(|(_, inside)| !**inside)
            .all(|(at, _)| filled[at * 3..][..3] == samples[at * 3..][..3]);
        (off, kept)
    }

    #[test]
    fn a_fill_lighter_than_around_it_comes_out_as_light() {
        let (off, kept) = evened(12.0);
        assert!(off.iter().all(|off| off.abs() < 0.5), "{off:?}");
        assert!(kept, "outside the hole, nothing moved");
    }

    #[test]
    fn a_fill_far_lighter_than_around_it_is_evened_out_less() {
        // 60 levels lighter is mostly something the fill didn't carry on: it's taken down by
        // (16 / 60)² of 60, about 4 levels.
        let (off, kept) = evened(60.0);
        assert!(
            off.iter().all(|off| (off - (60.0 - 4.27)).abs() < 0.5),
            "{off:?}"
        );
        assert!(kept);
    }

    #[test]
    fn a_difference_spreads_smoothly_between_the_edges() {
        // A grid with its left column given 0 and its right 100: what's between is a straight
        // ramp, as Laplace's equation has it.
        let (width, height) = (64, 40);
        let mut cells = vec![Cell::Unknown; width * height];
        let mut values = vec![0.0; width * height];
        for y in 0..height {
            cells[y * width] = Cell::Fixed;
            cells[y * width + width - 1] = Cell::Fixed;
            values[y * width + width - 1] = 100.0;
        }
        let mut grid = Grid::new(width, height, 1, cells, values);
        solve(&mut grid, 4);
        let worst = (0..width * height)
            .map(|at| {
                let expected = 100.0 * (at % width) as f32 / (width - 1) as f32;
                (grid.values[at] - expected).abs()
            })
            .fold(0.0, f32::max);
        assert!(worst < 0.5, "{worst} levels off");
    }

    #[test]
    fn a_long_thin_hole_is_evened_out_along_it() {
        // A diagonal band across a wide grid, given 0 along its upper edge and 50 along its
        // lower: across the band the values climb from one to the other, as they do on a grid as
        // wide as the band, which works only where its rows have cells.
        let (width, height) = (400, 60);
        let mut cells = vec![Cell::Outside; width * height];
        let mut values = vec![0.0; width * height];
        for y in 0..height {
            let start = y * 6;
            for x in start..(start + 9).min(width) {
                let at = y * width + x;
                cells[at] = match x - start {
                    0 => Cell::Fixed,
                    8 => {
                        values[at] = 50.0;
                        Cell::Fixed
                    }
                    _ => Cell::Unknown,
                };
            }
        }
        let mut grid = Grid::new(width, height, 1, cells, values);
        assert!(
            grid.rows.iter().all(|row| row.len() <= 9),
            "rows only where the band is"
        );
        solve(&mut grid, 4);
        for y in 0..height {
            let start = y * 6;
            for x in start + 1..(start + 8).min(width) {
                let value = grid.values[y * width + x];
                assert!((0.0..=50.0).contains(&value), "({x}, {y}): {value}");
            }
        }
    }
}
