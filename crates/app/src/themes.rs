//! The app's own themes, besides GPUI Kit's light and dark ones: One Dark Pro, for while the app
//! is dark, in GPUI Kit's theme format, in the accent picked. And the title bar a theme gives the
//! window, which Windows draws.

use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeRegistry, ThemeSet};
use gpui_kit::{App, Global, Hsla, Rgba, SharedString};
use imangoe_core::title_bar::{Rgb, TitleBar};

use crate::settings::{Accent, DarkTheme};

/// One Dark Pro, VS Code's take on Atom's One Dark, as GPUI Kit's theme format has it: its colors
/// alone. GPUI Kit keeps a theme's corner radius and fonts until another theme sets them, so a
/// theme that set them would leave them behind once another is picked. Its accent is
/// [`Accent::BLUE`], which [`with_accent`] replaces.
const ONE_DARK_PRO: &str = include_str!("themes/one-dark-pro.json");

/// One Dark Pro as read at start, if it could be. The app keeps it rather than GPUI Kit's
/// `ThemeRegistry`: whenever the registry changes, it puts its own theme of the same name in place
/// of the dark one, which would drop the accent.
struct OneDarkPro(Option<Rc<ThemeConfig>>);

impl Global for OneDarkPro {}

/// Reads the app's themes. Call once at start-up, before the settings are applied.
pub fn init(cx: &mut App) {
    let theme = match serde_json::from_str::<ThemeSet>(ONE_DARK_PRO) {
        Ok(set) => set.themes.into_iter().next().map(Rc::new),
        Err(error) => {
            eprintln!("warning: unable to read the One Dark Pro theme: {error:#}");
            None
        }
    };
    cx.set_global(OneDarkPro(theme));
}

/// The theme for while the app is dark: One Dark Pro in `accent`, or GPUI Kit's own for Black,
/// and if One Dark Pro couldn't be read.
pub fn dark(choice: DarkTheme, accent: Accent, cx: &App) -> Rc<ThemeConfig> {
    let one_dark_pro = cx
        .try_global::<OneDarkPro>()
        .and_then(|theme| theme.0.as_deref());
    match (choice, one_dark_pro) {
        (DarkTheme::OneDarkPro, Some(theme)) => Rc::new(with_accent(theme, accent)),
        _ => ThemeRegistry::global(cx).default_dark_theme().clone(),
    }
}

/// An accent Settings offers by name.
pub struct Preset {
    pub name: &'static str,
    pub accent: Accent,
    /// Whether the color picker's row of quick colors has it too, which holds 11 at most: One
    /// Dark's own, and the user's pick of each family of the others.
    pub in_picker: bool,
}

/// The accents Settings offers, in its order: from One Dark Pro's blue around the color wheel,
/// One Dark's own colors and others the user picked, each family's first the one the color
/// picker has.
pub const ACCENTS: [Preset; 16] = [
    preset("Blue", 0x4d78cc, true),
    preset("Lavender", 0xbd93f9, true),
    preset("Violet", 0xa78bfa, false),
    preset("Muted violet", 0x9d7cd8, false),
    preset("Purple", 0xc678dd, true),
    preset("Rose", 0xf4a7c3, true),
    preset("Blossom", 0xffc4dc, false),
    preset("Lilac pink", 0xf5c2e7, false),
    preset("Red", 0xe06c75, true),
    preset("Dark salmon", 0xe9967a, true),
    preset("Salmon", 0xfa8072, false),
    preset("Soft salmon", 0xf6a192, false),
    preset("Orange", 0xd19a66, true),
    preset("Yellow", 0xe5c07b, true),
    preset("Green", 0x98c379, true),
    preset("Cyan", 0x56b6c2, true),
];

const fn preset(name: &'static str, rgb: u32, in_picker: bool) -> Preset {
    let [_, red, green, blue] = rgb.to_be_bytes();
    Preset {
        name,
        accent: Accent([red, green, blue]),
        in_picker,
    }
}

/// The text on a button in an accent: One Dark Pro's light, or its background, whichever reads
/// better on it.
const LIGHT_TEXT: Accent = Accent([0xf8, 0xfa, 0xfd]);
const DARK_TEXT: Accent = Accent([0x28, 0x2c, 0x34]);

/// `theme` in `accent`: the twelve colors an accent gives set from it. What's primary, as buttons,
/// sliders, checkboxes, switches and progress bars, and its text; the focus ring and the text
/// cursor; what's selected, tinted, with its border; the drop target, tinted, and text selected,
/// tinted too. The tints of what's selected are as strong as GPUI Kit lets them be, 20%; the drop
/// target's 25% and text selected's 30%.
pub fn with_accent(theme: &ThemeConfig, accent: Accent) -> ThemeConfig {
    let mut theme = theme.clone();
    let solid = || Some(SharedString::from(accent.hex()));
    let tint = |alpha: u8| Some(SharedString::from(format!("{}{alpha:02x}", accent.hex())));
    let text = || Some(SharedString::from(text_on(accent).hex()));
    let colors = &mut theme.colors;
    colors.primary = solid();
    colors.primary_foreground = text();
    colors.ring = solid();
    colors.caret = solid();
    colors.sidebar_primary = solid();
    colors.sidebar_primary_foreground = text();
    colors.list_active = tint(0x33);
    colors.list_active_border = solid();
    colors.table_active = tint(0x33);
    colors.table_active_border = solid();
    colors.drop_target = tint(0x40);
    colors.selection = tint(0x4d);
    theme
}

/// The text for a button in `accent`: One Dark Pro's light or dark, whichever stands out more
/// from it, by WCAG's contrast ratio.
pub fn text_on(accent: Accent) -> Accent {
    if contrast(accent, LIGHT_TEXT) >= contrast(accent, DARK_TEXT) {
        LIGHT_TEXT
    } else {
        DARK_TEXT
    }
}

/// How far apart two colors' lightness is, as WCAG's contrast ratio: 1 to 21.
fn contrast(one: Accent, other: Accent) -> f32 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// A color's relative luminance, as WCAG has it.
fn luminance(color: Accent) -> f32 {
    let linear = |level: u8| {
        let value = f32::from(level) / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let [red, green, blue] = color.0;
    0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
}

/// The accent a color picked is, as if it were opaque.
pub fn accent_of(color: Hsla) -> Accent {
    let Rgb { red, green, blue } = rgb(color);
    Accent([red, green, blue])
}

/// An accent as GPUI draws it.
pub fn hsla_of(accent: Accent) -> Hsla {
    let [red, green, blue] = accent.0.map(|level| f32::from(level) / 255.);
    Rgba {
        r: red,
        g: green,
        b: blue,
        a: 1.,
    }
    .into()
}

/// The title bar `theme` gives the window: the theme's title bar color, its text's and its
/// window border's, and the buttons for a dark bar while it's dark.
pub fn title_bar(theme: &Theme) -> TitleBar {
    TitleBar {
        dark: theme.is_dark(),
        background: rgb(theme.title_bar),
        text: rgb(theme.foreground),
        border: rgb(theme.window_border),
    }
}

/// A theme's color as levels of red, green and blue, as if it were opaque.
pub fn rgb(color: Hsla) -> Rgb {
    let color = Rgba::from(color);
    let level = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    Rgb {
        red: level(color.r),
        green: level(color.g),
        blue: level(color.b),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui_kit::component::{ThemeMode, try_parse_color};
    use serde_json::{Map, Value};

    use super::*;

    fn one_dark_pro() -> ThemeSet {
        serde_json::from_str(ONE_DARK_PRO).expect("One Dark Pro is a theme file")
    }

    /// One Dark Pro's theme, as the app reads it.
    fn theme() -> ThemeConfig {
        one_dark_pro().themes.remove(0)
    }

    /// A theme's colors by GPUI Kit's keys, as GPUI Kit reads them.
    fn colors(theme: &ThemeConfig) -> Map<String, Value> {
        let Value::Object(colors) = serde_json::to_value(&theme.colors).unwrap() else {
            panic!("a theme's colors are an object");
        };
        colors
    }

    /// The colors an accent sets, by GPUI Kit's keys.
    const ACCENT_KEYS: [&str; 12] = [
        "primary.background",
        "primary.foreground",
        "ring",
        "caret",
        "sidebar.primary.background",
        "sidebar.primary.foreground",
        "list.active.background",
        "list.active.border",
        "table.active.background",
        "table.active.border",
        "drop_target.background",
        "selection.background",
    ];

    /// The accents Settings offers, and others as far apart as accents go: white, near black, and
    /// a color picked translucent.
    fn accents() -> Vec<Accent> {
        let translucent = Hsla {
            a: 0.4,
            ..hsla_of(Accent([0x12, 0x80, 0x56]))
        };
        let others = [Accent([0xff; 3]), Accent([0x10; 3]), accent_of(translucent)];
        ACCENTS
            .iter()
            .map(|preset| preset.accent)
            .chain(others)
            .collect()
    }

    #[test]
    fn one_dark_pro_is_a_dark_theme_of_colors_alone() {
        let set = one_dark_pro();
        let [theme] = set.themes.as_slice() else {
            panic!("One Dark Pro is one theme, not {}", set.themes.len());
        };
        assert_eq!(theme.name.as_ref(), "One Dark Pro");
        assert_eq!(theme.mode, ThemeMode::Dark);
        assert_eq!(
            (
                theme.radius,
                theme.radius_lg,
                theme.window_radius,
                theme.shadow
            ),
            (None, None, None, None)
        );
        assert_eq!(
            (&theme.font_family, theme.font_size),
            (&None, None),
            "fonts"
        );
        assert_eq!(
            (&theme.mono_font_family, theme.mono_font_size),
            (&None, None),
            "monospace fonts"
        );
    }

    /// GPUI Kit ignores a key it doesn't know, and a color it can't read takes Default Dark's:
    /// either would leave a part of the window in another theme's colors without a word.
    #[test]
    fn gpui_kit_reads_every_color_one_dark_pro_has() {
        let file: Value = serde_json::from_str(ONE_DARK_PRO).unwrap();
        let theme = &file["themes"][0];
        let read = serde_json::to_value(&one_dark_pro().themes[0]).unwrap();
        for key in theme.as_object().unwrap().keys() {
            assert!(read.get(key).is_some(), "GPUI Kit doesn't read {key}");
        }
        let colors = theme["colors"].as_object().unwrap();
        assert!(colors.len() > 50, "only {} colors", colors.len());
        for (key, value) in colors {
            assert_eq!(
                read["colors"].get(key),
                Some(value),
                "GPUI Kit doesn't read {key}"
            );
            let color = value.as_str().unwrap();
            assert!(
                try_parse_color(color).is_ok(),
                "{key}: {color} isn't a color"
            );
        }
    }

    #[test]
    fn colors_come_back_as_their_levels() {
        let level = |hex: &str| rgb(try_parse_color(hex).unwrap());
        assert_eq!(
            level("#282c34"),
            Rgb {
                red: 0x28,
                green: 0x2c,
                blue: 0x34
            }
        );
        assert_eq!(
            level("#abb2bf"),
            Rgb {
                red: 0xab,
                green: 0xb2,
                blue: 0xbf
            }
        );
        assert_eq!(
            level("#ffffff"),
            Rgb {
                red: 0xff,
                green: 0xff,
                blue: 0xff
            }
        );
    }

    #[test]
    fn an_accent_sets_its_own_colors_and_no_others() {
        let theme = theme();
        let before = colors(&theme);
        for accent in accents() {
            let after = colors(&with_accent(&theme, accent));
            let changed: Vec<&str> = before
                .iter()
                .filter(|(key, value)| after.get(*key) != Some(*value))
                .map(|(key, _)| key.as_str())
                .collect();
            let (hex, text) = (accent.hex(), text_on(accent).hex());
            assert!(
                changed.iter().all(|key| ACCENT_KEYS.contains(key)),
                "{hex} changed {changed:?}"
            );
            let solid = [
                "primary.background",
                "ring",
                "caret",
                "sidebar.primary.background",
                "list.active.border",
                "table.active.border",
            ];
            let expected = solid.map(|key| (key, hex.clone())).into_iter().chain([
                ("primary.foreground", text.clone()),
                ("sidebar.primary.foreground", text),
                ("list.active.background", format!("{hex}33")),
                ("table.active.background", format!("{hex}33")),
                ("drop_target.background", format!("{hex}40")),
                ("selection.background", format!("{hex}4d")),
            ]);
            for (key, value) in expected {
                assert_eq!(after[key], Value::from(value), "{key} in {hex}");
            }
        }
    }

    #[test]
    fn blue_gives_one_dark_pro_as_its_file_has_it() {
        let theme = theme();
        assert_eq!(colors(&with_accent(&theme, Accent::BLUE)), colors(&theme));
        assert_eq!(ACCENTS[0].accent, Accent::BLUE);
        assert_eq!(Accent::default(), Accent::BLUE);
    }

    #[test]
    fn a_button_takes_the_text_that_stands_out_more_from_its_accent() {
        assert!((contrast(Accent([0xff; 3]), Accent([0; 3])) - 21.).abs() < 0.01);
        for accent in accents() {
            let (text, other) = match text_on(accent) {
                LIGHT_TEXT => (LIGHT_TEXT, DARK_TEXT),
                _ => (DARK_TEXT, LIGHT_TEXT),
            };
            assert!(
                contrast(accent, text) >= contrast(accent, other),
                "{}",
                accent.hex()
            );
        }
        // One Dark Pro's blue takes the light, as its file has it. The others are lighter.
        for preset in &ACCENTS {
            let expected = if preset.accent == Accent::BLUE {
                LIGHT_TEXT
            } else {
                DARK_TEXT
            };
            assert_eq!(text_on(preset.accent), expected, "{}", preset.name);
        }
    }

    #[test]
    fn the_presets_are_each_a_color_of_its_own() {
        let names: HashSet<&str> = ACCENTS.iter().map(|preset| preset.name).collect();
        let accents: HashSet<Accent> = ACCENTS.iter().map(|preset| preset.accent).collect();
        assert_eq!((names.len(), accents.len()), (16, 16));
        // The color picker's row of quick colors doesn't wrap, and holds 11.
        let in_picker = ACCENTS.iter().filter(|preset| preset.in_picker).count();
        assert_eq!(in_picker, 10);
    }

    #[test]
    fn an_accent_comes_back_from_gpui_as_it_went_opaque() {
        for preset in &ACCENTS {
            assert_eq!(accent_of(hsla_of(preset.accent)), preset.accent);
        }
        let translucent = Hsla {
            a: 0.25,
            ..hsla_of(Accent::BLUE)
        };
        assert_eq!(accent_of(translucent), Accent::BLUE);
    }
}
