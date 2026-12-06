//! The user's settings: the theme, the dark theme and its accent, whether hidden files show, and
//! the folder to start in, plus how the browser was last left: the folder, the view, the sort
//! order, the thumbnail size and shape and the folder tree's width, whether the viewer showed
//! photos side by side, how wide the edit panel was and whether the looks showed under the photo,
//! and where Move by Format last moved each format; and the looks the user saved, My looks. They
//! live in `%APPDATA%\imangoe\settings.json` and are saved whenever they change, or for an accent
//! dragged in the color picker, once the picker closes.

use std::cell::Cell;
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
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::browser::{ThumbnailShape, ViewMode};
use crate::themes;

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

/// The theme the app takes while it's dark, always or as Windows is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DarkTheme {
    /// Atom's One Dark, as VS Code's One Dark Pro has it: blue-grey, with blue for what's picked.
    #[default]
    OneDarkPro,
    /// GPUI Kit's own: black, with white for what's picked.
    Black,
}

impl DarkTheme {
    /// Each choice as stored, with its label.
    pub const OPTIONS: [(Self, &'static str, &'static str); 2] = [
        (Self::OneDarkPro, "one_dark_pro", "One Dark Pro"),
        (Self::Black, "black", "Black"),
    ];
}

/// One Dark Pro's accent: the color of what's selected, of buttons and sliders, and of the text
/// cursor. Opaque, and kept as `#rrggbb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Accent(pub [u8; 3]);

impl Accent {
    /// One Dark Pro's own, the blue of its badges.
    pub const BLUE: Self = Self([0x4d, 0x78, 0xcc]);

    /// The color as `#rrggbb`, in lower case.
    pub fn hex(self) -> String {
        let [red, green, blue] = self.0;
        format!("#{red:02x}{green:02x}{blue:02x}")
    }

    /// The color `#rrggbb` names, in either case.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let level = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
        Some(Self([level(0)?, level(2)?, level(4)?]))
    }
}

impl Default for Accent {
    fn default() -> Self {
        Self::BLUE
    }
}

impl Serialize for Accent {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Accent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("not a color: {text}")))
    }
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

/// A setting as the file has it, or its default if this version can't read it, as a theme a
/// later version added: that setting starts over rather than all of them.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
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
    #[serde(deserialize_with = "or_default")]
    pub theme: ThemeChoice,
    /// The theme while the app is dark.
    #[serde(deserialize_with = "or_default")]
    pub dark_theme: DarkTheme,
    /// One Dark Pro's accent.
    #[serde(deserialize_with = "or_default")]
    pub accent: Accent,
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
    /// The folder Save as JPEG… last saved to, where the next save starts: one in the photos'
    /// folder by its path from there, as `Edits`, so the next photos' edits go to the folder of
    /// that name in theirs; any other by its full path; nothing for the photos' own folder.
    pub save_jpeg_folder: String,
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
            dark_theme: DarkTheme::default(),
            accent: Accent::default(),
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
            save_jpeg_folder: String::new(),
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
/// notifies observers of this global; [`AppSettings::update_unsaved`] leaves saving them to
/// [`AppSettings::save`].
pub struct AppSettings {
    settings: Settings,
    file: Option<PathBuf>,
    /// Whether the settings have changed since they were last written.
    unsaved: Cell<bool>,
}

impl Global for AppSettings {}

impl AppSettings {
    /// Loads the settings from `file`. Without a file, as in tests, they're kept in memory only.
    pub fn init(file: Option<PathBuf>, cx: &mut App) {
        let settings = file.as_deref().map(Settings::load).unwrap_or_default();
        cx.set_global(Self {
            settings,
            file,
            unsaved: Cell::new(false),
        });
    }

    pub fn get(cx: &App) -> &Settings {
        &cx.global::<Self>().settings
    }

    /// Changes the settings. If anything changed, they're saved and observers are notified.
    pub fn update(cx: &mut App, change: impl FnOnce(&mut Settings)) {
        if Self::change(cx, change) {
            Self::save(cx);
        }
    }

    /// Changes the settings as [`Self::update`] does, but leaves writing them to [`Self::save`],
    /// as for a color dragged in a picker: each write waits for the disk, on the UI thread.
    pub fn update_unsaved(cx: &mut App, change: impl FnOnce(&mut Settings)) {
        Self::change(cx, change);
    }

    /// Writes the settings, if they've changed since they were last written.
    pub fn save(cx: &App) {
        let this = cx.global::<Self>();
        if !this.unsaved.replace(false) {
            return;
        }
        if let Some(file) = &this.file
            && let Err(error) = this.settings.save(file)
        {
            eprintln!("warning: unable to save the settings: {error:#}");
        }
    }

    /// Whether the settings have changed since they were last written.
    #[cfg(test)]
    pub fn is_unsaved(cx: &App) -> bool {
        cx.global::<Self>().unsaved.get()
    }

    /// Changes the settings in memory, notifying observers if anything changed, and says whether
    /// it did.
    fn change(cx: &mut App, change: impl FnOnce(&mut Settings)) -> bool {
        let mut settings = Self::get(cx).clone();
        change(&mut settings);
        if &settings == Self::get(cx) {
            return false;
        }
        let this = cx.global_mut::<Self>();
        this.settings = settings;
        this.unsaved.set(true);
        true
    }
}

/// Applies the theme settings: always light, always dark, or whatever Windows uses, dark in the
/// dark theme chosen, in its accent.
pub fn apply_theme(window: Option<&mut Window>, cx: &mut App) {
    let settings = AppSettings::get(cx);
    let (choice, dark) = (
        settings.theme,
        themes::dark(settings.dark_theme, settings.accent, cx),
    );
    // GPUI Kit keeps a theme for each mode and loads it as it switches to that mode, the mode it's
    // in too. Given in the same update as a switch, it would be taken as loaded already.
    Theme::update(cx, |theme| theme.dark_theme = dark);
    match choice {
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
            dark_theme: DarkTheme::Black,
            accent: Accent([0xc6, 0x78, 0xdd]),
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
            save_jpeg_folder: "Edits".to_owned(),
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
        // Settings kept before there was a choice are dark in One Dark Pro, in its blue.
        assert_eq!(settings.dark_theme, DarkTheme::OneDarkPro);
        assert_eq!(settings.accent, Accent::BLUE);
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
        assert_eq!(settings.save_jpeg_folder, "", "beside the photo at first");
        assert_eq!(settings.move_by_format, MoveSettings::default());
    }

    #[test]
    fn a_theme_this_version_doesnt_know_starts_over_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(
            &file,
            r#"{ "theme": "dark", "dark_theme": "solarized", "show_hidden": true }"#,
        )
        .unwrap();

        let settings = Settings::load(&file);

        assert_eq!(settings.dark_theme, DarkTheme::OneDarkPro);
        assert_eq!(settings.theme, ThemeChoice::Dark);
        assert!(settings.show_hidden, "the other settings stay as they were");

        fs::write(&file, r#"{ "theme": "sepia", "dark_theme": "black" }"#).unwrap();
        let settings = Settings::load(&file);
        assert_eq!(settings.theme, ThemeChoice::System);
        assert_eq!(settings.dark_theme, DarkTheme::Black);
    }

    #[test]
    fn keeps_the_accent_as_its_hex_and_starts_over_alone_from_another() {
        let text = serde_json::to_string(&customized()).unwrap();
        assert!(text.contains(r##""accent":"#c678dd""##), "{text}");

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let accent_of = |accent: &str| {
            fs::write(
                &file,
                format!(r#"{{ "accent": {accent}, "show_hidden": true }}"#),
            )
            .unwrap();
            let settings = Settings::load(&file);
            assert!(
                settings.show_hidden,
                "the other settings stay with {accent}"
            );
            settings.accent
        };
        assert_eq!(accent_of(r##""#C678DD""##), Accent([0xc6, 0x78, 0xdd]));
        assert_eq!(accent_of(r##""#f4a7c3""##), Accent([0xf4, 0xa7, 0xc3]));
        for unread in [
            r#""purple""#,
            r##""#12""##,
            r##""#c678dd80""##,
            r##""c678dd""##,
            r##""#c678dg""##,
            "12",
            "null",
        ] {
            assert_eq!(accent_of(unread), Accent::BLUE, "{unread}");
        }
    }

    #[gpui_kit::test]
    fn an_unsaved_change_waits_to_be_written_once(cx: &mut gpui_kit::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let purple = Accent([0xc6, 0x78, 0xdd]);
        cx.update(|cx| {
            AppSettings::init(Some(file.clone()), cx);
            AppSettings::update_unsaved(cx, |settings| settings.accent = purple);
            assert_eq!(AppSettings::get(cx).accent, purple);
        });
        assert!(!file.exists(), "written before it was saved");

        cx.update(|cx| AppSettings::save(cx));
        assert_eq!(Settings::load(&file).accent, purple);
        // Written once: saved again with nothing changed since, it isn't written again.
        fs::remove_file(&file).unwrap();
        cx.update(|cx| AppSettings::save(cx));
        assert!(!file.exists());

        // A change saved at once writes the ones waiting too.
        cx.update(|cx| {
            AppSettings::update_unsaved(cx, |settings| settings.accent = Accent::BLUE);
            AppSettings::update(cx, |settings| settings.show_hidden = true);
            assert!(!AppSettings::is_unsaved(cx));
        });
        let saved = Settings::load(&file);
        assert_eq!((saved.accent, saved.show_hidden), (Accent::BLUE, true));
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
        assert_eq!(
            from_key(&DarkTheme::OPTIONS, "one_dark_pro"),
            Some(DarkTheme::OneDarkPro)
        );
        // The keys the dropdowns go by are the ones the file has.
        fn stored<T: Serialize>(choice: T) -> String {
            serde_json::to_value(choice)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        }
        for (choice, key, _) in ThemeChoice::OPTIONS {
            assert_eq!(stored(choice), key);
        }
        for (choice, key, _) in DarkTheme::OPTIONS {
            assert_eq!(stored(choice), key);
        }
        assert_eq!(stored(Accent::BLUE), "#4d78cc");
        for (choice, key, _) in StartFolder::OPTIONS {
            assert_eq!(stored(choice), key);
        }
    }
}
