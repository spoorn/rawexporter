//! The user's settings: the theme, whether hidden files show, and the folder to start in, plus
//! how the browser was last left: the folder, the view, the sort order, the thumbnail size and
//! shape and the folder tree's width, whether the viewer showed photos side by side, how wide the
//! edit panel was and whether the looks showed under the photo, and where Move by Format last
//! moved each format; and the looks the user saved, My looks. They live in
//! `%APPDATA%\imangoe\settings.json` and are saved whenever they change.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Window};
use imangoe_core::browse::{SortDirection, SortKey, SortOrder};
use imangoe_core::fileops::OnConflict;
use imangoe_core::grade::Grade;
use serde::{Deserialize, Deserializer, Serialize};

use crate::browser::{ThumbnailShape, ViewMode};

/// The thumbnail size the grid starts with, in logical pixels, and the range it may have.
pub const DEFAULT_THUMBNAIL_SIZE: u32 = 160;
pub const THUMBNAIL_SIZES: std::ops::RangeInclusive<u32> = 96..=320;
/// The folder tree's starting width, in logical pixels, and the range it may have.
pub const DEFAULT_TREE_WIDTH: u32 = 260;
pub const TREE_WIDTHS: std::ops::RangeInclusive<u32> = 160..=600;
/// The edit panel's starting width, in logical pixels, and the range it may have.
pub const DEFAULT_EDIT_PANEL_WIDTH: u32 = 340;
pub const EDIT_PANEL_WIDTHS: std::ops::RangeInclusive<u32> = 300..=640;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    /// Follow the Windows light or dark setting.
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    /// Each choice as stored, with its label.
    pub const OPTIONS: [(Self, &'static str, &'static str); 3] = [
        (Self::System, "system", "Same as Windows"),
        (Self::Light, "light", "Light"),
        (Self::Dark, "dark", "Dark"),
    ];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartFolder {
    #[default]
    Pictures,
    /// The folder that was open when the app was last closed.
    LastFolder,
}

impl StartFolder {
    /// Each choice as stored, with its label.
    pub const OPTIONS: [(Self, &'static str, &'static str); 2] = [
        (Self::Pictures, "pictures", "The Pictures folder"),
        (
            Self::LastFolder,
            "last_folder",
            "The last folder you had open",
        ),
    ];
}

/// Finds the stored key of a choice in an options table, or the choice for a key.
pub fn key_of<T: PartialEq + Copy>(
    options: &[(T, &'static str, &'static str)],
    value: T,
) -> &'static str {
    options
        .iter()
        .find(|(option, _, _)| *option == value)
        .map(|(_, key, _)| *key)
        .unwrap_or_default()
}

pub fn from_key<T: Copy>(options: &[(T, &'static str, &'static str)], key: &str) -> Option<T> {
    options
        .iter()
        .find(|(_, option_key, _)| *option_key == key)
        .map(|(value, _, _)| *value)
}

/// What the folder is sorted by, as stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    #[default]
    Name,
    Type,
    Size,
    Modified,
}

/// The sort order, as stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedSort {
    pub by: SortBy,
    pub descending: bool,
}

impl SavedSort {
    pub fn order(self) -> SortOrder {
        let key = match self.by {
            SortBy::Name => SortKey::Name,
            SortBy::Type => SortKey::Type,
            SortBy::Size => SortKey::Size,
            SortBy::Modified => SortKey::Modified,
        };
        let direction = if self.descending {
            SortDirection::Descending
        } else {
            SortDirection::Ascending
        };
        SortOrder { key, direction }
    }

    pub fn of(order: SortOrder) -> Self {
        let by = match order.key {
            SortKey::Name => SortBy::Name,
            SortKey::Type => SortBy::Type,
            SortKey::Size => SortBy::Size,
            SortKey::Modified => SortBy::Modified,
        };
        Self {
            by,
            descending: order.direction == SortDirection::Descending,
        }
    }
}

/// What Move by Format does with a file of the same name, as stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedConflict {
    #[default]
    Skip,
    KeepBoth,
    Replace,
}

impl SavedConflict {
    pub fn choice(self) -> OnConflict {
        match self {
            Self::Skip => OnConflict::Skip,
            Self::KeepBoth => OnConflict::KeepBoth,
            Self::Replace => OnConflict::Replace,
        }
    }

    pub fn of(choice: OnConflict) -> Self {
        match choice {
            OnConflict::Skip => Self::Skip,
            // A merge is a paste's or a drop's, never offered here; it keeps both when it can't
            // tell the files are the same.
            OnConflict::KeepBoth | OnConflict::Merge => Self::KeepBoth,
            OnConflict::Replace => Self::Replace,
        }
    }
}

/// What Move by Format was last given.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MoveSettings {
    /// Where each format's photos went, as typed, by format: `arw`, `heif`, `jpeg` and `png`.
    /// A folder's name alone is one in whichever folder the photos are in.
    pub destinations: BTreeMap<String, String>,
    pub on_conflict: SavedConflict,
}

/// A look the user saved: the grades of the edit it was saved from, which it applies in turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedLook {
    /// Tells it from the others for as long as it's kept, renamed or not.
    pub id: u64,
    pub name: String,
    pub grades: Vec<Grade>,
}

/// My looks as the file has them: one that can't be read is left out rather than all of them,
/// and so is everything but a list.
fn looks_that_read<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<SavedLook>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    let serde_json::Value::Array(looks) = value else {
        return Ok(Vec::new());
    };
    Ok(looks
        .into_iter()
        .filter_map(|look| serde_json::from_value(look).ok())
        .collect())
}

/// `looks` as the app can use them: each grade within its sliders' ranges, and each look with an
/// id no other has, the first keeping it and the others taking new ones.
fn tidy_looks(looks: Vec<SavedLook>) -> Vec<SavedLook> {
    let mut next = looks.iter().map(|look| look.id).max().unwrap_or(0);
    let mut seen = HashSet::new();
    looks
        .into_iter()
        .map(|mut look| {
            if !seen.insert(look.id) {
                next += 1;
                look.id = next;
            }
            look.grades = look.grades.iter().map(Grade::clamped).collect();
            look
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub show_hidden: bool,
    pub start_in: StartFolder,
    /// The folder open most recently, for [`StartFolder::LastFolder`]. Kept whatever the setting,
    /// so switching to it works right away.
    pub last_folder: Option<PathBuf>,
    /// How the folder was shown last.
    pub view: ViewMode,
    pub sort: SavedSort,
    /// The size of the thumbnails in the grid, in logical pixels. Kept to [`THUMBNAIL_SIZES`]
    /// when read.
    pub thumbnail_size: u32,
    /// The shape of the grid's tiles: 3:2, or square.
    pub thumbnail_shape: ThumbnailShape,
    /// The width of the folder tree, in logical pixels. Kept to [`TREE_WIDTHS`] when read.
    pub tree_width: u32,
    /// Whether the viewer shows a photo with the folder's other photos of the same name, as
    /// Formats Side by Side was left.
    pub side_by_side: bool,
    /// The width of the edit panel, in logical pixels. Kept to [`EDIT_PANEL_WIDTHS`] when read.
    pub edit_panel_width: u32,
    /// Whether edit mode shows the looks under the photo, or only their bar, as it was left.
    pub looks_strip: bool,
    pub move_by_format: MoveSettings,
    /// The looks the user saved, My looks, in the order they were saved.
    #[serde(deserialize_with = "looks_that_read")]
    pub my_looks: Vec<SavedLook>,
    /// The id the last look saved was given. A look saved after takes the next, never one a
    /// look deleted had, which an edit, its history or Previous may still pick it by.
    pub last_look_id: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            show_hidden: false,
            start_in: StartFolder::default(),
            last_folder: None,
            view: ViewMode::default(),
            sort: SavedSort::default(),
            thumbnail_size: DEFAULT_THUMBNAIL_SIZE,
            thumbnail_shape: ThumbnailShape::default(),
            tree_width: DEFAULT_TREE_WIDTH,
            side_by_side: false,
            edit_panel_width: DEFAULT_EDIT_PANEL_WIDTH,
            looks_strip: true,
            move_by_format: MoveSettings::default(),
            my_looks: Vec::new(),
            last_look_id: 0,
        }
    }
}

impl Settings {
    /// Reads the settings at `path`. A missing file gives the defaults, and so does one that
    /// can't be read or parsed, so a damaged file never stops the app from starting. Missing
    /// fields get their defaults and unknown ones are ignored; a look that can't be read is left
    /// out.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut settings: Self = serde_json::from_str(&text).unwrap_or_default();
        settings.thumbnail_size = settings
            .thumbnail_size
            .clamp(*THUMBNAIL_SIZES.start(), *THUMBNAIL_SIZES.end());
        settings.tree_width = settings
            .tree_width
            .clamp(*TREE_WIDTHS.start(), *TREE_WIDTHS.end());
        settings.edit_panel_width = settings
            .edit_panel_width
            .clamp(*EDIT_PANEL_WIDTHS.start(), *EDIT_PANEL_WIDTHS.end());
        settings.my_looks = tidy_looks(std::mem::take(&mut settings.my_looks));
        let highest = settings.my_looks.iter().map(|look| look.id).max();
        settings.last_look_id = settings.last_look_id.max(highest.unwrap_or(0));
        settings
    }

    /// Writes the settings to `path` through a temporary file renamed into place, so a failed
    /// write leaves the previous settings intact.
    pub fn save(&self, path: &Path) -> Result<()> {
        let folder = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("settings path has no folder: {}", path.display()))?;
        fs::create_dir_all(folder)
            .with_context(|| format!("unable to create {}", folder.display()))?;
        let text = serde_json::to_string_pretty(self).context("unable to encode the settings")?;
        let temporary = path.with_extension("json.tmp");
        let write = || -> Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&temporary)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            Ok(())
        };
        if let Err(error) = write() {
            let _ = fs::remove_file(&temporary);
            return Err(error).with_context(|| format!("unable to write {}", temporary.display()));
        }
        fs::rename(&temporary, path)
            .with_context(|| format!("unable to replace {}", path.display()))
    }

    /// The folder to open at start-up: the last one if that's the setting and it's still there,
    /// or else the Pictures folder, or else the home folder.
    pub fn start_folder(&self) -> Option<PathBuf> {
        if self.start_in == StartFolder::LastFolder
            && let Some(folder) = self.last_folder.as_ref().filter(|folder| folder.is_dir())
        {
            return Some(folder.clone());
        }
        dirs::picture_dir()
            .filter(|folder| folder.is_dir())
            .or_else(dirs::home_dir)
    }
}

/// Where the settings are kept: `%APPDATA%\imangoe\settings.json`.
pub fn settings_file() -> Option<PathBuf> {
    dirs::config_dir().map(|folder| folder.join("imangoe").join("settings.json"))
}

/// The settings of the running app. Changing them through [`AppSettings::update`] saves them and
/// notifies observers of this global.
pub struct AppSettings {
    settings: Settings,
    file: Option<PathBuf>,
}

impl Global for AppSettings {}

impl AppSettings {
    /// Loads the settings from `file`. Without a file, as in tests, they're kept in memory only.
    pub fn init(file: Option<PathBuf>, cx: &mut App) {
        let settings = file.as_deref().map(Settings::load).unwrap_or_default();
        cx.set_global(Self { settings, file });
    }

    pub fn get(cx: &App) -> &Settings {
        &cx.global::<Self>().settings
    }

    /// Changes the settings. If anything changed, they're saved and observers are notified.
    pub fn update(cx: &mut App, change: impl FnOnce(&mut Settings)) {
        let mut settings = Self::get(cx).clone();
        change(&mut settings);
        if &settings == Self::get(cx) {
            return;
        }
        let this = cx.global_mut::<Self>();
        this.settings = settings;
        if let Some(file) = &this.file
            && let Err(error) = this.settings.save(file)
        {
            eprintln!("warning: unable to save the settings: {error:#}");
        }
    }
}

/// Applies the theme setting: always light, always dark, or whatever Windows uses.
pub fn apply_theme(window: Option<&mut Window>, cx: &mut App) {
    match AppSettings::get(cx).theme {
        ThemeChoice::System => Theme::sync_system_appearance(window, cx),
        ThemeChoice::Light => Theme::change(ThemeMode::Light, window, cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, window, cx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn customized() -> Settings {
        Settings {
            theme: ThemeChoice::Dark,
            show_hidden: true,
            start_in: StartFolder::LastFolder,
            last_folder: Some(PathBuf::from(r"D:\Photos\2026")),
            view: ViewMode::Details,
            sort: SavedSort {
                by: SortBy::Modified,
                descending: true,
            },
            thumbnail_size: 224,
            thumbnail_shape: ThumbnailShape::Square,
            tree_width: 320,
            side_by_side: true,
            edit_panel_width: 420,
            looks_strip: false,
            move_by_format: MoveSettings {
                destinations: BTreeMap::from([
                    ("arw".to_owned(), "RAW".to_owned()),
                    ("heif".to_owned(), r"D:\Photos\HIF".to_owned()),
                ]),
                on_conflict: SavedConflict::KeepBoth,
            },
            my_looks: vec![SavedLook {
                id: 1,
                name: "Warm skin".to_owned(),
                grades: vec![
                    imangoe_core::grade::looks()[2].grade.clone(),
                    Grade {
                        exposure: 0.25,
                        ..Grade::default()
                    },
                ],
            }],
            last_look_id: 3,
        }
    }

    #[test]
    fn a_look_that_cant_be_read_is_left_out_and_the_rest_stay() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(
            &file,
            r#"{
                "theme": "dark",
                "my_looks": [
                    { "id": 4, "name": "Teal", "grades": [{ "contrast": 20 }] },
                    { "id": 5, "name": "Broken", "grades": "not grades" },
                    { "id": 4, "name": "Same id", "grades": [{ "contrast": 900 }] }
                ]
            }"#,
        )
        .unwrap();

        let settings = Settings::load(&file);

        assert_eq!(settings.theme, ThemeChoice::Dark);
        let looks: Vec<(u64, &str, f32)> = settings
            .my_looks
            .iter()
            .map(|look| (look.id, look.name.as_str(), look.grades[0].contrast))
            .collect();
        // The one with an id taken gets one of its own, and its grade is kept within range.
        assert_eq!(looks, [(4, "Teal", 20.0), (5, "Same id", 100.0)]);
        // A look saved next takes an id after theirs.
        assert_eq!(settings.last_look_id, 5);

        fs::write(&file, r#"{ "theme": "light", "my_looks": "none" }"#).unwrap();
        let settings = Settings::load(&file);
        assert_eq!(settings.theme, ThemeChoice::Light);
        assert!(settings.my_looks.is_empty());
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();

        assert_eq!(
            Settings::load(&dir.path().join("settings.json")),
            Settings::default()
        );
    }

    #[test]
    fn saves_and_loads_the_settings() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("imangoe").join("settings.json");

        customized().save(&file).unwrap();

        assert_eq!(Settings::load(&file), customized());
        // Only the settings file remains; the temporary file was renamed into place.
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_damaged_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(&file, "{ not json").unwrap();

        assert_eq!(Settings::load(&file), Settings::default());
    }

    #[test]
    fn missing_fields_get_their_defaults_and_unknown_ones_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(&file, r#"{ "theme": "light", "from_a_newer_version": 1 }"#).unwrap();

        let settings = Settings::load(&file);

        assert_eq!(settings.theme, ThemeChoice::Light);
        assert!(!settings.show_hidden);
        assert_eq!(settings.start_in, StartFolder::Pictures);
        assert_eq!(settings.view, ViewMode::Thumbnails);
        assert_eq!(settings.sort.order(), SortOrder::default());
        assert_eq!(settings.thumbnail_size, DEFAULT_THUMBNAIL_SIZE);
        // Settings kept before the thumbnails had a shape show them 3:2.
        assert_eq!(settings.thumbnail_shape, ThumbnailShape::ThreeByTwo);
        assert_eq!(settings.tree_width, DEFAULT_TREE_WIDTH);
        assert!(!settings.side_by_side);
        assert_eq!(settings.edit_panel_width, DEFAULT_EDIT_PANEL_WIDTH);
        assert!(
            settings.looks_strip,
            "the looks show under the photo at first"
        );
        assert_eq!(settings.move_by_format, MoveSettings::default());
    }

    #[test]
    fn stores_where_move_by_format_moved_each_format() {
        for choice in [OnConflict::Skip, OnConflict::KeepBoth, OnConflict::Replace] {
            assert_eq!(SavedConflict::of(choice).choice(), choice);
        }
        let text = serde_json::to_string(&customized()).unwrap();
        assert!(
            text.contains(
                r#""move_by_format":{"destinations":{"arw":"RAW","heif":"D:\\Photos\\HIF"},"on_conflict":"keep_both"}"#
            ),
            "{text}"
        );
    }

    #[test]
    fn keeps_sizes_from_the_file_in_range() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(
            &file,
            r#"{ "thumbnail_size": 4000, "tree_width": 0, "edit_panel_width": 9000 }"#,
        )
        .unwrap();

        let settings = Settings::load(&file);

        assert_eq!(settings.thumbnail_size, 320);
        assert_eq!(settings.tree_width, 160);
        assert_eq!(settings.edit_panel_width, 640);
        fs::write(&file, r#"{ "edit_panel_width": 12 }"#).unwrap();
        assert_eq!(Settings::load(&file).edit_panel_width, 300);
    }

    #[test]
    fn stores_the_sort_order() {
        for key in [
            SortKey::Name,
            SortKey::Type,
            SortKey::Size,
            SortKey::Modified,
        ] {
            for direction in [SortDirection::Ascending, SortDirection::Descending] {
                let order = SortOrder { key, direction };
                assert_eq!(SavedSort::of(order).order(), order);
            }
        }
        let text = serde_json::to_string(&customized()).unwrap();
        assert!(
            text.contains(r#""view":"details","sort":{"by":"modified","descending":true}"#),
            "{text}"
        );
    }

    #[test]
    fn stores_the_shape_of_the_thumbnails() {
        let text = serde_json::to_string(&customized()).unwrap();
        assert!(text.contains(r#""thumbnail_shape":"square""#), "{text}");
        let three_by_two = Settings {
            thumbnail_shape: ThumbnailShape::ThreeByTwo,
            ..customized()
        };
        let text = serde_json::to_string(&three_by_two).unwrap();
        assert!(
            text.contains(r#""thumbnail_shape":"three_by_two""#),
            "{text}"
        );
    }

    #[test]
    fn starts_in_the_last_folder_only_if_it_is_still_there() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings {
            start_in: StartFolder::LastFolder,
            last_folder: Some(dir.path().to_path_buf()),
            ..Settings::default()
        };
        assert_eq!(settings.start_folder(), Some(dir.path().to_path_buf()));

        settings.last_folder = Some(dir.path().join("gone"));
        assert_ne!(settings.start_folder(), Some(dir.path().join("gone")));
    }

    #[test]
    fn maps_choices_to_their_stored_keys() {
        assert_eq!(key_of(&ThemeChoice::OPTIONS, ThemeChoice::Dark), "dark");
        assert_eq!(
            from_key(&StartFolder::OPTIONS, "last_folder"),
            Some(StartFolder::LastFolder)
        );
        assert_eq!(from_key(&ThemeChoice::OPTIONS, "purple"), None);
    }
}
