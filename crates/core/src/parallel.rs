//! Work on a large picture shared out among threads: grading it, making its colours, and copying
//! its pixels from one layout to another.

use std::thread;

/// The most threads worth copying pixels on, as from RGB to RGBA: memory, not the cores, sets the
/// pace beyond them. Eight made a full-size a6700 picture RGBA in 13 ms where one took 43, and 28
/// took 11.
pub(crate) const COPYING: usize = 8;

/// How many bytes of pixels are worth a thread of their own when copying them: a million RGBA
/// pixels.
pub(crate) const BYTES_PER_COPY: usize = 4 << 20;

/// How many threads to share `items` out among, `per_thread` or more each: one, unless there are
/// enough for more, but no more than `most`, nor than the cores.
pub(crate) fn threads(items: usize, per_thread: usize, most: usize) -> usize {
    let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
    (items / per_thread.max(1)).min(most).min(cores).max(1)
}

/// Runs `work` on `items`, split into about equal runs of whole `unit`s, one for each of
/// `threads`, on threads of their own when there's more than one. `work` gets the run and the
/// number, in units, of its first; what it returns comes back in order.
pub(crate) fn in_parallel<T: Send, R: Send>(
    items: &mut [T],
    unit: usize,
    threads: usize,
    work: impl Fn(usize, &mut [T]) -> R + Sync,
) -> Vec<R> {
    let unit = unit.max(1);
    let units = items.len() / unit;
    let threads = threads.clamp(1, units.max(1));
    if threads == 1 {
        return vec![work(0, items)];
    }
    let per_thread = units.div_ceil(threads);
    thread::scope(|scope| {
        let work = &work;
        let handles: Vec<_> = items
            .chunks_mut(per_thread * unit)
            .enumerate()
            .map(|(index, run)| scope.spawn(move || work(index * per_thread, run)))
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_work_in_order_on_whole_units() {
        let mut items: Vec<usize> = (0..300_000).collect();
        let firsts = in_parallel(&mut items, 3, 8, |first, run| {
            assert_eq!(run.len() % 3, 0, "whole units");
            assert_eq!(run[0], first * 3);
            for item in run.iter_mut() {
                *item += 1;
            }
            first
        });
        assert_eq!(firsts.len(), 8);
        assert!(firsts.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(firsts[0], 0);
        assert!(items.iter().enumerate().all(|(i, &item)| item == i + 1));
        let mut few = [1, 2, 3];
        assert_eq!(
            in_parallel(&mut few, 1, 8, |first, run| (first, run.len())),
            [(0, 1), (1, 1), (2, 1)]
        );
        // One thread, no threads of its own, or nothing to share.
        assert_eq!(
            in_parallel(&mut few, 1, 1, |first, run| (first, run.len())),
            [(0, 3)]
        );
        assert_eq!(
            in_parallel(&mut [0_u8; 0], 0, 8, |first, run| (first, run.len())),
            [(0, 0)]
        );
    }

    #[test]
    fn takes_a_thread_for_each_share_up_to_the_most_and_the_cores() {
        let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
        assert_eq!(threads(0, 10, 8), 1);
        assert_eq!(threads(19, 10, 8), 1);
        assert_eq!(threads(20, 10, 8), 2.min(cores));
        assert_eq!(threads(1000, 10, 8), 8.min(cores));
        assert_eq!(threads(1000, 0, 3), 3.min(cores));
    }
}
