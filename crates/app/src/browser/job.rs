//! A job: work on photos that runs in the background while the browser stays in use: Copy as
//! JPEG, a delete, an undo or redo, or edit mode's Save as JPEG and Copy. The status bars say how
//! far it's got, with a Cancel button, and the commands that change files or the clipboard wait
//! until it's done. This is its model, without UI code: what it does, how far it's got, and what
//! the status bar says of it.

use super::undo_stack::ActionKind;

/// What a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// Copy as JPEG: a JPEG of each photo, for the clipboard.
    MakingJpegs,
    /// Save as JPEG: an edit saved in the folder chosen, named as the JPEG.
    SavingJpeg,
    /// Deleting photos to the Recycle Bin.
    Recycling,
    /// Deleting photos for good, where there's no Recycle Bin.
    DeletingPermanently,
    /// Undoing an action of this kind, a change at a time.
    Undoing(ActionKind),
    /// Redoing one.
    Redoing(ActionKind),
}

/// How far a job has got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    kind: JobKind,
    /// How many photos it's for.
    total: usize,
    /// How many it's done with, whatever became of them.
    done: usize,
    /// The name of the photo it's working on.
    current: Option<String>,
    /// Cancel was pressed: it stops once it's done with the photo it's working on.
    cancelling: bool,
}

impl Job {
    /// A job of `kind` for `total` photos, not started on any yet.
    pub fn new(kind: JobKind, total: usize) -> Self {
        Self {
            kind,
            total,
            done: 0,
            current: None,
            cancelling: false,
        }
    }

    /// It's working on the photo named `name` now.
    pub fn start_on(&mut self, name: impl Into<String>) {
        self.current = Some(name.into());
    }

    /// It's done with the photo it was working on.
    pub fn finish_one(&mut self) {
        self.done = (self.done + 1).min(self.total);
        self.current = None;
    }

    /// Cancel was pressed.
    pub fn cancel(&mut self) {
        self.cancelling = true;
    }

    pub fn is_cancelling(&self) -> bool {
        self.cancelling
    }

    /// What the status bar says: what it's doing, which photo of how many it's at, and that
    /// photo's name, as `Making JPEGs: 3 of 12 · DSC00274.HIF`. For a single photo, its name
    /// alone, as `Making a JPEG of DSC00274.HIF`.
    pub fn text(&self) -> String {
        if self.total == 1 {
            let name = self.current.as_deref();
            return match (self.kind, name) {
                (JobKind::MakingJpegs, Some(name)) => format!("Making a JPEG of {name}"),
                (JobKind::MakingJpegs, None) => "Making a JPEG".to_owned(),
                (JobKind::SavingJpeg, Some(name)) => format!("Saving {name}"),
                (JobKind::SavingJpeg, None) => "Saving a JPEG".to_owned(),
                (JobKind::Recycling, Some(name)) => format!("Deleting {name}"),
                (JobKind::Recycling, None) => "Deleting a photo".to_owned(),
                (JobKind::DeletingPermanently, Some(name)) => {
                    format!("Deleting {name} permanently")
                }
                (JobKind::DeletingPermanently, None) => "Deleting a photo permanently".to_owned(),
                (JobKind::Undoing(kind), Some(name)) => format!("Undoing {}: {name}", kind.name()),
                (JobKind::Undoing(kind), None) => format!("Undoing {}", kind.name()),
                (JobKind::Redoing(kind), Some(name)) => format!("Redoing {}: {name}", kind.name()),
                (JobKind::Redoing(kind), None) => format!("Redoing {}", kind.name()),
            };
        }
        let doing = match self.kind {
            JobKind::MakingJpegs => "Making JPEGs".to_owned(),
            JobKind::SavingJpeg => "Saving JPEGs".to_owned(),
            JobKind::Recycling => "Deleting".to_owned(),
            JobKind::DeletingPermanently => "Deleting permanently".to_owned(),
            JobKind::Undoing(kind) => format!("Undoing {}", kind.name()),
            JobKind::Redoing(kind) => format!("Redoing {}", kind.name()),
        };
        // The photo it's at, counted from 1, as the move dialog counts.
        let at = (self.done + 1).min(self.total);
        match &self.current {
            Some(name) => format!("{doing}: {at} of {} · {name}", self.total),
            None => format!("{doing}: {at} of {}", self.total),
        }
    }

    /// How far it's got, as a percentage of the photos it's done with, for the progress bar.
    pub fn percent(&self) -> f32 {
        if self.total == 0 {
            return 100.;
        }
        (self.done as f64 / self.total as f64 * 100.) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_which_photo_of_how_many_it_is_at() {
        let mut job = Job::new(JobKind::MakingJpegs, 12);
        assert_eq!(job.text(), "Making JPEGs: 1 of 12");
        assert_eq!(job.percent(), 0.);

        job.start_on("DSC00273.HIF");
        assert_eq!(job.text(), "Making JPEGs: 1 of 12 · DSC00273.HIF");
        job.finish_one();
        job.finish_one();
        job.start_on("DSC00275.HIF");
        assert_eq!(job.text(), "Making JPEGs: 3 of 12 · DSC00275.HIF");
        job.finish_one();
        assert_eq!(job.percent(), 25.);
    }

    #[test]
    fn names_a_single_photo_alone() {
        let names = |kind| {
            let mut job = Job::new(kind, 1);
            let before = job.text();
            job.start_on("DSC00273.ARW");
            (before, job.text())
        };

        assert_eq!(
            names(JobKind::MakingJpegs),
            (
                "Making a JPEG".to_owned(),
                "Making a JPEG of DSC00273.ARW".to_owned()
            )
        );
        assert_eq!(
            names(JobKind::Recycling),
            (
                "Deleting a photo".to_owned(),
                "Deleting DSC00273.ARW".to_owned()
            )
        );
        assert_eq!(
            names(JobKind::SavingJpeg),
            ("Saving a JPEG".to_owned(), "Saving DSC00273.ARW".to_owned())
        );
        assert_eq!(
            names(JobKind::DeletingPermanently),
            (
                "Deleting a photo permanently".to_owned(),
                "Deleting DSC00273.ARW permanently".to_owned()
            )
        );
    }

    #[test]
    fn says_what_a_delete_does() {
        let mut job = Job::new(JobKind::Recycling, 150);
        job.start_on("DSC00001.ARW");
        assert_eq!(job.text(), "Deleting: 1 of 150 · DSC00001.ARW");

        let mut job = Job::new(JobKind::DeletingPermanently, 150);
        job.start_on("DSC00001.ARW");
        assert_eq!(job.text(), "Deleting permanently: 1 of 150 · DSC00001.ARW");
    }

    #[test]
    fn says_what_an_undo_or_redo_is_at() {
        let mut job = Job::new(JobKind::Undoing(ActionKind::MoveByFormat), 14);
        job.start_on("DSC00003.ARW");
        assert_eq!(job.text(), "Undoing Move by Format: 1 of 14 · DSC00003.ARW");

        let mut job = Job::new(JobKind::Redoing(ActionKind::Rename), 1);
        job.start_on("DSC00001.ARW");
        assert_eq!(job.text(), "Redoing Rename: DSC00001.ARW");
    }

    #[test]
    fn done_with_every_photo_it_counts_no_further() {
        let mut job = Job::new(JobKind::Recycling, 2);
        for _ in 0..3 {
            job.finish_one();
        }

        // Still under way, as when its JPEGs go on the clipboard.
        assert_eq!(job.text(), "Deleting: 2 of 2");
        assert_eq!(job.percent(), 100.);
    }

    #[test]
    fn cancel_is_remembered_until_it_stops() {
        let mut job = Job::new(JobKind::MakingJpegs, 3);
        job.start_on("a.png");
        assert!(!job.is_cancelling());

        job.cancel();

        assert!(job.is_cancelling());
        // It goes on with the photo it's working on meanwhile.
        assert_eq!(job.text(), "Making JPEGs: 1 of 3 · a.png");
    }
}
