//! The user's settings: the theme, the dark theme and its accent, whether hidden files show, the
//! folder to start in, what each retouch tool's Remove fills with, and what the Lasso and the Wand
//! do to the selection with no key held, plus how the browser was
//! last left: the folder, the view, the sort order, the thumbnail size and shape and the folder
//! tree's width, whether the viewer showed photos side by side, how wide the edit panel was and
//! whether the looks showed under the photo, the aspect ratio the crop tool last kept, and where
//! Move by Format last moved each format; and the looks the user saved, My looks. They
//! live in `%APPDATA%\imangoe\settings.json` and are saved whenever they change, or for an accent
//! dragged in the color picker, once the picker closes.
//!
//! Several windows of the app may be open, each with settings of its own, which share the file:
//! each writes what it changed since it last read or wrote the file, over what the file holds,
//! which the others may have written meanwhile. A window shows what another changed once it's
//! opened again.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Window};
use imangoe_core::browse::{SortDirection, SortKey, SortOrder};
use imangoe_core::fileops::OnConflict;
use imangoe_core::grade::Grade;
use imangoe_core::retouch::FillEngine;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::browser::{ThumbnailShape, ViewMode};
use crate::themes;
use crate::viewer::{Aspect, Making, Tool};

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

/// What Remove fills with for each retouch tool, as it was last picked: LaMa, the AI model, for
/// the Lasso, the Brush and the Wand, which select what's taken out, and the fill built in for
/// Heal, which takes a spot out at once, where LaMa takes a second or more whatever its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FillWith {
    pub lasso: FillEngine,
    pub brush: FillEngine,
    pub wand: FillEngine,
    pub heal: FillEngine,
}

impl Default for FillWith {
    fn default() -> Self {
        Self {
            lasso: FillEngine::Lama,
            brush: FillEngine::Lama,
            wand: FillEngine::Lama,
            heal: FillEngine::BuiltIn,
        }
    }
}

impl FillWith {
    /// Each choice as stored, with its label.
    pub const OPTIONS: [(FillEngine, &'static str, &'static str); 2] = [
        (FillEngine::Lama, "lama", "LaMa"),
        (FillEngine::BuiltIn, "built_in", "Built-in"),
    ];

    /// What `engine` is called where it's offered, LaMa saying so where its model isn't installed.
    pub fn label(engine: FillEngine, has_lama: bool) -> &'static str {
        if engine == FillEngine::Lama && !has_lama {
            return "LaMa (not installed)";
        }
        Self::OPTIONS
            .iter()
            .find(|(option, _, _)| *option == engine)
            .map_or("", |(_, _, label)| label)
    }

    /// What a Remove made with `tool` fills with; with none, as a layer changed to a Remove with
    /// no retouch tool open, LaMa.
    pub fn of(&self, tool: Option<Tool>) -> FillEngine {
        match tool {
            Some(Tool::Lasso) => self.lasso,
            Some(Tool::Brush) => self.brush,
            Some(Tool::Wand) => self.wand,
            Some(Tool::Heal) => self.heal,
            Some(Tool::Crop) | None => FillEngine::Lama,
        }
    }

    /// Makes `tool`'s Removes fill with `engine`. The crop tool makes none.
    pub fn set(&mut self, tool: Tool, engine: FillEngine) {
        match tool {
            Tool::Lasso => self.lasso = engine,
            Tool::Brush => self.brush = engine,
            Tool::Wand => self.wand = engine,
            Tool::Heal => self.heal = engine,
            Tool::Crop => {}
        }
    }
}

impl<'de> Deserialize<'de> for FillWith {
    /// Each tool's as the file has it, or its default where it has none or one this version
    /// can't read, as a fill a later version added: that tool's starts over rather than all.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let mut fill_with = Self::default();
        let tools = [
            ("lasso", &mut fill_with.lasso),
            ("brush", &mut fill_with.brush),
            ("wand", &mut fill_with.wand),
            ("heal", &mut fill_with.heal),
        ];
        for (tool, engine) in tools {
            if let Some(read) = value
                .get(tool)
                .and_then(|kept| FillEngine::deserialize(kept).ok())
            {
                *engine = read;
            }
        }
        Ok(fill_with)
    }
}

/// What a lasso, or a click of the wand, does to the selection with no key held, for the Lasso
/// and the Wand, as it was last picked: a new selection at first, Shift adding and Alt taking away.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Selecting {
    pub lasso: Making,
    pub wand: Making,
}

impl Selecting {
    /// What `tool` does to the selection with no key held: the Lasso's and the Wand's own, and
    /// for the others, as the Brush paints on, a new selection.
    pub fn of(&self, tool: Tool) -> Making {
        match tool {
            Tool::Lasso => self.lasso,
            Tool::Wand => self.wand,
            Tool::Brush | Tool::Heal | Tool::Crop => Making::New,
        }
    }

    /// Makes `tool` do `making` with no key held: the Lasso and the Wand alone.
    pub fn set(&mut self, tool: Tool, making: Making) {
        match tool {
            Tool::Lasso => self.lasso = making,
            Tool::Wand => self.wand = making,
            Tool::Brush | Tool::Heal | Tool::Crop => {}
        }
    }
}

impl<'de> Deserialize<'de> for Selecting {
    /// Each tool's as the file has it, or its default where it has none or one this version
    /// can't read: that tool's starts over rather than both.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let mut selecting = Self::default();
        for (tool, making) in [
            ("lasso", &mut selecting.lasso),
            ("wand", &mut selecting.wand),
        ] {
            if let Some(read) = value
                .get(tool)
                .and_then(|kept| Making::deserialize(kept).ok())
            {
                *making = read;
            }
        }
        Ok(selecting)
    }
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
    /// Whether the viewer, showing a photo alone, steps from one name to the next as side by side
    /// does, as Step by Shot was left.
    pub step_by_shot: bool,
    /// The width of the edit panel, in logical pixels. Kept to [`EDIT_PANEL_WIDTHS`] when read.
    pub edit_panel_width: u32,
    /// Whether edit mode shows the looks under the photo, or only their bar, as it was left.
    pub looks_strip: bool,
    /// The folder Save as JPEG… last saved to, where the next save starts: one in the photos'
    /// folder by its path from there, as `Edits`, so the next photos' edits go to the folder of
    /// that name in theirs; any other by its full path; nothing for the photos' own folder.
    pub save_jpeg_folder: String,
    /// The aspect ratio the crop tool keeps, as it was last picked.
    pub crop_aspect: Aspect,
    /// What each retouch tool's Remove fills with.
    pub fill_with: FillWith,
    /// What the Lasso and the Wand do to the selection with no key held.
    pub selecting: Selecting,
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
            step_by_shot: false,
            edit_panel_width: DEFAULT_EDIT_PANEL_WIDTH,
            looks_strip: true,
            save_jpeg_folder: String::new(),
            crop_aspect: Aspect::default(),
            fill_with: FillWith::default(),
            selecting: Selecting::default(),
            move_by_format: MoveSettings::default(),
            my_looks: Vec::new(),
            last_look_id: 0,
        }
    }
}

impl Settings {
    /// Reads the settings at `path`. A missing file gives the defaults, and so does one that
    /// can't be read or parsed, so a damaged file never stops the app from starting. Missing
    /// fields get their defaults and unknown ones are ignored. A setting this version can't read,
    /// as a view a later version added, keeps its default alone, and a look that can't be read is
    /// left out alone: the file keeps them for that version.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(Value::Object(keys)) = serde_json::from_str::<Value>(&text) else {
            return Self::default();
        };
        // Each setting read on its own, the others taking their defaults: one that doesn't read
        // is left out, so it takes its default, not all of them.
        let readable: Map<String, Value> = keys
            .into_iter()
            .filter(|(key, value)| {
                let alone = Map::from_iter([(key.clone(), value.clone())]);
                serde_json::from_value::<Self>(Value::Object(alone)).is_ok()
            })
            .collect();
        let mut settings: Self =
            serde_json::from_value(Value::Object(readable)).unwrap_or_default();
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

/// The keys of the settings file that are merged by rules of their own: My looks by their ids,
/// the id the last look was given as the larger, Move by Format's folders by format, and what each
/// tool fills with and does to the selection by tool. Every other key is a setting, which takes a
/// window's value where the window changed it.
const MY_LOOKS: &str = "my_looks";
const LOOK_ID: &str = "id";
const LAST_LOOK_ID: &str = "last_look_id";
const MOVE_BY_FORMAT: &str = "move_by_format";
const DESTINATIONS: &str = "destinations";
const FILL_WITH: &str = "fill_with";
const SELECTING: &str = "selecting";
/// How the viewer steps, one choice of three kept as two settings, which go together.
const STEPPING: [&str; 2] = ["side_by_side", "step_by_shot"];

/// The settings file, which every window of the app open shares: each writes what it changed
/// since it last read or wrote the file, over what the file holds, which the others may have
/// written meanwhile.
struct SharedFile {
    path: PathBuf,
    /// The settings as this window last read or wrote them, which tell what it has changed.
    base: Settings,
}

impl SharedFile {
    /// Locks the file against the other windows, as long as what this gives is kept, and reads
    /// what it holds. Fails where the lock can't be taken, as another window could write
    /// meanwhile, or the file is there but can't be read, as what the other windows wrote would
    /// be lost: nothing is written then.
    fn hold(&self) -> Result<Held> {
        let lock = lock(&self.path)?;
        let saved = read_saved(&self.path)?;
        Ok(Held { _lock: lock, saved })
    }

    /// Writes what `mine`, this window's settings, changed since it last read or wrote the file,
    /// over what the file holds: as `held` read it, or else as it holds it now. A write that fails
    /// leaves what was changed to be written with the next.
    fn write(&mut self, mine: &Settings, held: Option<Held>) -> Result<()> {
        let Held { _lock, saved } = match held {
            Some(held) => held,
            None => self.hold()?,
        };
        let written = merged(saved, &self.base, mine).context("unable to encode the settings")?;
        let text = serde_json::to_string_pretty(&Value::Object(written))
            .context("unable to encode the settings")?;
        write_settings(&self.path, &text)?;
        self.base = mine.clone();
        Ok(())
    }
}

/// The settings file, locked against the other windows while this is kept, with what it held.
struct Held {
    _lock: File,
    saved: Map<String, Value>,
}

impl Held {
    /// The highest id the file says a look was given, by any window: its `last_look_id`, or one
    /// of My looks' own.
    fn last_look_id(&self) -> u64 {
        let last = self.saved.get(LAST_LOOK_ID).and_then(Value::as_u64);
        let looks = self.saved.get(MY_LOOKS).and_then(Value::as_array);
        let highest = looks.and_then(|looks| looks.iter().filter_map(look_id).max());
        last.unwrap_or(0).max(highest.unwrap_or(0))
    }
}

/// Locks the settings file at `path` against the other windows, until the lock this gives goes:
/// a file of its own beside it, `settings.json.lock`, which stays. Makes their folder first.
fn lock(path: &Path) -> Result<File> {
    let beside = path.with_extension("json.lock");
    if let Some(folder) = beside.parent() {
        fs::create_dir_all(folder)
            .with_context(|| format!("unable to create {}", folder.display()))?;
    }
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&beside)
        .with_context(|| format!("unable to open {}", beside.display()))?;
    file.lock()
        .with_context(|| format!("unable to lock {}", beside.display()))?;
    Ok(file)
}

/// What the settings file at `path` holds, by key: nothing where it isn't there yet, or is
/// damaged, as it's replaced then. One that's there but can't be read, as one another program has
/// open, is an error: what it holds isn't known, so nothing may be written over it.
fn read_saved(path: &Path) -> Result<Map<String, Value>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        // Not UTF-8: damaged.
        Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok(Map::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("unable to read {}", path.display()));
        }
    };
    Ok(match serde_json::from_str(&text) {
        Ok(Value::Object(saved)) => saved,
        _ => Map::new(),
    })
}

/// Writes `text` to the settings file at `path` through a temporary file renamed into place, so
/// a failed write leaves the settings as they were.
fn write_settings(path: &Path, text: &str) -> Result<()> {
    let folder = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("settings path has no folder: {}", path.display()))?;
    fs::create_dir_all(folder).with_context(|| format!("unable to create {}", folder.display()))?;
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
    fs::rename(&temporary, path).with_context(|| format!("unable to replace {}", path.display()))
}

/// What the settings file is to hold once a window writes `mine`, its settings, having last read
/// or written them as `base`, while the file holds `saved`, as other windows may have written it
/// since: each setting the window changed takes its value, and every other keeps the file's,
/// settings this version doesn't know or can't read among them, or where the file has none, takes
/// the window's. My looks go by their ids, Move by Format's folders by format, what each tool fills
/// with and does to the selection by tool, and the id the last look was given is the larger. How
/// the viewer steps is one choice, though two settings: a window that changed either writes both,
/// so its choice isn't half another window's.
fn merged(
    mut saved: Map<String, Value>,
    base: &Settings,
    mine: &Settings,
) -> serde_json::Result<Map<String, Value>> {
    let (mut base, mut mine) = (keys_of(base)?, keys_of(mine)?);
    let looks = looks_merged(
        saved.remove(MY_LOOKS),
        base.remove(MY_LOOKS),
        mine.remove(MY_LOOKS),
    );
    let id = |value: Option<Value>| value.as_ref().and_then(Value::as_u64).unwrap_or(0);
    base.remove(LAST_LOOK_ID);
    let last_look_id = id(saved.remove(LAST_LOOK_ID)).max(id(mine.remove(LAST_LOOK_ID)));
    let moves = moves_merged(
        saved.remove(MOVE_BY_FORMAT),
        base.remove(MOVE_BY_FORMAT),
        mine.remove(MOVE_BY_FORMAT),
    );
    let by_tool = |key: &str, saved: &mut Map<String, Value>, base: &mut Map<String, Value>| {
        keys_merged(
            object(saved.remove(key)),
            &object(base.remove(key)),
            object(mine.get(key).cloned()),
        )
    };
    let fill_with = by_tool(FILL_WITH, &mut saved, &mut base);
    let selecting = by_tool(SELECTING, &mut saved, &mut base);
    mine.remove(FILL_WITH);
    mine.remove(SELECTING);
    if STEPPING.iter().any(|key| base.get(*key) != mine.get(*key)) {
        // Taken as changed, both are written.
        for key in STEPPING {
            base.remove(key);
        }
    }
    let mut written = keys_merged(saved, &base, mine);
    written.insert(MY_LOOKS.to_owned(), looks);
    written.insert(LAST_LOOK_ID.to_owned(), Value::from(last_look_id));
    written.insert(MOVE_BY_FORMAT.to_owned(), moves);
    written.insert(FILL_WITH.to_owned(), Value::Object(fill_with));
    written.insert(SELECTING.to_owned(), Value::Object(selecting));
    Ok(written)
}

/// The settings as the file keeps them, by key.
fn keys_of(settings: &Settings) -> serde_json::Result<Map<String, Value>> {
    Ok(object(Some(serde_json::to_value(settings)?)))
}

/// `value`'s keys, or none for anything but an object.
fn object(value: Option<Value>) -> Map<String, Value> {
    match value {
        Some(Value::Object(keys)) => keys,
        _ => Map::new(),
    }
}

/// `saved`, keys the file holds, with each of `mine` that a window changed from `base` taking
/// `mine`'s value, as does each the file lacks, and each the window took out going.
fn keys_merged(
    mut saved: Map<String, Value>,
    base: &Map<String, Value>,
    mine: Map<String, Value>,
) -> Map<String, Value> {
    for key in base.keys() {
        if !mine.contains_key(key) {
            saved.remove(key);
        }
    }
    for (key, value) in mine {
        if base.get(&key) != Some(&value) || !saved.contains_key(&key) {
            saved.insert(key, value);
        }
    }
    saved
}

/// My looks as the file holds them, `saved`, with what a window changed from `base` to `mine`,
/// look by look, by their ids: one it added or changed is as it has it, in its place, or after the
/// others where the file has none, as when another window deleted it; one it deleted goes. The
/// others stay as the file has them, those other windows saved among them.
fn looks_merged(saved: Option<Value>, base: Option<Value>, mine: Option<Value>) -> Value {
    let list = |looks: Option<Value>| match looks {
        Some(Value::Array(looks)) => looks,
        _ => Vec::new(),
    };
    let (mut looks, base, mine) = (list(saved), list(base), list(mine));
    let before: HashMap<u64, &Value> = base
        .iter()
        .filter_map(|look| Some((look_id(look)?, look)))
        .collect();
    let kept: HashSet<u64> = mine.iter().filter_map(look_id).collect();
    looks.retain(|look| {
        look_id(look).is_none_or(|id| !before.contains_key(&id) || kept.contains(&id))
    });
    for look in mine {
        let Some(id) = look_id(&look) else {
            continue;
        };
        if before.get(&id).is_some_and(|before| **before == look) {
            continue;
        }
        match looks.iter_mut().find(|saved| look_id(saved) == Some(id)) {
            Some(saved) => *saved = look,
            None => looks.push(look),
        }
    }
    Value::Array(looks)
}

/// The id of a look as the file keeps it.
fn look_id(look: &Value) -> Option<u64> {
    look.get(LOOK_ID)?.as_u64()
}

/// Move by Format's settings as the file holds them, `saved`, with what a window changed from
/// `base` to `mine`: each format's folder on its own, so a move of ARWs in one window and of HIFs
/// in another keeps both, and what's done with a file of the same name as a setting is.
fn moves_merged(saved: Option<Value>, base: Option<Value>, mine: Option<Value>) -> Value {
    let (mut saved, mut base, mut mine) = (object(saved), object(base), object(mine));
    let destinations = keys_merged(
        object(saved.remove(DESTINATIONS)),
        &object(base.remove(DESTINATIONS)),
        object(mine.remove(DESTINATIONS)),
    );
    let mut moves = keys_merged(saved, &base, mine);
    moves.insert(DESTINATIONS.to_owned(), Value::Object(destinations));
    Value::Object(moves)
}

/// The settings of the running app. Changing them through [`AppSettings::update`] saves them and
/// notifies observers of this global; [`AppSettings::update_unsaved`] leaves saving them to
/// [`AppSettings::save`]. Saving them writes what changed, over what other windows of the app
/// wrote meanwhile.
pub struct AppSettings {
    settings: Settings,
    /// The settings file, which other windows of the app may share; none in tests, which keep the
    /// settings in memory. Written through a shared borrow, as writing the settings isn't a
    /// change their observers hear of.
    file: Option<RefCell<SharedFile>>,
    /// Whether the settings have changed since they were last written.
    unsaved: Cell<bool>,
}

impl Global for AppSettings {}

impl AppSettings {
    /// Loads the settings from `file`. Without a file, as in tests, they're kept in memory only.
    pub fn init(file: Option<PathBuf>, cx: &mut App) {
        let settings = file.as_deref().map(Settings::load).unwrap_or_default();
        let file = file.map(|path| {
            RefCell::new(SharedFile {
                path,
                base: settings.clone(),
            })
        });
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

    /// Changes the settings as [`Self::update`] does, giving `change` the highest id the settings
    /// file says a look was given, by this window or another, for a look saved to take the next.
    /// The file stays locked from before the change until it's written, so no other window gives
    /// out that id meanwhile, and the change is kept only once it's written: kept unwritten,
    /// another window could give out the id too, and one of the two looks would replace the
    /// other. Says why it couldn't be written, the settings staying as they were.
    pub fn update_with_ids(cx: &mut App, change: impl FnOnce(&mut Settings, u64)) -> Result<()> {
        let this = cx.global::<Self>();
        let mut settings = this.settings.clone();
        let Some(file) = &this.file else {
            // In memory alone, as in tests, no other window gives out ids.
            change(&mut settings, 0);
            Self::set(cx, settings);
            return Ok(());
        };
        let held = file.borrow().hold()?;
        change(&mut settings, held.last_look_id());
        if settings == this.settings {
            return Ok(());
        }
        file.borrow_mut().write(&settings, Some(held))?;
        // Written, with any change that was waiting to be.
        let this = cx.global_mut::<Self>();
        this.settings = settings;
        this.unsaved.set(false);
        Ok(())
    }

    /// Writes the settings, if they've changed since they were last written: what changed, over
    /// what other windows of the app wrote meanwhile.
    pub fn save(cx: &App) {
        Self::write(cx, None);
    }

    /// Writes the settings as [`Self::save`] does. One that fails stays to be written, with the
    /// next change or as the app quits.
    fn write(cx: &App, held: Option<Held>) {
        let this = cx.global::<Self>();
        if !this.unsaved.replace(false) {
            return;
        }
        if let Some(file) = &this.file
            && let Err(error) = file.borrow_mut().write(&this.settings, held)
        {
            this.unsaved.set(true);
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
        Self::set(cx, settings)
    }

    /// Takes `settings` in place of these, to be written, notifying observers, and says whether
    /// that changed anything.
    fn set(cx: &mut App, settings: Settings) -> bool {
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
            step_by_shot: true,
            edit_panel_width: 420,
            looks_strip: false,
            save_jpeg_folder: "Edits".to_owned(),
            crop_aspect: Aspect::ThreeByTwo,
            fill_with: FillWith {
                lasso: FillEngine::BuiltIn,
                brush: FillEngine::Lama,
                wand: FillEngine::BuiltIn,
                heal: FillEngine::Lama,
            },
            selecting: Selecting {
                lasso: Making::Add,
                wand: Making::Subtract,
            },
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
        let mut shared = SharedFile {
            path: file.clone(),
            base: Settings::default(),
        };

        shared.write(&customized(), None).unwrap();

        assert_eq!(Settings::load(&file), customized());
        // The temporary file was renamed into place; the lock stays beside the settings.
        let mut names: Vec<String> = fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["settings.json", "settings.json.lock"]);
    }

    /// The settings file's keys, as `settings` have them.
    fn keys(settings: &Settings) -> Map<String, Value> {
        keys_of(settings).unwrap()
    }

    /// What a window that read the settings as `base` and has `mine` now writes over a file
    /// holding `saved`, read as the app reads the file.
    fn merge(saved: &Settings, base: &Settings, mine: &Settings) -> Settings {
        let written = merged(keys(saved), base, mine).unwrap();
        serde_json::from_value(Value::Object(written)).unwrap()
    }

    fn look(id: u64, name: &str) -> SavedLook {
        SavedLook {
            id,
            name: name.to_owned(),
            grades: Vec::new(),
        }
    }

    #[test]
    fn a_window_writes_only_what_it_changed() {
        let base = Settings::default();
        // Another window turned the theme dark and opened a folder since.
        let saved = Settings {
            theme: ThemeChoice::Dark,
            last_folder: Some(PathBuf::from(r"D:\Photos")),
            ..Settings::default()
        };
        // This one made the thumbnails larger.
        let mine = Settings {
            thumbnail_size: 224,
            ..Settings::default()
        };

        let merged = merge(&saved, &base, &mine);

        assert_eq!(merged.theme, ThemeChoice::Dark);
        assert_eq!(merged.last_folder, Some(PathBuf::from(r"D:\Photos")));
        assert_eq!(merged.thumbnail_size, 224);
    }

    #[test]
    fn how_the_viewer_steps_is_written_whole() {
        // Another window went side by side since.
        let saved = Settings {
            side_by_side: true,
            ..Settings::default()
        };
        // This one went to stepping by shot alone: side by side off, as it read it.
        let mine = Settings {
            step_by_shot: true,
            ..Settings::default()
        };

        let merged = merge(&saved, &Settings::default(), &mine);

        assert!(!merged.side_by_side, "the choice made last, whole");
        assert!(merged.step_by_shot);
        // A window that changed neither leaves the other's as it is.
        let theme = Settings {
            theme: ThemeChoice::Dark,
            ..Settings::default()
        };
        let merged = merge(&saved, &Settings::default(), &theme);
        assert!(merged.side_by_side);
        assert_eq!(merged.theme, ThemeChoice::Dark);
    }

    #[test]
    fn the_same_setting_changed_in_two_windows_takes_the_later_write() {
        let purple = Accent([0xc6, 0x78, 0xdd]);
        let green = Accent([0x98, 0xc3, 0x79]);
        let saved = Settings {
            accent: purple,
            ..Settings::default()
        };
        let mine = Settings {
            accent: green,
            ..Settings::default()
        };

        assert_eq!(merge(&saved, &Settings::default(), &mine).accent, green);
    }

    #[test]
    fn my_looks_go_by_their_ids() {
        // This window read four looks.
        let base = Settings {
            my_looks: vec![
                look(1, "Warm"),
                look(2, "Night"),
                look(3, "Dusk"),
                look(5, "Mono"),
            ],
            last_look_id: 5,
            ..Settings::default()
        };
        // Since, another renamed Night, deleted Dusk and saved Teal.
        let saved = Settings {
            my_looks: vec![
                look(1, "Warm"),
                look(2, "Night sky"),
                look(5, "Mono"),
                look(6, "Teal"),
            ],
            last_look_id: 6,
            ..Settings::default()
        };
        // This one renamed Warm and Dusk, deleted Mono and saved Fog.
        let mine = Settings {
            my_looks: vec![
                look(1, "Warm skin"),
                look(2, "Night"),
                look(3, "Dusk blue"),
                look(7, "Fog"),
            ],
            last_look_id: 7,
            ..Settings::default()
        };

        let merged = merge(&saved, &base, &mine);

        // Dusk, renamed here and deleted there, comes back after the others.
        assert_eq!(
            merged.my_looks,
            [
                look(1, "Warm skin"),
                look(2, "Night sky"),
                look(6, "Teal"),
                look(3, "Dusk blue"),
                look(7, "Fog"),
            ]
        );
        assert_eq!(merged.last_look_id, 7);
    }

    #[test]
    fn move_by_format_keeps_each_formats_folder() {
        let moved = |destinations: &[(&str, &str)], on_conflict| Settings {
            move_by_format: MoveSettings {
                destinations: destinations
                    .iter()
                    .map(|&(format, folder)| (format.to_owned(), folder.to_owned()))
                    .collect(),
                on_conflict,
            },
            ..Settings::default()
        };
        let base = moved(&[("heif", "HIF")], SavedConflict::Skip);
        // Another window moved ARWs, keeping both of a name.
        let saved = moved(&[("arw", "RAW"), ("heif", "HIF")], SavedConflict::KeepBoth);
        // This one moved HIFs elsewhere.
        let mine = moved(&[("heif", "HEIF")], SavedConflict::Skip);

        assert_eq!(
            merge(&saved, &base, &mine).move_by_format,
            moved(&[("arw", "RAW"), ("heif", "HEIF")], SavedConflict::KeepBoth).move_by_format
        );
    }

    #[test]
    fn keeps_what_this_version_cannot_read() {
        let mut saved = keys(&Settings::default());
        saved.insert("from_a_newer_version".to_owned(), Value::from(1));
        saved.insert("dark_theme".to_owned(), Value::from("solarized"));
        let mine = Settings {
            show_hidden: true,
            ..Settings::default()
        };

        let written = merged(saved, &Settings::default(), &mine).unwrap();

        assert_eq!(written["from_a_newer_version"], 1);
        assert_eq!(written["dark_theme"], "solarized");
        assert_eq!(written["show_hidden"], true);
    }

    #[test]
    fn writes_all_a_window_has_where_the_file_has_nothing() {
        let written = merged(Map::new(), &Settings::default(), &customized()).unwrap();

        assert_eq!(written, keys(&customized()));
    }

    #[test]
    fn the_keys_merged_by_rules_of_their_own_are_the_settings() {
        let saved = keys(&customized());

        for key in [MY_LOOKS, LAST_LOOK_ID, MOVE_BY_FORMAT, FILL_WITH] {
            assert!(saved.contains_key(key), "{key}");
        }
        assert!(saved[MOVE_BY_FORMAT].get(DESTINATIONS).is_some());
        assert_eq!(look_id(&saved[MY_LOOKS][0]), Some(1));
    }

    #[test]
    fn the_id_a_look_was_given_last_is_the_highest_the_file_names() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let shared = SharedFile {
            path: file.clone(),
            base: Settings::default(),
        };
        assert_eq!(shared.hold().unwrap().last_look_id(), 0);

        fs::write(
            &file,
            r#"{ "last_look_id": 2, "my_looks": [{ "id": 5, "name": "Teal", "grades": [] }] }"#,
        )
        .unwrap();
        assert_eq!(shared.hold().unwrap().last_look_id(), 5);
        fs::write(&file, r#"{ "last_look_id": 9 }"#).unwrap();
        assert_eq!(shared.hold().unwrap().last_look_id(), 9);
    }

    #[test]
    fn nothing_is_written_where_the_file_cant_be_locked_or_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let lock = dir.path().join("settings.json.lock");
        let mut shared = SharedFile {
            path: file.clone(),
            base: Settings::default(),
        };

        // No lock: another window could write meanwhile.
        fs::create_dir(&lock).unwrap();
        assert!(shared.write(&customized(), None).is_err());
        assert!(!file.exists());
        fs::remove_dir(&lock).unwrap();

        // A file that's there but can't be read: what the other windows wrote isn't known.
        fs::create_dir(&file).unwrap();
        assert!(read_saved(&file).is_err());
        assert!(shared.write(&customized(), None).is_err());
        fs::remove_dir(&file).unwrap();

        // One not there yet holds nothing, and so does a damaged one, which is replaced.
        assert_eq!(read_saved(&file).unwrap(), Map::new());
        fs::write(&file, [0xff, 0xfe, b'{']).unwrap();
        assert_eq!(read_saved(&file).unwrap(), Map::new());
        shared.write(&customized(), None).unwrap();
        assert_eq!(Settings::load(&file), customized());
    }

    #[gpui_kit::test]
    fn a_write_that_fails_is_tried_again(cx: &mut gpui_kit::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let lock = dir.path().join("settings.json.lock");
        fs::create_dir(&lock).unwrap();
        cx.update(|cx| {
            AppSettings::init(Some(file.clone()), cx);
            AppSettings::update(cx, |settings| settings.show_hidden = true);
            assert!(AppSettings::is_unsaved(cx), "kept to be written");
        });
        assert!(!file.exists());

        // As the app quits.
        fs::remove_dir(&lock).unwrap();
        cx.update(|cx| AppSettings::save(cx));
        assert!(Settings::load(&file).show_hidden);
    }

    #[test]
    fn a_setting_this_version_cant_read_keeps_its_default_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(
            &file,
            r#"{
                "theme": "dark",
                "show_hidden": true,
                "view": "filmstrip",
                "sort": { "by": "rating", "descending": true },
                "thumbnail_size": "large",
                "looks_strip": "folded",
                "crop_aspect": "65:24",
                "move_by_format": { "on_conflict": "ask" },
                "fill_with": { "lasso": "migan", "heal": "lama" },
                "selecting": { "lasso": "intersect", "wand": "add" },
                "tree_width": 320,
                "my_looks": [{ "id": 2, "name": "Teal", "grades": [] }]
            }"#,
        )
        .unwrap();

        let settings = Settings::load(&file);

        // Each takes the default the settings have, not its type's.
        assert_eq!(settings.view, ViewMode::Thumbnails);
        assert_eq!(settings.sort, Settings::default().sort);
        assert_eq!(settings.thumbnail_size, DEFAULT_THUMBNAIL_SIZE);
        assert!(settings.looks_strip);
        assert_eq!(settings.crop_aspect, Aspect::Free);
        assert_eq!(settings.move_by_format, MoveSettings::default());
        // A tool's fill too, alone.
        assert_eq!(settings.fill_with.lasso, FillEngine::Lama);
        assert_eq!(settings.fill_with.heal, FillEngine::Lama);
        assert_eq!(settings.fill_with.brush, FillEngine::Lama);
        // And a tool's way of selecting.
        assert_eq!(settings.selecting.lasso, Making::New);
        assert_eq!(settings.selecting.wand, Making::Add);
        // The others stay as the file has them.
        assert_eq!(settings.theme, ThemeChoice::Dark);
        assert!(settings.show_hidden);
        assert_eq!(settings.tree_width, 320);
        assert_eq!(settings.my_looks, [look(2, "Teal")]);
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
        assert!(!settings.step_by_shot, "photo by photo at first");
        assert_eq!(settings.edit_panel_width, DEFAULT_EDIT_PANEL_WIDTH);
        assert!(
            settings.looks_strip,
            "the looks show under the photo at first"
        );
        assert_eq!(settings.save_jpeg_folder, "", "beside the photo at first");
        assert_eq!(settings.crop_aspect, Aspect::Free, "any shape at first");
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
    fn stores_what_each_tool_fills_with_lama_but_for_heal_at_first() {
        let fill_with = FillWith::default();
        let tools = [Tool::Lasso, Tool::Brush, Tool::Wand, Tool::Heal].map(Some);
        assert_eq!(
            tools.map(|tool| fill_with.of(tool)),
            [
                FillEngine::Lama,
                FillEngine::Lama,
                FillEngine::Lama,
                FillEngine::BuiltIn
            ]
        );
        // Without a tool, as for a layer changed to a Remove, LaMa.
        assert_eq!(fill_with.of(None), FillEngine::Lama);
        assert_eq!(fill_with.of(Some(Tool::Crop)), FillEngine::Lama);
        let mut changed = fill_with;
        changed.set(Tool::Wand, FillEngine::BuiltIn);
        changed.set(Tool::Crop, FillEngine::BuiltIn);
        assert_eq!(changed.of(Some(Tool::Wand)), FillEngine::BuiltIn);
        assert_eq!(changed.of(Some(Tool::Lasso)), FillEngine::Lama);

        let text = serde_json::to_string(&customized()).unwrap();
        assert!(
            text.contains(
                r#""fill_with":{"lasso":"built_in","brush":"lama","wand":"built_in","heal":"lama"}"#
            ),
            "{text}"
        );
    }

    #[test]
    fn stores_what_the_lasso_and_the_wand_do_with_no_key_held_new_at_first() {
        let selecting = Selecting::default();
        let tools = [Tool::Lasso, Tool::Brush, Tool::Wand, Tool::Heal, Tool::Crop];
        assert_eq!(tools.map(|tool| selecting.of(tool)), [Making::New; 5]);
        let mut changed = selecting;
        changed.set(Tool::Wand, Making::Subtract);
        changed.set(Tool::Brush, Making::Subtract);
        assert_eq!(changed.of(Tool::Wand), Making::Subtract);
        assert_eq!(changed.of(Tool::Brush), Making::New);
        assert_eq!(changed.of(Tool::Lasso), Making::New);

        let text = serde_json::to_string(&customized()).unwrap();
        assert!(
            text.contains(r#""selecting":{"lasso":"add","wand":"subtract"}"#),
            "{text}"
        );
        // Another window made the Lasso add; this one, the Wand take away.
        let with = |change: fn(&mut Selecting)| {
            let mut settings = Settings::default();
            change(&mut settings.selecting);
            settings
        };
        let saved = with(|selecting| selecting.lasso = Making::Add);
        let mine = with(|selecting| selecting.wand = Making::Subtract);
        let merged = merge(&saved, &Settings::default(), &mine);
        assert_eq!(merged.selecting.lasso, Making::Add);
        assert_eq!(merged.selecting.wand, Making::Subtract);
    }

    #[test]
    fn what_each_tool_fills_with_goes_by_tool() {
        let fill_with = |change: fn(&mut FillWith)| {
            let mut settings = Settings::default();
            change(&mut settings.fill_with);
            settings
        };
        // Another window made the Lasso fill with the fill built in; this one, Heal with LaMa.
        let saved = fill_with(|fill_with| fill_with.lasso = FillEngine::BuiltIn);
        let mine = fill_with(|fill_with| fill_with.heal = FillEngine::Lama);

        let merged = merge(&saved, &Settings::default(), &mine);

        assert_eq!(merged.fill_with.lasso, FillEngine::BuiltIn);
        assert_eq!(merged.fill_with.heal, FillEngine::Lama);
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
        for (choice, key, _) in FillWith::OPTIONS {
            assert_eq!(stored(choice), key);
        }
    }
}
