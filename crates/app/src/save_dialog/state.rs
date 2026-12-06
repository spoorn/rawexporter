//! What Save as JPEG… holds: the name the JPEGs of an edit take, what follows it in each photo's,
//! which of the other photos' are ticked, and the folder they go to as typed, with what was found
//! there. From these it works out where each JPEG goes, what the dialog says under its fields, and
//! whether it can save. Also how that folder is kept for the next save, and where that one starts.
//!
//! It has no UI code and calls no file system: the dialog looks at the folder in the background
//! and hands in what it found.

use std::path::{Path, PathBuf};

use imangoe_core::fileops::Found;

use crate::destination;
use crate::name_dialog::{Taken, free_file_name, names_problem};

/// What was found at a folder the JPEGs may go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looked {
    /// The folder looked at.
    pub folder: PathBuf,
    pub found: Found,
    /// The names of everything in it, which the JPEGs can't take: none unless it's a folder whose
    /// contents could be read.
    pub names: Taken,
}

/// A line the dialog says under its fields: where a JPEG goes, or why it can't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    /// It says why nothing can be saved as it is.
    pub warning: bool,
}

impl Line {
    fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warning: false,
        }
    }

    fn warning(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warning: true,
        }
    }
}

/// What the dialog's fields are to show anew, where it changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refill {
    pub folder: Option<String>,
    pub name: Option<String>,
}

/// Where the JPEGs go and what they're called, once the dialog can save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// The folder they go to, which saving makes if it isn't there.
    pub folder: PathBuf,
    /// The name typed, which each JPEG's starts with, without spaces at either end.
    pub name: String,
    /// Which of the other photos' JPEGs are saved too.
    pub others: Vec<bool>,
}

/// The name and the folder the dialog has, and what was found at the folder.
pub struct SaveState {
    /// The folder the photos are in, in full, which a folder's name alone, or a path that starts
    /// with one, is in.
    photo_folder: PathBuf,
    /// The name offered, as `DSC01234 edit`, with a number while it's taken.
    stem: String,
    /// What follows the name in each photo's JPEG, the photo open's first: `.jpg`, or for a
    /// shot, its format first, as ` ARW.jpg`.
    endings: Vec<String>,
    /// The name as typed.
    name: String,
    /// The name was typed, rather than offered: it stays, whichever folder is chosen.
    typed: bool,
    /// Whether each other photo's JPEG is saved: those after the photo open's.
    others: Vec<bool>,
    /// The folder as typed.
    folder: String,
    /// A folder was typed or picked: the one the dialog started in no longer counts.
    folder_chosen: bool,
    /// What was found at the folder last looked at.
    looked: Option<Looked>,
    /// The folder has been looked at for a while without an answer, as a network drive that's
    /// asleep or gone can take.
    slow: bool,
}

impl SaveState {
    /// The dialog for an edit of photos in `photo_folder`, saved as a JPEG of each, named with
    /// what follows the name in each, `endings`, the photo open's first, and every one ticked,
    /// offering `stem` until the folder has been looked at. It starts in the folder the last
    /// save went to, as [`to_keep`] kept it in `kept`, or the photos' own: [`SaveState::set_start`]
    /// takes which, once that's been looked at.
    pub fn new(photo_folder: &Path, stem: String, endings: Vec<String>, kept: &str) -> Self {
        let photo_folder = destination::full(photo_folder);
        let start = kept_folder(&photo_folder, kept).unwrap_or_else(|| photo_folder.clone());
        Self {
            folder: start.display().to_string(),
            photo_folder,
            name: stem.clone(),
            stem,
            others: vec![true; endings.len().saturating_sub(1)],
            endings,
            typed: false,
            folder_chosen: false,
            looked: None,
            slow: false,
        }
    }

    /// The folder the photos are in, in full.
    pub fn photo_folder(&self) -> &Path {
        &self.photo_folder
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The folder as typed.
    pub fn folder_text(&self) -> &str {
        &self.folder
    }

    /// What follows the name in the JPEG of the photo open, as `.jpg`.
    pub fn ending(&self) -> &str {
        self.endings.first().map_or("", String::as_str)
    }

    /// Whether each other photo's JPEG is saved.
    pub fn others(&self) -> &[bool] {
        &self.others
    }

    /// Takes the name as typed. It stays, whichever folder is chosen after.
    pub fn set_name(&mut self, name: String) {
        self.name = name;
        self.typed = true;
    }

    /// Ticks the JPEG of the other photo at `other`, or unticks it.
    pub fn set_ticked(&mut self, other: usize, ticked: bool) {
        if let Some(tick) = self.others.get_mut(other) {
            *tick = ticked;
        }
    }

    /// Takes the folder as typed, or picked: what was found at the one before no longer counts,
    /// unless it's the same folder, and nor does the one the dialog started in.
    pub fn set_folder(&mut self, text: String) {
        self.folder = text;
        self.folder_chosen = true;
        self.slow = false;
    }

    /// The folder the JPEGs go to, as typed.
    pub fn folder(&self) -> Result<PathBuf, destination::Problem> {
        destination::resolve(&self.photo_folder, &self.folder)
    }

    /// Takes what was found at the folder the dialog starts in, as `look_for_start` chose it: the
    /// one the last save went to, or the photos' own in its place. Unless a folder was typed or
    /// picked meanwhile, the JPEGs go there. Returns what the fields are to show anew.
    pub fn set_start(&mut self, start: Looked) -> Refill {
        if self.folder_chosen {
            return Refill::default();
        }
        let text = start.folder.display().to_string();
        let folder = (text != self.folder).then(|| text.clone());
        self.folder = text;
        let name = self.set_looked(start);
        Refill { folder, name }
    }

    /// Takes what was found at a folder, while the JPEGs still go there. Unless it was typed, the
    /// name is offered anew for it: returns the name to show then, if it's another.
    pub fn set_looked(&mut self, looked: Looked) -> Option<String> {
        let folder = self.folder().ok()?;
        if !destination::same_folder(&folder, &looked.folder) {
            return None;
        }
        let offered = free_file_name(&self.stem, &self.endings, &looked.names);
        self.looked = Some(looked);
        if self.typed || offered == self.name {
            return None;
        }
        self.name = offered.clone();
        Some(offered)
    }

    /// The folder has been looked at for a while, with no answer yet: the dialog says so.
    pub fn still_looking(&mut self) {
        if self.looked().is_none() {
            self.slow = true;
        }
    }

    /// What was found at the folder the JPEGs go to, once it's been looked at.
    fn looked(&self) -> Option<&Looked> {
        let folder = self.folder().ok()?;
        self.looked
            .as_ref()
            .filter(|looked| destination::same_folder(&folder, &looked.folder))
    }

    /// The names of the JPEGs saved: the photo open's, then those of the others ticked.
    fn names(&self) -> Vec<String> {
        let name = self.name.trim();
        let ticked = std::iter::once(true).chain(self.others.iter().copied());
        self.endings
            .iter()
            .zip(ticked)
            .filter(|(_, ticked)| *ticked)
            .map(|(ending, _)| format!("{name}{ending}"))
            .collect()
    }

    /// What the dialog says under its fields: where each JPEG goes, in full, the photo open's
    /// first, and when the folder isn't there yet, that saving makes it, or while it's taking
    /// long to look at, that it's being looked at; or why they can't go there.
    pub fn lines(&self) -> Vec<Line> {
        let folder = match self.folder() {
            Ok(folder) => folder,
            Err(problem) => return vec![Line::warning(problem.message())],
        };
        if self.name.trim().is_empty() {
            return vec![Line::warning("Type a name")];
        }
        let looked = self.looked();
        let found = looked.map(|looked| looked.found);
        let blocked = match found {
            Some(Found::File) => Some("a file has that name"),
            Some(Found::FileAbove) => Some("a file is in the way"),
            Some(Found::NoDrive) => Some("that drive isn't there"),
            Some(Found::Folder | Found::Nothing | Found::Unknown) | None => None,
        };
        if let Some(why) = blocked {
            return vec![Line::warning(format!("{}: {why}", folder.display()))];
        }
        let names = self.names();
        let mut lines: Vec<Line> = names
            .iter()
            .map(|name| Line::plain(folder.join(name).display().to_string()))
            .collect();
        let Some(looked) = looked else {
            if self.slow {
                lines.push(Line::plain("Looking at the folder…"));
            }
            return lines;
        };
        if let Some(problem) = names_problem(&names, &looked.names) {
            lines.push(Line::warning(problem));
        } else if looked.found == Found::Nothing {
            lines.push(Line::plain(format!(
                "{} is a new folder: saving makes it",
                name_of(&folder)
            )));
        }
        lines
    }

    /// Where the JPEGs go and what they're called, once they can go there: the folder has been
    /// looked at, and is there or can be made, and the name is one Windows takes and the folder
    /// doesn't have.
    pub fn chosen(&self) -> Option<Chosen> {
        let folder = self.folder().ok()?;
        let looked = self.looked()?;
        let goes = matches!(
            looked.found,
            Found::Folder | Found::Nothing | Found::Unknown
        );
        let name = self.name.trim();
        if !goes || name.is_empty() || names_problem(&self.names(), &looked.names).is_some() {
            return None;
        }
        Some(Chosen {
            folder,
            name: name.to_owned(),
            others: self.others.clone(),
        })
    }
}

/// How `folder`, which an edit of photos in `photo_folder` was saved to, is kept for the next save:
/// a folder in theirs by its path from there, so the next photos' edits go to the folder of that
/// name in theirs, the photos' folder itself as nothing, and any other folder by its full path.
pub fn to_keep(photo_folder: &Path, folder: &Path) -> String {
    let folder = destination::full(folder);
    match destination::inside(&folder, &destination::full(photo_folder)) {
        Some(inside) => inside.display().to_string(),
        None => folder.display().to_string(),
    }
}

/// The folder the last save went to, as [`to_keep`] kept it, for photos in `photo_folder`; `None`
/// when it was their own, or nothing was kept.
pub fn kept_folder(photo_folder: &Path, kept: &str) -> Option<PathBuf> {
    destination::resolve(photo_folder, kept).ok()
}

/// Whether a save starts in the folder the last save went to, as [`to_keep`] kept it in `kept`,
/// as `found` there. One kept by its path from the photos' folder does, made as the JPEGs are
/// saved if it isn't there; one kept by its full path only while it's there, as on a card, which
/// may have been taken out. Otherwise the save starts in the photos' own folder.
pub fn starts_in(kept: &str, found: Found) -> bool {
    match found {
        Found::Folder => true,
        Found::Nothing => !Path::new(destination::unquoted(kept)).is_absolute(),
        Found::File | Found::FileAbove | Found::NoDrive | Found::Unknown => false,
    }
}

/// A folder's name, or its path for the top of a drive.
fn name_of(folder: &Path) -> String {
    folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHOTOS: &str = r"D:\Photos\Trip";

    fn looked(folder: &str, found: Found, names: &[&str]) -> Looked {
        Looked {
            folder: PathBuf::from(folder),
            found,
            names: names.iter().collect(),
        }
    }

    /// The dialog for one photo in `PHOTOS`, started there, which holds `names`.
    fn one_photo(names: &[&str]) -> SaveState {
        let mut state = SaveState::new(
            Path::new(PHOTOS),
            "DSC01234 edit".to_owned(),
            vec![".jpg".to_owned()],
            "",
        );
        state.set_start(looked(PHOTOS, Found::Folder, names));
        state
    }

    fn texts(state: &SaveState) -> Vec<String> {
        state.lines().into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn says_where_the_jpeg_goes_in_full() {
        let state = one_photo(&["DSC01234.ARW"]);

        assert_eq!(state.name(), "DSC01234 edit");
        assert_eq!(state.folder_text(), PHOTOS);
        assert_eq!(state.ending(), ".jpg");
        assert_eq!(
            state.lines(),
            [Line::plain(r"D:\Photos\Trip\DSC01234 edit.jpg")]
        );
        assert_eq!(
            state.chosen(),
            Some(Chosen {
                folder: PathBuf::from(PHOTOS),
                name: "DSC01234 edit".to_owned(),
                others: Vec::new(),
            })
        );
    }

    #[test]
    fn starts_before_the_folder_is_looked_at_and_says_so_once_it_takes_long() {
        let mut state = SaveState::new(
            Path::new(PHOTOS),
            "DSC01234 edit".to_owned(),
            vec![".jpg".to_owned()],
            r"\\nas\photos\Edits",
        );
        // In the folder the last save went to, until it's found to be gone.
        assert_eq!(state.folder_text(), r"\\nas\photos\Edits");
        assert_eq!(texts(&state), [r"\\nas\photos\Edits\DSC01234 edit.jpg"]);
        assert_eq!(state.chosen(), None, "not looked at yet");
        state.still_looking();
        assert_eq!(
            texts(&state),
            [
                r"\\nas\photos\Edits\DSC01234 edit.jpg",
                "Looking at the folder…"
            ]
        );

        // Gone: beside the photos instead, under a name free there.
        let refill = state.set_start(looked(PHOTOS, Found::Folder, &["DSC01234 edit.jpg"]));
        assert_eq!(
            refill,
            Refill {
                folder: Some(PHOTOS.to_owned()),
                name: Some("DSC01234 edit (2)".to_owned()),
            }
        );
        assert_eq!(texts(&state), [r"D:\Photos\Trip\DSC01234 edit (2).jpg"]);
        assert!(state.chosen().is_some());
    }

    #[test]
    fn a_folder_typed_before_the_start_is_looked_at_stays() {
        let mut state = SaveState::new(
            Path::new(PHOTOS),
            "DSC01234 edit".to_owned(),
            vec![".jpg".to_owned()],
            "",
        );
        state.set_folder("Edits".to_owned());

        assert_eq!(
            state.set_start(looked(PHOTOS, Found::Folder, &[])),
            Refill::default()
        );
        assert_eq!(state.folder_text(), "Edits");
        assert_eq!(state.chosen(), None, "Edits isn't looked at yet");
    }

    #[test]
    fn a_relative_photos_folder_is_taken_from_where_the_app_started() {
        let relative = Path::new("Photos");
        let full = destination::full(relative);
        let mut state = SaveState::new(relative, "a edit".to_owned(), vec![".jpg".to_owned()], "");

        assert_eq!(state.photo_folder(), full);
        assert_eq!(state.folder_text(), full.display().to_string());
        state.set_start(looked(&full.display().to_string(), Found::Folder, &[]));
        assert_eq!(
            state.chosen().map(|chosen| chosen.folder),
            Some(full.clone())
        );
        assert_eq!(to_keep(relative, &full.join("Edits")), "Edits");
    }

    #[test]
    fn offers_a_free_name_in_each_folder_until_one_is_typed() {
        let mut state = one_photo(&["DSC01234 edit.jpg"]);
        assert_eq!(state.name(), "DSC01234 edit (2)");

        // Another folder, where the name is free: offered as it's looked at.
        state.set_folder("Edits".to_owned());
        assert_eq!(state.chosen(), None, "not looked at yet");
        let edits = r"D:\Photos\Trip\Edits";
        assert_eq!(
            state.set_looked(looked(edits, Found::Nothing, &[])),
            Some("DSC01234 edit".to_owned())
        );
        assert_eq!(state.name(), "DSC01234 edit");
        assert_eq!(
            texts(&state),
            [
                r"D:\Photos\Trip\Edits\DSC01234 edit.jpg",
                "Edits is a new folder: saving makes it"
            ]
        );
        assert!(state.chosen().is_some());

        // A name typed stays, wherever it goes.
        state.set_name("Harbour".to_owned());
        state.set_folder(PHOTOS.to_owned());
        assert_eq!(
            state.set_looked(looked(PHOTOS, Found::Folder, &["DSC01234 edit.jpg"])),
            None
        );
        assert_eq!(state.name(), "Harbour");
        assert_eq!(texts(&state), [r"D:\Photos\Trip\Harbour.jpg"]);
    }

    #[test]
    fn what_was_found_counts_only_for_the_folder_it_was_found_at() {
        let mut state = one_photo(&[]);
        state.set_folder("Edits".to_owned());

        // Found at the folder typed before: let go.
        assert_eq!(
            state.set_looked(looked(r"D:\Photos\Trip\Edit", Found::Nothing, &[])),
            None
        );
        assert_eq!(state.chosen(), None);
        assert_eq!(texts(&state), [r"D:\Photos\Trip\Edits\DSC01234 edit.jpg"]);

        // The same folder by another case or route counts.
        state.set_looked(looked(r"d:\photos\trip\edits", Found::Folder, &[]));
        assert!(state.chosen().is_some());
        state.set_folder(r"Edits\..\Edits\".to_owned());
        assert!(state.chosen().is_some());
    }

    #[test]
    fn says_why_the_jpeg_cant_go_there() {
        let mut state = one_photo(&["Harbour.JPG"]);

        state.set_name("harbour".to_owned());
        assert_eq!(
            state.lines(),
            [
                Line::plain(r"D:\Photos\Trip\harbour.jpg"),
                Line::warning("harbour.jpg is already in this folder")
            ]
        );
        assert_eq!(state.chosen(), None);

        state.set_name("Harbour?".to_owned());
        assert!(
            state.lines()[1]
                .text
                .starts_with("A name can't have any of")
        );
        assert_eq!(state.chosen(), None);

        state.set_name("  ".to_owned());
        assert_eq!(state.lines(), [Line::warning("Type a name")]);
        assert_eq!(state.chosen(), None);

        state.set_name(" Harbour 2 ".to_owned());
        assert_eq!(
            state.chosen().map(|chosen| chosen.name),
            Some("Harbour 2".to_owned())
        );

        state.set_folder("notes".to_owned());
        state.set_looked(looked(r"D:\Photos\Trip\notes", Found::File, &[]));
        assert_eq!(
            state.lines(),
            [Line::warning(r"D:\Photos\Trip\notes: a file has that name")]
        );
        assert_eq!(state.chosen(), None);

        state.set_folder(r"notes\Edits".to_owned());
        state.set_looked(looked(r"D:\Photos\Trip\notes\Edits", Found::FileAbove, &[]));
        assert_eq!(
            state.lines(),
            [Line::warning(
                r"D:\Photos\Trip\notes\Edits: a file is in the way"
            )]
        );
        assert_eq!(state.chosen(), None);

        state.set_folder(r"Z:\Edits".to_owned());
        state.set_looked(looked(r"Z:\Edits", Found::NoDrive, &[]));
        assert_eq!(
            state.lines(),
            [Line::warning(r"Z:\Edits: that drive isn't there")]
        );
        assert_eq!(state.chosen(), None);

        state.set_folder("D:Edits".to_owned());
        assert_eq!(
            state.lines(),
            [Line::warning(destination::Problem::Partial.message())]
        );
        state.set_folder(String::new());
        assert_eq!(
            state.lines(),
            [Line::warning(destination::Problem::Empty.message())]
        );
        assert_eq!(state.chosen(), None);
    }

    #[test]
    fn a_folder_that_cant_be_looked_at_is_tried() {
        let mut state = one_photo(&[]);
        state.set_folder(r"\\nas\photos".to_owned());
        state.set_looked(looked(r"\\nas\photos", Found::Unknown, &[]));

        assert_eq!(texts(&state), [r"\\nas\photos\DSC01234 edit.jpg"]);
        assert!(state.chosen().is_some());
    }

    #[test]
    fn a_shot_saves_a_jpeg_of_each_format_ticked() {
        let mut state = SaveState::new(
            Path::new(PHOTOS),
            "DSC01234 edit".to_owned(),
            vec![" ARW.jpg".to_owned(), " HIF.jpg".to_owned()],
            "",
        );
        state.set_start(looked(PHOTOS, Found::Folder, &["DSC01234 edit HIF.jpg"]));
        // Free for one format only isn't free.
        assert_eq!(state.name(), "DSC01234 edit (2)");
        assert_eq!(state.ending(), " ARW.jpg");
        assert_eq!(state.others(), [true]);
        assert_eq!(
            texts(&state),
            [
                r"D:\Photos\Trip\DSC01234 edit (2) ARW.jpg",
                r"D:\Photos\Trip\DSC01234 edit (2) HIF.jpg"
            ]
        );

        // Unticked, the HIF's name taken doesn't count.
        state.set_name("DSC01234 edit".to_owned());
        assert_eq!(state.chosen(), None);
        state.set_ticked(0, false);
        assert_eq!(texts(&state), [r"D:\Photos\Trip\DSC01234 edit ARW.jpg"]);
        assert_eq!(
            state.chosen().map(|chosen| chosen.others),
            Some(vec![false])
        );
    }

    #[test]
    fn keeps_a_folder_in_the_photos_folder_by_its_path_from_there() {
        let photos = Path::new(PHOTOS);

        assert_eq!(to_keep(photos, photos), "");
        assert_eq!(to_keep(photos, Path::new(r"D:\Photos\Trip\Edits")), "Edits");
        assert_eq!(
            to_keep(photos, Path::new(r"D:\Photos\Trip\Edits\2026")),
            r"Edits\2026"
        );
        assert_eq!(
            to_keep(photos, Path::new(r"D:\Photos\Edits")),
            r"D:\Photos\Edits"
        );

        // Kept so, it's the folder of that name in the next photos' folder.
        let next = Path::new(r"E:\DCIM\100MSDCF");
        assert_eq!(kept_folder(next, ""), None);
        assert_eq!(
            kept_folder(next, "Edits"),
            Some(PathBuf::from(r"E:\DCIM\100MSDCF\Edits"))
        );
        assert_eq!(
            kept_folder(next, r"D:\Photos\Edits"),
            Some(PathBuf::from(r"D:\Photos\Edits"))
        );
    }

    #[test]
    fn starts_in_the_last_folder_while_it_can() {
        assert!(starts_in("Edits", Found::Folder));
        assert!(starts_in(r"Edits\2026", Found::Nothing), "made as it saves");
        assert!(starts_in(r"E:\Edits", Found::Folder));
        // Kept by its full path, it's used only while it's there, even in the photos' folder:
        // gone, as a card taken out, or with a file in its way, the photos' own instead.
        assert!(!starts_in(r"D:\Photos\Exports", Found::Nothing));
        assert!(!starts_in(r#""D:\Photos\Exports""#, Found::Nothing));
        assert!(!starts_in(r"E:\Edits", Found::NoDrive));
        assert!(!starts_in("Edits", Found::File));
        assert!(!starts_in(r"Edits\2026", Found::FileAbove));
        assert!(!starts_in(r"E:\Edits", Found::Unknown));
    }
}
