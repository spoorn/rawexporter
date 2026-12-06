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
use crate::name_dialog::{free_file_name, names_problem};

/// What was found at a folder the JPEGs may go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looked {
    /// The folder looked at.
    pub folder: PathBuf,
    pub found: Found,
    /// The names of everything in it, which the JPEGs can't take: none unless it's a folder.
    pub names: Vec<String>,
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
    /// The folder the photos are in, which a folder's name alone, or a path that starts with
    /// one, is in.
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
    /// What was found at the folder last looked at.
    looked: Option<Looked>,
}

impl SaveState {
    /// The dialog for an edit of photos in `photo_folder`, saved as a JPEG of each, named with
    /// what follows the name in each, `endings`, the photo open's first, and every one ticked.
    /// It starts in the folder `start` looked at, offering `stem`, or with a number while any of
    /// the JPEGs' names is taken there.
    pub fn new(photo_folder: PathBuf, stem: String, endings: Vec<String>, start: Looked) -> Self {
        let name = free_file_name(&stem, &endings, &start.names);
        Self {
            photo_folder,
            stem,
            others: vec![true; endings.len().saturating_sub(1)],
            endings,
            name,
            typed: false,
            folder: start.folder.display().to_string(),
            looked: Some(start),
        }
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

    /// Takes the folder as typed: what was found at the one before no longer counts, unless it's
    /// the same folder.
    pub fn set_folder(&mut self, text: String) {
        self.folder = text;
    }

    /// The folder the JPEGs go to, as typed.
    pub fn folder(&self) -> Result<PathBuf, destination::Problem> {
        destination::resolve(&self.photo_folder, &self.folder)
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
    /// first, and when the folder isn't there yet, that saving makes it; or why they can't go
    /// there.
    pub fn lines(&self) -> Vec<Line> {
        let folder = match self.folder() {
            Ok(folder) => folder,
            Err(problem) => return vec![Line::warning(problem.message())],
        };
        if self.name.trim().is_empty() {
            return vec![Line::warning("Type a name")];
        }
        let looked = self.looked();
        match looked.map(|looked| looked.found) {
            Some(Found::File) => {
                return vec![Line::warning(format!(
                    "{}: a file has that name",
                    folder.display()
                ))];
            }
            Some(Found::NoDrive) => {
                return vec![Line::warning(format!(
                    "{}: that drive isn't there",
                    folder.display()
                ))];
            }
            Some(Found::Folder | Found::Nothing | Found::Unknown) | None => {}
        }
        let names = self.names();
        let mut lines: Vec<Line> = names
            .iter()
            .map(|name| Line::plain(folder.join(name).display().to_string()))
            .collect();
        let taken = looked.map_or(&[][..], |looked| looked.names.as_slice());
        if let Some(problem) = names_problem(&names, taken) {
            lines.push(Line::warning(problem));
        } else if looked.is_some_and(|looked| looked.found == Found::Nothing) {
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
    match destination::inside(folder, photo_folder) {
        Some(inside) => inside.display().to_string(),
        None => folder.display().to_string(),
    }
}

/// The folder the last save went to, as [`to_keep`] kept it, for photos in `photo_folder`; `None`
/// when it was their own, or nothing was kept.
pub fn kept_folder(photo_folder: &Path, kept: &str) -> Option<PathBuf> {
    destination::resolve(photo_folder, kept).ok()
}

/// Whether a save of photos in `photo_folder` starts in `folder`, the one the last save went to,
/// as `found` there. One in their folder does, made as the JPEGs are saved if it isn't there; one
/// elsewhere only while it's there, as on a card, which may have been taken out. Otherwise the
/// save starts in the photos' own folder.
pub fn starts_in(photo_folder: &Path, folder: &Path, found: Found) -> bool {
    match found {
        Found::Folder => true,
        Found::Nothing => destination::inside(folder, photo_folder).is_some(),
        Found::File | Found::NoDrive | Found::Unknown => false,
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
            names: names.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    /// The dialog for one photo in `PHOTOS`, starting there, which holds `names`.
    fn one_photo(names: &[&str]) -> SaveState {
        SaveState::new(
            PathBuf::from(PHOTOS),
            "DSC01234 edit".to_owned(),
            vec![".jpg".to_owned()],
            looked(PHOTOS, Found::Folder, names),
        )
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
    fn a_folder_that_cant_be_looked_in_is_tried() {
        let mut state = one_photo(&[]);
        state.set_folder(r"\\nas\photos".to_owned());
        state.set_looked(looked(r"\\nas\photos", Found::Unknown, &[]));

        assert_eq!(texts(&state), [r"\\nas\photos\DSC01234 edit.jpg"]);
        assert!(state.chosen().is_some());
    }

    #[test]
    fn a_shot_saves_a_jpeg_of_each_format_ticked() {
        let mut state = SaveState::new(
            PathBuf::from(PHOTOS),
            "DSC01234 edit".to_owned(),
            vec![" ARW.jpg".to_owned(), " HIF.jpg".to_owned()],
            looked(PHOTOS, Found::Folder, &["DSC01234 edit HIF.jpg"]),
        );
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
        let photos = Path::new(PHOTOS);
        let inside = Path::new(r"D:\Photos\Trip\Edits");
        let elsewhere = Path::new(r"E:\Edits");

        assert!(starts_in(photos, inside, Found::Folder));
        assert!(
            starts_in(photos, inside, Found::Nothing),
            "made as it saves"
        );
        assert!(starts_in(photos, elsewhere, Found::Folder));
        // Gone, as a card taken out, or with a file in its place: the photos' own instead.
        assert!(!starts_in(photos, elsewhere, Found::Nothing));
        assert!(!starts_in(photos, elsewhere, Found::NoDrive));
        assert!(!starts_in(photos, inside, Found::File));
        assert!(!starts_in(photos, elsewhere, Found::Unknown));
    }
}
