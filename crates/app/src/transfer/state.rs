//! What a paste or a drop holds: the files and folders it moves or copies into a folder, of any
//! kind, as Explorer takes them, how that's going, and then how it went.
//!
//! It has no UI code and calls no file system: the dialog counts the files in the background and
//! hands in what it found, then runs each step in the background and hands in what it did.

use std::path::{Path, PathBuf};

use imangoe_core::fileops::Outcome;
use imangoe_core::fileops::folders::{Done, Plan, Step};

use crate::browser::format_size;
use crate::move_by_format::{Trouble, count, names, reasons};

/// Where the files come from, which the dialog's title says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// From the clipboard: copied, or moved once they were cut.
    Paste,
    /// Dropped on the window.
    Drop,
}

/// What a file or folder taken is, as the report counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A photo, which the folder shows.
    Photo,
    /// A file of another kind, which the folder doesn't show.
    File,
    Folder,
}

/// A file or folder to move or copy, once counted, with what that takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    /// Where a folder goes, which can have a number added; a file's folder.
    pub target: PathBuf,
    pub steps: Vec<Step>,
}

/// What counting the files and folders found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counted {
    pub items: Vec<Item>,
    /// Links and junctions, and whole drives, by name: they aren't taken.
    pub left_out: Vec<String>,
    /// Those no longer there.
    pub missing: Vec<String>,
    /// Those that couldn't be looked at, with why.
    pub failed: Vec<(String, String)>,
    /// The links and junctions in the folders, which stay where they are.
    pub links: Vec<String>,
    /// The folders in them that couldn't be read, with why: what's in them stays.
    pub unreadable: Vec<(String, String)>,
}

impl Counted {
    /// Takes in what a plan of the folder `item`'s steps left out: links, and folders that
    /// couldn't be read, named from the folder above the item.
    pub fn note_plan(&mut self, item: &Path, plan: &Plan) {
        let above = item.parent().unwrap_or(item);
        self.links
            .extend(plan.links.iter().map(|link| relative(link, above)));
        self.unreadable.extend(
            plan.unreadable
                .iter()
                .map(|(folder, reason)| (relative(folder, above), reason.clone())),
        );
    }
}

/// A file or folder taken, as the move or copy goes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Taken {
    path: PathBuf,
    kind: Kind,
    target: PathBuf,
    /// Something of it didn't go as asked.
    trouble: bool,
    /// Something of it was moved or copied, or a folder of it made: not all of it was there
    /// already.
    went: bool,
    /// It's no longer where it was: moved.
    gone: bool,
    /// Every step of it ran.
    finished: bool,
}

/// A move or copy under way, or done.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    /// The work, in files moved or copied one at a time, and folders moved in one go, and the
    /// files' size.
    pub total: usize,
    pub total_bytes: u64,
    pub done: usize,
    pub done_bytes: u64,
    /// The file or folder being moved or copied now.
    pub current: Option<String>,
    /// Cancel was pressed: it stops after the step under way.
    pub cancelling: bool,
    /// It stopped before every step ran.
    pub cancelled: bool,
    taken: Vec<Taken>,
    /// Files the same as those there already, which stay where they are, and so do they.
    already_there: usize,
    /// Files moved or copied under a name with a number, beside another of their name.
    numbered: usize,
    copied_only: Vec<(String, String)>,
    missing: Vec<String>,
    failed: Vec<(String, String)>,
    /// Folders a move left where they were, as something is still in them.
    stayed: Vec<String>,
    left_out: Vec<String>,
    links: Vec<String>,
    unreadable: Vec<(String, String)>,
}

/// Where the move or copy is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// Looking at what's taken, and counting the files in folders.
    Counting,
    Running(Run),
    Done(Run),
}

/// A paste or drop: the files and folders moved or copied into a folder, and how it goes.
pub struct TransferState {
    into: PathBuf,
    copies: bool,
    origin: Origin,
    stage: Stage,
}

impl TransferState {
    /// A move into the folder `into`, or with `copies`, a copy, from `origin`, counting first.
    pub fn new(into: PathBuf, copies: bool, origin: Origin) -> Self {
        Self {
            into,
            copies,
            origin,
            stage: Stage::Counting,
        }
    }

    pub fn destination(&self) -> &Path {
        &self.into
    }

    pub fn copies(&self) -> bool {
        self.copies
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    /// Whether it's counting or moving, which only its Cancel stops.
    pub fn is_running(&self) -> bool {
        !matches!(self.stage, Stage::Done(_))
    }

    /// The dialog's title.
    pub fn title(&self) -> &'static str {
        match (self.origin, self.copies) {
            (Origin::Paste, _) => "Pasting",
            (Origin::Drop, true) => "Copying",
            (Origin::Drop, false) => "Moving",
        }
    }

    /// The verbs for what's done, as `Move`, `Moving` and `moved`.
    fn words(&self) -> (&'static str, &'static str, &'static str) {
        if self.copies {
            ("Copy", "Copying", "copied")
        } else {
            ("Move", "Moving", "moved")
        }
    }

    /// Takes what counting found and starts running its steps, unless Cancel was pressed while
    /// it counted. Returns the steps of each file and folder taken, by its place among them.
    pub fn counted(&mut self, counted: Counted) -> Vec<(usize, Vec<Step>)> {
        let cancelled = matches!(&self.stage, Stage::Running(run) if run.cancelling);
        let mut run = Run {
            left_out: counted.left_out,
            missing: counted.missing,
            failed: counted.failed,
            links: counted.links,
            unreadable: counted.unreadable,
            ..Run::default()
        };
        let mut work = Vec::new();
        for (at, item) in counted.items.into_iter().enumerate() {
            for step in &item.steps {
                if let Some(bytes) = work_of(step) {
                    run.total += 1;
                    run.total_bytes += bytes;
                }
            }
            run.taken.push(Taken {
                path: item.path,
                kind: item.kind,
                target: item.target,
                trouble: false,
                went: false,
                gone: false,
                finished: false,
            });
            work.push((at, item.steps));
        }
        run.cancelling = cancelled;
        self.stage = Stage::Running(run);
        if cancelled { Vec::new() } else { work }
    }

    /// The step `step` is under way.
    pub fn working_on(&mut self, step: &Step) {
        let Stage::Running(run) = &mut self.stage else {
            return;
        };
        let path = match step {
            Step::File { from, .. } | Step::MoveFolder { from, .. } => from,
            Step::MakeFolder(_) | Step::RemoveEmptied { .. } => return,
        };
        run.current = Some(name_of(path));
    }

    /// Takes what the step `step` of the file or folder at `at` did, or why it failed.
    pub fn did(&mut self, at: usize, step: &Step, result: &Result<Done, String>) {
        let Stage::Running(run) = &mut self.stage else {
            return;
        };
        let Some(taken) = run.taken.get(at) else {
            return;
        };
        let item = taken.path.clone();
        let label = |path: &Path| relative(path, item.parent().unwrap_or(&item));
        let counts = work_of(step);
        let mut trouble = false;
        match (step, result) {
            (_, Err(reason)) => {
                let path = match step {
                    Step::MakeFolder(folder) => folder,
                    Step::MoveFolder { from, .. } | Step::File { from, .. } => from,
                    Step::RemoveEmptied { from: folder, .. } => folder,
                };
                // A folder that can't be made where it goes is named as the folder taken.
                let name = match step {
                    Step::MakeFolder(_) => name_of(path),
                    _ => label(path),
                };
                run.failed.push((name, reason.clone()));
                trouble = true;
            }
            (Step::MakeFolder(_), Ok(Done::Made { new: true })) => run.taken[at].went = true,
            (Step::MoveFolder { from, .. }, Ok(Done::Moved)) => {
                run.taken[at].went = true;
                if *from == item {
                    run.taken[at].gone = true;
                }
            }
            (Step::MoveFolder { .. }, Ok(Done::Planned(plan))) => {
                // Its files take the place of the folder in the count.
                let (files, bytes) = plan.files();
                run.total = run.total - 1 + files;
                run.total_bytes += bytes;
                run.current = None;
                let above = item.parent().unwrap_or(&item);
                run.links
                    .extend(plan.links.iter().map(|link| relative(link, above)));
                run.unreadable.extend(
                    plan.unreadable
                        .iter()
                        .map(|(folder, reason)| (relative(folder, above), reason.clone())),
                );
                return;
            }
            (Step::File { from, .. }, Ok(Done::File(outcome))) => match outcome {
                Outcome::Moved { to, .. } | Outcome::Copied { to, .. } => {
                    run.taken[at].went = true;
                    // Beside another file of its name: a copy into its own folder is a copy
                    // that's asked for, and takes a number as it should.
                    if to.file_name() != from.file_name() && to.parent() != from.parent() {
                        run.numbered += 1;
                    }
                    if *from == item && matches!(outcome, Outcome::Moved { .. }) {
                        run.taken[at].gone = true;
                    }
                }
                Outcome::AlreadyThere { .. } => run.already_there += 1,
                Outcome::CopiedOnly { reason, .. } => {
                    run.copied_only.push((label(from), reason.clone()));
                    trouble = true;
                }
                Outcome::Missing => {
                    run.missing.push(label(from));
                    trouble = true;
                }
                Outcome::Skipped { .. } | Outcome::NotReplaced { .. } => {
                    let reason = "a file of that name is there".to_owned();
                    run.failed.push((label(from), reason));
                    trouble = true;
                }
                // Not done: it's where it was, and the steps after it don't run.
                Outcome::Cancelled => {
                    run.current = None;
                    return;
                }
            },
            (Step::RemoveEmptied { from: folder, .. }, Ok(Done::Removed)) if *folder == item => {
                run.taken[at].gone = true;
            }
            (Step::RemoveEmptied { from: folder, .. }, Ok(Done::NotEmpty)) => {
                run.stayed.push(label(folder));
                trouble = true;
            }
            _ => {}
        }
        if trouble {
            run.taken[at].trouble = true;
        }
        if let Some(bytes) = counts {
            run.done += 1;
            run.done_bytes += bytes;
        }
    }

    /// Every step of the file or folder at `at` has run.
    pub fn finished(&mut self, at: usize) {
        if let Stage::Running(run) = &mut self.stage
            && let Some(taken) = run.taken.get_mut(at)
        {
            taken.finished = true;
        }
    }

    /// Cancel was pressed: it stops once the step under way is done.
    pub fn cancel(&mut self) {
        match &mut self.stage {
            Stage::Running(run) => run.cancelling = true,
            // Counting, it starts nothing once it has counted.
            Stage::Counting => {
                self.stage = Stage::Running(Run {
                    cancelling: true,
                    ..Run::default()
                });
            }
            Stage::Done(_) => {}
        }
    }

    /// Whether Cancel was pressed.
    pub fn is_cancelling(&self) -> bool {
        matches!(&self.stage, Stage::Running(run) if run.cancelling)
    }

    /// It has stopped, done or cancelled.
    pub fn finish(&mut self) {
        let run = match &self.stage {
            Stage::Running(run) => run.clone(),
            Stage::Counting => Run {
                cancelled: true,
                ..Run::default()
            },
            Stage::Done(_) => return,
        };
        let mut run = run;
        run.current = None;
        // Cancel pressed once the last step was under way leaves nothing undone.
        run.cancelled = run.cancelling
            && (run.taken.is_empty() || run.taken.iter().any(|taken| !taken.finished));
        self.stage = Stage::Done(run);
    }

    /// Once done: whether it stopped before everything was moved or copied.
    pub fn was_cancelled(&self) -> bool {
        matches!(&self.stage, Stage::Done(run) if run.cancelled)
    }

    /// While it runs: what it's at, how far it's got in bytes, and as a percentage.
    pub fn progress(&self) -> (String, String, f32) {
        let run = match &self.stage {
            Stage::Counting => return ("Counting files…".to_owned(), String::new(), 0.),
            Stage::Running(run) | Stage::Done(run) => run,
        };
        let (_, doing, _) = self.words();
        let at = (run.done + 1).min(run.total.max(1));
        let line = match (&run.current, run.cancelling) {
            (_, true) => "Cancelling…".to_owned(),
            (Some(name), false) => format!("{doing} {at} of {}: {name}", run.total),
            (None, false) => format!("{doing} {at} of {}", run.total),
        };
        let bytes = format!(
            "{} of {}",
            format_size(run.done_bytes),
            format_size(run.total_bytes)
        );
        let share = if run.total_bytes > 0 {
            run.done_bytes as f64 / run.total_bytes as f64
        } else {
            run.done as f64 / run.total.max(1) as f64
        };
        (line, bytes, (share * 100.) as f32)
    }

    /// Once done: what went, as `Copied 3 photos, 2 other files and 1 folder.`, and what was
    /// there already.
    pub fn summary(&self) -> Option<String> {
        let Stage::Done(run) = &self.stage else {
            return None;
        };
        let (_, _, done) = self.words();
        let mut summary = match (went(run), run.cancelled) {
            (Some(what), true) => format!("Cancelled: {what} {done}."),
            (None, true) => format!("Cancelled: nothing was {done}."),
            (Some(what), false) => {
                let mut verb = done.to_owned();
                verb[..1].make_ascii_uppercase();
                format!("{verb} {what}.")
            }
            (None, false) => format!("Nothing was {done}."),
        };
        if let Some(besides) = besides(run) {
            summary.push(' ');
            summary.push_str(&besides);
        }
        Some(summary)
    }

    /// Once done: the title and detail of the notification that says how it went, when it went
    /// well, as `Pasted 3 photos here` or `Moved 2 photos to Selects`.
    pub fn notice(&self) -> Option<(String, Option<String>)> {
        let Stage::Done(run) = &self.stage else {
            return None;
        };
        let folder = name_of(&self.into);
        let title = match (went(run), self.origin, self.copies) {
            (Some(what), Origin::Paste, true) => format!("Pasted {what} here"),
            (Some(what), Origin::Paste, false) => format!("Moved {what} here"),
            (Some(what), Origin::Drop, true) => format!("Copied {what} to {folder}"),
            (Some(what), Origin::Drop, false) => format!("Moved {what} to {folder}"),
            (None, Origin::Paste, _) => "Nothing was pasted".to_owned(),
            (None, Origin::Drop, true) => "Nothing was copied".to_owned(),
            (None, Origin::Drop, false) => "Nothing was moved".to_owned(),
        };
        Some((title, besides(run)))
    }

    /// Once done: what didn't go as asked.
    pub fn troubles(&self) -> Vec<Trouble> {
        let Stage::Done(run) = &self.stage else {
            return Vec::new();
        };
        let (_, _, done) = self.words();
        let mut troubles = Vec::new();
        if !run.copied_only.is_empty() {
            troubles.push(Trouble {
                title: format!(
                    "{} copied, but the original stays where it was",
                    run.copied_only.len()
                ),
                lines: reasons(&run.copied_only),
            });
        }
        if !run.missing.is_empty() {
            troubles.push(Trouble {
                title: format!("{} no longer there", run.missing.len()),
                lines: vec![names(&run.missing)],
            });
        }
        if !run.failed.is_empty() {
            troubles.push(Trouble {
                title: format!("{} couldn't be {done}", run.failed.len()),
                lines: reasons(&run.failed),
            });
        }
        if !run.stayed.is_empty() {
            let title = match run.stayed.len() {
                1 => "1 folder stayed where it was, as something is still in it".to_owned(),
                many => {
                    format!("{many} folders stayed where they were, as something is still in them")
                }
            };
            troubles.push(Trouble {
                title,
                lines: vec![names(&run.stayed)],
            });
        }
        if !run.left_out.is_empty() {
            troubles.push(Trouble {
                title: format!(
                    "{} left out: links and whole drives aren't {done}",
                    run.left_out.len()
                ),
                lines: vec![names(&run.left_out)],
            });
        }
        if !run.links.is_empty() {
            let title = match run.links.len() {
                1 => "1 link in the folders stayed where it is".to_owned(),
                many => format!("{many} links in the folders stayed where they are"),
            };
            troubles.push(Trouble {
                title,
                lines: vec![names(&run.links)],
            });
        }
        if !run.unreadable.is_empty() {
            let title = match run.unreadable.len() {
                1 => "1 folder couldn't be read, and what's in it stayed where it is".to_owned(),
                many => format!(
                    "{many} folders couldn't be read, and what's in them stayed where it is"
                ),
            };
            troubles.push(Trouble {
                title,
                lines: reasons(&run.unreadable),
            });
        }
        troubles
    }

    /// Once done: the files and folders that are no longer where they were.
    pub fn gone(&self) -> Vec<PathBuf> {
        let Stage::Done(run) = &self.stage else {
            return Vec::new();
        };
        run.taken
            .iter()
            .filter(|taken| taken.gone)
            .map(|taken| taken.path.clone())
            .collect()
    }

    /// Once done: the folders that moved, from where to where, for the browser to follow its
    /// open folder if it was one of them, or in one.
    pub fn moved_folders(&self) -> Vec<(PathBuf, PathBuf)> {
        let Stage::Done(run) = &self.stage else {
            return Vec::new();
        };
        run.taken
            .iter()
            .filter(|taken| taken.gone && taken.kind == Kind::Folder)
            .map(|taken| (taken.path.clone(), taken.target.clone()))
            .collect()
    }

    /// The folders that have something new in them, or are new: the folder the files went to,
    /// and the folders taken there, as the folder tree shows them.
    pub fn changed_folders(&self) -> Vec<PathBuf> {
        let mut folders = vec![self.into.clone()];
        if let Stage::Running(run) | Stage::Done(run) = &self.stage {
            folders.extend(
                run.taken
                    .iter()
                    .filter(|taken| taken.kind == Kind::Folder)
                    .map(|taken| taken.target.clone()),
            );
        }
        folders
    }
}

/// What went of what was taken, as `3 photos, 2 other files and 1 folder`: those every step of
/// which went as asked, which weren't all there already. `None` for nothing.
fn went(run: &Run) -> Option<String> {
    let went = |kind: Kind| {
        run.taken
            .iter()
            .filter(|taken| taken.kind == kind && taken.finished && !taken.trouble && taken.went)
            .count()
    };
    what_went(went(Kind::Photo), went(Kind::File), went(Kind::Folder))
}

/// What a report says besides what went: the files there already, and those that took a number.
fn besides(run: &Run) -> Option<String> {
    let mut lines = Vec::new();
    match run.already_there {
        0 => {}
        1 => lines.push("1 file was there already, the same.".to_owned()),
        many => lines.push(format!("{many} files were there already, the same.")),
    }
    if run.numbered > 0 {
        lines.push(format!(
            "{} with a number added, as another file of the name is there.",
            count(run.numbered, "file", "files")
        ));
    }
    (!lines.is_empty()).then(|| lines.join(" "))
}

/// How much work `step` counts as, in bytes, if it counts: a file, or a folder moved in one go.
fn work_of(step: &Step) -> Option<u64> {
    match step {
        Step::File { size, .. } => Some(*size),
        Step::MoveFolder { .. } => Some(0),
        Step::MakeFolder(_) | Step::RemoveEmptied { .. } => None,
    }
}

/// What went, as `3 photos, 2 other files and a folder`; `None` for nothing.
fn what_went(photos: usize, files: usize, folders: usize) -> Option<String> {
    let mut parts = Vec::new();
    if photos > 0 {
        parts.push(count(photos, "photo", "photos"));
    }
    if files > 0 {
        let (one, many) = if photos > 0 {
            ("other file", "other files")
        } else {
            ("file", "files")
        };
        parts.push(count(files, one, many));
    }
    if folders > 0 {
        parts.push(count(folders, "folder", "folders"));
    }
    match parts.as_slice() {
        [] => None,
        [one] => Some(one.clone()),
        [first @ .., last] => Some(format!("{} and {last}", first.join(", "))),
    }
}

/// A file or folder's name, for showing.
pub fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `path` as the report names it: from `above`, the folder above what was taken, as
/// `Trip\Day 2\DSC00002.HIF`.
fn relative(path: &Path, above: &Path) -> String {
    path.strip_prefix(above).map_or_else(
        |_| path.display().to_string(),
        |inside| inside.display().to_string(),
    )
}

#[cfg(test)]
mod tests {
    use imangoe_core::fileops::folders::Plan;

    use super::*;

    fn file(path: &str, into: &str, size: u64) -> Step {
        Step::File {
            from: PathBuf::from(path),
            into: PathBuf::from(into),
            size,
        }
    }

    fn item(path: &str, kind: Kind, target: &str, steps: Vec<Step>) -> Item {
        Item {
            path: PathBuf::from(path),
            name: name_of(Path::new(path)),
            kind,
            target: PathBuf::from(target),
            steps,
        }
    }

    fn copied(to: &str) -> Result<Done, String> {
        Ok(Done::File(Outcome::Copied {
            to: PathBuf::from(to),
            replaced: false,
        }))
    }

    fn moved(to: &str) -> Result<Done, String> {
        Ok(Done::File(Outcome::Moved {
            to: PathBuf::from(to),
            copied: false,
            replaced: false,
        }))
    }

    /// Runs every step of `work` through `answer`, as the dialog does, then finishes.
    fn run_through(
        state: &mut TransferState,
        work: Vec<(usize, Vec<Step>)>,
        answer: impl Fn(&Step) -> Result<Done, String>,
    ) {
        for (at, steps) in work {
            for step in &steps {
                state.working_on(step);
                state.did(at, step, &answer(step));
            }
            state.finished(at);
        }
        state.finish();
    }

    #[test]
    fn copies_photos_other_files_and_folders_and_says_so() {
        let mut state = TransferState::new(PathBuf::from("/Sorted"), true, Origin::Paste);
        assert_eq!(state.title(), "Pasting");
        assert_eq!(state.progress().0, "Counting files…");

        let work = state.counted(Counted {
            items: vec![
                item(
                    "/Card/a.ARW",
                    Kind::Photo,
                    "/Sorted",
                    vec![file("/Card/a.ARW", "/Sorted", 30)],
                ),
                item(
                    "/Card/notes.txt",
                    Kind::File,
                    "/Sorted",
                    vec![file("/Card/notes.txt", "/Sorted", 10)],
                ),
                item(
                    "/Card/Trip",
                    Kind::Folder,
                    "/Sorted/Trip",
                    vec![
                        Step::MakeFolder(PathBuf::from("/Sorted/Trip")),
                        file("/Card/Trip/b.HIF", "/Sorted/Trip", 60),
                    ],
                ),
            ],
            ..Counted::default()
        });
        state.working_on(&work[2].1[1]);
        assert_eq!(
            state.progress(),
            (
                "Copying 1 of 3: b.HIF".to_owned(),
                "0 bytes of 100 bytes".to_owned(),
                0.
            )
        );
        run_through(&mut state, work, |step| match step {
            Step::File { from, into, .. } => {
                copied(&into.join(from.file_name().unwrap()).display().to_string())
            }
            _ => Ok(Done::Made { new: true }),
        });

        assert_eq!(
            state.summary().unwrap(),
            "Copied 1 photo, 1 other file and 1 folder."
        );
        assert!(state.troubles().is_empty());
        assert!(state.gone().is_empty(), "a copy leaves them");
        assert_eq!(
            state.changed_folders(),
            [PathBuf::from("/Sorted"), PathBuf::from("/Sorted/Trip")]
        );
    }

    #[test]
    fn a_move_says_what_left_and_where_folders_went() {
        let mut state = TransferState::new(PathBuf::from("/Sorted"), false, Origin::Drop);
        assert_eq!(state.title(), "Moving");
        let work = state.counted(Counted {
            items: vec![
                item(
                    "/Photos/Trip",
                    Kind::Folder,
                    "/Sorted/Trip",
                    vec![Step::MoveFolder {
                        from: PathBuf::from("/Photos/Trip"),
                        to: PathBuf::from("/Sorted/Trip"),
                    }],
                ),
                item(
                    "/Photos/a.ARW",
                    Kind::Photo,
                    "/Sorted",
                    vec![file("/Photos/a.ARW", "/Sorted", 30)],
                ),
            ],
            left_out: vec!["Latest".to_owned()],
            ..Counted::default()
        });
        run_through(&mut state, work, |step| match step {
            Step::MoveFolder { .. } => Ok(Done::Moved),
            _ => moved("/Sorted/a.ARW"),
        });

        assert_eq!(state.summary().unwrap(), "Moved 1 photo and 1 folder.");
        assert_eq!(
            state.gone(),
            [
                PathBuf::from("/Photos/Trip"),
                PathBuf::from("/Photos/a.ARW")
            ]
        );
        assert_eq!(
            state.moved_folders(),
            [(PathBuf::from("/Photos/Trip"), PathBuf::from("/Sorted/Trip"))]
        );
        let troubles = state.troubles();
        assert_eq!(troubles.len(), 1);
        assert_eq!(
            troubles[0].title,
            "1 left out: links and whole drives aren't moved"
        );
    }

    #[test]
    fn a_folder_planned_file_by_file_counts_its_files_and_what_stays() {
        let mut state = TransferState::new(PathBuf::from("/Sorted"), false, Origin::Drop);
        let trip = PathBuf::from("/Card/Trip");
        let move_whole = Step::MoveFolder {
            from: trip.clone(),
            to: PathBuf::from("/Sorted/Trip"),
        };
        let work = state.counted(Counted {
            items: vec![item(
                "/Card/Trip",
                Kind::Folder,
                "/Sorted/Trip",
                vec![move_whole.clone()],
            )],
            ..Counted::default()
        });
        assert_eq!(state.progress().0, "Moving 1 of 1");
        // On another drive, it's moved file by file.
        let plan = Plan {
            target: PathBuf::from("/Sorted/Trip"),
            steps: vec![
                Step::MakeFolder(PathBuf::from("/Sorted/Trip")),
                file("/Card/Trip/a.ARW", "/Sorted/Trip", 30),
                file("/Card/Trip/b.ARW", "/Sorted/Trip", 30),
                file("/Card/Trip/c.ARW", "/Sorted/Trip", 30),
                Step::RemoveEmptied {
                    from: trip.clone(),
                    to: PathBuf::from("/Sorted/Trip"),
                },
            ],
            links: vec![PathBuf::from("/Card/Trip/Latest")],
            unreadable: Vec::new(),
        };
        let at = work[0].0;
        state.did(at, &move_whole, &Ok(Done::Planned(plan.clone())));
        assert_eq!(state.progress().0, "Moving 1 of 3");
        let outcomes = [
            Ok(Done::Made { new: true }),
            moved("/Sorted/Trip/a.ARW"),
            Ok(Done::File(Outcome::AlreadyThere {
                existing: PathBuf::from("/Sorted/Trip/b.ARW"),
            })),
            Ok(Done::File(Outcome::CopiedOnly {
                to: PathBuf::from("/Sorted/Trip/c.ARW"),
                reason: "it's read-only".to_owned(),
                replaced: false,
            })),
            Ok(Done::NotEmpty),
        ];
        for (step, outcome) in plan.steps.iter().zip(outcomes) {
            state.did(at, step, &outcome);
        }
        state.finished(at);
        state.finish();

        assert_eq!(
            state.summary().unwrap(),
            "Nothing was moved. 1 file was there already, the same."
        );
        assert!(
            state.gone().is_empty(),
            "the folder stays, with what's left"
        );
        let troubles: Vec<(String, Vec<String>)> = state
            .troubles()
            .into_iter()
            .map(|trouble| (trouble.title, trouble.lines))
            .collect();
        // Named from the folder above what was taken, as the paths were given.
        assert_eq!(
            troubles,
            [
                (
                    "1 copied, but the original stays where it was".to_owned(),
                    vec!["Trip/c.ARW: it's read-only".to_owned()]
                ),
                (
                    "1 folder stayed where it was, as something is still in it".to_owned(),
                    vec!["Trip".to_owned()]
                ),
                (
                    "1 link in the folders stayed where it is".to_owned(),
                    vec!["Trip/Latest".to_owned()]
                ),
            ]
        );
    }

    #[test]
    fn cancel_stops_between_steps_and_says_what_went() {
        let mut state = TransferState::new(PathBuf::from("/Sorted"), true, Origin::Paste);
        let work = state.counted(Counted {
            items: vec![
                item(
                    "/a.ARW",
                    Kind::Photo,
                    "/Sorted",
                    vec![file("/a.ARW", "/Sorted", 1)],
                ),
                item(
                    "/b.ARW",
                    Kind::Photo,
                    "/Sorted",
                    vec![file("/b.ARW", "/Sorted", 1)],
                ),
            ],
            ..Counted::default()
        });
        let (at, steps) = &work[0];
        state.did(*at, &steps[0], &copied("/Sorted/a.ARW"));
        state.finished(*at);
        state.cancel();
        assert_eq!(state.progress().0, "Cancelling…");
        state.finish();

        assert!(state.was_cancelled());
        assert_eq!(state.summary().unwrap(), "Cancelled: 1 photo copied.");
    }

    #[test]
    fn cancelled_while_counting_starts_nothing() {
        let mut state = TransferState::new(PathBuf::from("/Sorted"), true, Origin::Drop);
        state.cancel();

        let work = state.counted(Counted {
            items: vec![item(
                "/a.ARW",
                Kind::Photo,
                "/Sorted",
                vec![file("/a.ARW", "/Sorted", 1)],
            )],
            ..Counted::default()
        });
        state.finish();

        assert!(work.is_empty());
        assert!(state.was_cancelled());
        assert_eq!(state.summary().unwrap(), "Cancelled: nothing was copied.");
    }

    #[test]
    fn names_numbered_copies_and_failures() {
        let mut state = TransferState::new(PathBuf::from("/Photos"), true, Origin::Paste);
        let work = state.counted(Counted {
            items: vec![
                item(
                    "/Card/a.ARW",
                    Kind::Photo,
                    "/Photos",
                    vec![file("/Card/a.ARW", "/Photos", 1)],
                ),
                item(
                    "/Card/b.ARW",
                    Kind::Photo,
                    "/Photos",
                    vec![file("/Card/b.ARW", "/Photos", 1)],
                ),
                item(
                    "/Photos/c.ARW",
                    Kind::Photo,
                    "/Photos",
                    vec![file("/Photos/c.ARW", "/Photos", 1)],
                ),
            ],
            missing: vec!["d.ARW".to_owned()],
            ..Counted::default()
        });
        run_through(&mut state, work, |step| match step {
            Step::File { from, .. } if from.ends_with("a.ARW") => copied("/Photos/a (2).ARW"),
            // Copied into its own folder: the number is what's asked for.
            Step::File { from, .. } if from.ends_with("c.ARW") => copied("/Photos/c (2).ARW"),
            _ => Err("the card was taken out".to_owned()),
        });

        assert_eq!(
            state.summary().unwrap(),
            "Copied 2 photos. 1 file with a number added, as another file of the name is there."
        );
        assert_eq!(
            state.notice().unwrap(),
            (
                "Pasted 2 photos here".to_owned(),
                Some(
                    "1 file with a number added, as another file of the name is there.".to_owned()
                )
            )
        );
        let titles: Vec<String> = state.troubles().into_iter().map(|t| t.title).collect();
        assert_eq!(titles, ["1 no longer there", "1 couldn't be copied"]);
        assert_eq!(what_went(0, 2, 0).unwrap(), "2 files");
        assert_eq!(what_went(3, 0, 2).unwrap(), "3 photos and 2 folders");
    }
}
