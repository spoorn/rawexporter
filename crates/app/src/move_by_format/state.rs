//! What Move by Format holds: the photos to move, a row for each of their formats with the folder
//! that format's photos go to, how the move is going, and then how it went. Move to… and Copy
//! to… use it too, with one row for all the photos.
//!
//! It has no UI code and calls no file system: the dialog looks at the folders in the background
//! and hands in what it found, and hands in what became of each photo as it's moved.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use imangoe_core::browse::{Entry, EntryKind};
use imangoe_core::fileops::{Found, OnConflict, Outcome};
use imangoe_core::format::ImageFormat;

use crate::browser::format_size;

/// The formats, in the order the dialog lists them.
const FORMATS: [ImageFormat; 4] = [
    ImageFormat::Arw,
    ImageFormat::Heif,
    ImageFormat::Jpeg,
    ImageFormat::Png,
];

/// How many photos a line of the report names before it says how many more there are.
const NAMES_SHOWN: usize = 12;

/// The choices for a file of the same name, in the order the dialog offers them.
pub const CONFLICTS: [(OnConflict, &str); 3] = [
    (OnConflict::Skip, "Skip it"),
    (OnConflict::KeepBoth, "Keep both"),
    (OnConflict::Replace, "Replace it"),
];

/// The key a format's destination is kept under in the settings.
pub fn format_key(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Arw => "arw",
        ImageFormat::Heif => "heif",
        ImageFormat::Jpeg => "jpeg",
        ImageFormat::Png => "png",
    }
}

/// The keys the destinations of Move to… and Copy to… are kept under, beside the formats'.
pub const MOVE_TO_KEY: &str = "move-to";
pub const COPY_TO_KEY: &str = "copy-to";

/// What the dialog does with the photos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Moves them into a folder for each format.
    ByFormat,
    /// Moves them all into one folder.
    MoveTo,
    /// Copies them all into one folder, leaving them where they are too.
    CopyTo,
}

impl Kind {
    /// Whether the photos stay where they are, copied.
    pub fn copies(self) -> bool {
        self == Self::CopyTo
    }

    /// The verb for what's done, as `Move`, `Moving` and `moved`.
    fn words(self) -> (&'static str, &'static str, &'static str) {
        if self.copies() {
            ("Copy", "Copying", "copied")
        } else {
            ("Move", "Moving", "moved")
        }
    }
}

/// Which photos the dialog moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Those selected. The `folders` selected with them stay where they are.
    Selection { folders: usize },
    /// Every photo the folder lists.
    Folder,
}

/// A photo to move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Photo {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
}

/// The photos of one format, and where they go.
#[derive(Debug, Clone)]
pub struct Row {
    pub format: ImageFormat,
    /// The extensions its photos have, as `.ARW`, the most common first.
    pub extensions: Vec<String>,
    pub photos: Vec<Photo>,
    /// Whether its photos move. Those of a row that's not stay where they are.
    pub included: bool,
    /// Where they go, as typed: a folder's name, for one in the folder the photos are in, or a
    /// full path.
    pub destination: String,
    /// What was found at the destination, when it's been looked at.
    pub check: Option<Check>,
}

impl Row {
    /// The format as the extensions of its photos, as `.JPG, .JPEG`.
    pub fn label(&self) -> String {
        self.extensions.join(", ")
    }

    pub fn bytes(&self) -> u64 {
        self.photos.iter().map(|photo| photo.size).sum()
    }

    /// How many photos it has, and their size, as `312 photos, 7.9 GB`.
    pub fn amount(&self) -> String {
        format!(
            "{}, {}",
            count(self.photos.len(), "photo", "photos"),
            format_size(self.bytes())
        )
    }
}

/// What was found at a folder photos are to go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// The folder looked at.
    pub folder: PathBuf,
    pub found: Found,
    /// Whether its drive has a Recycle Bin, for files the photos would replace.
    pub recycle_bin: bool,
}

/// Why a destination as typed can't be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Empty,
    /// A drive without the folder's path from its top, as `D:Photos`, or a path from the top of
    /// a drive without the drive, as `\Photos`.
    Partial,
    /// A name with a character Windows doesn't take in names, or ending in a space or a dot.
    BadName,
    /// The folder the photos are in already.
    SameFolder,
}

impl Problem {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "Type a folder's name, or a path",
            Self::Partial => r"Give the drive and the whole path, as D:\Photos, or a folder's name",
            Self::BadName => {
                r#"A folder's name can't have any of < > : " | ? * in it, or end in a space or a dot"#
            }
            Self::SameFolder => "That's the folder the photos are in",
        }
    }
}

/// The folder that `text`, as typed for a destination, names for photos in `folder`. A name, or
/// a path that starts with one, is in `folder`, and `..` goes up from it. Quotes around the text
/// are dropped, as Explorer's Copy as Path puts there.
pub fn resolve(folder: &Path, text: &str) -> Result<PathBuf, Problem> {
    let text = text.trim().trim_matches('"').trim();
    if text.is_empty() {
        return Err(Problem::Empty);
    }
    let typed = Path::new(text);
    let has_prefix = matches!(typed.components().next(), Some(Component::Prefix(_)));
    if (has_prefix || typed.has_root()) && !typed.is_absolute() {
        return Err(Problem::Partial);
    }
    let bad_name = typed.components().any(|component| match component {
        Component::Normal(name) => !is_good_name(&name.to_string_lossy()),
        _ => false,
    });
    if bad_name {
        return Err(Problem::BadName);
    }
    let resolved = if typed.is_absolute() {
        normalize(typed)
    } else {
        normalize(&folder.join(typed))
    };
    if same_path(&resolved, &normalize(folder)) {
        return Err(Problem::SameFolder);
    }
    Ok(resolved)
}

/// Whether Windows takes `name` as a folder's name as it is. It drops a space or a dot at the
/// end, so a folder of another name would be made.
fn is_good_name(name: &str) -> bool {
    let bad_character = name
        .chars()
        .any(|character| character < ' ' || r#"<>:"|?*"#.contains(character));
    !bad_character && !name.ends_with([' ', '.'])
}

/// `path` with `.` and `..` worked out, never going above its drive.
fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            other => normal.push(other.as_os_str()),
        }
    }
    normal
}

/// Whether two worked-out paths name the same folder, ignoring case as Windows does.
fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// What a row says under its destination: where its photos would go, or why they can't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub text: String,
    /// The photos can't go there as it is, and the move can't start.
    pub warning: bool,
}

/// The photos of one row, and the folder they go to, as a move hands them out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub row: usize,
    pub folder: PathBuf,
    pub photos: Vec<Photo>,
}

/// What went to the folder of one row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowResult {
    /// Where its photos went; `None` for a row that wasn't included.
    pub folder: Option<PathBuf>,
    /// The folder is there: the move made it, or found it. Not so when the move was cancelled
    /// before it got to the row.
    pub made: bool,
    pub moved: usize,
    /// Of those moved, how many under a name with a number added.
    pub renamed: usize,
    /// Of those moved, how many in place of a file of the same name.
    pub replaced: usize,
    /// Why the folder couldn't be made, so its photos stayed where they were.
    pub failed: Option<String>,
}

/// A move under way, or done.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    pub total: usize,
    pub total_bytes: u64,
    /// How many photos have been dealt with, moved or not, and their size.
    pub done: usize,
    pub done_bytes: u64,
    /// The photo being moved now.
    pub current: Option<String>,
    /// Cancel was pressed: the move stops after the photo being moved.
    pub cancelling: bool,
    /// The move stopped before every photo was dealt with.
    pub cancelled: bool,
    /// By row, what went to its folder.
    pub results: Vec<RowResult>,
    /// The photos that stayed where they were, as a file of the same name was there.
    pub skipped: Vec<String>,
    /// Those that stayed, as the file of the same name couldn't go to a Recycle Bin.
    pub not_replaced: Vec<String>,
    /// Those copied to another drive whose originals stayed, with why.
    pub copied_only: Vec<(String, String)>,
    /// Those gone from the folder before they could be moved.
    pub missing: Vec<String>,
    /// Those that couldn't be moved, with why.
    pub failed: Vec<(String, String)>,
}

/// Something in the report that didn't go as asked, with the photos it's about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub title: String,
    pub lines: Vec<String>,
}

/// What the report says of a row's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowReport {
    pub row: usize,
    pub label: String,
    pub folder: PathBuf,
    /// How many photos went there, or why none could.
    pub text: String,
    /// Whether the folder is there to be opened.
    pub opens: bool,
}

/// Where the dialog is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// Choosing where the photos go.
    Setup,
    Moving(Run),
    Done(Run),
}

/// The photos the dialog moves, by format, and where each format goes.
pub struct MoveState {
    /// The folder the photos are in.
    folder: PathBuf,
    scope: Scope,
    kind: Kind,
    rows: Vec<Row>,
    on_conflict: OnConflict,
    stage: Stage,
    /// It's a paste: the photos go to the open folder, which can be their own, at once.
    paste: bool,
    /// What a paste leaves out, by name: the folders and files on the clipboard that aren't
    /// photos.
    left_out: Vec<String>,
}

impl MoveState {
    /// The dialog for the photos among `entries`, which are in `folder`, chosen as `scope` says.
    /// A format's photos go where they went the last time, as `remembered` says by
    /// [`format_key`], or to a folder in `folder` named after their extension.
    pub fn new(
        folder: PathBuf,
        entries: &[Entry],
        scope: Scope,
        remembered: &BTreeMap<String, String>,
        on_conflict: OnConflict,
    ) -> Self {
        let rows = FORMATS
            .iter()
            .filter_map(|&format| {
                let photos: Vec<Photo> = entries
                    .iter()
                    .filter(|entry| entry.kind == EntryKind::Image(format))
                    .map(|entry| Photo {
                        path: entry.path.clone(),
                        name: entry.name.clone(),
                        size: entry.size.unwrap_or(0),
                    })
                    .collect();
                if photos.is_empty() {
                    return None;
                }
                let extensions = extensions(&photos);
                let destination = remembered
                    .get(format_key(format))
                    .filter(|text| !text.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| extensions[0].trim_start_matches('.').to_owned());
                Some(Row {
                    format,
                    extensions,
                    photos,
                    included: true,
                    destination,
                    check: None,
                })
            })
            .collect();
        Self {
            folder,
            scope,
            kind: Kind::ByFormat,
            rows,
            on_conflict,
            stage: Stage::Setup,
            paste: false,
            left_out: Vec::new(),
        }
    }

    /// The dialog that moves the photos among `entries`, or copies them as `kind` says, into one
    /// folder, `destination` as typed. They're in `folder`, chosen as `scope` says.
    pub fn to_one_folder(
        folder: PathBuf,
        entries: &[Entry],
        scope: Scope,
        kind: Kind,
        destination: String,
        on_conflict: OnConflict,
    ) -> Self {
        let photos: Vec<(ImageFormat, Photo)> = entries
            .iter()
            .filter_map(|entry| match entry.kind {
                EntryKind::Image(format) => Some((
                    format,
                    Photo {
                        path: entry.path.clone(),
                        name: entry.name.clone(),
                        size: entry.size.unwrap_or(0),
                    },
                )),
                EntryKind::Folder | EntryKind::File => None,
            })
            .collect();
        let rows = match photos.first() {
            Some(&(format, _)) => {
                let photos: Vec<Photo> = photos.into_iter().map(|(_, photo)| photo).collect();
                vec![Row {
                    format,
                    extensions: extensions(&photos),
                    photos,
                    included: true,
                    destination,
                    check: None,
                }]
            }
            None => Vec::new(),
        };
        Self {
            folder,
            scope,
            kind,
            rows,
            on_conflict,
            stage: Stage::Setup,
            paste: false,
            left_out: Vec::new(),
        }
    }

    /// The paste of `photos`, from the clipboard, into `destination`, the folder open: copied,
    /// or moved as `kind` says once they were cut. A name that's taken there takes a number, as
    /// a paste into the photos' own folder does. `left_out` names what the clipboard held that
    /// isn't a photo.
    pub fn pasting(
        photos: &[Entry],
        left_out: Vec<String>,
        kind: Kind,
        destination: &Path,
    ) -> Self {
        let mut state = Self::to_one_folder(
            destination.to_path_buf(),
            photos,
            Scope::Folder,
            kind,
            destination.display().to_string(),
            OnConflict::KeepBoth,
        );
        state.paste = true;
        state.left_out = left_out;
        state
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Whether it's a paste, which starts at once and goes to the open folder.
    pub fn is_paste(&self) -> bool {
        self.paste
    }

    /// Once done: whether the move was cancelled before every photo was dealt with.
    pub fn was_cancelled(&self) -> bool {
        matches!(&self.stage, Stage::Done(run) if run.cancelled)
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn is_running(&self) -> bool {
        matches!(self.stage, Stage::Moving(_))
    }

    pub fn on_conflict(&self) -> OnConflict {
        self.on_conflict
    }

    pub fn set_on_conflict(&mut self, on_conflict: OnConflict) {
        self.on_conflict = on_conflict;
    }

    pub fn set_included(&mut self, row: usize, included: bool) {
        if let Some(row) = self.rows.get_mut(row) {
            row.included = included;
        }
    }

    /// Takes the destination of `row` as typed. What was found at the one before is let go.
    pub fn set_destination(&mut self, row: usize, text: String) {
        if let Some(row) = self.rows.get_mut(row) {
            row.destination = text;
            row.check = None;
        }
    }

    /// The folder the photos of `row` go to, as typed. A paste's is the folder open, even when
    /// that's the photos' own.
    pub fn destination(&self, row: usize) -> Result<PathBuf, Problem> {
        if self.paste {
            return Ok(PathBuf::from(&self.rows[row].destination));
        }
        resolve(&self.folder, &self.rows[row].destination)
    }

    /// Takes what was found at a folder for `row`. It's kept only while the row still goes there.
    pub fn set_check(&mut self, row: usize, check: Check) {
        if self.destination(row).as_ref() == Ok(&check.folder) {
            self.rows[row].check = Some(check);
        }
    }

    /// What `row` says under its destination.
    pub fn hint(&self, at: usize) -> Hint {
        let row = &self.rows[at];
        if !row.included {
            let text = if row.photos.len() == 1 {
                "Stays where it is"
            } else {
                "Stay where they are"
            };
            return Hint {
                text: text.to_owned(),
                warning: false,
            };
        }
        let folder = match self.destination(at) {
            Ok(folder) => folder,
            Err(problem) => {
                return Hint {
                    text: problem.message().to_owned(),
                    warning: true,
                };
            }
        };
        let mut text = folder.display().to_string();
        let mut warning = false;
        if let Some(check) = row.check.as_ref().filter(|check| check.folder == folder) {
            match check.found {
                Found::Nothing => text.push_str(" (a new folder)"),
                Found::File => {
                    text.push_str(": a file has that name");
                    warning = true;
                }
                Found::NoDrive => {
                    text.push_str(": that drive isn't there");
                    warning = true;
                }
                Found::Folder | Found::Unknown => {}
            }
            if self.on_conflict == OnConflict::Replace && !check.recycle_bin && !warning {
                text.push_str(". No Recycle Bin there, so nothing is replaced");
            }
        }
        Hint { text, warning }
    }

    /// How many photos the move takes: those of the rows included.
    pub fn photo_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.included)
            .map(|row| row.photos.len())
            .sum()
    }

    /// Whether the move can start: there are photos to move, and every row included goes to a
    /// folder that can be.
    pub fn can_start(&self) -> bool {
        self.stage == Stage::Setup
            && self.photo_count() > 0
            && (0..self.rows.len()).all(|at| !self.rows[at].included || !self.hint(at).warning)
    }

    /// The label of the button that starts the move, as `Move 624 photos`, or for a copy, `Copy`.
    pub fn start_label(&self) -> String {
        let (verb, _, _) = self.kind.words();
        match self.photo_count() {
            0 => verb.to_owned(),
            1 => format!("{verb} 1 photo"),
            count => format!("{verb} {count} photos"),
        }
    }

    /// Where each format included went, as typed, by [`format_key`], to be kept for next time.
    /// Move to… and Copy to… keep their one folder under keys of their own; a paste keeps none.
    pub fn destinations_to_keep(&self) -> Vec<(String, String)> {
        if self.paste {
            return Vec::new();
        }
        self.rows
            .iter()
            .filter(|row| row.included)
            .map(|row| {
                let text = row.destination.trim().to_owned();
                let key = match self.kind {
                    Kind::ByFormat => format_key(row.format),
                    Kind::MoveTo => MOVE_TO_KEY,
                    Kind::CopyTo => COPY_TO_KEY,
                };
                (key.to_owned(), text)
            })
            .collect()
    }

    /// Starts the move, unless it can't, and hands out the photos to move, by folder.
    pub fn start(&mut self) -> Option<Vec<Batch>> {
        if !self.can_start() {
            return None;
        }
        let batches: Vec<Batch> = (0..self.rows.len())
            .filter(|&at| self.rows[at].included)
            .filter_map(|at| {
                Some(Batch {
                    row: at,
                    folder: self.destination(at).ok()?,
                    photos: self.rows[at].photos.clone(),
                })
            })
            .collect();
        let mut results = vec![RowResult::default(); self.rows.len()];
        for batch in &batches {
            results[batch.row].folder = Some(batch.folder.clone());
        }
        let photos = batches.iter().flat_map(|batch| &batch.photos);
        self.stage = Stage::Moving(Run {
            total: photos.clone().count(),
            total_bytes: photos.map(|photo| photo.size).sum(),
            results,
            ..Run::default()
        });
        Some(batches)
    }

    /// The folder of `row` is there, for its photos to be moved into, and to be opened after.
    pub fn folder_made(&mut self, row: usize) {
        if let Stage::Moving(run) = &mut self.stage {
            run.results[row].made = true;
        }
    }

    /// The photo `name` is being moved.
    pub fn moving(&mut self, name: &str) {
        if let Stage::Moving(run) = &mut self.stage {
            run.current = Some(name.to_owned());
        }
    }

    /// Takes what became of `photo`, of `row`: what [`Outcome`] says, or why it couldn't be
    /// moved.
    pub fn record(&mut self, row: usize, photo: &Photo, result: Result<Outcome, String>) {
        let Stage::Moving(run) = &mut self.stage else {
            return;
        };
        run.current = None;
        let name = photo.name.clone();
        match result {
            Ok(Outcome::Moved { to, replaced, .. } | Outcome::Copied { to, replaced }) => {
                let result = &mut run.results[row];
                result.moved += 1;
                if to.file_name() != photo.path.file_name() {
                    result.renamed += 1;
                }
                if replaced {
                    result.replaced += 1;
                }
            }
            Ok(Outcome::Skipped { .. }) => run.skipped.push(name),
            Ok(Outcome::NotReplaced { .. }) => run.not_replaced.push(name),
            Ok(Outcome::CopiedOnly { reason, .. }) => run.copied_only.push((name, reason)),
            Ok(Outcome::Missing) => run.missing.push(name),
            // Not dealt with: it's left, as the photos after it are.
            Ok(Outcome::Cancelled) => return,
            Err(reason) => run.failed.push((name, reason)),
        }
        run.done += 1;
        run.done_bytes += photo.size;
    }

    /// The folder of `batch` couldn't be made, for `reason`: its photos stay where they are.
    pub fn folder_failed(&mut self, batch: &Batch, reason: String) {
        let Stage::Moving(run) = &mut self.stage else {
            return;
        };
        run.results[batch.row].failed = Some(reason);
        run.done += batch.photos.len();
        run.done_bytes += batch.photos.iter().map(|photo| photo.size).sum::<u64>();
    }

    /// Cancel was pressed: the move stops once the photo being moved is dealt with.
    pub fn cancel(&mut self) {
        if let Stage::Moving(run) = &mut self.stage {
            run.cancelling = true;
        }
    }

    /// The move has stopped, done or cancelled.
    pub fn finish(&mut self) {
        if let Stage::Moving(run) = &self.stage {
            let mut run = run.clone();
            run.current = None;
            run.cancelled = run.done < run.total;
            self.stage = Stage::Done(run);
        }
    }

    /// What the dialog says the move does, before it starts.
    pub fn description(&self) -> String {
        let folder = self.folder.display();
        let count: usize = self.rows.iter().map(|row| row.photos.len()).sum();
        let mut text = match (self.kind, self.scope) {
            (Kind::ByFormat, Scope::Folder) => {
                format!("Moves the photos in {folder} into a folder for each format.")
            }
            (Kind::ByFormat, Scope::Selection { .. }) => match count {
                1 => format!("Moves the photo selected in {folder} into a folder for its format."),
                count => format!(
                    "Moves the {count} photos selected in {folder} into a folder for each format."
                ),
            },
            (kind, scope) => {
                let verb = if kind.copies() { "Copies" } else { "Moves" };
                let which = match (scope, count) {
                    (Scope::Folder, _) => "the photos".to_owned(),
                    (Scope::Selection { .. }, 1) => "the photo selected".to_owned(),
                    (Scope::Selection { .. }, count) => format!("the {count} photos selected"),
                };
                format!("{verb} {which} in {folder} into the folder below.")
            }
        };
        match self.scope {
            Scope::Selection { folders: 1 } => {
                text.push_str(" The folder selected stays where it is.");
            }
            Scope::Selection { folders } if folders > 1 => {
                text.push_str(&format!(
                    " The {folders} folders selected stay where they are."
                ));
            }
            _ => {}
        }
        text.push_str(match self.kind {
            Kind::ByFormat => {
                " A name alone is a folder in this one. Folders that aren't there are made."
            }
            Kind::MoveTo | Kind::CopyTo => {
                " A name alone is a folder in this one. A folder that isn't there is made."
            }
        });
        text
    }

    /// While the move is under way: which photo it's at, and how far it's got, in bytes and as a
    /// percentage.
    pub fn progress(&self) -> Option<(String, String, f32)> {
        let Stage::Moving(run) = &self.stage else {
            return None;
        };
        let at = (run.done + 1).min(run.total);
        let (_, doing, _) = self.kind.words();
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
        Some((line, bytes, (share * 100.) as f32))
    }

    /// Once done: how many photos were moved, of how many.
    pub fn summary(&self) -> Option<String> {
        let Stage::Done(run) = &self.stage else {
            return None;
        };
        let moved: usize = run.results.iter().map(|result| result.moved).sum();
        let total = run.total;
        let (_, _, done) = self.kind.words();
        let mut done_title = done.to_owned();
        done_title[..1].make_ascii_uppercase();
        let summary = if run.cancelled {
            format!(
                "Cancelled: {moved} of {} {done}.",
                count(total, "photo", "photos")
            )
        } else if moved == total {
            match total {
                1 => format!("{done_title} the photo."),
                2 => format!("{done_title} both photos."),
                _ => format!("{done_title} all {total} photos."),
            }
        } else if moved == 0 {
            format!("No photos were {done}.")
        } else {
            format!(
                "{done_title} {moved} of {}.",
                count(total, "photo", "photos")
            )
        };
        Some(summary)
    }

    /// Once done: where each row's photos went.
    pub fn reports(&self) -> Vec<RowReport> {
        let Stage::Done(run) = &self.stage else {
            return Vec::new();
        };
        run.results
            .iter()
            .enumerate()
            .filter_map(|(at, result)| {
                let folder = result.folder.clone()?;
                let (text, opens) = match &result.failed {
                    Some(reason) => (format!("Couldn't make the folder: {reason}"), false),
                    None => {
                        let (_, _, done) = self.kind.words();
                        let mut text = format!("{} {done}", result.moved);
                        if result.renamed > 0 {
                            text += &format!(", {} with a number added", result.renamed);
                        }
                        if result.replaced > 0 {
                            text += &format!(", {} in place of a file there", result.replaced);
                        }
                        (text, result.made)
                    }
                };
                Some(RowReport {
                    row: at,
                    label: self.rows[at].label(),
                    folder,
                    text,
                    opens,
                })
            })
            .collect()
    }

    /// Once done: what didn't go as asked.
    pub fn troubles(&self) -> Vec<Trouble> {
        let Stage::Done(run) = &self.stage else {
            return Vec::new();
        };
        let mut troubles = Vec::new();
        if !run.skipped.is_empty() {
            troubles.push(Trouble {
                title: format!(
                    "{} skipped, as a file of the same name is there",
                    run.skipped.len()
                ),
                lines: vec![names(&run.skipped)],
            });
        }
        let (_, _, done) = self.kind.words();
        if !run.not_replaced.is_empty() {
            troubles.push(Trouble {
                title: format!(
                    "{} not {done}, as the file of the same name there can't go to a Recycle Bin",
                    run.not_replaced.len()
                ),
                lines: vec![names(&run.not_replaced)],
            });
        }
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
                title: format!("{} no longer in the folder", run.missing.len()),
                lines: vec![names(&run.missing)],
            });
        }
        if !run.failed.is_empty() {
            troubles.push(Trouble {
                title: format!("{} couldn't be {done}", run.failed.len()),
                lines: reasons(&run.failed),
            });
        }
        if !self.left_out.is_empty() {
            troubles.push(Trouble {
                title: format!(
                    "{} left out, as only photos are pasted",
                    self.left_out.len()
                ),
                lines: vec![names(&self.left_out)],
            });
        }
        troubles
    }
}

/// The extensions of `photos`, upper case with a dot, the most common first.
fn extensions(photos: &[Photo]) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for photo in photos {
        let extension = Path::new(&photo.name)
            .extension()
            .map(|extension| format!(".{}", extension.to_string_lossy().to_uppercase()))
            .unwrap_or_default();
        match counts.iter_mut().find(|(known, _)| *known == extension) {
            Some((_, count)) => *count += 1,
            None => counts.push((extension, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts.into_iter().map(|(extension, _)| extension).collect()
}

/// A number of things, as `1 photo` or `3 photos`.
fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {many}")
    }
}

/// Photos' names on a line, the first few of many with how many more there are.
fn names(names: &[String]) -> String {
    let shown = names[..names.len().min(NAMES_SHOWN)].join(", ");
    match names.len().saturating_sub(NAMES_SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// A line for each photo with why, the first few of many with how many more there are.
fn reasons(reasons: &[(String, String)]) -> Vec<String> {
    let mut lines: Vec<String> = reasons
        .iter()
        .take(NAMES_SHOWN)
        .map(|(name, reason)| format!("{name}: {reason}"))
        .collect();
    if reasons.len() > NAMES_SHOWN {
        lines.push(format!("and {} more", reasons.len() - NAMES_SHOWN));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, size: u64) -> Entry {
        let format = ImageFormat::from_path(Path::new(name));
        Entry {
            path: Path::new(r"C:\Photos").join(name),
            name: name.to_owned(),
            kind: format.map_or(EntryKind::Folder, EntryKind::Image),
            size: format.map(|_| size),
            modified: None,
        }
    }

    /// A card's folder: two RAW+HEIF pairs, a JPEG of each kind of extension and a subfolder.
    fn card() -> Vec<Entry> {
        vec![
            entry("Selects", 0),
            entry("DSC00001.ARW", 30),
            entry("DSC00001.HIF", 10),
            entry("DSC00002.ARW", 30),
            entry("DSC00002.HIF", 10),
            entry("IMG_0001.JPG", 5),
            entry("IMG_0002.jpg", 5),
            entry("export.jpeg", 5),
        ]
    }

    fn open(entries: &[Entry]) -> MoveState {
        MoveState::new(
            PathBuf::from(r"C:\Photos"),
            entries,
            Scope::Folder,
            &BTreeMap::new(),
            OnConflict::Skip,
        )
    }

    fn check(folder: &str, found: Found, recycle_bin: bool) -> Check {
        Check {
            folder: PathBuf::from(folder),
            found,
            recycle_bin,
        }
    }

    fn moved(to: &str) -> Result<Outcome, String> {
        Ok(Outcome::Moved {
            to: PathBuf::from(to),
            copied: false,
            replaced: false,
        })
    }

    #[test]
    fn has_a_row_for_each_format_named_after_its_extensions() {
        let state = open(&card());

        let rows: Vec<(String, String, String)> = state
            .rows()
            .iter()
            .map(|row| (row.label(), row.amount(), row.destination.clone()))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    ".ARW".to_owned(),
                    "2 photos, 60 bytes".to_owned(),
                    "ARW".to_owned()
                ),
                (
                    ".HIF".to_owned(),
                    "2 photos, 20 bytes".to_owned(),
                    "HIF".to_owned()
                ),
                (
                    ".JPG, .JPEG".to_owned(),
                    "3 photos, 15 bytes".to_owned(),
                    "JPG".to_owned()
                ),
            ]
        );
        assert_eq!(state.photo_count(), 7);
        assert_eq!(state.start_label(), "Move 7 photos");
    }

    #[test]
    fn a_format_goes_where_it_went_last_time() {
        let remembered = BTreeMap::from([
            ("arw".to_owned(), r"D:\Raw".to_owned()),
            ("heif".to_owned(), "  ".to_owned()),
        ]);

        let state = MoveState::new(
            PathBuf::from(r"C:\Photos"),
            &card(),
            Scope::Folder,
            &remembered,
            OnConflict::KeepBoth,
        );

        assert_eq!(state.rows()[0].destination, r"D:\Raw");
        // Nothing to go by: the extension's name, as the first time.
        assert_eq!(state.rows()[1].destination, "HIF");
        assert_eq!(state.on_conflict(), OnConflict::KeepBoth);
    }

    #[test]
    fn works_out_the_folder_a_destination_names() {
        let folder = Path::new(r"E:\DCIM\100MSDCF");
        let resolved = |text| resolve(folder, text);

        assert_eq!(resolved("ARW"), Ok(PathBuf::from(r"E:\DCIM\100MSDCF\ARW")));
        assert_eq!(
            resolved(r"Sorted\RAW\"),
            Ok(PathBuf::from(r"E:\DCIM\100MSDCF\Sorted\RAW"))
        );
        assert_eq!(resolved(r"..\ARW"), Ok(PathBuf::from(r"E:\DCIM\ARW")));
        assert_eq!(
            resolved(r"D:\Photos\RAW"),
            Ok(PathBuf::from(r"D:\Photos\RAW"))
        );
        assert_eq!(
            resolved(r#" "D:\Photos\RAW" "#),
            Ok(PathBuf::from(r"D:\Photos\RAW"))
        );
        assert_eq!(
            resolved("D:/Photos/RAW"),
            Ok(PathBuf::from(r"D:\Photos\RAW"))
        );
        assert_eq!(
            resolved(r"\\nas\photos\RAW"),
            Ok(PathBuf::from(r"\\nas\photos\RAW"))
        );
        // `..` stops at the top of the drive.
        assert_eq!(resolved(r"..\..\..\..\RAW"), Ok(PathBuf::from(r"E:\RAW")));
    }

    #[test]
    fn says_why_a_destination_cannot_be_used() {
        let folder = Path::new(r"E:\DCIM\100MSDCF");
        let resolved = |text| resolve(folder, text);

        assert_eq!(resolved("  "), Err(Problem::Empty));
        assert_eq!(resolved(r#""""#), Err(Problem::Empty));
        assert_eq!(resolved("D:Photos"), Err(Problem::Partial));
        assert_eq!(resolved(r"\Photos"), Err(Problem::Partial));
        assert_eq!(resolved("RAW?"), Err(Problem::BadName));
        assert_eq!(resolved(r"Sorted\RAW."), Err(Problem::BadName));
        assert_eq!(resolved(r"RAW \2026"), Err(Problem::BadName));
        // Spaces around the whole are only dropped.
        assert_eq!(
            resolved(" RAW "),
            Ok(PathBuf::from(r"E:\DCIM\100MSDCF\RAW"))
        );
        assert_eq!(resolved("."), Err(Problem::SameFolder));
        assert_eq!(resolved(r"ARW\.."), Err(Problem::SameFolder));
        assert_eq!(resolved(r"e:\dcim\100msdcf"), Err(Problem::SameFolder));
        assert_eq!(resolved(r"..\100MSDCF"), Err(Problem::SameFolder));
    }

    #[test]
    fn a_row_says_where_its_photos_go_once_the_folder_is_looked_at() {
        let mut state = open(&card());
        assert_eq!(state.hint(0).text, r"C:\Photos\ARW");

        state.set_check(0, check(r"C:\Photos\ARW", Found::Nothing, true));
        assert_eq!(state.hint(0).text, r"C:\Photos\ARW (a new folder)");

        // What was found where the row went before is let go.
        state.set_destination(0, "RAW".to_owned());
        assert_eq!(state.hint(0).text, r"C:\Photos\RAW");
        state.set_check(0, check(r"C:\Photos\ARW", Found::File, true));
        assert_eq!(state.hint(0).text, r"C:\Photos\RAW");

        state.set_check(0, check(r"C:\Photos\RAW", Found::File, true));
        assert_eq!(
            state.hint(0),
            Hint {
                text: r"C:\Photos\RAW: a file has that name".to_owned(),
                warning: true
            }
        );
        assert!(!state.can_start());

        // Left out, the row stops the move no longer.
        state.set_included(0, false);
        assert_eq!(state.hint(0).text, "Stay where they are");
        assert!(state.can_start());
        assert_eq!(state.start_label(), "Move 5 photos");
    }

    #[test]
    fn a_row_says_when_its_folder_cannot_be_made_or_replace_would_do_nothing() {
        let mut state = open(&card());
        state.set_destination(1, r"Q:\Photos".to_owned());
        state.set_check(1, check(r"Q:\Photos", Found::NoDrive, true));
        assert_eq!(state.hint(1).text, r"Q:\Photos: that drive isn't there");
        assert!(state.hint(1).warning);

        state.set_destination(1, r"E:\HIF".to_owned());
        state.set_check(1, check(r"E:\HIF", Found::Folder, false));
        assert_eq!(state.hint(1).text, r"E:\HIF");
        state.set_on_conflict(OnConflict::Replace);
        assert_eq!(
            state.hint(1),
            Hint {
                text: r"E:\HIF. No Recycle Bin there, so nothing is replaced".to_owned(),
                warning: false
            }
        );
        assert!(state.can_start());
    }

    #[test]
    fn cannot_start_without_photos_or_with_a_destination_that_cannot_be() {
        let mut state = open(&card());
        state.set_destination(2, "".to_owned());
        assert!(state.hint(2).warning);
        assert!(!state.can_start());
        assert!(state.start().is_none());
        assert_eq!(state.stage(), &Stage::Setup);

        for row in 0..3 {
            state.set_included(row, false);
        }
        assert_eq!(state.start_label(), "Move");
        assert!(!state.can_start());
    }

    #[test]
    fn hands_out_the_photos_by_folder_and_keeps_where_they_went() {
        let mut state = open(&card());
        state.set_included(2, false);
        state.set_destination(1, r" D:\HIF ".to_owned());

        let batches = state.start().unwrap();

        let folders: Vec<(usize, PathBuf, usize)> = batches
            .iter()
            .map(|batch| (batch.row, batch.folder.clone(), batch.photos.len()))
            .collect();
        assert_eq!(
            folders,
            [
                (0, PathBuf::from(r"C:\Photos\ARW"), 2),
                (1, PathBuf::from(r"D:\HIF"), 2)
            ]
        );
        assert_eq!(
            state.destinations_to_keep(),
            [
                ("arw".to_owned(), "ARW".to_owned()),
                ("heif".to_owned(), r"D:\HIF".to_owned())
            ]
        );
        assert!(state.is_running());
        assert!(!state.can_start());
    }

    #[test]
    fn follows_the_move_and_reports_what_did_not_go_as_asked() {
        let mut state = open(&card());
        let batches = state.start().unwrap();
        let [arw, hif, jpeg] = batches.as_slice() else {
            panic!("three batches");
        };

        state.folder_made(0);
        state.folder_made(1);
        state.moving("DSC00001.ARW");
        assert_eq!(
            state.progress(),
            Some((
                "Moving 1 of 7: DSC00001.ARW".to_owned(),
                "0 bytes of 95 bytes".to_owned(),
                0.
            ))
        );
        state.record(0, &arw.photos[0], moved(r"C:\Photos\ARW\DSC00001.ARW"));
        state.record(0, &arw.photos[1], moved(r"C:\Photos\ARW\DSC00002 (2).ARW"));
        state.record(
            1,
            &hif.photos[0],
            Ok(Outcome::Skipped {
                existing: PathBuf::from(r"C:\Photos\HIF\DSC00001.HIF"),
            }),
        );
        state.record(1, &hif.photos[1], Err("access is denied".to_owned()));
        state.folder_failed(jpeg, "a file has that name".to_owned());
        let (_, bytes, percent) = state.progress().unwrap();
        assert_eq!(bytes, "95 bytes of 95 bytes");
        assert_eq!(percent, 100.);
        state.finish();

        assert_eq!(state.summary().as_deref(), Some("Moved 2 of 7 photos."));
        let reports: Vec<(String, String, bool)> = state
            .reports()
            .into_iter()
            .map(|report| (report.label, report.text, report.opens))
            .collect();
        assert_eq!(
            reports,
            [
                (
                    ".ARW".to_owned(),
                    "2 moved, 1 with a number added".to_owned(),
                    true
                ),
                (".HIF".to_owned(), "0 moved".to_owned(), true),
                (
                    ".JPG, .JPEG".to_owned(),
                    "Couldn't make the folder: a file has that name".to_owned(),
                    false
                ),
            ]
        );
        assert_eq!(
            state.troubles(),
            [
                Trouble {
                    title: "1 skipped, as a file of the same name is there".to_owned(),
                    lines: vec!["DSC00001.HIF".to_owned()],
                },
                Trouble {
                    title: "1 couldn't be moved".to_owned(),
                    lines: vec!["DSC00002.HIF: access is denied".to_owned()],
                },
            ]
        );
    }

    #[test]
    fn a_cancelled_move_says_how_far_it_got() {
        let mut state = open(&card());
        let batches = state.start().unwrap();

        state.folder_made(0);
        state.record(
            0,
            &batches[0].photos[0],
            moved(r"C:\Photos\ARW\DSC00001.ARW"),
        );
        state.cancel();
        assert_eq!(state.progress().unwrap().0, "Cancelling…");
        state.record(0, &batches[0].photos[1], Ok(Outcome::Cancelled));
        state.finish();

        assert_eq!(
            state.summary().as_deref(),
            Some("Cancelled: 1 of 7 photos moved.")
        );
        assert!(state.troubles().is_empty());
        // The folders it didn't get to weren't made, so there's nothing to open.
        let opens: Vec<bool> = state.reports().iter().map(|report| report.opens).collect();
        assert_eq!(opens, [true, false, false]);
    }

    #[test]
    fn says_when_every_photo_moved() {
        let mut state = open(&card()[..2]);
        let batches = state.start().unwrap();
        state.record(
            0,
            &batches[0].photos[0],
            moved(r"C:\Photos\ARW\DSC00001.ARW"),
        );
        state.finish();

        assert_eq!(state.summary().as_deref(), Some("Moved the photo."));
    }

    #[test]
    fn lists_the_first_names_of_many() {
        let many: Vec<String> = (1..=15).map(|at| format!("DSC{at:05}.ARW")).collect();

        let line = names(&many);

        assert!(line.starts_with("DSC00001.ARW, DSC00002.ARW"), "{line}");
        assert!(line.ends_with("DSC00012.ARW and 3 more"), "{line}");
    }

    #[test]
    fn describes_what_moves() {
        let state = open(&card());
        assert_eq!(
            state.description(),
            r"Moves the photos in C:\Photos into a folder for each format. A name alone is a folder in this one. Folders that aren't there are made."
        );

        let selection = MoveState::new(
            PathBuf::from(r"C:\Photos"),
            &card()[1..3],
            Scope::Selection { folders: 2 },
            &BTreeMap::new(),
            OnConflict::Skip,
        );
        assert!(
            selection.description().starts_with(
                r"Moves the 2 photos selected in C:\Photos into a folder for each format. The 2 folders selected stay where they are."
            ),
            "{}",
            selection.description()
        );
    }

    fn to_one_folder(kind: Kind, destination: &str) -> MoveState {
        MoveState::to_one_folder(
            PathBuf::from(r"C:\Photos"),
            &card(),
            Scope::Selection { folders: 1 },
            kind,
            destination.to_owned(),
            OnConflict::Skip,
        )
    }

    #[test]
    fn moves_or_copies_every_format_into_one_folder() {
        let state = to_one_folder(Kind::CopyTo, r"D:\Backup");

        assert_eq!(state.rows().len(), 1);
        let row = &state.rows()[0];
        assert_eq!(row.label(), ".ARW, .HIF, .JPG, .JPEG");
        assert_eq!(row.amount(), "7 photos, 95 bytes");
        assert_eq!(state.destination(0), Ok(PathBuf::from(r"D:\Backup")));
        assert_eq!(state.start_label(), "Copy 7 photos");
        assert_eq!(
            state.description(),
            r"Copies the 7 photos selected in C:\Photos into the folder below. The folder selected stays where it is. A name alone is a folder in this one. A folder that isn't there is made."
        );
        assert_eq!(
            state.destinations_to_keep(),
            [(COPY_TO_KEY.to_owned(), r"D:\Backup".to_owned())]
        );
        assert_eq!(
            to_one_folder(Kind::MoveTo, "Keepers").start_label(),
            "Move 7 photos"
        );
    }

    #[test]
    fn says_how_a_copy_went_in_its_own_words() {
        let mut state = to_one_folder(Kind::CopyTo, r"D:\Backup");
        let batches = state.start().unwrap();
        state.folder_made(0);
        assert_eq!(state.progress().unwrap().0, "Copying 1 of 7");

        for (at, photo) in batches[0].photos.iter().enumerate() {
            let result = match at {
                0 => Ok(Outcome::Skipped {
                    existing: PathBuf::from(r"D:\Backup\DSC00001.ARW"),
                }),
                1 => Err("the card was taken out".to_owned()),
                _ => Ok(Outcome::Copied {
                    to: Path::new(r"D:\Backup").join(&photo.name),
                    replaced: false,
                }),
            };
            state.record(0, photo, result);
        }
        state.finish();

        assert_eq!(state.summary().unwrap(), "Copied 5 of 7 photos.");
        assert_eq!(state.reports()[0].text, "5 copied");
        let titles: Vec<String> = state.troubles().into_iter().map(|t| t.title).collect();
        assert_eq!(
            titles,
            [
                "1 skipped, as a file of the same name is there",
                "1 couldn't be copied"
            ]
        );
    }

    #[test]
    fn a_paste_goes_to_the_folder_open_even_the_photos_own_and_keeps_both() {
        let mut state = MoveState::pasting(
            &card()[1..3],
            vec!["Selects".to_owned(), "notes.txt".to_owned()],
            Kind::CopyTo,
            Path::new(r"C:\Photos"),
        );

        assert!(state.is_paste());
        assert_eq!(state.on_conflict(), OnConflict::KeepBoth);
        assert_eq!(state.destination(0), Ok(PathBuf::from(r"C:\Photos")));
        assert!(state.can_start());
        assert!(state.destinations_to_keep().is_empty());
        let batches = state.start().unwrap();
        for photo in &batches[0].photos {
            let copy = format!(r"C:\Photos\{}", photo.name.replace('.', " (2)."));
            state.record(
                0,
                photo,
                Ok(Outcome::Copied {
                    to: PathBuf::from(copy),
                    replaced: false,
                }),
            );
        }
        state.finish();

        assert_eq!(state.summary().unwrap(), "Copied both photos.");
        assert!(!state.was_cancelled());
        let troubles = state.troubles();
        assert_eq!(troubles.len(), 1);
        assert_eq!(troubles[0].title, "2 left out, as only photos are pasted");
        assert_eq!(troubles[0].lines, ["Selects, notes.txt"]);
    }

    #[test]
    fn a_selection_of_folders_alone_has_nothing_to_move() {
        let state = MoveState::to_one_folder(
            PathBuf::from(r"C:\Photos"),
            &card()[..1],
            Scope::Selection { folders: 1 },
            Kind::MoveTo,
            String::new(),
            OnConflict::Skip,
        );

        assert!(state.rows().is_empty());
        assert!(!state.can_start());
    }
}
