//! Finding, for each patch over the hole, the patch outside it most like it, as PatchMatch does
//! (Barnes, Shechtman, Finkelstein and Goldman, 2009). Each target starts with a source, at
//! random or as the size half as large found it, and each sweep through the targets tries, for
//! each, its neighbor's source moved by a pixel, as patches side by side are often copied from
//! side by side, then a few sources at random, from anywhere in the window to nearer and nearer
//! the best so far, keeping whichever is most like it.
//!
//! The targets are swept in bands of rows, each band from a seed of its own, reading the rows of
//! the bands beside it as they were before the sweep: on any number of threads the same matches
//! come out.

use super::{BAND_ROWS, PER_THREAD, RADIUS, Random, Stage, mix, parallel};

/// The source found for a target: the middle of its patch, and how unlike the target's patch it
/// is, as [`Stage::cost`] says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Match {
    pub x: u32,
    pub y: u32,
    pub cost: f32,
}

/// How far, in pixels, a source is looked for around the one the size half as large found, when
/// that's no source here, as when it's beside the hole, which is a little larger here.
const NEAREST_WITHIN: isize = 8;

/// Runs `work` on each band of the stage's matches, on up to `threads` threads: with the stage,
/// the band's matches, the row of the targets it starts at, and its number.
fn by_bands(
    stage: &mut Stage,
    threads: usize,
    work: impl Fn(&Stage, &mut [Match], usize, usize) + Sync,
) {
    let mut matches = std::mem::take(&mut stage.matches);
    let width = stage.targets.width();
    if width > 0 {
        let view: &Stage = stage;
        let band = BAND_ROWS * width;
        let threads = parallel::threads(matches.len(), PER_THREAD, threads);
        parallel::in_parallel(&mut matches, band, threads, |first, run| {
            for (number, matches) in (first..).zip(run.chunks_mut(band)) {
                work(view, matches, number * BAND_ROWS, number);
            }
        });
    }
    stage.matches = matches;
}

/// Calls `each` with each target of a band starting at the row `first_row` of the targets and
/// `count` long: its place in the band, its column and row among the targets, and its middle.
fn targets_of(
    stage: &Stage,
    first_row: usize,
    count: usize,
    mut each: impl FnMut(usize, usize, usize, (usize, usize)),
) {
    let width = stage.targets.width();
    for at in 0..count {
        let (column, row) = (at % width, first_row + at / width);
        if stage.is_target(column, row) {
            let middle = (stage.targets.left + column, stage.targets.top + row);
            each(at, column, row, middle);
        }
    }
}

/// Gives each target a source at random, from `seed`.
pub(super) fn scatter(stage: &mut Stage, seed: u64, threads: usize) {
    by_bands(stage, threads, |stage, band, first_row, number| {
        let mut random = Random::new(mix(seed, &[number as u64]));
        let count = band.len();
        targets_of(stage, first_row, count, |at, _, _, target| {
            if let Some(source) = stage.random_source(&mut random) {
                band[at] = found(stage, target, source);
            }
        });
    });
}

/// Gives each target the source its middle took as the hole was peeled, as `taken` has it for each
/// pixel of the hole's span, or else one at random from `seed`.
pub(super) fn start_at(
    stage: &mut Stage,
    taken: &[Option<(usize, usize)>],
    seed: u64,
    threads: usize,
) {
    by_bands(stage, threads, |stage, band, first_row, number| {
        let mut random = Random::new(mix(seed, &[number as u64]));
        let span = stage.hole_span;
        let count = band.len();
        targets_of(stage, first_row, count, |at, _, _, (x, y)| {
            let peeled = span
                .contains(x, y)
                .then(|| taken[span.index(x, y)])
                .flatten();
            if let Some(source) = peeled.or_else(|| stage.random_source(&mut random)) {
                band[at] = found(stage, (x, y), source);
            }
        });
    });
}

/// Gives each target the source `coarse`, the size half as large, found for the target over it,
/// twice as far from it, or the nearest source to that when that's none here, or else one at
/// random from `seed`.
pub(super) fn upsample(stage: &mut Stage, coarse: &Stage, seed: u64, threads: usize) {
    by_bands(stage, threads, |stage, band, first_row, number| {
        let mut random = Random::new(mix(seed, &[number as u64]));
        let count = band.len();
        targets_of(stage, first_row, count, |at, _, _, (x, y)| {
            let (over_x, over_y) = (x / 2, y / 2);
            let guess = coarse
                .targets
                .contains(over_x, over_y)
                .then(|| coarse.targets.index(over_x, over_y))
                .filter(|&target| coarse.boosts[target].is_finite())
                .map(|target| {
                    let source = coarse.matches[target];
                    let away_x = 2 * (source.x as isize - over_x as isize);
                    let away_y = 2 * (source.y as isize - over_y as isize);
                    (x as isize + away_x, y as isize + away_y)
                });
            let source = guess
                .and_then(|(x, y)| nearest_source(stage, x, y))
                .or_else(|| stage.random_source(&mut random));
            if let Some(source) = source {
                band[at] = found(stage, (x, y), source);
            }
        });
    });
}

/// Works out again how unlike each target is to its source, as the hole has changed.
pub(super) fn refresh(stage: &mut Stage, threads: usize) {
    by_bands(stage, threads, |stage, band, first_row, _| {
        let count = band.len();
        targets_of(stage, first_row, count, |at, _, _, target| {
            let source = (band[at].x as usize, band[at].y as usize);
            band[at].cost = stage.cost(target, source, f32::INFINITY);
        });
    });
}

/// Sweeps the targets once, from the top left with `forward`, else from the bottom right, each
/// band from a seed of its own from `seed`.
pub(super) fn sweep(stage: &mut Stage, seed: u64, forward: bool, threads: usize) {
    let before = stage.matches.clone();
    by_bands(stage, threads, |stage, band, first_row, number| {
        let mut random = Random::new(mix(seed, &[number as u64]));
        sweep_band(stage, band, &before, first_row, forward, &mut random);
    });
}

/// Sweeps the band `band` of the targets, starting at their row `first_row`: each target tries
/// its neighbor's source moved by a pixel, from the one before it in the sweep across and the one
/// above or below it, which for the band's first row is in the band beside it, as `before` has
/// it, then sources at `random`.
fn sweep_band(
    stage: &Stage,
    band: &mut [Match],
    before: &[Match],
    first_row: usize,
    forward: bool,
    random: &mut Random,
) {
    let width = stage.targets.width();
    let rows = band.len() / width;
    let all_rows = stage.targets.height();
    // The neighbors looked at are those already swept: left and above going forward, right and
    // below going back.
    let step: isize = if forward { -1 } else { 1 };
    let count = band.len();
    for turn in 0..count {
        let at = if forward { turn } else { count - 1 - turn };
        let (column, row) = (at % width, first_row + at / width);
        if !stage.is_target(column, row) {
            continue;
        }
        let target = (stage.targets.left + column, stage.targets.top + row);
        let mut best = band[at];
        if let Some(beside) = column
            .checked_add_signed(step)
            .filter(|&beside| beside < width)
            && stage.is_target(beside, row)
        {
            let neighbor = band[at - column + beside];
            try_source(
                stage,
                target,
                (neighbor.x as isize - step, neighbor.y as isize),
                &mut best,
            );
        }
        if let Some(next_row) = row.checked_add_signed(step).filter(|&next| next < all_rows)
            && stage.is_target(column, next_row)
        {
            let neighbor = if (first_row..first_row + rows).contains(&next_row) {
                band[(next_row - first_row) * width + column]
            } else {
                before[next_row * width + column]
            };
            try_source(
                stage,
                target,
                (neighbor.x as isize, neighbor.y as isize - step),
                &mut best,
            );
        }
        let (right, bottom) = (stage.width - 1 - RADIUS, stage.height - 1 - RADIUS);
        let mut reach = stage.width.max(stage.height);
        while reach >= 1 {
            let (x, y) = (best.x as usize, best.y as usize);
            let candidate = (
                random.between(x.saturating_sub(reach).max(RADIUS), (x + reach).min(right)),
                random.between(y.saturating_sub(reach).max(RADIUS), (y + reach).min(bottom)),
            );
            try_source(
                stage,
                target,
                (candidate.0 as isize, candidate.1 as isize),
                &mut best,
            );
            reach /= 2;
        }
        band[at] = best;
    }
}

/// The source nearest `(x, y)`, within [`NEAREST_WITHIN`] each way, by rings of squares around
/// it, each ring row by row.
fn nearest_source(stage: &Stage, x: isize, y: isize) -> Option<(usize, usize)> {
    (0..=NEAREST_WITHIN).find_map(|ring| {
        (-ring..=ring).find_map(|dy| {
            (-ring..=ring)
                .filter(|dx| dx.abs() == ring || dy.abs() == ring)
                .find_map(|dx| source_at(stage, x + dx, y + dy))
        })
    })
}

/// `(x, y)` when it's a source of the stage.
fn source_at(stage: &Stage, x: isize, y: isize) -> Option<(usize, usize)> {
    let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
    stage.is_source(x, y).then_some((x, y))
}

/// `source` as the match of `target`, with its cost.
fn found(stage: &Stage, target: (usize, usize), source: (usize, usize)) -> Match {
    Match {
        x: source.0 as u32,
        y: source.1 as u32,
        cost: stage.cost(target, source, f32::INFINITY),
    }
}

/// Makes `candidate` the best match of `target` if it's a source more like it.
fn try_source(stage: &Stage, target: (usize, usize), candidate: (isize, isize), best: &mut Match) {
    let Some((x, y)) = source_at(stage, candidate.0, candidate.1) else {
        return;
    };
    if (x as u32, y as u32) == (best.x, best.y) {
        return;
    }
    let cost = stage.cost(target, (x, y), best.cost);
    if cost < best.cost {
        *best = Match {
            x: x as u32,
            y: y as u32,
            cost,
        };
    }
}
