//! Which thumbnails to make next. The view says what it wants, most urgent first; workers take
//! jobs up to a limit; and when another folder opens, the queue starts over and the results of
//! jobs still running are ignored. There are no threads here: the app runs the jobs.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::SystemTime;

/// A thumbnail to make: an image file as listed, at most `max_side` pixels on its longer side.
/// The file's size and modified time are part of the request, so a file that has changed since
/// is a new one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThumbnailRequest {
    pub path: PathBuf,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub max_side: u32,
}

/// A request handed to a worker. Give it back to [`ThumbnailQueue::finish`] when it's done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub request: ThumbnailRequest,
    generation: u64,
}

#[derive(Debug)]
pub struct ThumbnailQueue {
    max_running: usize,
    generation: u64,
    /// What's wanted and not yet started, most urgent first.
    wanted: VecDeque<ThumbnailRequest>,
    /// Jobs handed out and not yet finished, including ones from before a reset.
    running: Vec<Job>,
}

impl ThumbnailQueue {
    /// A queue that hands out at most `max_running` jobs at a time.
    pub fn new(max_running: usize) -> Self {
        Self {
            max_running: max_running.max(1),
            generation: 0,
            wanted: VecDeque::new(),
            running: Vec::new(),
        }
    }

    /// Replaces what's wanted, most urgent first, such as the visible tiles and then those just
    /// out of view. A request already running isn't queued again, and one no longer wanted leaves
    /// the queue; jobs already running finish anyway.
    pub fn want(&mut self, requests: impl IntoIterator<Item = ThumbnailRequest>) {
        let mut seen = HashSet::new();
        let wanted: VecDeque<ThumbnailRequest> = requests
            .into_iter()
            .filter(|request| !self.is_running(request) && seen.insert(request.clone()))
            .collect();
        self.wanted = wanted;
    }

    /// Starts over, as when another folder opens: nothing is wanted, and the jobs still running
    /// are ignored when they finish. They count toward the limit until then.
    pub fn reset(&mut self) {
        self.generation += 1;
        self.wanted.clear();
    }

    /// The next job to run, unless as many as allowed are running or nothing is wanted.
    pub fn next_job(&mut self) -> Option<Job> {
        if self.running.len() >= self.max_running {
            return None;
        }
        let request = self.wanted.pop_front()?;
        let job = Job {
            request,
            generation: self.generation,
        };
        self.running.push(job.clone());
        Some(job)
    }

    /// Records that a job finished, and returns whether its result is still wanted: false when
    /// the queue has started over since the job began.
    pub fn finish(&mut self, job: &Job) -> bool {
        if let Some(index) = self.running.iter().position(|running| running == job) {
            self.running.swap_remove(index);
        }
        job.generation == self.generation
    }

    /// How many requests wait for a worker.
    pub fn waiting(&self) -> usize {
        self.wanted.len()
    }

    /// How many jobs are running, including ignored ones from before a reset.
    pub fn running(&self) -> usize {
        self.running.len()
    }

    fn is_running(&self, request: &ThumbnailRequest) -> bool {
        self.running
            .iter()
            .any(|job| job.generation == self.generation && &job.request == request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(name: &str) -> ThumbnailRequest {
        ThumbnailRequest {
            path: PathBuf::from(name),
            size: Some(1),
            modified: None,
            max_side: 256,
        }
    }

    fn requests(names: &[&str]) -> Vec<ThumbnailRequest> {
        names.iter().map(|name| request(name)).collect()
    }

    fn next_name(queue: &mut ThumbnailQueue) -> Option<String> {
        queue
            .next_job()
            .map(|job| job.request.path.display().to_string())
    }

    #[test]
    fn hands_out_the_most_urgent_jobs_first_up_to_the_limit() {
        let mut queue = ThumbnailQueue::new(2);
        queue.want(requests(&["a", "b", "c"]));

        let first = queue.next_job().unwrap();
        assert_eq!(next_name(&mut queue).as_deref(), Some("b"));
        assert_eq!(next_name(&mut queue), None);

        assert!(queue.finish(&first));
        assert_eq!(next_name(&mut queue).as_deref(), Some("c"));
        assert_eq!(queue.running(), 2);
        assert_eq!(queue.waiting(), 0);
    }

    #[test]
    fn does_not_queue_a_request_twice_or_while_it_runs() {
        let mut queue = ThumbnailQueue::new(4);
        queue.want(requests(&["a", "a", "b"]));
        assert_eq!(queue.waiting(), 2);

        assert_eq!(next_name(&mut queue).as_deref(), Some("a"));
        queue.want(requests(&["a", "b"]));

        assert_eq!(queue.waiting(), 1);
        assert_eq!(next_name(&mut queue).as_deref(), Some("b"));
    }

    #[test]
    fn drops_requests_that_are_no_longer_wanted() {
        let mut queue = ThumbnailQueue::new(4);
        queue.want(requests(&["a", "b", "c"]));
        assert_eq!(next_name(&mut queue).as_deref(), Some("a"));

        // The view scrolled: only c is wanted now. a keeps running.
        queue.want(requests(&["c"]));

        assert_eq!(next_name(&mut queue).as_deref(), Some("c"));
        assert_eq!(next_name(&mut queue), None);
        assert_eq!(queue.running(), 2);
    }

    #[test]
    fn a_file_that_changed_is_a_new_request() {
        let mut queue = ThumbnailQueue::new(4);
        queue.want(requests(&["a"]));
        assert_eq!(next_name(&mut queue).as_deref(), Some("a"));

        // A refresh lists the file with another size while the old job still runs.
        let changed = ThumbnailRequest {
            size: Some(2),
            ..request("a")
        };
        queue.want([changed]);

        assert_eq!(queue.waiting(), 1);
    }

    #[test]
    fn ignores_results_from_before_a_reset() {
        let mut queue = ThumbnailQueue::new(4);
        queue.want(requests(&["a", "b"]));
        let old = queue.next_job().unwrap();

        queue.reset();

        assert_eq!(queue.waiting(), 0);
        assert!(!queue.finish(&old));
        // The same file is wanted again in the new folder view, and runs again.
        queue.want(requests(&["a"]));
        let new = queue.next_job().unwrap();
        assert!(queue.finish(&new));
    }

    #[test]
    fn jobs_from_before_a_reset_still_count_toward_the_limit() {
        let mut queue = ThumbnailQueue::new(1);
        queue.want(requests(&["a"]));
        let old = queue.next_job().unwrap();
        queue.reset();
        queue.want(requests(&["b"]));

        assert_eq!(next_name(&mut queue), None);
        queue.finish(&old);
        assert_eq!(next_name(&mut queue).as_deref(), Some("b"));
    }
}
