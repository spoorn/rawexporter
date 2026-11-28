//! The user's settings: the theme, whether hidden files show, and the folder to start in. They
//! live in `%APPDATA%\imangoe\settings.json` and are saved whenever they change.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Window};
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub show_hidden: bool,
    pub start_in: StartFolder,
    /// The folder open most recently, for [`StartFolder::LastFolder`]. Kept whatever the setting,
    /// so switching to it works right away.
    pub last_folder: Option<PathBuf>,
}

impl Settings {
    /// Reads the settings at `path`. A missing file gives the defaults, and so does one that
    /// can't be read or parsed, so a damaged file never stops the app from starting. Missing
    /// fields get their defaults and unknown ones are ignored.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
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
        }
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
