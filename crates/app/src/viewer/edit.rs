//! Edit mode's model: the look picked, built in or one of My looks, and its Amount, and the
//! panel's own settings, from Light and Color to the color mixer, the palette, color grading, the
//! gradient map, curves, the vignette and grain; how the photo is turned, mirrored and cropped;
//! its retouches; the edit's own history, which Undo and Redo go through while editing, whether
//! the edit has been saved, the tool open over the photo, and whether the original shows in its
//! place, or a look tried before it's picked. It has no UI code: the panel shows it, and the
//! viewer grades the photo as it says.
//!
//! A slider or a curve dragged changes the edit at once, so the photo follows, and the edit's
//! history takes a step once it's let go ([`EditState::commit`]). Picking a look, Previous, Reset,
//! a section's reset, and adding or removing a color of the palette or the gradient map are steps
//! of their own, and so is a turn or a mirror outside the crop tool. What's done in the crop tool
//! is one step once it's applied, and goes once it's cancelled. Each section of the panel says
//! whether it changes the photo, and what it changes, for its header
//! ([`Adjustments::section_summary`]).
//!
//! Retouches, a Remove, a Blur or a Pixelate of part of the photo, stay with the photo, as its
//! geometry does: Previous and a look saved carry neither, and trying or picking a look keeps
//! them. Adding or deleting one is a step of its own, as `Undo Remove` or `Undo Delete Blur`, and
//! so is filling a Remove again; a retouch's slider is a step once it's let go.

use std::path::PathBuf;
use std::sync::Arc;

use imangoe_core::geometry::{Crop, Geometry};
use imangoe_core::grade::{Band, Edit, Grade, Grain, Pipeline, Stop, Tint, Vignette, looks};
use imangoe_core::retouch::{Area, FillEngine, Kind, Op, Retouch, Shape};

/// The most colors a palette has.
pub const PALETTE_COLORS: usize = 3;
/// The fewest and the most colors a gradient map has.
pub const MIN_GRADIENT_COLORS: usize = 2;
pub const MAX_GRADIENT_COLORS: usize = 4;
/// The colors a gradient map starts with, from dark to light: deep blue to cream.
pub const GRADIENT_START: [[u8; 3]; 2] = [[0x1b, 0x1b, 0x3a], [0xff, 0xe8, 0xc8]];
/// The hues a palette's colors start at, in turn, each far from those before: orange, then
/// blue, green, magenta, yellow and purple, skipping one near a color the palette has.
const PALETTE_HUES: [f32; 6] = [30.0, 210.0, 120.0, 300.0, 60.0, 270.0];
/// How strongly a palette's first color pulls, so it shows as it's added.
const FIRST_PULL: f32 = 50.0;

/// What a slider of a color mixer band moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixSetting {
    Hue,
    Saturation,
    Luminance,
}

impl MixSetting {
    pub const ALL: [Self; 3] = [Self::Hue, Self::Saturation, Self::Luminance];
}

/// A range of tones color grading tints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToneRange {
    Shadows,
    Midtones,
    Highlights,
}

impl ToneRange {
    pub const ALL: [Self; 3] = [Self::Shadows, Self::Midtones, Self::Highlights];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shadows => "Shadows",
            Self::Midtones => "Midtones",
            Self::Highlights => "Highlights",
        }
    }
}

/// What a slider of a color grading tint moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TintSetting {
    Hue,
    Strength,
}

/// A channel of the Curves section: the three together, or one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Rgb,
    Red,
    Green,
    Blue,
}

impl Channel {
    pub const ALL: [Self; 4] = [Self::Rgb, Self::Red, Self::Green, Self::Blue];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB",
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
        }
    }
}

/// A section of the edit panel, under the look, in the panel's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelSection {
    Light,
    Color,
    ColorMixer,
    Palette,
    ColorGrading,
    GradientMap,
    Curves,
    Effects,
}

impl PanelSection {
    pub const ALL: [Self; 8] = [
        Self::Light,
        Self::Color,
        Self::ColorMixer,
        Self::Palette,
        Self::ColorGrading,
        Self::GradientMap,
        Self::Curves,
        Self::Effects,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Color => "Color",
            Self::ColorMixer => "Color mixer",
            Self::Palette => "Palette",
            Self::ColorGrading => "Color grading",
            Self::GradientMap => "Gradient map",
            Self::Curves => "Curves",
            Self::Effects => "Effects",
        }
    }

    /// Its title as a menu item or a tooltip names it, in title case as the Edit menu's items
    /// are: `Reset Color Mixer`.
    pub fn menu_title(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Color => "Color",
            Self::ColorMixer => "Color Mixer",
            Self::Palette => "Palette",
            Self::ColorGrading => "Color Grading",
            Self::GradientMap => "Gradient Map",
            Self::Curves => "Curves",
            Self::Effects => "Effects",
        }
    }

    /// Its place in [`PanelSection::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// Puts its settings in `grade` back where they start.
    fn reset(self, grade: &mut Grade) {
        let start = Grade::default();
        match self {
            Self::Light => {
                grade.exposure = start.exposure;
                grade.contrast = start.contrast;
                grade.highlights = start.highlights;
                grade.shadows = start.shadows;
                grade.fade = start.fade;
            }
            Self::Color => {
                grade.temperature = start.temperature;
                grade.tint = start.tint;
                grade.vibrance = start.vibrance;
                grade.saturation = start.saturation;
            }
            Self::ColorMixer => grade.mixer = start.mixer,
            Self::Palette => grade.palette = start.palette,
            Self::ColorGrading => grade.grading = start.grading,
            Self::GradientMap => grade.gradient = start.gradient,
            Self::Curves => grade.curves = start.curves,
            Self::Effects => {
                grade.vignette = start.vignette;
                grade.grain = start.grain;
            }
        }
    }

    /// The Edit menu's Undo and Redo once its reset is a step: `Undo Reset Light`.
    fn reset_labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Light => ("Undo Reset Light", "Redo Reset Light"),
            Self::Color => ("Undo Reset Color", "Redo Reset Color"),
            Self::ColorMixer => ("Undo Reset Color Mixer", "Redo Reset Color Mixer"),
            Self::Palette => ("Undo Reset Palette", "Redo Reset Palette"),
            Self::ColorGrading => ("Undo Reset Color Grading", "Redo Reset Color Grading"),
            Self::GradientMap => ("Undo Reset Gradient Map", "Redo Reset Gradient Map"),
            Self::Curves => ("Undo Reset Curves", "Redo Reset Curves"),
            Self::Effects => ("Undo Reset Effects", "Redo Reset Effects"),
        }
    }
}

/// A color a section's summary shows before its words: a band of the color mixer, a hue on the
/// color wheel, or the gradient map's colors as a strip.
#[derive(Debug, Clone, PartialEq)]
pub enum Swatch {
    Band(Band),
    Hue(f32),
    Gradient(Vec<[u8; 3]>),
}

/// A part of a closed section's summary: swatches, then words, as `● Shadows 25`. A header
/// puts ` · ` between parts.
#[derive(Debug, Clone, PartialEq)]
pub struct SummaryPart {
    pub swatches: Vec<Swatch>,
    pub text: String,
}

impl SummaryPart {
    fn words(text: impl Into<String>) -> Self {
        Self {
            swatches: Vec::new(),
            text: text.into(),
        }
    }

    fn with(swatches: Vec<Swatch>, text: impl Into<String>) -> Self {
        Self {
            swatches,
            text: text.into(),
        }
    }
}

/// The words of a summary alone, its parts joined by ` · `, as the header says them to assistive
/// technology: `Exposure +0.40 · Contrast +12`.
pub fn summary_text(parts: &[SummaryPart]) -> String {
    let texts: Vec<&str> = parts
        .iter()
        .map(|part| part.text.as_str())
        .filter(|text| !text.is_empty())
        .collect();
    texts.join(" · ")
}

/// A section of the panel whose settings make one step of the history together, as the Edit
/// menu names it: a slider of the color mixer is `Undo Color Mixer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    ColorMixer,
    Palette,
    ColorGrading,
    GradientMap,
    Curves,
    Vignette,
    Grain,
}

impl Section {
    fn undo_label(self) -> &'static str {
        match self {
            Self::ColorMixer => "Undo Color Mixer",
            Self::Palette => "Undo Palette",
            Self::ColorGrading => "Undo Color Grading",
            Self::GradientMap => "Undo Gradient Map",
            Self::Curves => "Undo Curves",
            Self::Vignette => "Undo Vignette",
            Self::Grain => "Undo Grain",
        }
    }

    fn redo_label(self) -> &'static str {
        match self {
            Self::ColorMixer => "Redo Color Mixer",
            Self::Palette => "Redo Palette",
            Self::ColorGrading => "Redo Color Grading",
            Self::GradientMap => "Redo Gradient Map",
            Self::Curves => "Redo Curves",
            Self::Vignette => "Redo Vignette",
            Self::Grain => "Redo Grain",
        }
    }
}

/// A slider of the edit panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// How strong the look is.
    Amount,
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Fade,
    /// Blue to orange.
    Temperature,
    /// Green to magenta.
    Tint,
    Vibrance,
    Saturation,
    /// A band of the color mixer: its hue, saturation or luminance.
    Mix(Band, MixSetting),
    /// The hue of the palette's color at this place, 0 to 360.
    PaletteHue(usize),
    /// How hard the palette pulls each color toward the nearest of its own.
    PalettePull,
    /// How much it mutes the colors far from all of its own.
    PaletteMute,
    /// A tone range's tint of color grading: its hue, 0 to 360, or its strength.
    Grading(ToneRange, TintSetting),
    /// Moves color grading's split between shadows and highlights.
    Balance,
    /// How much the photo takes the gradient map's colors.
    GradientAmount,
    /// How much darker the corners are, or lighter.
    VignetteAmount,
    /// How far in from the corners the vignette reaches.
    VignetteSize,
    /// How gently the vignette comes in.
    VignetteFeather,
    GrainAmount,
    /// How large the grains are.
    GrainSize,
}

impl Control {
    /// The Light section's sliders, in order.
    pub const LIGHT: [Self; 5] = [
        Self::Exposure,
        Self::Contrast,
        Self::Highlights,
        Self::Shadows,
        Self::Fade,
    ];
    /// The Color section's sliders, in order.
    pub const COLOR: [Self; 4] = [
        Self::Temperature,
        Self::Tint,
        Self::Vibrance,
        Self::Saturation,
    ];
    /// The Effects section's sliders of the vignette, then of the grain, in order.
    pub const VIGNETTE: [Self; 3] = [
        Self::VignetteAmount,
        Self::VignetteSize,
        Self::VignetteFeather,
    ];
    pub const GRAIN: [Self; 2] = [Self::GrainAmount, Self::GrainSize];

    /// Every slider, in the panel's order, each at its place: see [`Control::index`].
    pub fn all() -> Vec<Self> {
        let mut all = vec![Self::Amount];
        all.extend(Self::LIGHT);
        all.extend(Self::COLOR);
        for band in Band::ALL {
            all.extend(MixSetting::ALL.map(|setting| Self::Mix(band, setting)));
        }
        all.extend((0..PALETTE_COLORS).map(Self::PaletteHue));
        all.extend([Self::PalettePull, Self::PaletteMute]);
        for range in ToneRange::ALL {
            all.extend(
                [TintSetting::Hue, TintSetting::Strength].map(|it| Self::Grading(range, it)),
            );
        }
        all.extend([Self::Balance, Self::GradientAmount]);
        all.extend(Self::VIGNETTE);
        all.extend(Self::GRAIN);
        all
    }

    /// Its place among [`Control::all`], to tell its slider by.
    pub fn index(self) -> usize {
        match self {
            Self::Amount => 0,
            Self::Exposure => 1,
            Self::Contrast => 2,
            Self::Highlights => 3,
            Self::Shadows => 4,
            Self::Fade => 5,
            Self::Temperature => 6,
            Self::Tint => 7,
            Self::Vibrance => 8,
            Self::Saturation => 9,
            Self::Mix(band, setting) => 10 + band as usize * 3 + setting as usize,
            Self::PaletteHue(at) => 34 + at.min(PALETTE_COLORS - 1),
            Self::PalettePull => 37,
            Self::PaletteMute => 38,
            Self::Grading(range, setting) => 39 + range as usize * 2 + setting as usize,
            Self::Balance => 45,
            Self::GradientAmount => 46,
            Self::VignetteAmount => 47,
            Self::VignetteSize => 48,
            Self::VignetteFeather => 49,
            Self::GrainAmount => 50,
            Self::GrainSize => 51,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Amount | Self::GradientAmount | Self::VignetteAmount | Self::GrainAmount => {
                "Amount"
            }
            Self::VignetteSize | Self::GrainSize => "Size",
            Self::VignetteFeather => "Feather",
            Self::Exposure => "Exposure",
            Self::Contrast => "Contrast",
            Self::Highlights => "Highlights",
            Self::Shadows => "Shadows",
            Self::Fade => "Fade",
            Self::Temperature => "Temperature",
            Self::Tint => "Tint",
            Self::Vibrance => "Vibrance",
            Self::Saturation | Self::Mix(_, MixSetting::Saturation) => "Saturation",
            Self::Mix(_, MixSetting::Hue) | Self::Grading(_, TintSetting::Hue) => "Hue",
            Self::Mix(_, MixSetting::Luminance) => "Luminance",
            Self::PaletteHue(0) => "Color 1",
            Self::PaletteHue(1) => "Color 2",
            Self::PaletteHue(_) => "Color 3",
            Self::PalettePull => "Pull",
            Self::PaletteMute => "Mute",
            Self::Grading(_, TintSetting::Strength) => "Strength",
            Self::Balance => "Balance",
        }
    }

    /// The lowest and highest it goes.
    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Amount => (0.0, 150.0),
            Self::Exposure => (-3.0, 3.0),
            Self::PaletteHue(_) | Self::Grading(_, TintSetting::Hue) => (0.0, 360.0),
            Self::Fade
            | Self::PalettePull
            | Self::PaletteMute
            | Self::Grading(_, TintSetting::Strength)
            | Self::GradientAmount
            | Self::VignetteSize
            | Self::VignetteFeather
            | Self::GrainAmount
            | Self::GrainSize => (0.0, 100.0),
            _ => (-100.0, 100.0),
        }
    }

    /// How far a step of the slider goes.
    pub fn step(self) -> f32 {
        match self {
            Self::Exposure => 0.05,
            _ => 1.0,
        }
    }

    /// Where it starts, and goes back to when it's reset: where it changes nothing, or for
    /// Amount, the look as it's made, and for the vignette's and the grain's shape, the shape
    /// the built-in looks have.
    pub fn default_value(self) -> f32 {
        match self {
            Self::Amount => 100.0,
            Self::VignetteSize => Vignette::default().size,
            Self::VignetteFeather => Vignette::default().feather,
            Self::GrainSize => Grain::default().size,
            _ => 0.0,
        }
    }

    /// Whether a hue on a color wheel, which has no value where it changes nothing: a
    /// double-click leaves it as it is.
    pub fn is_hue(self) -> bool {
        matches!(
            self,
            Self::PaletteHue(_) | Self::Grading(_, TintSetting::Hue)
        )
    }

    /// The section it's of, whose settings make one step of the history together; `None` for
    /// Amount and the Light and Color sliders, each a step of its own.
    pub fn section(self) -> Option<Section> {
        match self {
            Self::Mix(..) => Some(Section::ColorMixer),
            Self::PaletteHue(_) | Self::PalettePull | Self::PaletteMute => Some(Section::Palette),
            Self::Grading(..) | Self::Balance => Some(Section::ColorGrading),
            Self::GradientAmount => Some(Section::GradientMap),
            Self::VignetteAmount | Self::VignetteSize | Self::VignetteFeather => {
                Some(Section::Vignette)
            }
            Self::GrainAmount | Self::GrainSize => Some(Section::Grain),
            _ => None,
        }
    }

    /// Its value as the panel shows it: `100%` for Amount, `+0.40` for Exposure, `210°` for a
    /// hue, `50` for a slider from 0, and `−15` for the others, with a minus sign rather than a
    /// hyphen.
    pub fn format(self, value: f32) -> String {
        let text = match self {
            Self::Amount => return format!("{value:.0}%"),
            _ if self.is_hue() => return format!("{value:.0}°"),
            _ if self.range().0 >= 0.0 => return format!("{value:.0}"),
            Self::Exposure => format!("{:.2}", value.abs()),
            _ => format!("{:.0}", value.abs()),
        };
        // A value that shows as zero has no sign.
        if text.bytes().all(|byte| byte == b'0' || byte == b'.') {
            text
        } else if value < 0.0 {
            format!("−{text}")
        } else {
            format!("+{text}")
        }
    }

    /// Its Edit menu items, as `Undo Exposure`, for one outside a section.
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Amount => ("Undo Amount", "Redo Amount"),
            Self::Exposure => ("Undo Exposure", "Redo Exposure"),
            Self::Contrast => ("Undo Contrast", "Redo Contrast"),
            Self::Highlights => ("Undo Highlights", "Redo Highlights"),
            Self::Shadows => ("Undo Shadows", "Redo Shadows"),
            Self::Fade => ("Undo Fade", "Redo Fade"),
            Self::Temperature => ("Undo Temperature", "Redo Temperature"),
            Self::Tint => ("Undo Tint", "Redo Tint"),
            Self::Vibrance => ("Undo Vibrance", "Redo Vibrance"),
            Self::Saturation => ("Undo Saturation", "Redo Saturation"),
            other => other
                .section()
                .map_or(("Undo Edit", "Redo Edit"), |section| {
                    (section.undo_label(), section.redo_label())
                }),
        }
    }
}

/// A look picked: a built-in one, by its place among [`looks`], or one of My looks, by its id,
/// with its grades as they were when it was picked, so the edit and its history stay as they are
/// when the look is renamed or deleted.
#[derive(Debug, Clone, PartialEq)]
pub enum Picked {
    BuiltIn(usize),
    Mine { id: u64, grades: Arc<[Grade]> },
}

impl Picked {
    /// The grades it applies, in turn.
    pub fn grades(&self) -> Vec<Grade> {
        match self {
            Self::BuiltIn(at) => looks()
                .get(*at)
                .map(|look| vec![look.grade.clone()])
                .unwrap_or_default(),
            Self::Mine { grades, .. } => grades.to_vec(),
        }
    }
}

/// Whose area: a layer's, all its retouches', or a retouch's, by their numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaOf {
    Layer(u64),
    Retouch(u64),
}

/// A layer over the photo: the retouches made in it, in turn, the name the user gave it, if any,
/// and whether it's hidden, which leaves the photo as if none of its retouches were there, on
/// screen, in the fills of the layers above it and in the JPEG, while they stay in the edit.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// Tells it from the others while the edit lasts: no layer of the edit has had it before.
    pub id: u64,
    pub name: Option<String>,
    pub hidden: bool,
    /// Its retouches, the first made first.
    pub retouches: Vec<Retouch>,
}

impl Layer {
    /// A layer numbered `id`, shown, with no retouches yet.
    pub fn new(id: u64) -> Self {
        Self {
            id,
            name: None,
            hidden: false,
            retouches: Vec::new(),
        }
    }

    /// What the panel calls it: its name, or else `Layer 2`, by its number.
    pub fn label(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| format!("Layer {}", self.id))
    }

    /// What it holds, by effect, in the order each was first made, as `2 removes · 1 blur`, or
    /// `Empty`.
    pub fn contents(&self) -> String {
        let mut counts: Vec<(RetouchName, usize)> = Vec::new();
        for retouch in &self.retouches {
            let name = RetouchName::of(&retouch.kind);
            match counts.iter_mut().find(|(each, _)| *each == name) {
                Some((_, count)) => *count += 1,
                None => counts.push((name, 1)),
            }
        }
        if counts.is_empty() {
            return "Empty".to_owned();
        }
        counts
            .iter()
            .map(|(name, count)| {
                let (one, many) = name.counted();
                if *count == 1 {
                    format!("1 {one}")
                } else {
                    format!("{count} {many}")
                }
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Where the retouch numbered `id` is among its retouches, from 1, the first made, as its pin
    /// and its row say.
    pub fn number_of(&self, id: u64) -> Option<usize> {
        self.retouches
            .iter()
            .position(|retouch| retouch.id == id)
            .map(|at| at + 1)
    }

    /// What its retouches cover, as one area, each retouch's added whole, the parts it takes
    /// away of itself its own: what its Select Area selects. None while it has none.
    pub fn area(&self) -> Option<Area> {
        let shapes: Vec<(Op, Shape)> = self
            .retouches
            .iter()
            .filter(|retouch| !retouch.area.shapes.is_empty())
            .map(|retouch| match retouch.area.shapes.as_slice() {
                [(Op::Add, shape)] => (Op::Add, shape.clone()),
                shapes => (Op::Add, Shape::Group(shapes.into())),
            })
            .collect();
        (!shapes.is_empty()).then_some(Area {
            shapes,
            feather: 0.0,
        })
    }
}

/// Everything the panel says: the look picked, its Amount, the panel's own settings, how the
/// photo is turned, mirrored and cropped, and its retouches. A step of the edit's history.
#[derive(Debug, Clone, PartialEq)]
pub struct Adjustments {
    pub look: Option<Picked>,
    /// How strong the look is, in percent: 100 as it's made, from 0 to 150.
    pub amount: f32,
    /// The panel's own settings.
    pub grade: Grade,
    /// How the photo is turned, mirrored and cropped. It stays with the photo: Previous and a
    /// look saved carry only the rest.
    pub geometry: Geometry,
    /// The changes to parts of the photo, in layers, made in turn before its colors are graded,
    /// of the photo upright, the first layer's first, those of hidden layers not at all. They stay
    /// with the photo, as the geometry does. Their areas' points are shared, so the history's
    /// steps are cheap to keep.
    pub layers: Vec<Layer>,
}

impl Default for Adjustments {
    fn default() -> Self {
        Self {
            look: None,
            amount: Control::Amount.default_value(),
            grade: Grade::default(),
            geometry: Geometry::default(),
            layers: Vec::new(),
        }
    }
}

impl Adjustments {
    /// The edit to grade the photo with: its layers shown, not the hidden ones.
    pub fn edit(&self) -> Edit {
        Edit {
            look: self.look.as_ref().map(Picked::grades).unwrap_or_default(),
            amount: self.amount / 100.0,
            settings: self.grade.clone(),
            geometry: self.geometry,
            retouches: self.retouches(),
        }
    }

    /// The retouches of the layers shown, in the order they're made: each layer's in turn, the
    /// first layer's first.
    pub fn retouches(&self) -> Vec<Retouch> {
        self.layers
            .iter()
            .filter(|layer| !layer.hidden)
            .flat_map(|layer| layer.retouches.iter().cloned())
            .collect()
    }

    /// Whether it changes the photo: its colors, how it's turned, mirrored or cropped, or a part
    /// of it. A retouch in a layer hidden counts too, as leaving would lose it; an empty layer
    /// doesn't.
    pub fn changes_anything(&self) -> bool {
        self.changes_colors() || !self.geometry.is_identity() || self.has_retouches()
    }

    /// Whether any layer, hidden or not, has a retouch.
    pub fn has_retouches(&self) -> bool {
        self.layers.iter().any(|layer| !layer.retouches.is_empty())
    }

    /// It without its empty layers, which change nothing of the photo: what tells whether it was
    /// saved as it is.
    fn without_empty_layers(&self) -> Self {
        Self {
            layers: self
                .layers
                .iter()
                .filter(|layer| !layer.retouches.is_empty())
                .cloned()
                .collect(),
            ..self.clone()
        }
    }

    /// Whether it changes the photo's colors: a look at more than 0%, or a setting that changes
    /// colors, as a palette with a color and a pull does, not one with colors alone, or a
    /// vignette or grain.
    pub fn changes_colors(&self) -> bool {
        Pipeline::new(&self.edit()).changes_anything()
    }

    /// The edit's colors alone, with the photo as it lies and none of it retouched: what Previous
    /// carries to another photo.
    pub fn colors(&self) -> Self {
        Self {
            geometry: Geometry::default(),
            layers: Vec::new(),
            ..self.clone()
        }
    }

    pub fn value(&self, control: Control) -> f32 {
        let grade = &self.grade;
        match control {
            Control::Amount => self.amount,
            Control::Exposure => grade.exposure,
            Control::Contrast => grade.contrast,
            Control::Highlights => grade.highlights,
            Control::Shadows => grade.shadows,
            Control::Fade => grade.fade,
            Control::Temperature => grade.temperature,
            Control::Tint => grade.tint,
            Control::Vibrance => grade.vibrance,
            Control::Saturation => grade.saturation,
            Control::Mix(band, setting) => {
                let mix = &grade.mixer[band as usize];
                match setting {
                    MixSetting::Hue => mix.hue,
                    MixSetting::Saturation => mix.saturation,
                    MixSetting::Luminance => mix.luminance,
                }
            }
            Control::PaletteHue(at) => grade.palette.hues.get(at).copied().unwrap_or(0.0),
            Control::PalettePull => grade.palette.pull,
            Control::PaletteMute => grade.palette.mute,
            Control::Grading(range, setting) => {
                let tint = self.tint(range);
                match setting {
                    TintSetting::Hue => tint.hue,
                    TintSetting::Strength => tint.strength,
                }
            }
            Control::Balance => grade.grading.balance,
            Control::GradientAmount => grade.gradient.amount,
            Control::VignetteAmount => grade.vignette.amount,
            Control::VignetteSize => grade.vignette.size,
            Control::VignetteFeather => grade.vignette.feather,
            Control::GrainAmount => grade.grain.amount,
            Control::GrainSize => grade.grain.size,
        }
    }

    /// Color grading's tint of `range`.
    pub fn tint(&self, range: ToneRange) -> Tint {
        let grading = &self.grade.grading;
        match range {
            ToneRange::Shadows => grading.shadows,
            ToneRange::Midtones => grading.midtones,
            ToneRange::Highlights => grading.highlights,
        }
    }

    /// The gradient map's colors as the panel shows them, from dark to light: its own, or the
    /// ones it starts with while it has none.
    pub fn gradient_colors(&self) -> Vec<[u8; 3]> {
        let stops = &self.grade.gradient.stops;
        if stops.len() >= MIN_GRADIENT_COLORS {
            stops.iter().map(|stop| stop.color).collect()
        } else {
            GRADIENT_START.to_vec()
        }
    }

    /// The points of the curve of `channel`; none for a straight line.
    pub fn curve(&self, channel: Channel) -> &[[f32; 2]] {
        let curves = &self.grade.curves;
        match channel {
            Channel::Rgb => &curves.rgb,
            Channel::Red => &curves.red,
            Channel::Green => &curves.green,
            Channel::Blue => &curves.blue,
        }
    }

    /// The edit with `look` picked, as picking it makes it: at 100%, with the panel's settings,
    /// the photo's geometry and its retouches kept. The look it has already keeps its Amount.
    pub fn with_look(&self, look: Option<Picked>) -> Self {
        if look == self.look {
            return self.clone();
        }
        Self {
            look,
            amount: Control::Amount.default_value(),
            ..self.clone()
        }
    }

    /// The edit with the colors of `colors`, as Previous gives them, the photo staying turned,
    /// mirrored, cropped and retouched as it is.
    pub fn with_colors_of(&self, colors: &Self) -> Self {
        Self {
            geometry: self.geometry,
            layers: self.layers.clone(),
            ..colors.clone()
        }
    }

    /// Whether the settings of `section` change the photo, as grading goes by them: a palette
    /// needs a pull or a mute as well as colors, color grading a strength, the gradient map its
    /// Amount, and the vignette and grain theirs, not a shape alone.
    pub fn section_changes(&self, section: PanelSection) -> bool {
        let grade = &self.grade;
        let moved = |values: &[f32]| values.iter().any(|&value| value != 0.0);
        match section {
            PanelSection::Light => moved(&[
                grade.exposure,
                grade.contrast,
                grade.highlights,
                grade.shadows,
                grade.fade,
            ]),
            PanelSection::Color => moved(&[
                grade.temperature,
                grade.tint,
                grade.vibrance,
                grade.saturation,
            ]),
            PanelSection::ColorMixer => Band::ALL.into_iter().any(|band| self.band_moved(band)),
            PanelSection::Palette => {
                let palette = &grade.palette;
                !palette.hues.is_empty() && moved(&[palette.pull, palette.mute])
            }
            PanelSection::ColorGrading => ToneRange::ALL
                .into_iter()
                .any(|range| self.tint(range).strength != 0.0),
            PanelSection::GradientMap => {
                let gradient = &grade.gradient;
                gradient.amount != 0.0 && gradient.stops.len() >= MIN_GRADIENT_COLORS
            }
            PanelSection::Curves => Channel::ALL
                .into_iter()
                .any(|channel| self.curve(channel).len() >= 2),
            PanelSection::Effects => moved(&[grade.vignette.amount, grade.grain.amount]),
        }
    }

    /// Whether every setting of `section` is where it starts, so there's nothing to reset.
    pub fn section_is_default(&self, section: PanelSection) -> bool {
        let mut reset = self.grade.clone();
        section.reset(&mut reset);
        reset == self.grade
    }

    /// Whether any setting of a band of the color mixer has moved.
    pub fn band_moved(&self, band: Band) -> bool {
        MixSetting::ALL
            .into_iter()
            .any(|setting| self.value(Control::Mix(band, setting)) != 0.0)
    }

    /// What the settings of `section` change, for its header while it's closed: the sliders
    /// moved with their values, as `Exposure +0.40`, the bands moved, the palette's colors with
    /// its pull, each range tinted, the gradient map's colors with its Amount, the curves bent,
    /// and the vignette's and grain's amounts. Nothing for a section that changes nothing.
    pub fn section_summary(&self, section: PanelSection) -> Vec<SummaryPart> {
        if !self.section_changes(section) {
            return Vec::new();
        }
        let grade = &self.grade;
        let sliders = |controls: &[Control]| -> Vec<SummaryPart> {
            controls
                .iter()
                .filter(|&&control| self.value(control) != control.default_value())
                .map(|&control| {
                    let value = control.format(self.value(control));
                    SummaryPart::words(format!("{} {value}", control.label()))
                })
                .collect()
        };
        match section {
            PanelSection::Light => sliders(&Control::LIGHT),
            PanelSection::Color => sliders(&Control::COLOR),
            PanelSection::ColorMixer => Band::ALL
                .into_iter()
                .filter(|&band| self.band_moved(band))
                .map(|band| SummaryPart::with(vec![Swatch::Band(band)], band_name(band)))
                .collect(),
            PanelSection::Palette => {
                let palette = &grade.palette;
                let colors = palette.hues.iter().map(|&hue| Swatch::Hue(hue)).collect();
                let pull = format!("Pull {}", Control::PalettePull.format(palette.pull));
                let mut parts = vec![SummaryPart::with(colors, pull)];
                if palette.mute != 0.0 {
                    let mute = Control::PaletteMute.format(palette.mute);
                    parts.push(SummaryPart::words(format!("Mute {mute}")));
                }
                parts
            }
            PanelSection::ColorGrading => {
                let mut parts: Vec<SummaryPart> = ToneRange::ALL
                    .into_iter()
                    .filter(|&range| self.tint(range).strength != 0.0)
                    .map(|range| {
                        let tint = self.tint(range);
                        let strength = Control::Grading(range, TintSetting::Strength);
                        let text = format!("{} {}", range.label(), strength.format(tint.strength));
                        SummaryPart::with(vec![Swatch::Hue(tint.hue)], text)
                    })
                    .collect();
                if grade.grading.balance != 0.0 {
                    let balance = Control::Balance.format(grade.grading.balance);
                    parts.push(SummaryPart::words(format!("Balance {balance}")));
                }
                parts
            }
            PanelSection::GradientMap => {
                let gradient = &grade.gradient;
                let colors = vec![Swatch::Gradient(self.gradient_colors())];
                let amount = Control::GradientAmount.format(gradient.amount);
                let mut parts = vec![SummaryPart::with(colors, format!("Amount {amount}"))];
                if gradient.keep_light {
                    parts.push(SummaryPart::words("Keeps the light"));
                }
                parts
            }
            PanelSection::Curves => {
                let bent: Vec<&str> = Channel::ALL
                    .into_iter()
                    .filter(|&channel| self.curve(channel).len() >= 2)
                    .map(Channel::label)
                    .collect();
                vec![SummaryPart::words(bent.join(", "))]
            }
            PanelSection::Effects => {
                let mut parts = Vec::new();
                if grade.vignette.amount != 0.0 {
                    let amount = Control::VignetteAmount.format(grade.vignette.amount);
                    parts.push(SummaryPart::words(format!("Vignette {amount}")));
                }
                if grade.grain.amount != 0.0 {
                    let amount = Control::GrainAmount.format(grade.grain.amount);
                    parts.push(SummaryPart::words(format!("Grain {amount}")));
                }
                parts
            }
        }
    }

    fn slot(&mut self, control: Control) -> Option<&mut f32> {
        let grade = &mut self.grade;
        Some(match control {
            Control::Amount => &mut self.amount,
            Control::Exposure => &mut grade.exposure,
            Control::Contrast => &mut grade.contrast,
            Control::Highlights => &mut grade.highlights,
            Control::Shadows => &mut grade.shadows,
            Control::Fade => &mut grade.fade,
            Control::Temperature => &mut grade.temperature,
            Control::Tint => &mut grade.tint,
            Control::Vibrance => &mut grade.vibrance,
            Control::Saturation => &mut grade.saturation,
            Control::Mix(band, setting) => {
                let mix = &mut grade.mixer[band as usize];
                match setting {
                    MixSetting::Hue => &mut mix.hue,
                    MixSetting::Saturation => &mut mix.saturation,
                    MixSetting::Luminance => &mut mix.luminance,
                }
            }
            Control::PaletteHue(at) => grade.palette.hues.get_mut(at)?,
            Control::PalettePull => &mut grade.palette.pull,
            Control::PaletteMute => &mut grade.palette.mute,
            Control::Grading(range, setting) => {
                let grading = &mut grade.grading;
                let tint = match range {
                    ToneRange::Shadows => &mut grading.shadows,
                    ToneRange::Midtones => &mut grading.midtones,
                    ToneRange::Highlights => &mut grading.highlights,
                };
                match setting {
                    TintSetting::Hue => &mut tint.hue,
                    TintSetting::Strength => &mut tint.strength,
                }
            }
            Control::Balance => &mut grade.grading.balance,
            Control::GradientAmount => &mut grade.gradient.amount,
            Control::VignetteAmount => &mut grade.vignette.amount,
            Control::VignetteSize => &mut grade.vignette.size,
            Control::VignetteFeather => &mut grade.vignette.feather,
            Control::GrainAmount => &mut grade.grain.amount,
            Control::GrainSize => &mut grade.grain.size,
        })
    }

    fn curve_mut(&mut self, channel: Channel) -> &mut Vec<[f32; 2]> {
        let curves = &mut self.grade.curves;
        match channel {
            Channel::Rgb => &mut curves.rgb,
            Channel::Red => &mut curves.red,
            Channel::Green => &mut curves.green,
            Channel::Blue => &mut curves.blue,
        }
    }

    /// Gives the gradient map the colors it starts with, if it has none, spaced from dark to
    /// light. Says whether it did.
    fn start_gradient(&mut self) -> bool {
        let stops = &mut self.grade.gradient.stops;
        if stops.len() >= MIN_GRADIENT_COLORS {
            return false;
        }
        *stops = spaced(&GRADIENT_START);
        true
    }
}

/// `colors` as a gradient map's stops, evenly spaced from dark, 0, to light, 100.
fn spaced(colors: &[[u8; 3]]) -> Vec<Stop> {
    let last = colors.len().saturating_sub(1).max(1) as f32;
    colors
        .iter()
        .enumerate()
        .map(|(at, &color)| Stop {
            at: at as f32 * 100.0 / last,
            color,
        })
        .collect()
}

/// A band's name, as the color mixer's tooltips and a summary say it.
pub fn band_name(band: Band) -> &'static str {
    match band {
        Band::Red => "Red",
        Band::Orange => "Orange",
        Band::Yellow => "Yellow",
        Band::Green => "Green",
        Band::Aqua => "Aqua",
        Band::Blue => "Blue",
        Band::Purple => "Purple",
        Band::Magenta => "Magenta",
    }
}

/// How far apart two hues are on the color wheel, 0 to 180.
fn hue_distance(a: f32, b: f32) -> f32 {
    let apart = (a - b).rem_euclid(360.0);
    apart.min(360.0 - apart)
}

/// Whether a curve through `points` is the straight line: none is off it by half a level.
fn is_straight(points: &[[f32; 2]]) -> bool {
    points.iter().all(|&[x, y]| (x - y).abs() < 0.5)
}

/// How a step changed the photo's geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shaping {
    /// It's cropped otherwise, turned or not.
    Crop,
    /// It's turned a quarter, or more, with its crop.
    Rotate,
    /// It's mirrored, with its crop, turned or not.
    Flip,
}

impl Shaping {
    /// How `after` shapes the photo otherwise than `before`: a turn that carries the crop with
    /// it is a Rotate, or with a mirror a Flip; anything else a Crop.
    fn between(before: &Geometry, after: &Geometry) -> Self {
        if before.turn == after.turn {
            return Self::Crop;
        }
        let carried = before.with_turn(after.turn).crop;
        let crop = after.crop;
        let same = [
            (carried.left, crop.left),
            (carried.top, crop.top),
            (carried.right, crop.right),
            (carried.bottom, crop.bottom),
        ]
        .iter()
        .all(|(a, b)| (a - b).abs() < 1e-9);
        match (same, before.turn.is_mirrored() == after.turn.is_mirrored()) {
            (false, _) => Self::Crop,
            (true, true) => Self::Rotate,
            (true, false) => Self::Flip,
        }
    }
}

/// What a retouch does, as its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetouchName {
    Remove,
    Blur,
    Pixelate,
    Adjust,
}

impl RetouchName {
    fn of(kind: &Kind) -> Self {
        match kind {
            Kind::Remove { .. } => Self::Remove,
            Kind::Blur { .. } => Self::Blur,
            Kind::Pixelate { .. } => Self::Pixelate,
            Kind::Adjust(_) => Self::Adjust,
        }
    }

    /// Its own of `labels`, which are a Remove's, a Blur's, a Pixelate's and an Adjust's.
    fn pick(self, labels: [(&'static str, &'static str); 4]) -> (&'static str, &'static str) {
        labels[self as usize]
    }

    /// What one of it is called in a count, and what more than one are.
    fn counted(self) -> (&'static str, &'static str) {
        self.pick([
            ("remove", "removes"),
            ("blur", "blurs"),
            ("pixelate", "pixelates"),
            ("adjust", "adjusts"),
        ])
    }
}

/// What a step did to a retouch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Touched {
    /// One was added.
    Added(RetouchName),
    Deleted(RetouchName),
    /// A Blur's Amount moved.
    BlurAmount,
    /// A Pixelate's Size moved.
    PixelateSize,
    /// An area's Feather moved.
    Feather,
    /// A Remove was filled again, from another seed.
    FillAgain,
    /// A Remove was given another fill to fill with.
    FillWith(FillEngine),
    /// A setting of a local adjustment's Light & Color moved.
    Adjusted(Control),
    /// A retouch was made again, just after itself.
    Duplicated(RetouchName),
    /// A retouch was given another effect, keeping its area.
    ChangedTo(RetouchName),
    /// A selection was added to a retouch's area, or taken from it.
    AddedTo(RetouchName),
    TakenFrom(RetouchName),
    /// A layer was made, empty.
    NewLayer,
    /// A layer was deleted, with its retouches.
    DeletedLayer,
    /// A layer was hidden, or shown again.
    HiddenLayer,
    ShownLayer,
    /// A layer was given a name, or its own again.
    Renamed,
    /// A layer was moved, made before or after others.
    MovedLayer,
    /// A layer was made again, above itself.
    DuplicatedLayer,
    /// A layer's retouches went into the layer under it, after its own.
    MergedDown,
    /// Every layer was deleted.
    ResetLayers,
    /// Anything else.
    Other,
}

impl Touched {
    /// What changed from the layers `before` to those `after`: each layer made or deleted, by its
    /// number, and what changed of each kept; anything else, as their order, is another change.
    fn between(before: &[Layer], after: &[Layer]) -> Vec<Self> {
        let mut touched = Vec::new();
        for layer in after {
            match before.iter().find(|was| was.id == layer.id) {
                None => touched.push(Self::NewLayer),
                Some(was) => touched.extend(Self::of_layer(was, layer)),
            }
        }
        if before
            .iter()
            .any(|was| !after.iter().any(|layer| layer.id == was.id))
        {
            touched.push(Self::DeletedLayer);
        }
        if touched.is_empty() && before != after {
            touched.push(Self::Other);
        }
        touched
    }

    /// What changed of the layer `was`, now `is`: each of its retouches added or deleted, by its
    /// number, what changed of each kept, whether it's hidden, and its name.
    fn of_layer(was: &Layer, is: &Layer) -> Vec<Self> {
        let mut touched = Vec::new();
        for retouch in &is.retouches {
            match was.retouches.iter().find(|before| before.id == retouch.id) {
                None => touched.push(Self::Added(RetouchName::of(&retouch.kind))),
                Some(before) => touched.extend(Self::of_one(before, retouch)),
            }
        }
        for gone in &was.retouches {
            if !is.retouches.iter().any(|retouch| retouch.id == gone.id) {
                touched.push(Self::Deleted(RetouchName::of(&gone.kind)));
            }
        }
        if was.hidden != is.hidden {
            touched.push(if is.hidden {
                Self::HiddenLayer
            } else {
                Self::ShownLayer
            });
        }
        if was.name != is.name {
            touched.push(Self::Renamed);
        }
        touched
    }

    /// What changed of the retouch `was`, now `is`.
    fn of_one(was: &Retouch, is: &Retouch) -> Vec<Self> {
        let mut touched = Vec::new();
        match (&was.kind, &is.kind) {
            (Kind::Blur { amount: was }, Kind::Blur { amount: is }) if was != is => {
                touched.push(Self::BlurAmount);
            }
            (Kind::Pixelate { size: was }, Kind::Pixelate { size: is }) if was != is => {
                touched.push(Self::PixelateSize);
            }
            (
                Kind::Remove {
                    seed: was_seed,
                    engine: was,
                },
                Kind::Remove {
                    seed: is_seed,
                    engine: is,
                },
            ) => {
                if was != is {
                    touched.push(Self::FillWith(*is));
                }
                if was_seed != is_seed {
                    touched.push(Self::FillAgain);
                }
            }
            (Kind::Adjust(was), Kind::Adjust(is)) => {
                let moved = Control::LIGHT
                    .into_iter()
                    .chain(Control::COLOR)
                    .filter(|&control| {
                        light_and_color(was, control) != light_and_color(is, control)
                    });
                touched.extend(moved.map(Self::Adjusted));
            }
            (was, is) if RetouchName::of(was) != RetouchName::of(is) => {
                touched.push(Self::ChangedTo(RetouchName::of(is)));
            }
            _ => {}
        }
        if was.area.feather != is.area.feather {
            touched.push(Self::Feather);
        }
        if was.area.shapes != is.area.shapes {
            touched.push(Self::Other);
        }
        touched
    }

    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Added(RetouchName::Remove) => ("Undo Remove", "Redo Remove"),
            Self::Added(RetouchName::Blur) => ("Undo Blur", "Redo Blur"),
            Self::Added(RetouchName::Pixelate) => ("Undo Pixelate", "Redo Pixelate"),
            Self::Deleted(RetouchName::Remove) => ("Undo Delete Remove", "Redo Delete Remove"),
            Self::Deleted(RetouchName::Blur) => ("Undo Delete Blur", "Redo Delete Blur"),
            Self::Deleted(RetouchName::Pixelate) => {
                ("Undo Delete Pixelate", "Redo Delete Pixelate")
            }
            Self::Added(RetouchName::Adjust) => ("Undo Adjust", "Redo Adjust"),
            Self::Deleted(RetouchName::Adjust) => ("Undo Delete Adjust", "Redo Delete Adjust"),
            Self::Adjusted(control) => adjusted_labels(control),
            Self::BlurAmount => ("Undo Blur Amount", "Redo Blur Amount"),
            Self::PixelateSize => ("Undo Pixelate Size", "Redo Pixelate Size"),
            Self::Feather => ("Undo Feather", "Redo Feather"),
            Self::FillAgain => ("Undo Fill Again", "Redo Fill Again"),
            Self::FillWith(FillEngine::Lama) => ("Undo Fill with LaMa", "Redo Fill with LaMa"),
            Self::FillWith(FillEngine::BuiltIn) => {
                ("Undo Fill with Built-in", "Redo Fill with Built-in")
            }
            Self::NewLayer => ("Undo New Layer", "Redo New Layer"),
            Self::DeletedLayer => ("Undo Delete Layer", "Redo Delete Layer"),
            Self::HiddenLayer => ("Undo Hide Layer", "Redo Hide Layer"),
            Self::ShownLayer => ("Undo Show Layer", "Redo Show Layer"),
            Self::Renamed => ("Undo Rename Layer", "Redo Rename Layer"),
            Self::MovedLayer => ("Undo Move Layer", "Redo Move Layer"),
            Self::DuplicatedLayer => ("Undo Duplicate Layer", "Redo Duplicate Layer"),
            Self::MergedDown => ("Undo Merge Down", "Redo Merge Down"),
            Self::Duplicated(name) => name.pick([
                ("Undo Duplicate Remove", "Redo Duplicate Remove"),
                ("Undo Duplicate Blur", "Redo Duplicate Blur"),
                ("Undo Duplicate Pixelate", "Redo Duplicate Pixelate"),
                ("Undo Duplicate Adjust", "Redo Duplicate Adjust"),
            ]),
            Self::ChangedTo(name) => name.pick([
                ("Undo Change to Remove", "Redo Change to Remove"),
                ("Undo Change to Blur", "Redo Change to Blur"),
                ("Undo Change to Pixelate", "Redo Change to Pixelate"),
                ("Undo Change to Adjust", "Redo Change to Adjust"),
            ]),
            Self::AddedTo(name) => name.pick([
                ("Undo Add to Remove", "Redo Add to Remove"),
                ("Undo Add to Blur", "Redo Add to Blur"),
                ("Undo Add to Pixelate", "Redo Add to Pixelate"),
                ("Undo Add to Adjust", "Redo Add to Adjust"),
            ]),
            Self::TakenFrom(name) => name.pick([
                ("Undo Take from Remove", "Redo Take from Remove"),
                ("Undo Take from Blur", "Redo Take from Blur"),
                ("Undo Take from Pixelate", "Redo Take from Pixelate"),
                ("Undo Take from Adjust", "Redo Take from Adjust"),
            ]),
            Self::ResetLayers => ("Undo Reset Layers", "Redo Reset Layers"),
            Self::Other => ("Undo Retouch", "Redo Retouch"),
        }
    }
}

/// What a step of the history changed, for the Edit menu's Undo and Redo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Changed {
    Look,
    /// A slider outside the sections, as Exposure.
    Control(Control),
    /// Settings of one section, as the color mixer's.
    Section(Section),
    /// How the photo is turned, mirrored or cropped.
    Shape(Shaping),
    /// A retouch, as one added.
    Retouch(Touched),
    /// Reset put everything back where it changes nothing.
    Reset,
    /// A section's reset put its settings back where they start.
    ResetSection(PanelSection),
    /// Reset Crop turned the photo upright and uncropped it.
    ResetCrop,
    /// Full Photo uncropped it, keeping how it's turned and mirrored.
    FullPhoto,
    /// Several things at once, as Previous moves them.
    Several,
}

/// One thing a step can have changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Control(Control),
    Section(Section),
    Shape(Shaping),
    Retouch(Touched),
}

impl Changed {
    /// What changed from `before` to `after`: the look, if it's another, else the slider moved,
    /// the section changed or the photo's geometry, or several.
    fn between(before: &Adjustments, after: &Adjustments) -> Self {
        if before.look != after.look {
            return Self::Look;
        }
        let mut parts: Vec<Part> = Control::all()
            .into_iter()
            .filter(|&control| before.value(control) != after.value(control))
            .map(|control| {
                control
                    .section()
                    .map_or(Part::Control(control), Part::Section)
            })
            .collect();
        let (was, is) = (&before.grade, &after.grade);
        if was.palette.hues.len() != is.palette.hues.len() {
            parts.push(Part::Section(Section::Palette));
        }
        if was.gradient.stops != is.gradient.stops
            || was.gradient.keep_light != is.gradient.keep_light
        {
            parts.push(Part::Section(Section::GradientMap));
        }
        if was.curves != is.curves {
            parts.push(Part::Section(Section::Curves));
        }
        if before.geometry != after.geometry {
            let shaping = Shaping::between(&before.geometry, &after.geometry);
            parts.push(Part::Shape(shaping));
        }
        let touched = Touched::between(&before.layers, &after.layers);
        parts.extend(touched.into_iter().map(Part::Retouch));
        let mut different: Vec<Part> = Vec::new();
        for part in parts {
            if !different.contains(&part) {
                different.push(part);
            }
        }
        match different.as_slice() {
            [Part::Control(control)] => Self::Control(*control),
            [Part::Section(section)] => Self::Section(*section),
            [Part::Shape(shaping)] => Self::Shape(*shaping),
            [Part::Retouch(touched)] => Self::Retouch(*touched),
            _ => Self::Several,
        }
    }

    fn undo_label(self) -> &'static str {
        match self {
            Self::Look => "Undo Look",
            Self::Control(control) => control.labels().0,
            Self::Section(section) => section.undo_label(),
            Self::Shape(Shaping::Crop) => "Undo Crop",
            Self::Shape(Shaping::Rotate) => "Undo Rotate",
            Self::Shape(Shaping::Flip) => "Undo Flip",
            Self::Retouch(touched) => touched.labels().0,
            Self::Reset => "Undo Reset",
            Self::ResetSection(section) => section.reset_labels().0,
            Self::ResetCrop => "Undo Reset Crop",
            Self::FullPhoto => "Undo Full Photo",
            Self::Several => "Undo Edit",
        }
    }

    fn redo_label(self) -> &'static str {
        match self {
            Self::Look => "Redo Look",
            Self::Control(control) => control.labels().1,
            Self::Section(section) => section.redo_label(),
            Self::Shape(Shaping::Crop) => "Redo Crop",
            Self::Shape(Shaping::Rotate) => "Redo Rotate",
            Self::Shape(Shaping::Flip) => "Redo Flip",
            Self::Retouch(touched) => touched.labels().1,
            Self::Reset => "Redo Reset",
            Self::ResetSection(section) => section.reset_labels().1,
            Self::ResetCrop => "Redo Reset Crop",
            Self::FullPhoto => "Redo Full Photo",
            Self::Several => "Redo Edit",
        }
    }
}

/// A tool of edit mode, open over the photo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// The photo shows whole, turned as the edit says, with the crop over it to drag.
    Crop,
    /// Lassos drawn over the photo select a part of it to retouch.
    Lasso,
    /// A round brush paints over the photo the part to retouch.
    Brush,
    /// A click selects the part of the photo like the pixel clicked.
    Wand,
    /// A round brush takes out what it's clicked or painted over at once, filled from around it.
    Heal,
}

impl Tool {
    /// Whether it retouches parts of the photo, rather than cropping it: the photo shows as
    /// edited meanwhile, and the rest of the edit stays in use.
    pub fn retouches(self) -> bool {
        matches!(self, Self::Lasso | Self::Brush | Self::Wand | Self::Heal)
    }

    /// Whether it paints with a round brush, of a size `[` and `]` change.
    pub fn brushes(self) -> bool {
        matches!(self, Self::Brush | Self::Heal)
    }

    /// Its name, as the rail's button and the panel say.
    pub fn name(self) -> &'static str {
        match self {
            Self::Crop => "Crop",
            Self::Lasso => "Lasso",
            Self::Brush => "Brush",
            Self::Wand => "Wand",
            Self::Heal => "Heal",
        }
    }
}

/// The wand's Tolerance at first: colors up to 0.1 apart in OKLab, a band of a sky or of a wall
/// in light falling off.
pub const TOLERANCE_START: f32 = 20.0;

/// How large a brush is at its Size's 100: its radius, as a part of the photo's long side.
const BRUSH_MOST: f32 = 0.1;
/// The brush's Size at first: a radius of 0.4% of the photo's long side, about 25 pixels of an
/// a6700's photo, as a dust spot takes.
pub const BRUSH_START: f32 = 20.0;
/// How much larger `]` makes the brush's Size, and `[` smaller.
const BRUSH_STEP: f32 = 1.15;

/// The radius of a brush whose Size is `size`, from 1 to 100, as a part of the photo's long side:
/// by its square, so small sizes have the finer steps.
pub fn brush_radius(size: f32) -> f32 {
    let part = size.clamp(1.0, 100.0) / 100.0;
    part * part * BRUSH_MOST
}

/// The brush's Size a step larger than `size`, with `larger`, or smaller, as `]` and `[` make it:
/// by [`BRUSH_STEP`], at least 1 each way, from 1 to 100.
pub fn brush_resized(size: f32, larger: bool) -> f32 {
    let size = size.clamp(1.0, 100.0);
    let resized = if larger {
        (size * BRUSH_STEP).round().max(size + 1.0)
    } else {
        (size / BRUSH_STEP).round().min(size - 1.0)
    };
    resized.clamp(1.0, 100.0)
}

/// What the edit shows of the photo, for the viewer to make its pictures by. While the original
/// shows in its place, the viewer shows the photo's own colors in the same frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Showing {
    /// Goes up whenever the colors shown change, the look tried in the edit's place among them,
    /// but not when the geometry does: a picture graded for one shows them in any frame.
    pub colors: u64,
    /// The colors shown change the photo, or its grain does, or its vignette while it shows: its
    /// pictures are graded.
    pub graded: bool,
    /// The vignette shows: not while the crop is chosen, as it's measured from the crop.
    pub vignette: bool,
    /// How the photo is turned and cropped as it shows: whole and turned while the crop is
    /// chosen.
    pub geometry: Geometry,
    /// The version of the retouches it shows, which goes up whenever they change, or none while
    /// it has none. They show while the crop is chosen too, as they come before it.
    pub retouches: Option<u64>,
}

impl Showing {
    /// Whether the photo shows otherwise than as it is.
    pub fn changes(&self) -> bool {
        self.graded || !self.geometry.is_identity() || self.retouches.is_some()
    }
}

/// What the colors of an edit do, besides the geometry: worked out once a change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Shades {
    colors: bool,
    vignette: bool,
    grain: bool,
}

impl Shades {
    fn of(adjustments: &Adjustments) -> Self {
        let pipeline = Pipeline::new(&adjustments.edit());
        Self {
            colors: pipeline.changes_colors(),
            vignette: pipeline.adds_vignette(),
            grain: pipeline.adds_grain(),
        }
    }

    /// Whether they change the photo at all, as [`Adjustments::changes_colors`] says.
    fn change_anything(self) -> bool {
        self.colors || self.vignette || self.grain
    }
}

/// A step of the edit's history: the edit as it was then, and what made it so.
#[derive(Debug, Clone)]
struct Step {
    adjustments: Adjustments,
    made_by: Changed,
}

/// An edit under way.
#[derive(Debug, Clone)]
pub struct EditState {
    /// As the panel shows it, a slider being dragged included.
    now: Adjustments,
    /// The steps Undo and Redo go through, the first as editing began.
    history: Vec<Step>,
    /// The step of `history` the edit was last committed at.
    at: usize,
    /// What was last saved as JPEGs, if anything was, and the photos it was saved of.
    saved: Option<(Adjustments, Vec<PathBuf>)>,
    /// The original shows in place of the edit.
    original: bool,
    /// A look tried before it's picked, as the pointer rests on its tile: the photo shows it in
    /// place of the edit, which stays as it is.
    preview: Option<Adjustments>,
    /// The tool open over the photo, if one is.
    tool: Option<Tool>,
    /// The history as the crop tool found it, and the step it was at, which Cancel puts back.
    opened_with: Option<(Vec<Step>, usize)>,
    /// Goes up at every change of what the photo shows, the edit or a preview, so a picture
    /// graded for an older one can be told from one graded for this one.
    version: u64,
    /// Goes up at every change of the colors the photo shows: see [`Showing::colors`].
    colors_version: u64,
    /// The colors the photo shows, as [`Adjustments::colors`] has them, which `colors_version`
    /// is of.
    colors_of: Adjustments,
    /// What those colors do.
    shades: Shades,
    /// Goes up at every change of the retouches the photo shows: see [`Showing::retouches`].
    retouches_version: u64,
    /// The retouches the photo shows, which `retouches_version` is of.
    retouches_of: Vec<Retouch>,
    /// Whether the edit changes the photo, worked out at every change.
    changes: bool,
    /// Whether the edit changes the photo's colors.
    colors_change: bool,
    /// The highest number a retouch was given, so none is given twice, even once the step that
    /// gave it has gone from the history: the viewer shows a Remove's last fill by its number.
    last_retouch_id: u64,
    /// The highest number a layer was given, likewise, as a layer goes by its number.
    last_layer_id: u64,
    /// The layer made active last, which retouches go into while the edit has it. Not a step of
    /// the history: undone away, the top layer takes its place, and redone, it's active again.
    active: Option<u64>,
}

impl Default for EditState {
    fn default() -> Self {
        Self {
            now: Adjustments::default(),
            history: vec![Step {
                adjustments: Adjustments::default(),
                made_by: Changed::Several,
            }],
            at: 0,
            saved: None,
            original: false,
            preview: None,
            tool: None,
            opened_with: None,
            version: 0,
            colors_version: 0,
            colors_of: Adjustments::default(),
            shades: Shades::default(),
            retouches_version: 0,
            retouches_of: Vec::new(),
            changes: false,
            colors_change: false,
            last_retouch_id: 0,
            last_layer_id: 0,
            active: None,
        }
    }
}

impl EditState {
    pub fn adjustments(&self) -> &Adjustments {
        &self.now
    }

    /// The edit to grade the photo with.
    pub fn edit(&self) -> Edit {
        self.now.edit()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Whether the edit changes the photo, its colors or how it's turned, mirrored or cropped.
    pub fn changes_anything(&self) -> bool {
        self.changes
    }

    /// Whether the edit changes the photo's colors, which a look saved of it keeps.
    pub fn changes_colors(&self) -> bool {
        self.colors_change
    }

    pub fn value(&self, control: Control) -> f32 {
        self.now.value(control)
    }

    pub fn look(&self) -> Option<&Picked> {
        self.now.look.as_ref()
    }

    /// How the edit turns, mirrors and crops the photo.
    pub fn geometry(&self) -> Geometry {
        self.now.geometry
    }

    /// The retouches of the edit's layers shown, in the order they're made.
    pub fn retouches(&self) -> Vec<Retouch> {
        self.now.retouches()
    }

    /// The edit's layers, hidden ones too, in the order they're made, the top one last.
    pub fn layers(&self) -> &[Layer] {
        &self.now.layers
    }

    /// The layer numbered `id`, hidden or not.
    pub fn layer(&self, id: u64) -> Option<&Layer> {
        self.now.layers.iter().find(|layer| layer.id == id)
    }

    /// The retouch numbered `id`, of a layer hidden or not.
    pub fn retouch(&self, id: u64) -> Option<&Retouch> {
        self.now
            .layers
            .iter()
            .flat_map(|layer| &layer.retouches)
            .find(|retouch| retouch.id == id)
    }

    /// The layer of the retouch numbered `id`.
    pub fn layer_of(&self, id: u64) -> Option<&Layer> {
        self.now
            .layers
            .iter()
            .find(|layer| layer.retouches.iter().any(|retouch| retouch.id == id))
    }

    /// The layer retouches go into, by its number: the one made active last while the edit has
    /// it, or else the top one; none while there's none.
    pub fn active_layer(&self) -> Option<u64> {
        self.active
            .filter(|&id| self.layer(id).is_some())
            .or_else(|| self.now.layers.last().map(|layer| layer.id))
    }

    /// Makes the layer numbered `id` the one retouches go into, which no step of the history
    /// records. Says whether it wasn't.
    pub fn set_active_layer(&mut self, id: u64) -> bool {
        if self.layer(id).is_none() || self.active_layer() == Some(id) {
            return false;
        }
        self.active = Some(id);
        true
    }

    /// The area of `of`: a layer's, as [`Layer::area`] says, or a retouch's; none for one the
    /// edit doesn't have, or a layer with no retouches.
    pub fn area_of(&self, of: AreaOf) -> Option<Area> {
        match of {
            AreaOf::Layer(id) => self.layer(id)?.area(),
            AreaOf::Retouch(id) => Some(self.retouch(id)?.area.clone()),
        }
    }

    /// The numbers of the retouches whose areas make `of`'s, the first made first.
    pub fn retouches_of(&self, of: AreaOf) -> Vec<u64> {
        let ids = |retouches: &[Retouch]| retouches.iter().map(|retouch| retouch.id).collect();
        match of {
            AreaOf::Layer(id) => self
                .layer(id)
                .map_or_else(Vec::new, |layer| ids(&layer.retouches)),
            AreaOf::Retouch(id) => self
                .retouch(id)
                .map_or_else(Vec::new, |retouch| ids(std::slice::from_ref(retouch))),
        }
    }

    /// Whether the layers are as the step the edit is at has them: not while a retouch's slider
    /// is being dragged.
    pub fn retouches_committed(&self) -> bool {
        self.history[self.at].adjustments.layers == self.now.layers
    }

    /// The edit changed: a preview made of it goes, its version goes up, and whether it changes
    /// the photo is worked out again: its colors only when they're others, as a drag of the crop
    /// leaves them.
    fn changed(&mut self) {
        self.preview = None;
        self.version += 1;
        // With no preview, the colors and retouches shown are the edit's.
        self.note_colors();
        self.note_retouches();
        self.colors_change = self.shades.change_anything();
        self.changes =
            self.colors_change || !self.now.geometry.is_identity() || self.now.has_retouches();
    }

    /// Whether the colors wait, as they do while the crop is chosen: what's done meanwhile is the
    /// crop tool's, a step of its own, which Cancel takes back whole.
    fn colors_wait(&self) -> bool {
        self.is_cropping()
    }

    /// The edit or the preview changed: if the colors the photo shows are others now, their
    /// version goes up and what they do is worked out again.
    fn note_colors(&mut self) {
        let shown = self.preview.as_ref().unwrap_or(&self.now).colors();
        if shown != self.colors_of {
            self.shades = Shades::of(&shown);
            self.colors_of = shown;
            self.colors_version += 1;
        }
    }

    /// The edit or the preview changed: if the retouches the photo shows are others now, their
    /// version goes up.
    fn note_retouches(&mut self) {
        let shown = self.preview.as_ref().unwrap_or(&self.now).retouches();
        if shown != self.retouches_of {
            self.retouches_of = shown;
            self.retouches_version += 1;
        }
    }

    /// Shows `preview` in place of the edit, as a look tried before it's picked, or the edit
    /// again with `None`. The edit and its history stay as they are, and any change to the edit
    /// ends the preview. Says whether what the photo shows changed.
    pub fn preview(&mut self, preview: Option<Adjustments>) -> bool {
        let preview = preview.filter(|preview| *preview != self.now && !self.colors_wait());
        if preview == self.preview {
            return false;
        }
        self.preview = preview;
        self.version += 1;
        self.note_colors();
        self.note_retouches();
        true
    }

    /// Whether a look is being tried in place of the edit.
    pub fn is_previewing(&self) -> bool {
        self.preview.is_some()
    }

    /// The edit to show the photo with: the one tried, or else the edit itself. Saving and
    /// copying go by [`EditState::edit`].
    pub fn shown_edit(&self) -> Edit {
        self.preview.as_ref().unwrap_or(&self.now).edit()
    }

    /// What the edit shows of the photo now, for the viewer: the preview or the edit, and while
    /// the crop is chosen, the whole photo turned, without the vignette, with its retouches. While
    /// the original shows in its place ([`EditState::shows_original`]), it's still what the edit
    /// shows, which the viewer keeps the frame of.
    pub fn showing(&self) -> Showing {
        let shown = self.preview.as_ref().unwrap_or(&self.now);
        let cropping = self.is_cropping();
        let Shades {
            colors,
            vignette,
            grain,
        } = self.shades;
        Showing {
            colors: self.colors_version,
            graded: colors || grain || (vignette && !cropping),
            vignette: !cropping,
            geometry: if cropping {
                shown.geometry.uncropped()
            } else {
                shown.geometry
            },
            retouches: shown
                .layers
                .iter()
                .any(|layer| !layer.hidden && !layer.retouches.is_empty())
                .then_some(self.retouches_version),
        }
    }

    /// Whether the crop tool is open.
    pub fn is_cropping(&self) -> bool {
        self.tool == Some(Tool::Crop)
    }

    /// The retouch tool open, if one is.
    pub fn retouch_tool(&self) -> Option<Tool> {
        self.tool.filter(|tool| tool.retouches())
    }

    /// Opens `tool`, a retouch tool, in place of the one open: the crop, while it's chosen, is
    /// applied first, as a step of its own. Says whether it opened.
    pub fn start_tool(&mut self, tool: Tool) -> bool {
        if !tool.retouches() || self.tool == Some(tool) {
            return false;
        }
        self.apply_crop();
        self.tool = Some(tool);
        true
    }

    /// Closes the retouch tool open. Says whether one was.
    pub fn close_tool(&mut self) -> bool {
        if self.retouch_tool().is_none() {
            return false;
        }
        self.tool = None;
        true
    }

    /// Opens the crop tool: the photo shows whole, turned as the edit says, with the crop over
    /// it, and what's done until the tool closes is one step of the history. A look tried, or the
    /// original, no longer shows in the edit's place, and the colors wait until it closes. Says
    /// whether it opened.
    pub fn start_crop(&mut self) -> bool {
        if self.is_cropping() {
            return false;
        }
        self.commit();
        self.opened_with = Some((self.history.clone(), self.at));
        self.tool = Some(Tool::Crop);
        self.original = false;
        self.preview = None;
        self.version += 1;
        self.note_colors();
        true
    }

    /// Closes the crop tool, keeping what was done in it as a step of the history, named by what
    /// it changed: `Undo Crop`, `Undo Rotate` or `Undo Flip`. Says whether it was open.
    pub fn apply_crop(&mut self) -> bool {
        if !self.is_cropping() {
            return false;
        }
        self.tool = None;
        self.opened_with = None;
        self.commit();
        self.version += 1;
        true
    }

    /// Closes the crop tool, taking back everything done in it: the edit, and its history as the
    /// tool found it, Redo as it was too, whatever Undo and Redo went through meanwhile. Says
    /// whether it was open.
    pub fn cancel_crop(&mut self) -> bool {
        if !self.is_cropping() {
            return false;
        }
        self.tool = None;
        if let Some((history, at)) = self.opened_with.take() {
            self.history = history;
            self.at = at;
        }
        let committed = &self.history[self.at].adjustments;
        if self.now == *committed {
            self.version += 1;
        } else {
            self.now = committed.clone();
            self.changed();
        }
        true
    }

    /// Turns, mirrors and crops the photo as `geometry` says, as the crop tool does: while it's
    /// open, part of its step; otherwise a step of its own, named by what changed, as
    /// `Undo Rotate`. Says whether anything changed.
    pub fn set_geometry(&mut self, geometry: Geometry) -> bool {
        if self.now.geometry == geometry {
            return false;
        }
        let cropping = self.is_cropping();
        if !cropping {
            self.commit();
        }
        self.now.geometry = geometry;
        self.changed();
        if !cropping {
            self.commit();
        }
        true
    }

    /// Turns what the photo shows a quarter clockwise, with `clockwise`, or anticlockwise, its
    /// crop with it, as [`EditState::set_geometry`] does.
    pub fn rotate(&mut self, clockwise: bool) -> bool {
        self.set_geometry(self.now.geometry.rotated(clockwise))
    }

    /// Mirrors what the photo shows, left to right with `horizontally` or top to bottom, its
    /// crop with it, as [`EditState::set_geometry`] does.
    pub fn flip(&mut self, horizontally: bool) -> bool {
        self.set_geometry(self.now.geometry.flipped(horizontally))
    }

    /// Turns the photo upright and uncrops it: while the crop tool is open, part of its step;
    /// otherwise a step of its own, `Undo Reset Crop`. Says whether anything changed.
    pub fn reset_geometry(&mut self) -> bool {
        if self.now.geometry.is_identity() {
            return false;
        }
        if self.is_cropping() {
            return self.set_geometry(Geometry::default());
        }
        self.commit();
        self.now.geometry = Geometry::default();
        self.changed();
        self.push(Changed::ResetCrop);
        true
    }

    /// Uncrops the photo, keeping how it's turned and mirrored, as Full Photo does: while the
    /// crop tool is open, part of its step; otherwise a step of its own, `Undo Full Photo`. Says
    /// whether anything changed.
    pub fn uncrop(&mut self) -> bool {
        if self.now.geometry.crop.is_whole() {
            return false;
        }
        let whole = Geometry {
            crop: Crop::WHOLE,
            ..self.now.geometry
        };
        if self.is_cropping() {
            return self.set_geometry(whole);
        }
        self.commit();
        self.now.geometry = whole;
        self.changed();
        self.push(Changed::FullPhoto);
        true
    }

    /// Moves a slider to `value`, as a drag does, on its step and within its range. Undo goes
    /// back to before it once it's committed. Says whether anything changed. Raised from 0, the
    /// gradient map's Amount gives it the colors it starts with, while it has none.
    pub fn set(&mut self, control: Control, value: f32) -> bool {
        if self.colors_wait() {
            return false;
        }
        let (min, max) = control.range();
        let step = control.step();
        // On the slider's steps counted from zero, so a value is the same however it was come to.
        let value = ((value.clamp(min, max) / step).round() * step).clamp(min, max);
        let value = if value == 0.0 { 0.0 } else { value };
        let Some(slot) = self.now.slot(control) else {
            return false;
        };
        if *slot == value {
            return false;
        }
        *slot = value;
        if control == Control::GradientAmount && value > 0.0 {
            self.now.start_gradient();
        }
        self.changed();
        true
    }

    /// Whether the edit is as the step it's at says, with nothing moved since.
    fn committed(&self) -> bool {
        self.history[self.at].adjustments == self.now
    }

    /// Makes the edit as it is now a step of its history, unless it's the step it's at already.
    /// What was undone can't be redone after it. Says whether it took a step. While the crop is
    /// chosen, it waits: what's done then is one step once the tool is applied.
    pub fn commit(&mut self) -> bool {
        if self.colors_wait() {
            return false;
        }
        self.take_step()
    }

    /// Makes the edit as it is now a step of its history, as [`EditState::commit`] does, while
    /// the crop is chosen too.
    fn take_step(&mut self) -> bool {
        let made_by = Changed::between(&self.history[self.at].adjustments, &self.now);
        self.push(made_by)
    }

    fn push(&mut self, made_by: Changed) -> bool {
        if self.committed() {
            return false;
        }
        self.history.truncate(self.at + 1);
        self.history.push(Step {
            adjustments: self.now.clone(),
            made_by,
        });
        self.at += 1;
        true
    }

    /// Picks a look, or none, with Amount at 100%. The sliders stay. Picking the look picked
    /// already changes nothing. A step of its own.
    pub fn pick_look(&mut self, look: Option<Picked>) {
        if look == self.now.look || self.colors_wait() {
            return;
        }
        self.commit();
        self.now = self.now.with_look(look);
        self.changed();
        self.push(Changed::Look);
    }

    /// Takes the colors of `adjustments` whole, as Previous does, the photo staying turned,
    /// mirrored, cropped and retouched as it is. A step of its own.
    pub fn apply(&mut self, adjustments: &Adjustments) {
        if self.colors_wait() {
            return;
        }
        self.commit();
        let adjustments = self.now.with_colors_of(adjustments);
        if self.now != adjustments {
            self.now = adjustments;
            self.changed();
            self.commit();
        }
    }

    /// Back to the photo as it is: no look, and every setting where it changes nothing. A step of
    /// its own.
    pub fn reset(&mut self) {
        if self.colors_wait() {
            return;
        }
        self.commit();
        if self.now != Adjustments::default() {
            self.now = Adjustments::default();
            self.changed();
            self.push(Changed::Reset);
        }
    }

    /// Puts the settings of `section` back where they start, the look and the other sections
    /// staying: a step of its own, `Undo Reset Light`. Says whether anything changed.
    pub fn reset_section(&mut self, section: PanelSection) -> bool {
        if self.now.section_is_default(section) || self.colors_wait() {
            return false;
        }
        self.commit();
        section.reset(&mut self.now.grade);
        self.changed();
        self.push(Changed::ResetSection(section));
        true
    }

    /// Adds a color to the palette, up to [`PALETTE_COLORS`], at a hue far from those it has.
    /// The first pulls at 50, so it shows. A step of its own. Says whether it added one.
    pub fn add_palette_color(&mut self) -> bool {
        let palette = &self.now.grade.palette;
        if palette.hues.len() >= PALETTE_COLORS || self.colors_wait() {
            return false;
        }
        let hue = PALETTE_HUES
            .into_iter()
            .find(|&hue| {
                palette
                    .hues
                    .iter()
                    .all(|&taken| hue_distance(hue, taken) >= 45.0)
            })
            .unwrap_or(PALETTE_HUES[0]);
        self.commit();
        let palette = &mut self.now.grade.palette;
        palette.hues.push(hue);
        if palette.pull == 0.0 && palette.mute == 0.0 {
            palette.pull = FIRST_PULL;
        }
        self.changed();
        self.push(Changed::Section(Section::Palette));
        true
    }

    /// Takes the palette's color at `at` away. A step of its own. Says whether it did.
    pub fn remove_palette_color(&mut self, at: usize) -> bool {
        if at >= self.now.grade.palette.hues.len() || self.colors_wait() {
            return false;
        }
        self.commit();
        self.now.grade.palette.hues.remove(at);
        self.changed();
        self.push(Changed::Section(Section::Palette));
        true
    }

    /// Sets the gradient map's color at `at`, from dark to light, as the color picker does: a
    /// gradient map without colors takes those it starts with first, and shows at 100%. The
    /// edit changes at once; commit once the color is picked. Says whether anything changed,
    /// starting the gradient map too, as a color picked that's one it starts with does.
    pub fn set_gradient_color(&mut self, at: usize, color: [u8; 3]) -> bool {
        if self.colors_wait() {
            return false;
        }
        let started = self.now.start_gradient();
        let gradient = &mut self.now.grade.gradient;
        if started && gradient.amount == 0.0 {
            gradient.amount = 100.0;
        }
        let changed = match gradient.stops.get_mut(at) {
            Some(stop) if stop.color != color => {
                stop.color = color;
                true
            }
            _ => false,
        };
        if started || changed {
            self.changed();
        }
        started || changed
    }

    /// Adds a color to the gradient map, up to [`MAX_GRADIENT_COLORS`], before its lightest:
    /// midway between that and the one before it. The colors stay evenly spaced. A step of its
    /// own. Says whether it added one.
    pub fn add_gradient_color(&mut self) -> bool {
        let mut colors = self.now.gradient_colors();
        if colors.len() >= MAX_GRADIENT_COLORS || self.colors_wait() {
            return false;
        }
        self.commit();
        let last = colors.len() - 1;
        let between = [0, 1, 2].map(|channel| {
            let sum = u16::from(colors[last - 1][channel]) + u16::from(colors[last][channel]);
            (sum / 2) as u8
        });
        colors.insert(last, between);
        self.take_gradient(&colors);
        true
    }

    /// Takes the gradient map's color at `at` away, down to [`MIN_GRADIENT_COLORS`]. The rest
    /// stay evenly spaced. A step of its own. Says whether it did.
    pub fn remove_gradient_color(&mut self, at: usize) -> bool {
        let mut colors = self.now.gradient_colors();
        if colors.len() <= MIN_GRADIENT_COLORS || at >= colors.len() || self.colors_wait() {
            return false;
        }
        self.commit();
        colors.remove(at);
        self.take_gradient(&colors);
        true
    }

    /// Makes `colors` the gradient map's, evenly spaced, as a step of the history.
    fn take_gradient(&mut self, colors: &[[u8; 3]]) {
        let gradient = &mut self.now.grade.gradient;
        gradient.stops = spaced(colors);
        if gradient.amount == 0.0 {
            gradient.amount = 100.0;
        }
        self.changed();
        self.push(Changed::Section(Section::GradientMap));
    }

    /// Has the gradient map keep the photo's light, taking only its colors' hue and saturation,
    /// or not. A step of its own.
    pub fn set_keep_light(&mut self, keep_light: bool) {
        if self.now.grade.gradient.keep_light == keep_light || self.colors_wait() {
            return;
        }
        self.commit();
        self.now.grade.gradient.keep_light = keep_light;
        self.changed();
        self.push(Changed::Section(Section::GradientMap));
    }

    /// Makes the curve of `channel` go through `points`, from 0 to 255 each way, as a drag in
    /// the curve editor does: a straight line is kept as none. The edit changes at once; commit
    /// once the drag ends. Says whether anything changed.
    pub fn set_curve(&mut self, channel: Channel, points: Vec<[f32; 2]>) -> bool {
        if self.colors_wait() {
            return false;
        }
        let points = if is_straight(&points) {
            Vec::new()
        } else {
            points
        };
        let curve = self.now.curve_mut(channel);
        if *curve == points {
            return false;
        }
        *curve = points;
        self.changed();
        true
    }

    pub fn can_redo(&self) -> bool {
        self.at + 1 < self.history.len() && self.committed()
    }

    /// Goes back a step. A change not yet committed is a step too, what the crop tool did so far
    /// among them. Says whether it went.
    pub fn undo(&mut self) -> bool {
        self.take_step();
        if self.at == 0 {
            return false;
        }
        self.at -= 1;
        self.now = self.history[self.at].adjustments.clone();
        self.changed();
        true
    }

    /// Goes forward a step that was undone. Says whether it went.
    pub fn redo(&mut self) -> bool {
        if !self.can_redo() {
            return false;
        }
        self.at += 1;
        self.now = self.history[self.at].adjustments.clone();
        self.changed();
        true
    }

    /// What Undo would take back, as its menu item says, such as `Undo Exposure`.
    pub fn undo_label(&self) -> Option<&'static str> {
        if !self.committed() {
            let before = &self.history[self.at].adjustments;
            return Some(Changed::between(before, &self.now).undo_label());
        }
        (self.at > 0).then(|| self.history[self.at].made_by.undo_label())
    }

    /// What Redo would do again, as `Redo Exposure`.
    pub fn redo_label(&self) -> Option<&'static str> {
        if !self.can_redo() {
            return None;
        }
        Some(self.history[self.at + 1].made_by.redo_label())
    }

    /// `adjustments`, the edit as it was, was saved for each of `photos`, those the save offered,
    /// as JPEGs of those the user ticked: with those saved for it before, as one format saved
    /// alone, then another.
    pub fn mark_saved(&mut self, adjustments: &Adjustments, photos: &[PathBuf]) {
        match &mut self.saved {
            Some((saved, of)) if saved == adjustments => {
                for photo in photos {
                    if !of.contains(photo) {
                        of.push(photo.clone());
                    }
                }
            }
            _ => self.saved = Some((adjustments.clone(), photos.to_vec())),
        }
    }

    /// Whether the edit changes the photo in a way that hasn't been saved for each of `photos`,
    /// those it's of now: leaving would lose it. Empty layers, which change nothing, don't count.
    pub fn is_unsaved(&self, photos: &[PathBuf]) -> bool {
        let now = self.now.without_empty_layers();
        let saved = self.saved.as_ref().is_some_and(|(adjustments, of)| {
            adjustments.without_empty_layers() == now
                && photos.iter().all(|photo| of.contains(photo))
        });
        self.changes_anything() && !saved
    }

    /// Whether the original shows in place of the edit.
    pub fn shows_original(&self) -> bool {
        self.original
    }

    /// Shows the original in place of the edit, or the edit again; not while the crop is chosen,
    /// which needs the photo as the edit turns it.
    pub fn toggle_original(&mut self) {
        if !self.is_cropping() {
            self.original = !self.original;
        }
    }
}

/// How soft an area's edge is at its Feather's 100: the σ of the blur it takes, as a part of the
/// photo's long side.
const FEATHER_MOST: f32 = 0.01;

/// Where the retouch tools' Feather starts: a σ of 0.1% of the photo's long side, which softens
/// a lasso's edge a little.
pub const FEATHER_START: f32 = 10.0;
/// A Blur's Amount as it's made: σ 0.8% of the photo's long side, enough to hide a face.
pub const BLUR_START: f32 = 40.0;
/// A Pixelate's Size as it's made: blocks 1.4% of the photo's long side, as large as a face
/// takes a few of across.
pub const PIXELATE_START: f32 = 20.0;

/// The feather of an area whose Feather is `value`, from 0 to 100: a σ as a part of the photo's
/// long side.
pub fn feather_of(value: f32) -> f32 {
    value.clamp(0.0, 100.0) / 100.0 * FEATHER_MOST
}

/// A setting of a retouch, with a slider of its own, from 0 to 100 in steps of 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetouchControl {
    /// A Blur's Amount.
    Amount,
    /// A Pixelate's Size.
    Size,
    /// The area's Feather, its edge's blur from none to [`FEATHER_MOST`].
    Feather,
}

impl RetouchControl {
    pub fn label(self) -> &'static str {
        match self {
            Self::Amount => "Amount",
            Self::Size => "Size",
            Self::Feather => "Feather",
        }
    }
}

/// What a retouch is called in the panel's list, with its setting, as `Blur 40`.
pub fn retouch_label(retouch: &Retouch) -> String {
    match &retouch.kind {
        Kind::Remove { .. } => "Remove".to_owned(),
        Kind::Blur { amount } => format!("Blur {amount:.0}"),
        Kind::Pixelate { size } => format!("Pixelate {size:.0}"),
        Kind::Adjust(_) => "Adjust".to_owned(),
    }
}

/// The value of `control`, one of Light & Color's, of `grade`, as a local adjustment has it;
/// none for any other.
pub fn light_and_color(grade: &Grade, control: Control) -> Option<f32> {
    Some(match control {
        Control::Exposure => grade.exposure,
        Control::Contrast => grade.contrast,
        Control::Highlights => grade.highlights,
        Control::Shadows => grade.shadows,
        Control::Fade => grade.fade,
        Control::Temperature => grade.temperature,
        Control::Tint => grade.tint,
        Control::Vibrance => grade.vibrance,
        Control::Saturation => grade.saturation,
        _ => return None,
    })
}

/// Where `control`, one of Light & Color's, is kept in `grade`; none for any other.
fn light_and_color_slot(grade: &mut Grade, control: Control) -> Option<&mut f32> {
    Some(match control {
        Control::Exposure => &mut grade.exposure,
        Control::Contrast => &mut grade.contrast,
        Control::Highlights => &mut grade.highlights,
        Control::Shadows => &mut grade.shadows,
        Control::Fade => &mut grade.fade,
        Control::Temperature => &mut grade.temperature,
        Control::Tint => &mut grade.tint,
        Control::Vibrance => &mut grade.vibrance,
        Control::Saturation => &mut grade.saturation,
        _ => return None,
    })
}

/// What Undo and Redo say of a step that moved `control` of a local adjustment, as
/// `Undo Adjust Exposure`.
fn adjusted_labels(control: Control) -> (&'static str, &'static str) {
    match control {
        Control::Exposure => ("Undo Adjust Exposure", "Redo Adjust Exposure"),
        Control::Contrast => ("Undo Adjust Contrast", "Redo Adjust Contrast"),
        Control::Highlights => ("Undo Adjust Highlights", "Redo Adjust Highlights"),
        Control::Shadows => ("Undo Adjust Shadows", "Redo Adjust Shadows"),
        Control::Fade => ("Undo Adjust Fade", "Redo Adjust Fade"),
        Control::Temperature => ("Undo Adjust Temperature", "Redo Adjust Temperature"),
        Control::Tint => ("Undo Adjust Tint", "Redo Adjust Tint"),
        Control::Vibrance => ("Undo Adjust Vibrance", "Redo Adjust Vibrance"),
        Control::Saturation => ("Undo Adjust Saturation", "Redo Adjust Saturation"),
        _ => ("Undo Adjust", "Redo Adjust"),
    }
}

/// The layers' changes, which the retouch tools and the panel's list of layers make. None is made
/// while the crop is chosen.
impl EditState {
    /// Adds a retouch of `kind` over `area` to the active layer, after those it has, showing the
    /// layer again if it's hidden, or with no layer, to a layer made for it, Layer 1, which is
    /// active then: a step of its own named for it, as `Undo Remove`, with a number no retouch of
    /// the edit has had. Gives its number.
    pub fn add_retouch(&mut self, kind: Kind, area: Area) -> Option<u64> {
        if self.is_cropping() {
            return None;
        }
        self.commit();
        let id = self.next_retouch_id();
        let name = RetouchName::of(&kind);
        let retouch = Retouch { id, kind, area };
        let active = self.active_layer();
        match self
            .now
            .layers
            .iter_mut()
            .find(|layer| Some(layer.id) == active)
        {
            Some(layer) => {
                layer.retouches.push(retouch);
                layer.hidden = false;
            }
            None => {
                let mut layer = Layer::new(self.next_layer_id());
                layer.retouches.push(retouch);
                self.active = Some(layer.id);
                self.now.layers.push(layer);
            }
        }
        self.changed();
        self.push(Changed::Retouch(Touched::Added(name)));
        Some(id)
    }

    /// Makes an empty layer on top of the others, active: a step of its own, `Undo New Layer`.
    /// Gives its number.
    pub fn new_layer(&mut self) -> Option<u64> {
        if self.is_cropping() {
            return None;
        }
        self.commit();
        let layer = Layer::new(self.next_layer_id());
        let id = layer.id;
        self.now.layers.push(layer);
        self.active = Some(id);
        self.changed();
        self.push(Changed::Retouch(Touched::NewLayer));
        Some(id)
    }

    /// A number for a new retouch: higher than any retouch of the edit has had.
    fn next_retouch_id(&mut self) -> u64 {
        let highest = self
            .history
            .iter()
            .map(|step| &step.adjustments)
            .chain([&self.now])
            .flat_map(|adjustments| &adjustments.layers)
            .flat_map(|layer| &layer.retouches)
            .map(|retouch| retouch.id)
            .max()
            .unwrap_or(0);
        self.last_retouch_id = self.last_retouch_id.max(highest) + 1;
        self.last_retouch_id
    }

    /// A number for a new layer: higher than any layer of the edit has had.
    fn next_layer_id(&mut self) -> u64 {
        let highest = self
            .history
            .iter()
            .map(|step| &step.adjustments)
            .chain([&self.now])
            .flat_map(|adjustments| &adjustments.layers)
            .map(|layer| layer.id)
            .max()
            .unwrap_or(0);
        self.last_layer_id = self.last_layer_id.max(highest) + 1;
        self.last_layer_id
    }

    /// Where the layer numbered `id` is among the edit's, unless the crop is chosen, while the
    /// layers wait.
    fn layer_at(&self, id: u64) -> Option<usize> {
        if self.is_cropping() {
            return None;
        }
        self.now.layers.iter().position(|layer| layer.id == id)
    }

    /// Where the retouch numbered `id` is: its layer's place among the edit's, and its own in
    /// that layer, unless the crop is chosen.
    fn retouch_at(&self, id: u64) -> Option<(usize, usize)> {
        if self.is_cropping() {
            return None;
        }
        self.now.layers.iter().enumerate().find_map(|(at, layer)| {
            let place = layer
                .retouches
                .iter()
                .position(|retouch| retouch.id == id)?;
            Some((at, place))
        })
    }

    /// Changes the layers as `change` does, as a step of its own, `touched`, if that changes
    /// them. Says whether it did.
    fn change_layers(&mut self, touched: Touched, change: impl FnOnce(&mut Vec<Layer>)) -> bool {
        self.commit();
        let was = self.now.layers.clone();
        change(&mut self.now.layers);
        if self.now.layers == was {
            return false;
        }
        self.changed();
        self.push(Changed::Retouch(touched));
        true
    }

    /// Changes the retouch numbered `id` as `change` does, as a step of its own, `touched`, if
    /// that changes it. Says whether it did.
    fn change_retouch(
        &mut self,
        id: u64,
        touched: Touched,
        change: impl FnOnce(&mut Retouch),
    ) -> bool {
        let Some((at, place)) = self.retouch_at(id) else {
            return false;
        };
        self.change_layers(touched, |layers| change(&mut layers[at].retouches[place]))
    }

    /// Deletes the retouch numbered `id`, its layer staying, empty or not, as a step of its own,
    /// as `Undo Delete Blur`. Says whether it did.
    pub fn remove_retouch(&mut self, id: u64) -> bool {
        let Some((at, place)) = self.retouch_at(id) else {
            return false;
        };
        let name = RetouchName::of(&self.now.layers[at].retouches[place].kind);
        self.change_layers(Touched::Deleted(name), |layers| {
            layers[at].retouches.remove(place);
        })
    }

    /// Deletes the layer numbered `id`, with its retouches, as a step of its own, `Undo Delete
    /// Layer`. Says whether it did.
    pub fn remove_layer(&mut self, id: u64) -> bool {
        let Some(at) = self.layer_at(id) else {
            return false;
        };
        self.change_layers(Touched::DeletedLayer, |layers| {
            layers.remove(at);
        })
    }

    /// Hides the layer numbered `id`, with `hidden`, so its retouches change nothing of the
    /// photo, or shows it again: a step of its own, as `Undo Hide Layer`. Says whether it
    /// changed.
    pub fn set_hidden(&mut self, id: u64, hidden: bool) -> bool {
        let Some(at) = self.layer_at(id) else {
            return false;
        };
        let touched = if hidden {
            Touched::HiddenLayer
        } else {
            Touched::ShownLayer
        };
        self.change_layers(touched, |layers| layers[at].hidden = hidden)
    }

    /// Names the layer numbered `id` `name`, its spaces at either end left out, or with no name,
    /// lets it go by its number again: a step of its own, `Undo Rename Layer`. Says whether it
    /// changed.
    pub fn rename_layer(&mut self, id: u64, name: &str) -> bool {
        let Some(at) = self.layer_at(id) else {
            return false;
        };
        let name = Some(name.trim().to_owned()).filter(|name| !name.is_empty());
        self.change_layers(Touched::Renamed, |layers| layers[at].name = name)
    }

    /// Moves the layer numbered `id` to `to` among the layers, counted from the first made, the
    /// others making way: its retouches are made after those of the layers before it there. A
    /// step of its own, `Undo Move Layer`. Says whether it moved.
    pub fn move_layer(&mut self, id: u64, to: usize) -> bool {
        let Some(at) = self.layer_at(id) else {
            return false;
        };
        let to = to.min(self.now.layers.len() - 1);
        if to == at {
            return false;
        }
        self.change_layers(Touched::MovedLayer, |layers| {
            let layer = layers.remove(at);
            layers.insert(to, layer);
        })
    }

    /// Makes the layer numbered `id` again, just above it, active, with numbers of its own for it
    /// and its retouches, called after it with ` copy`: a step of its own, `Undo Duplicate
    /// Layer`. Gives the copy's number.
    pub fn duplicate_layer(&mut self, id: u64) -> Option<u64> {
        let at = self.layer_at(id)?;
        self.commit();
        let mut copy = self.now.layers[at].clone();
        copy.name = Some(format!("{} copy", copy.label()));
        copy.id = self.next_layer_id();
        for retouch in &mut copy.retouches {
            retouch.id = self.next_retouch_id();
        }
        let copy_id = copy.id;
        self.now.layers.insert(at + 1, copy);
        self.active = Some(copy_id);
        self.changed();
        self.push(Changed::Retouch(Touched::DuplicatedLayer));
        Some(copy_id)
    }

    /// Whether the layer numbered `id` can be merged into the one under it: there's one, and
    /// neither is hidden, which would show or hide retouches.
    pub fn can_merge_down(&self, id: u64) -> bool {
        self.layer_at(id).is_some_and(|at| {
            at > 0 && !self.now.layers[at].hidden && !self.now.layers[at - 1].hidden
        })
    }

    /// Puts the retouches of the layer numbered `id` into the layer under it, after its own, so
    /// they're made as before, and deletes it, the layer under it active: a step of its own,
    /// `Undo Merge Down`. Says whether it did, which it can't where
    /// [`EditState::can_merge_down`] says so.
    pub fn merge_down(&mut self, id: u64) -> bool {
        if !self.can_merge_down(id) {
            return false;
        }
        let Some(at) = self.layer_at(id) else {
            return false;
        };
        self.active = Some(self.now.layers[at - 1].id);
        self.change_layers(Touched::MergedDown, |layers| {
            let merged = layers.remove(at);
            layers[at - 1].retouches.extend(merged.retouches);
        })
    }

    /// Makes the retouch numbered `id` again, just after it in its layer, with a number of its
    /// own: a step of its own, as `Undo Duplicate Blur`. Gives the copy's number.
    pub fn duplicate_retouch(&mut self, id: u64) -> Option<u64> {
        let (at, place) = self.retouch_at(id)?;
        self.commit();
        let mut copy = self.now.layers[at].retouches[place].clone();
        copy.id = self.next_retouch_id();
        let copy_id = copy.id;
        let name = RetouchName::of(&copy.kind);
        self.now.layers[at].retouches.insert(place + 1, copy);
        self.changed();
        self.push(Changed::Retouch(Touched::Duplicated(name)));
        Some(copy_id)
    }

    /// Gives the retouch numbered `id` the effect `kind` in place of its own, keeping its area: a
    /// step of its own, as `Undo Change to Pixelate`. Says whether it changed, which one of the
    /// same effect doesn't.
    pub fn change_kind(&mut self, id: u64, kind: Kind) -> bool {
        let name = RetouchName::of(&kind);
        if self
            .retouch(id)
            .is_none_or(|retouch| RetouchName::of(&retouch.kind) == name)
        {
            return false;
        }
        self.change_retouch(id, Touched::ChangedTo(name), |retouch| retouch.kind = kind)
    }

    /// Adds what `selection` covers to the area of the retouch numbered `id`, with `Op::Add`, or
    /// takes it away, as one shape, so what the selection takes away of itself is its own: a step
    /// of its own, as `Undo Add to Blur` or `Undo Take from Blur`. The retouch's feather stays
    /// its own. Says whether it changed.
    pub fn reshape_retouch(&mut self, id: u64, op: Op, selection: &Area) -> bool {
        let shape = match selection.shapes.as_slice() {
            [] => return false,
            // A shape added alone is what a group of it would be.
            [(Op::Add, shape)] => shape.clone(),
            shapes => Shape::Group(shapes.into()),
        };
        let Some(name) = self
            .retouch(id)
            .map(|retouch| RetouchName::of(&retouch.kind))
        else {
            return false;
        };
        let touched = match op {
            Op::Add => Touched::AddedTo(name),
            Op::Subtract => Touched::TakenFrom(name),
        };
        self.change_retouch(id, touched, |retouch| {
            retouch.area.shapes.push((op, shape));
        })
    }

    /// Deletes every layer, as a step of its own, `Undo Reset Layers`. Says whether there were
    /// any.
    pub fn reset_layers(&mut self) -> bool {
        if self.is_cropping() || self.now.layers.is_empty() {
            return false;
        }
        self.change_layers(Touched::ResetLayers, Vec::clear)
    }

    /// The retouch numbered `id`, of a layer hidden or not, to change.
    fn retouch_mut(&mut self, id: u64) -> Option<&mut Retouch> {
        self.now
            .layers
            .iter_mut()
            .flat_map(|layer| &mut layer.retouches)
            .find(|retouch| retouch.id == id)
    }

    /// Moves `control` of the retouch numbered `id` to `value`, as its slider does, on its steps
    /// and within its range: the edit changes at once, and Undo goes back to before it once it's
    /// committed. Says whether anything changed.
    pub fn set_retouch(&mut self, id: u64, control: RetouchControl, value: f32) -> bool {
        if !value.is_finite() || self.is_cropping() {
            return false;
        }
        let value = value.clamp(0.0, 100.0).round();
        let Some(retouch) = self.retouch_mut(id) else {
            return false;
        };
        let slot = match (control, &mut retouch.kind) {
            (RetouchControl::Amount, Kind::Blur { amount }) => amount,
            (RetouchControl::Size, Kind::Pixelate { size }) => size,
            (RetouchControl::Feather, _) => {
                let feather = value / 100.0 * FEATHER_MOST;
                if retouch.area.feather == feather {
                    return false;
                }
                retouch.area.feather = feather;
                self.changed();
                return true;
            }
            _ => return false,
        };
        if *slot == value {
            return false;
        }
        *slot = value;
        self.changed();
        true
    }

    /// Where the slider of `control` of the retouch numbered `id` is, if it has one.
    pub fn retouch_value(&self, id: u64, control: RetouchControl) -> Option<f32> {
        let retouch = self.retouch(id)?;
        match (control, &retouch.kind) {
            (RetouchControl::Amount, Kind::Blur { amount }) => Some(*amount),
            (RetouchControl::Size, Kind::Pixelate { size }) => Some(*size),
            (RetouchControl::Feather, _) => Some(retouch.area.feather / FEATHER_MOST * 100.0),
            _ => None,
        }
    }

    /// Moves `control`, one of Light & Color's, of the local adjustment numbered `id` to `value`,
    /// on its slider's steps and within its range, as the panel's slider does: the edit changes at
    /// once, and Undo goes back to before it once it's committed, as `Undo Adjust Exposure`. Says
    /// whether anything changed.
    pub fn set_adjust(&mut self, id: u64, control: Control, value: f32) -> bool {
        if !value.is_finite() || self.is_cropping() {
            return false;
        }
        let (min, max) = control.range();
        let step = control.step();
        let value = ((value.clamp(min, max) / step).round() * step).clamp(min, max);
        let value = if value == 0.0 { 0.0 } else { value };
        let Some(Kind::Adjust(grade)) = self.retouch_mut(id).map(|retouch| &mut retouch.kind)
        else {
            return false;
        };
        let Some(slot) = light_and_color_slot(grade, control) else {
            return false;
        };
        if *slot == value {
            return false;
        }
        *slot = value;
        self.changed();
        true
    }

    /// Where the slider of `control` of the local adjustment numbered `id` is, if it has one.
    pub fn adjust_value(&self, id: u64, control: Control) -> Option<f32> {
        let Kind::Adjust(grade) = &self.retouch(id)?.kind else {
            return None;
        };
        light_and_color(grade, control)
    }

    /// Makes the Remove numbered `id` fill with `engine`, which fills it again, as a step of its
    /// own, as `Undo Fill with LaMa`. Says whether it did: one that fills with it already
    /// doesn't.
    pub fn set_fill_engine(&mut self, id: u64, engine: FillEngine) -> bool {
        self.change_retouch(id, Touched::FillWith(engine), |retouch| {
            if let Kind::Remove { engine: had, .. } = &mut retouch.kind {
                *had = engine;
            }
        })
    }

    /// Fills the Remove numbered `id` again, from another seed, as a step of its own,
    /// `Undo Fill Again`. Says whether it did.
    pub fn refill(&mut self, id: u64) -> bool {
        self.change_retouch(id, Touched::FillAgain, |retouch| {
            if let Kind::Remove { seed, .. } = &mut retouch.kind {
                *seed = seed.wrapping_add(1);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use imangoe_core::geometry::{Crop, Turn};
    use imangoe_core::grade::GROUPS;
    use imangoe_core::retouch::FillEngine;

    use super::*;

    /// The place of the built-in look called `name`.
    fn look(name: &str) -> usize {
        looks()
            .iter()
            .position(|look| look.name == name)
            .unwrap_or_else(|| panic!("no look called {name}"))
    }

    /// The built-in look called `name`, picked.
    fn built_in(name: &str) -> Option<Picked> {
        Some(Picked::BuiltIn(look(name)))
    }

    #[test]
    fn starts_with_nothing_changed_and_nothing_to_undo() {
        let state = EditState::default();

        assert!(!state.changes_anything());
        assert!(!state.is_unsaved(&[PathBuf::from("DSC00001.ARW")]));
        assert!(!state.can_redo());
        assert_eq!(state.undo_label(), None);
        assert_eq!(
            state.edit(),
            Edit {
                amount: 1.0,
                ..Edit::default()
            }
        );
        assert_eq!(state.value(Control::Amount), 100.0);
    }

    #[test]
    fn a_look_applies_at_its_amount_under_the_sliders() {
        let mut state = EditState::default();
        state.set(Control::Exposure, 0.5);
        state.commit();

        state.pick_look(built_in("Vivid"));
        state.set(Control::Amount, 60.0);

        let edit = state.edit();
        assert_eq!(edit.look, [looks()[look("Vivid")].grade.clone()]);
        assert!((edit.amount - 0.6).abs() < 1e-6);
        assert_eq!(edit.settings.exposure, 0.5, "the sliders stay");
        assert!(state.changes_anything());

        // At 0% a look changes nothing.
        state.set(Control::Exposure, 0.0);
        state.set(Control::Amount, 0.0);
        assert!(!state.changes_anything());
    }

    #[test]
    fn picking_a_look_sets_amount_to_100_and_keeps_the_sliders() {
        let mut state = EditState::default();
        state.pick_look(built_in("Moody"));
        state.set(Control::Amount, 40.0);
        state.set(Control::Contrast, 12.0);
        state.commit();

        state.pick_look(built_in("Mono"));

        assert_eq!(state.look(), built_in("Mono").as_ref());
        assert_eq!(state.value(Control::Amount), 100.0);
        assert_eq!(state.value(Control::Contrast), 12.0);
        // The same look again keeps its Amount.
        state.set(Control::Amount, 70.0);
        state.commit();
        state.pick_look(built_in("Mono"));
        assert_eq!(state.value(Control::Amount), 70.0);
        assert_eq!(state.undo_label(), Some("Undo Amount"));
    }

    #[test]
    fn sliders_keep_to_their_steps_and_ranges() {
        let mut state = EditState::default();

        assert!(state.set(Control::Exposure, 0.4013));
        assert_eq!(state.value(Control::Exposure), 0.4);
        assert!(!state.set(Control::Exposure, 0.399), "the same step");
        state.set(Control::Contrast, 250.0);
        assert_eq!(state.value(Control::Contrast), 100.0);
        state.set(Control::Fade, -10.0);
        assert_eq!(state.value(Control::Fade), 0.0);
        state.set(Control::Amount, 151.0);
        assert_eq!(state.value(Control::Amount), 150.0);
        // Back to the start by another way, it's zero exactly.
        state.set(Control::Exposure, -0.0001);
        assert_eq!(state.value(Control::Exposure).to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn a_drag_is_one_step_once_let_go() {
        let mut state = EditState::default();
        let version = state.version();

        for value in [5.0, 10.0, 15.0] {
            assert!(state.set(Control::Contrast, value));
        }
        assert!(state.version() > version, "the photo follows the drag");
        assert!(state.commit());
        assert!(!state.commit(), "nothing new");

        assert_eq!(state.undo_label(), Some("Undo Contrast"));
        assert!(state.undo());
        assert_eq!(state.value(Control::Contrast), 0.0);
        assert!(!state.undo());
        assert_eq!(state.redo_label(), Some("Redo Contrast"));
        assert!(state.redo());
        assert_eq!(state.value(Control::Contrast), 15.0);
        assert!(!state.redo());
    }

    #[test]
    fn a_change_not_yet_committed_is_undone_too() {
        let mut state = EditState::default();
        state.set(Control::Shadows, 30.0);

        assert_eq!(state.undo_label(), Some("Undo Shadows"));
        assert!(state.undo());

        assert_eq!(state.value(Control::Shadows), 0.0);
        assert!(state.redo());
        assert_eq!(state.value(Control::Shadows), 30.0);
    }

    #[test]
    fn a_new_change_ends_what_can_be_redone() {
        let mut state = EditState::default();
        state.set(Control::Tint, 20.0);
        state.commit();
        state.set(Control::Tint, 40.0);
        state.commit();
        state.undo();

        state.set(Control::Vibrance, 25.0);
        state.commit();

        assert!(!state.can_redo());
        assert_eq!(state.redo_label(), None);
        state.undo();
        assert_eq!(state.value(Control::Tint), 20.0);
        assert_eq!(state.value(Control::Vibrance), 0.0);
    }

    #[test]
    fn names_what_each_step_changed() {
        let mut state = EditState::default();
        state.pick_look(built_in("Warm"));
        assert_eq!(state.undo_label(), Some("Undo Look"));

        state.reset();
        assert_eq!(state.undo_label(), Some("Undo Reset"));
        assert!(!state.changes_anything());

        let previous = Adjustments {
            look: built_in("Teal & Orange"),
            amount: 80.0,
            grade: Grade {
                exposure: -0.3,
                ..Grade::default()
            },
            ..Adjustments::default()
        };
        state.apply(&previous);
        assert_eq!(state.undo_label(), Some("Undo Look"));
        state.undo();
        assert_eq!(state.redo_label(), Some("Redo Look"));
        state.redo();

        let mut several = previous.clone();
        several.grade.exposure = 0.2;
        several.grade.tint = 10.0;
        state.apply(&several);
        assert_eq!(state.undo_label(), Some("Undo Edit"));

        // A slider moved back to where it changes nothing is that slider, not a reset.
        let mut state = EditState::default();
        state.set(Control::Saturation, -40.0);
        state.commit();
        state.set(Control::Saturation, 0.0);
        state.commit();
        assert_eq!(state.undo_label(), Some("Undo Saturation"));
    }

    #[test]
    fn reset_clears_everything_as_a_step_of_its_own() {
        let mut state = EditState::default();
        state.pick_look(built_in("Sepia"));
        state.set(Control::Exposure, 1.0);
        state.commit();

        state.reset();

        assert_eq!(state.adjustments(), &Adjustments::default());
        assert!(state.undo());
        assert_eq!(state.look(), built_in("Sepia").as_ref());
        assert_eq!(state.value(Control::Exposure), 1.0);
    }

    #[test]
    fn an_edit_is_unsaved_until_saved_as_it_is() {
        let photo = [PathBuf::from("DSC00001.ARW")];
        let mut state = EditState::default();
        state.set(Control::Temperature, 30.0);
        state.commit();
        assert!(state.is_unsaved(&photo));

        let now = state.adjustments().clone();
        state.mark_saved(&now, &photo);
        assert!(!state.is_unsaved(&photo));

        state.set(Control::Temperature, 35.0);
        assert!(state.is_unsaved(&photo));
        state.undo();
        assert!(!state.is_unsaved(&photo), "back to what was saved");
        // Nothing changed, nothing to lose.
        state.reset();
        assert!(!state.is_unsaved(&photo));
    }

    #[test]
    fn an_edit_of_the_whole_shot_is_saved_once_each_format_is() {
        let (arw, hif) = (PathBuf::from("DSC00001.ARW"), PathBuf::from("DSC00001.HIF"));
        let shot = [arw.clone(), hif.clone()];
        let mut state = EditState::default();
        state.set(Control::Temperature, 30.0);
        state.commit();
        let now = state.adjustments().clone();

        // Saved of the ARW alone: the HIF of the shot has no JPEG of it yet.
        state.mark_saved(&now, std::slice::from_ref(&arw));
        assert!(!state.is_unsaved(std::slice::from_ref(&arw)));
        assert!(state.is_unsaved(&shot));
        // Then of the HIF alone, the edit as it was: both have one.
        state.mark_saved(&now, std::slice::from_ref(&hif));
        assert!(!state.is_unsaved(&shot));
        // Changed and saved of the ARW alone, the HIF's is of the edit before.
        state.set(Control::Temperature, 40.0);
        state.commit();
        let changed = state.adjustments().clone();
        state.mark_saved(&changed, std::slice::from_ref(&arw));
        assert!(state.is_unsaved(&shot));
    }

    #[test]
    fn the_original_shows_without_changing_the_edit() {
        let mut state = EditState::default();
        state.set(Control::Contrast, 20.0);
        let version = state.version();

        state.toggle_original();

        assert!(state.shows_original());
        assert_eq!(state.version(), version);
        assert!(!state.can_redo());
        state.toggle_original();
        assert!(!state.shows_original());
    }

    #[test]
    fn says_each_value_as_the_panel_shows_it() {
        assert_eq!(Control::Amount.format(100.0), "100%");
        assert_eq!(Control::Exposure.format(0.4), "+0.40");
        assert_eq!(Control::Exposure.format(-1.25), "−1.25");
        assert_eq!(Control::Exposure.format(0.0), "0.00");
        assert_eq!(Control::Exposure.format(-0.001), "0.00");
        assert_eq!(Control::Contrast.format(15.0), "+15");
        assert_eq!(Control::Contrast.format(-15.0), "−15");
        assert_eq!(Control::Contrast.format(0.0), "0");
        // A slider from 0 has no sign, and a hue is in degrees.
        assert_eq!(Control::Fade.format(8.0), "8");
        assert_eq!(Control::PalettePull.format(50.0), "50");
        assert_eq!(Control::PaletteHue(0).format(210.0), "210°");
        assert_eq!(
            Control::Grading(ToneRange::Shadows, TintSetting::Hue).format(30.0),
            "30°"
        );
        assert_eq!(
            Control::Mix(Band::Green, MixSetting::Hue).format(-20.0),
            "−20"
        );
    }

    #[test]
    fn every_look_has_a_place_in_a_group() {
        assert!(looks().iter().all(|look| GROUPS.contains(&look.group)));
    }

    #[test]
    fn every_slider_has_a_place_of_its_own() {
        let all = Control::all();
        assert_eq!(all.len(), 52);
        for (at, control) in all.iter().enumerate() {
            assert_eq!(control.index(), at, "{control:?}");
        }
    }

    #[test]
    fn the_color_mixer_moves_a_band_as_one_step_of_its_section() {
        let mut state = EditState::default();
        let green_hue = Control::Mix(Band::Green, MixSetting::Hue);

        assert!(state.set(green_hue, 40.0));
        assert!(state.set(Control::Mix(Band::Green, MixSetting::Luminance), -10.0));
        state.commit();

        let mix = state.adjustments().grade.mixer[Band::Green as usize];
        assert_eq!((mix.hue, mix.luminance), (40.0, -10.0));
        assert!(state.changes_anything());
        // Two sliders of one section are one step, named after it.
        assert_eq!(state.undo_label(), Some("Undo Color Mixer"));
        state.undo();
        assert_eq!(state.value(green_hue), 0.0);
        assert!(!state.changes_anything());
    }

    #[test]
    fn a_palette_takes_up_to_three_colors_far_apart_and_the_first_pulls() {
        let mut state = EditState::default();
        assert!(state.add_palette_color());
        let palette = &state.adjustments().grade.palette;
        assert_eq!(
            (palette.hues.as_slice(), palette.pull),
            ([30.0].as_slice(), 50.0)
        );
        assert!(state.changes_anything());
        assert_eq!(state.undo_label(), Some("Undo Palette"));

        // The next go far from those it has.
        state.set(Control::PaletteHue(0), 200.0);
        state.commit();
        assert!(state.add_palette_color());
        assert!(state.add_palette_color());
        assert!(!state.add_palette_color(), "three at most");
        assert_eq!(state.adjustments().grade.palette.hues, [200.0, 30.0, 120.0]);
        assert!(!state.set(Control::PaletteHue(5), 10.0), "no such color");

        assert!(state.remove_palette_color(0));
        assert_eq!(state.adjustments().grade.palette.hues, [30.0, 120.0]);
        assert_eq!(state.undo_label(), Some("Undo Palette"));
        state.undo();
        assert_eq!(state.adjustments().grade.palette.hues, [200.0, 30.0, 120.0]);

        // Colors without a pull or a mute change nothing.
        state.set(Control::PalettePull, 0.0);
        assert!(!state.changes_anything());
    }

    #[test]
    fn color_grading_tints_a_range_as_a_step_of_its_section() {
        let mut state = EditState::default();
        let shadows = |setting| Control::Grading(ToneRange::Shadows, setting);

        // A hue alone tints nothing.
        state.set(shadows(TintSetting::Hue), 200.0);
        assert!(!state.changes_anything());
        state.set(shadows(TintSetting::Strength), 40.0);
        state.commit();

        let tint = state.adjustments().tint(ToneRange::Shadows);
        assert_eq!((tint.hue, tint.strength), (200.0, 40.0));
        assert!(state.changes_anything());
        assert_eq!(state.undo_label(), Some("Undo Color Grading"));
        assert_eq!(
            shadows(TintSetting::Hue).section(),
            Some(Section::ColorGrading)
        );
        assert!(shadows(TintSetting::Hue).is_hue());
    }

    #[test]
    fn a_gradient_map_starts_from_two_colors_and_takes_up_to_four() {
        let mut state = EditState::default();
        assert_eq!(state.adjustments().gradient_colors(), GRADIENT_START);
        assert!(state.adjustments().grade.gradient.stops.is_empty());

        // Raising its Amount gives it the colors it starts with.
        state.set(Control::GradientAmount, 60.0);
        state.commit();
        let gradient = &state.adjustments().grade.gradient;
        assert_eq!(gradient.stops.len(), 2);
        assert_eq!((gradient.stops[0].at, gradient.stops[1].at), (0.0, 100.0));
        assert!(state.changes_anything());
        assert_eq!(state.undo_label(), Some("Undo Gradient Map"));

        // Another goes before the lightest, midway, and they stay evenly spaced.
        assert!(state.add_gradient_color());
        let stops = &state.adjustments().grade.gradient.stops;
        let ats: Vec<f32> = stops.iter().map(|stop| stop.at).collect();
        assert_eq!(ats, [0.0, 50.0, 100.0]);
        assert_eq!(stops[1].color, [0x8d, 0x81, 0x81]);
        assert!(state.add_gradient_color());
        assert!(!state.add_gradient_color(), "four at most");
        assert!(state.remove_gradient_color(1));
        assert!(state.remove_gradient_color(1));
        assert!(!state.remove_gradient_color(0), "two at least");

        // A color picked changes it at once, and is a step once committed.
        assert!(state.set_gradient_color(1, [255, 0, 0]));
        state.commit();
        assert_eq!(state.adjustments().gradient_colors()[1], [255, 0, 0]);
        state.set_keep_light(true);
        assert!(state.adjustments().grade.gradient.keep_light);
        assert_eq!(state.undo_label(), Some("Undo Gradient Map"));

        // At 0% it changes nothing.
        state.set(Control::GradientAmount, 0.0);
        assert!(!state.changes_anything());
    }

    #[test]
    fn picking_a_color_starts_a_gradient_map_at_full_amount() {
        let mut state = EditState::default();

        assert!(state.set_gradient_color(0, [0, 0, 80]));

        let gradient = &state.adjustments().grade.gradient;
        assert_eq!(gradient.amount, 100.0);
        assert_eq!(gradient.stops[0].color, [0, 0, 80]);
        assert_eq!(gradient.stops[1].color, GRADIENT_START[1]);
        assert!(state.commit());
        assert_eq!(state.undo_label(), Some("Undo Gradient Map"));
    }

    #[test]
    fn picking_the_color_a_gradient_map_starts_with_starts_it() {
        let mut state = EditState::default();

        // The color is the one it starts with, so only starting it changes anything: that's
        // still a change, which the panel commits as a step.
        assert!(state.set_gradient_color(0, GRADIENT_START[0]));

        assert_eq!(state.adjustments().grade.gradient.amount, 100.0);
        assert!(state.changes_anything());
        assert!(state.commit());
        assert_eq!(state.undo_label(), Some("Undo Gradient Map"));
        // Picked again, it changes nothing.
        assert!(!state.set_gradient_color(0, GRADIENT_START[0]));
    }

    #[test]
    fn curves_are_steps_of_their_own_and_a_straight_one_is_none() {
        let mut state = EditState::default();
        let s_curve = vec![[0.0, 0.0], [64.0, 52.0], [192.0, 204.0], [255.0, 255.0]];

        assert!(state.set_curve(Channel::Rgb, s_curve.clone()));
        assert!(state.set_curve(Channel::Blue, vec![[0.0, 28.0], [255.0, 222.0]]));
        state.commit();

        assert_eq!(state.adjustments().curve(Channel::Rgb), s_curve.as_slice());
        assert!(state.changes_anything());
        assert_eq!(state.undo_label(), Some("Undo Curves"));

        // A curve back on the straight line is none.
        assert!(state.set_curve(
            Channel::Rgb,
            vec![[0.0, 0.0], [128.0, 128.2], [255.0, 255.0]]
        ));
        assert!(state.adjustments().curve(Channel::Rgb).is_empty());
        assert!(!state.set_curve(Channel::Red, vec![[0.0, 0.0], [255.0, 255.0]]));
    }

    #[test]
    fn a_look_at_nothing_changes_nothing_even_with_curves() {
        let mut state = EditState::default();
        let dramatic = looks()
            .iter()
            .position(|look| look.name == "Dramatic")
            .unwrap();
        state.pick_look(Some(Picked::BuiltIn(dramatic)));
        assert!(state.changes_anything());

        state.set(Control::Amount, 0.0);

        assert!(!state.changes_anything());
        assert!(!state.is_unsaved(&[PathBuf::from("DSC00001.ARW")]));
    }

    #[test]
    fn the_vignette_and_grain_are_steps_of_their_own_and_shapes_alone_change_nothing() {
        let mut state = EditState::default();
        assert_eq!(state.value(Control::VignetteSize), 50.0);
        assert_eq!(state.value(Control::VignetteFeather), 50.0);
        assert_eq!(state.value(Control::GrainSize), 0.0);

        state.set(Control::VignetteSize, 80.0);
        state.set(Control::VignetteFeather, 20.0);
        assert!(!state.changes_anything(), "a vignette's shape without one");
        state.set(Control::VignetteAmount, -30.0);
        state.commit();
        assert!(state.changes_anything());
        assert_eq!(state.undo_label(), Some("Undo Vignette"));
        assert_eq!(state.adjustments().grade.vignette.size, 80.0);

        state.set(Control::GrainAmount, 25.0);
        state.set(Control::GrainSize, 60.0);
        state.commit();
        assert_eq!(state.undo_label(), Some("Undo Grain"));
        assert_eq!(Control::VignetteAmount.format(-30.0), "−30");
        assert_eq!(Control::VignetteFeather.format(20.0), "20");
        assert_eq!(Control::GrainSize.default_value(), 0.0);
        state.undo();
        state.undo();
        assert!(!state.changes_anything());
        assert_eq!(state.value(Control::VignetteSize), 50.0);
    }

    #[test]
    fn a_look_of_my_own_applies_its_grades_as_they_were_picked() {
        let mut state = EditState::default();
        let grades: Arc<[Grade]> = vec![
            looks()[look("Moody")].grade.clone(),
            Grade {
                exposure: 0.5,
                ..Grade::default()
            },
        ]
        .into();
        let mine = Picked::Mine {
            id: 7,
            grades: grades.clone(),
        };

        state.pick_look(Some(mine.clone()));
        state.set(Control::Amount, 50.0);

        assert_eq!(state.look(), Some(&mine));
        assert_eq!(state.undo_label(), Some("Undo Amount"));
        let edit = state.edit();
        assert_eq!(edit.look, grades.to_vec());
        assert_eq!(edit.grades()[1].exposure, 0.25, "each grade at the Amount");
        assert_eq!(state.undo_label(), Some("Undo Amount"));
        state.commit();
        state.undo();
        state.undo();
        assert_eq!(state.look(), None);
        assert_eq!(state.redo_label(), Some("Redo Look"));
    }

    /// An edit of `grade` alone, without a look.
    fn of(grade: Grade) -> Adjustments {
        Adjustments {
            grade,
            ..Adjustments::default()
        }
    }

    #[test]
    fn a_section_changes_the_photo_as_grading_goes_by_it() {
        let mut shape_only = Grade::default();
        shape_only.vignette.size = 80.0;
        shape_only.grain.size = 40.0;
        let mut colors_only = Grade::default();
        colors_only.palette.hues = vec![30.0, 200.0];
        let mut balance_only = Grade::default();
        balance_only.grading.balance = 40.0;
        let mut stops_only = Grade::default();
        stops_only.gradient.stops = spaced(&GRADIENT_START);
        let nothing = [
            (PanelSection::Effects, shape_only),
            (PanelSection::Palette, colors_only),
            (PanelSection::ColorGrading, balance_only),
            (PanelSection::GradientMap, stops_only),
        ];
        for (section, grade) in nothing {
            let edit = of(grade);
            assert!(!edit.section_changes(section), "{section:?}");
            assert!(!edit.changes_anything(), "{section:?}");
            assert!(edit.section_summary(section).is_empty(), "{section:?}");
            // There's something to reset all the same.
            assert!(!edit.section_is_default(section), "{section:?}");
        }

        let mut grade = Grade {
            fade: 10.0,
            saturation: -20.0,
            ..Grade::default()
        };
        grade.mixer[Band::Aqua as usize].luminance = 5.0;
        grade.palette.hues = vec![200.0];
        grade.palette.mute = 30.0;
        grade.grading.midtones.strength = 10.0;
        grade.gradient.stops = spaced(&GRADIENT_START);
        grade.gradient.amount = 40.0;
        grade.curves.green = vec![[0.0, 10.0], [255.0, 255.0]];
        grade.grain.amount = 15.0;
        for section in PanelSection::ALL {
            // Each section alone changes the photo as the whole edit says it does.
            let mut only = grade.clone();
            for other in PanelSection::ALL
                .into_iter()
                .filter(|&other| other != section)
            {
                other.reset(&mut only);
            }
            let edit = of(only);
            assert!(edit.section_changes(section), "{section:?}");
            assert!(edit.changes_anything(), "{section:?}");
            assert!(!edit.section_summary(section).is_empty(), "{section:?}");
            // And the others, at their start, change nothing.
            for other in PanelSection::ALL
                .into_iter()
                .filter(|&other| other != section)
            {
                assert!(!edit.section_changes(other), "{other:?} in {section:?}");
                assert!(edit.section_is_default(other), "{other:?} in {section:?}");
            }
        }
    }

    #[test]
    fn every_setting_is_in_a_section() {
        use imangoe_core::grade::{Curves, GradientMap, Grading, Mix, Palette};
        let tint = Tint {
            hue: 1.0,
            strength: 1.0,
        };
        let bent = vec![[0.0, 1.0], [255.0, 255.0]];
        // Every field named, so one added later has to be given a section here.
        let mut everything = Grade {
            exposure: 1.0,
            contrast: 1.0,
            highlights: 1.0,
            shadows: 1.0,
            fade: 1.0,
            temperature: 1.0,
            tint: 1.0,
            vibrance: 1.0,
            saturation: 1.0,
            mixer: [Mix {
                hue: 1.0,
                saturation: 1.0,
                luminance: 1.0,
            }; 8],
            palette: Palette {
                hues: vec![1.0],
                pull: 1.0,
                mute: 1.0,
            },
            grading: Grading {
                shadows: tint,
                midtones: tint,
                highlights: tint,
                balance: 1.0,
            },
            gradient: GradientMap {
                stops: spaced(&GRADIENT_START),
                amount: 1.0,
                keep_light: true,
            },
            curves: Curves {
                rgb: bent.clone(),
                red: bent.clone(),
                green: bent.clone(),
                blue: bent,
            },
            vignette: Vignette {
                amount: 1.0,
                size: 1.0,
                feather: 1.0,
            },
            grain: Grain {
                amount: 1.0,
                size: 1.0,
            },
        };
        for section in PanelSection::ALL {
            assert!(!of(everything.clone()).section_is_default(section));
            section.reset(&mut everything);
        }
        assert_eq!(everything, Grade::default());
    }

    #[test]
    fn a_closed_section_sums_up_what_it_changes() {
        let mut grade = Grade {
            exposure: 0.4,
            contrast: 12.0,
            highlights: -25.0,
            temperature: 6.0,
            ..Grade::default()
        };
        grade.mixer[Band::Orange as usize].saturation = -10.0;
        grade.mixer[Band::Blue as usize].hue = -8.0;
        grade.palette.hues = vec![30.0, 210.0];
        grade.palette.pull = 50.0;
        grade.grading.shadows = Tint {
            hue: 205.0,
            strength: 25.0,
        };
        grade.grading.balance = 10.0;
        grade.gradient.stops = spaced(&GRADIENT_START);
        grade.gradient.amount = 60.0;
        grade.gradient.keep_light = true;
        grade.curves.rgb = vec![[0.0, 0.0], [64.0, 50.0], [255.0, 255.0]];
        grade.curves.blue = vec![[0.0, 20.0], [255.0, 240.0]];
        grade.vignette.amount = -20.0;
        let edit = of(grade);
        let says = |section| summary_text(&edit.section_summary(section));

        assert_eq!(
            says(PanelSection::Light),
            "Exposure +0.40 · Contrast +12 · Highlights −25"
        );
        assert_eq!(says(PanelSection::Color), "Temperature +6");
        assert_eq!(says(PanelSection::ColorMixer), "Orange · Blue");
        assert_eq!(
            edit.section_summary(PanelSection::ColorMixer)[0].swatches,
            [Swatch::Band(Band::Orange)]
        );
        assert_eq!(says(PanelSection::Palette), "Pull 50");
        assert_eq!(
            edit.section_summary(PanelSection::Palette)[0].swatches,
            [Swatch::Hue(30.0), Swatch::Hue(210.0)]
        );
        assert_eq!(says(PanelSection::ColorGrading), "Shadows 25 · Balance +10");
        assert_eq!(
            says(PanelSection::GradientMap),
            "Amount 60 · Keeps the light"
        );
        assert_eq!(
            edit.section_summary(PanelSection::GradientMap)[0].swatches,
            [Swatch::Gradient(GRADIENT_START.to_vec())]
        );
        assert_eq!(says(PanelSection::Curves), "RGB, Blue");
        assert_eq!(says(PanelSection::Effects), "Vignette −20");
    }

    #[test]
    fn a_section_resets_alone_as_a_step_of_its_own() {
        let mut state = EditState::default();
        state.pick_look(built_in("Moody"));
        state.set(Control::Exposure, 0.5);
        state.set(Control::Fade, 20.0);
        state.set(Control::Saturation, 30.0);
        state.commit();
        state.set(Control::VignetteSize, 70.0);
        state.commit();

        assert!(state.reset_section(PanelSection::Light));

        let now = state.adjustments();
        assert_eq!((now.grade.exposure, now.grade.fade), (0.0, 0.0));
        assert_eq!(now.grade.saturation, 30.0, "Color stays");
        assert_eq!(now.look, built_in("Moody"), "the look stays");
        assert!(now.section_is_default(PanelSection::Light));
        assert_eq!(state.undo_label(), Some("Undo Reset Light"));
        // A section where it starts has nothing to reset.
        assert!(!state.reset_section(PanelSection::Light));
        assert!(!state.reset_section(PanelSection::Curves));
        // The vignette's shape alone changes nothing, but resets.
        assert!(state.reset_section(PanelSection::Effects));
        assert_eq!(state.value(Control::VignetteSize), 50.0);
        assert_eq!(state.undo_label(), Some("Undo Reset Effects"));

        state.undo();
        state.undo();
        assert_eq!(state.value(Control::Exposure), 0.5);
        assert_eq!(state.value(Control::VignetteSize), 70.0);
        assert_eq!(state.redo_label(), Some("Redo Reset Light"));

        // A section's reset is named alike in its menu and in the Edit menu.
        for section in PanelSection::ALL {
            let (undo, redo) = section.reset_labels();
            assert_eq!(undo, format!("Undo Reset {}", section.menu_title()));
            assert_eq!(redo, format!("Redo Reset {}", section.menu_title()));
        }
    }

    #[test]
    fn a_look_tried_shows_in_place_of_the_edit_until_the_edit_changes() {
        let mut state = EditState::default();
        state.set(Control::Contrast, 20.0);
        state.commit();
        let edit = state.edit();
        let version = state.version();

        // Tried, a look shows as picking it would make the edit: at 100%, the sliders kept.
        let tried = state.adjustments().with_look(built_in("Mono"));
        assert!(state.preview(Some(tried.clone())));

        assert!(state.is_previewing());
        assert!(state.version() > version, "the photo is graded again");
        assert_eq!(state.shown_edit(), tried.edit());
        assert_eq!(state.shown_edit().settings.contrast, 20.0);
        // The edit, its history and whether it's saved stay as they were.
        assert_eq!(state.edit(), edit);
        assert_eq!(state.undo_label(), Some("Undo Contrast"));
        assert!(
            !state.preview(Some(tried)),
            "the same again changes nothing"
        );

        // The edit tried is the edit: nothing to show in its place.
        assert!(state.preview(Some(state.adjustments().clone())));
        assert!(!state.is_previewing());
        assert_eq!(state.shown_edit(), edit);

        // No look at all shows the photo as the sliders alone have it, and nothing at all as it
        // is.
        let mut state = EditState::default();
        state.pick_look(built_in("Sepia"));
        assert!(state.preview(Some(state.adjustments().with_look(None))));
        assert!(state.changes_anything());
        assert!(!state.showing().changes());
        assert!(state.preview(None));
        assert!(state.showing().changes());

        // Any change to the edit ends the preview.
        state.preview(Some(state.adjustments().with_look(built_in("Vivid"))));
        state.set(Control::Tint, 10.0);
        assert!(!state.is_previewing());
        assert_eq!(state.shown_edit(), state.edit());
    }

    /// The left half of the photo kept, turned as it is.
    fn left_half(geometry: Geometry) -> Geometry {
        Geometry {
            crop: Crop {
                right: 0.5,
                ..Crop::WHOLE
            },
            ..geometry
        }
    }

    #[test]
    fn what_the_crop_tool_does_is_one_step_once_applied() {
        let mut state = EditState::default();
        state.set(Control::Exposure, 0.5);
        state.commit();

        assert!(state.start_crop());
        assert!(state.is_cropping());
        state.set_geometry(left_half(Geometry::default()));
        state.rotate(true);
        // Nothing is a step yet: Undo would take back what the tool did so far.
        assert_eq!(state.undo_label(), Some("Undo Crop"));
        assert!(state.changes_anything());
        assert!(state.apply_crop());

        assert!(!state.is_cropping());
        assert_eq!(state.undo_label(), Some("Undo Crop"));
        assert_eq!(state.geometry().turn, Turn::new(1, false));
        assert_eq!(state.value(Control::Exposure), 0.5, "the rest stays");
        state.undo();
        assert!(state.geometry().is_identity());
        assert_eq!(state.undo_label(), Some("Undo Exposure"));
        assert_eq!(state.redo_label(), Some("Redo Crop"));
    }

    #[test]
    fn cancelling_the_crop_tool_takes_back_what_it_did() {
        let mut state = EditState::default();
        state.rotate(true);
        let rotated = state.geometry();
        assert_eq!(state.undo_label(), Some("Undo Rotate"));

        state.start_crop();
        state.set_geometry(left_half(rotated));
        state.flip(true);
        assert!(state.cancel_crop());

        assert!(!state.is_cropping());
        assert_eq!(state.geometry(), rotated);
        assert_eq!(state.undo_label(), Some("Undo Rotate"));
        assert!(!state.can_redo());
        // Closed without a change, it takes no step.
        state.start_crop();
        assert!(state.apply_crop());
        assert_eq!(state.undo_label(), Some("Undo Rotate"));
    }

    #[test]
    fn a_turn_or_a_mirror_outside_the_tool_is_a_step_named_for_it() {
        let mut state = EditState::default();
        state.set_geometry(left_half(Geometry::default()));
        state.commit();
        assert_eq!(state.undo_label(), Some("Undo Crop"));

        state.rotate(false);
        assert_eq!(state.undo_label(), Some("Undo Rotate"));
        // The crop turns with the photo: what was its left half is its bottom half now.
        let crop = state.geometry().crop;
        assert!(
            (crop.top - 0.5).abs() < 1e-12 && crop.bottom == 1.0,
            "{crop:?}"
        );
        state.flip(false);
        assert_eq!(state.undo_label(), Some("Undo Flip"));
        assert!(state.reset_geometry());
        assert_eq!(state.undo_label(), Some("Undo Reset Crop"));
        assert!(state.geometry().is_identity());
        assert!(!state.reset_geometry(), "nothing to reset");
        state.undo();
        assert!(state.geometry().turn.is_mirrored());
    }

    #[test]
    fn full_photo_uncrops_keeping_the_turn_a_step_of_its_own_or_of_the_tools() {
        let mut state = EditState::default();
        state.rotate(true);
        state.flip(true);
        let turn = state.geometry().turn;
        state.set_geometry(left_half(state.geometry()));
        state.commit();

        // Outside the tool, a step of its own.
        assert!(state.uncrop());
        assert!(state.geometry().crop.is_whole());
        assert_eq!(state.geometry().turn, turn, "turned and mirrored still");
        assert_eq!(state.undo_label(), Some("Undo Full Photo"));
        assert!(!state.uncrop(), "nothing left to uncrop");
        state.undo();
        assert!(!state.geometry().crop.is_whole());
        assert_eq!(state.redo_label(), Some("Redo Full Photo"));

        // In the tool, part of its step, which Cancel takes back.
        let cropped = state.geometry();
        state.start_crop();
        assert!(state.uncrop());
        assert!(state.geometry().crop.is_whole());
        assert!(state.cancel_crop());
        assert_eq!(state.geometry(), cropped);
        // Applied, the tool's step is named for what changed.
        state.start_crop();
        state.uncrop();
        state.apply_crop();
        assert_eq!(state.undo_label(), Some("Undo Crop"));
        assert_eq!(state.geometry().turn, turn);
    }

    #[test]
    fn the_geometry_changes_the_photo_but_not_its_colors() {
        let mut state = EditState::default();
        let colors = state.showing().colors;

        state.rotate(true);

        assert!(state.changes_anything());
        assert!(!state.changes_colors(), "nothing to save as a look");
        assert!(state.is_unsaved(&[PathBuf::from("DSC00001.ARW")]));
        let showing = state.showing();
        assert!(!showing.graded);
        assert_eq!(showing.colors, colors, "the colors are as they were");
        assert_eq!(showing.geometry, state.geometry());
        assert!(showing.changes());
        assert!(state.showing().changes());
        // The look and the sliders leave it as it is.
        state.pick_look(built_in("Mono"));
        assert_eq!(state.geometry().turn, Turn::new(1, false));
        assert!(state.showing().colors > colors);
        // Reset Edit puts it back upright with the rest.
        state.reset();
        assert!(state.geometry().is_identity());
    }

    #[test]
    fn while_the_crop_is_chosen_the_photo_shows_whole_without_its_vignette() {
        let mut state = EditState::default();
        state.set(Control::VignetteAmount, -40.0);
        state.commit();
        state.set_geometry(left_half(Geometry::default()).rotated(true));
        // The original shows in the edit's frame, which showing still gives.
        state.toggle_original();
        assert!(state.shows_original());
        assert_eq!(state.showing().geometry, state.geometry());
        let colors = state.showing().colors;

        state.start_crop();

        let showing = state.showing();
        assert!(!state.shows_original(), "the photo as edited, to crop");
        assert_eq!(showing.geometry, state.geometry().uncropped());
        assert!(
            !showing.vignette && !showing.graded,
            "a vignette alone hides"
        );
        // A drag of the crop changes neither the colors nor what the photo is made of.
        state.set_geometry(Geometry {
            crop: Crop {
                left: 0.25,
                ..state.geometry().crop
            },
            ..state.geometry()
        });
        assert_eq!(state.showing().geometry, showing.geometry);
        assert_eq!(state.showing().colors, colors);
        // The original waits for the crop.
        state.toggle_original();
        assert!(!state.shows_original());
        state.apply_crop();
        let showing = state.showing();
        assert!(showing.vignette && showing.graded);
        assert_eq!(showing.geometry, state.geometry());
    }

    #[test]
    fn while_the_crop_is_chosen_the_colors_wait() {
        let mut state = EditState::default();
        state.set(Control::Exposure, 0.5);
        state.commit();
        state.start_crop();
        state.set_geometry(left_half(Geometry::default()));

        // Nothing but the crop changes, nor does a slider let go make what the tool did a step.
        assert!(!state.set(Control::Exposure, 1.0));
        assert!(!state.commit());
        state.pick_look(built_in("Mono"));
        state.reset();
        assert!(!state.reset_section(PanelSection::Light));
        assert!(!state.add_palette_color());
        assert!(!state.set_gradient_color(0, [10, 20, 30]));
        assert!(!state.set_curve(Channel::Rgb, vec![[0.0, 20.0], [255.0, 255.0]]));
        let tried = state.adjustments().with_look(built_in("Vivid"));
        assert!(!state.preview(Some(tried)));
        assert_eq!(state.value(Control::Exposure), 0.5);
        assert_eq!(state.look(), None);
        assert!(!state.geometry().is_identity());

        // So Cancel still takes back all the tool did.
        state.cancel_crop();
        assert!(state.geometry().is_identity());
        assert_eq!(state.undo_label(), Some("Undo Exposure"));
        assert!(state.set(Control::Exposure, 1.0), "the colors move again");
    }

    #[test]
    fn cancelling_the_crop_puts_the_history_back_as_the_tool_found_it() {
        let mut state = EditState::default();
        state.pick_look(built_in("Mono"));
        state.undo();
        assert_eq!(state.redo_label(), Some("Redo Look"));
        state.start_crop();
        state.set_geometry(left_half(Geometry::default()));
        // Undo makes what the tool did a step and takes it back, which Redo would do again.
        state.undo();
        assert!(state.geometry().is_identity());
        assert_eq!(state.redo_label(), Some("Redo Crop"));
        state.set_geometry(left_half(Geometry::default()).rotated(true));

        state.cancel_crop();

        assert!(state.geometry().is_identity());
        assert_eq!(state.redo_label(), Some("Redo Look"));
        state.redo();
        assert_eq!(state.look(), built_in("Mono").as_ref());
    }

    #[test]
    fn previous_carries_the_colors_and_leaves_the_photo_as_it_lies() {
        let mut state = EditState::default();
        state.rotate(true);
        let previous = Adjustments {
            look: built_in("Mono"),
            geometry: left_half(Geometry::default()),
            ..Adjustments::default()
        };

        state.apply(&previous);

        assert_eq!(state.look(), built_in("Mono").as_ref());
        assert_eq!(state.geometry().turn, Turn::new(1, false));
        assert!(state.geometry().crop.is_whole());
        assert_eq!(previous.colors().geometry, Geometry::default());
        // A look tried keeps it too.
        let tried = state.adjustments().with_look(built_in("Vivid"));
        assert_eq!(tried.geometry, state.geometry());
    }

    /// A square area from `(left, top)` to `(right, bottom)`, parts of the photo.
    fn square(left: f32, top: f32, right: f32, bottom: f32) -> Area {
        Area::lasso([[left, top], [right, top], [right, bottom], [left, bottom]])
    }

    fn blur() -> Kind {
        Kind::Blur { amount: 40.0 }
    }

    #[test]
    fn each_retouch_added_or_deleted_is_a_step_named_for_it() {
        let mut state = EditState::default();

        let remove = state.add_retouch(
            Kind::Remove {
                seed: 1,
                engine: FillEngine::BuiltIn,
            },
            square(0.1, 0.1, 0.2, 0.2),
        );
        let blur = state.add_retouch(blur(), square(0.5, 0.5, 0.7, 0.7));

        let (remove, blur) = (remove.unwrap(), blur.unwrap());
        assert_ne!(remove, blur);
        assert_eq!(state.retouches().len(), 2);
        assert_eq!(state.undo_label(), Some("Undo Blur"));
        assert!(state.changes_anything());
        assert!(!state.changes_colors(), "a retouch is no color");
        assert!(state.edit().retouches.iter().any(|made| made.id == remove));

        assert!(state.remove_retouch(blur));
        assert_eq!(state.undo_label(), Some("Undo Delete Blur"));
        state.undo();
        assert_eq!(state.retouches().len(), 2);
        assert_eq!(state.redo_label(), Some("Redo Delete Blur"));
        state.undo();
        state.undo();
        assert_eq!(state.redo_label(), Some("Redo Remove"));
        assert!(!state.changes_anything());
        // A retouch added after an undo takes a number of its own still.
        let pixelate = state.add_retouch(Kind::Pixelate { size: 20.0 }, square(0.0, 0.0, 0.5, 0.5));
        assert_eq!(state.undo_label(), Some("Undo Pixelate"));
        assert!(pixelate.is_some_and(|id| id != remove));
    }

    #[test]
    fn a_retouchs_slider_is_a_step_once_let_go_and_fill_again_is_one_of_its_own() {
        let mut state = EditState::default();
        let blur = state
            .add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4))
            .unwrap();
        let remove = state
            .add_retouch(
                Kind::Remove {
                    seed: 1,
                    engine: FillEngine::BuiltIn,
                },
                square(0.5, 0.5, 0.6, 0.6),
            )
            .unwrap();

        assert!(state.set_retouch(blur, RetouchControl::Amount, 60.4));
        assert!(!state.retouches_committed(), "dragged, not yet a step");
        assert!(state.set_retouch(blur, RetouchControl::Amount, 75.0));
        assert_eq!(
            state.retouch_value(blur, RetouchControl::Amount),
            Some(75.0)
        );
        assert!(
            !state.set_retouch(blur, RetouchControl::Size, 30.0),
            "a blur has no size"
        );
        assert!(state.commit());
        assert!(state.retouches_committed());
        assert_eq!(state.undo_label(), Some("Undo Blur Amount"));

        assert!(state.set_retouch(blur, RetouchControl::Feather, 50.0));
        state.commit();
        assert_eq!(state.undo_label(), Some("Undo Feather"));
        assert_eq!(state.retouches()[0].area.feather, 0.005);

        assert!(state.refill(remove));
        assert_eq!(state.undo_label(), Some("Undo Fill Again"));
        assert_eq!(
            state.retouches()[1].kind,
            Kind::Remove {
                seed: 2,
                engine: FillEngine::BuiltIn,
            }
        );
        assert!(!state.refill(blur), "a blur has nothing to fill");
        state.undo();
        assert_eq!(
            state.retouches()[1].kind,
            Kind::Remove {
                seed: 1,
                engine: FillEngine::BuiltIn,
            }
        );
        state.undo();
        state.undo();
        assert_eq!(
            state.retouch_value(blur, RetouchControl::Amount),
            Some(40.0)
        );
    }

    #[test]
    fn a_remove_given_another_fill_is_a_step_of_its_own() {
        let mut state = EditState::default();
        let remove = |engine| Kind::Remove { seed: 3, engine };
        let id = state
            .add_retouch(remove(FillEngine::Lama), square(0.5, 0.5, 0.6, 0.6))
            .unwrap();
        let blur = state
            .add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4))
            .unwrap();

        assert!(state.set_fill_engine(id, FillEngine::BuiltIn));
        assert_eq!(state.undo_label(), Some("Undo Fill with Built-in"));
        let kind = |state: &EditState| state.retouch(id).unwrap().kind.clone();
        assert_eq!(kind(&state), remove(FillEngine::BuiltIn), "its seed kept");
        assert!(!state.set_fill_engine(id, FillEngine::BuiltIn), "it has it");
        assert!(
            !state.set_fill_engine(blur, FillEngine::Lama),
            "nothing to fill"
        );
        assert!(state.set_fill_engine(id, FillEngine::Lama));
        assert_eq!(state.undo_label(), Some("Undo Fill with LaMa"));

        state.undo();
        state.undo();
        assert_eq!(kind(&state), remove(FillEngine::Lama));
        assert_eq!(state.redo_label(), Some("Redo Fill with Built-in"));
    }

    #[test]
    fn retouches_stay_with_the_photo_through_looks_and_go_with_reset() {
        let mut state = EditState::default();
        state.add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4));
        let retouches = state.retouches().to_vec();

        // A look tried, or picked, keeps them; Previous keeps the photo's own.
        let tried = state.adjustments().with_look(built_in("Mono"));
        assert_eq!(tried.retouches(), retouches);
        state.pick_look(built_in("Mono"));
        assert_eq!(state.retouches(), retouches);
        let previous = Adjustments {
            look: built_in("Vivid"),
            ..Adjustments::default()
        };
        state.apply(&previous);
        assert_eq!(state.retouches(), retouches);
        // What Previous carries from it has none, as a look saved has none.
        assert!(state.adjustments().colors().layers.is_empty());

        // Reset clears them, as a step Undo takes back.
        state.reset();
        assert!(state.retouches().is_empty());
        assert_eq!(state.undo_label(), Some("Undo Reset"));
        state.undo();
        assert_eq!(state.retouches(), retouches);
    }

    #[test]
    fn a_hidden_layer_changes_nothing_of_the_photo_but_stays_in_the_edit() {
        let mut state = EditState::default();
        state.add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4));
        let layer = state.active_layer().unwrap();
        let photo = [PathBuf::from("DSC00001.ARW")];
        let saved = state.adjustments().clone();
        state.mark_saved(&saved, &photo);
        assert!(!state.is_unsaved(&photo));

        assert!(state.set_hidden(layer, true));

        assert_eq!(state.undo_label(), Some("Undo Hide Layer"));
        assert!(
            state.edit().retouches.is_empty(),
            "not graded, filled or saved"
        );
        assert_eq!(state.layers().len(), 1, "still in the edit");
        assert!(state.layers()[0].hidden);
        assert_eq!(state.showing().retouches, None, "the photo shows as it is");
        assert!(state.changes_anything(), "leaving would lose it");
        assert!(state.is_unsaved(&photo), "saved shown");
        assert!(!state.set_hidden(layer, true), "hidden already");
        // Shown again, a step of its own.
        assert!(state.set_hidden(layer, false));
        assert_eq!(state.undo_label(), Some("Undo Show Layer"));
        assert_eq!(state.retouches().len(), 1);
        assert!(state.showing().retouches.is_some());
        state.undo();
        assert!(state.layers()[0].hidden);
        assert_eq!(state.redo_label(), Some("Redo Show Layer"));
    }

    #[test]
    fn a_retouch_number_is_never_given_twice() {
        let mut state = EditState::default();
        let first = state
            .add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4))
            .unwrap();
        let second = state
            .add_retouch(blur(), square(0.5, 0.5, 0.6, 0.6))
            .unwrap();
        assert!(second > first);
        // Undone, then gone from the history as a new step replaces Redo's.
        state.undo();
        state.set(Control::Exposure, 0.5);
        state.commit();
        assert_eq!(state.redo_label(), None);
        let third = state
            .add_retouch(blur(), square(0.5, 0.5, 0.6, 0.6))
            .unwrap();
        assert!(third > second, "{third} after {second}");
        let copy = state.duplicate_retouch(first).unwrap();
        assert!(copy > third);
        // Nor a layer's.
        let layer = state.new_layer().unwrap();
        state.undo();
        state.set(Control::Exposure, 0.7);
        state.commit();
        let next = state.new_layer().unwrap();
        assert!(next > layer, "{next} after {layer}");
    }

    #[test]
    fn a_remove_over_a_layer_hidden_is_filled_without_it_and_shown_again_as_before() {
        // A photo of 600 by 400, where the blur reaches the Remove.
        let size = (600, 400);
        let chain = |state: &EditState| imangoe_core::retouch::chain(&state.edit().retouches, size);
        let mut state = EditState::default();
        state.add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4));
        let blurred = state.active_layer().unwrap();
        state.new_layer();
        let remove = state
            .add_retouch(
                Kind::Remove {
                    seed: 1,
                    engine: FillEngine::BuiltIn,
                },
                square(0.2, 0.2, 0.3, 0.3),
            )
            .unwrap();
        let with_blur = chain(&state);

        // Its patch is kept by what's made before it: hidden, the blur makes nothing.
        state.set_hidden(blurred, true);
        let alone = imangoe_core::retouch::chain(&[state.retouch(remove).unwrap().clone()], size);
        assert_eq!(chain(&state), alone);
        assert_ne!(alone[0], with_blur[1]);
        // Shown again, it's the patch it had.
        state.set_hidden(blurred, false);
        assert_eq!(chain(&state), with_blur);
        // A layer above it changes nothing of it, hidden or not.
        let above = state.new_layer().unwrap();
        state.add_retouch(Kind::Pixelate { size: 20.0 }, square(0.5, 0.5, 0.9, 0.9));
        state.set_hidden(above, true);
        assert_eq!(chain(&state), with_blur);
    }

    #[test]
    fn a_layer_renamed_moved_duplicated_or_given_another_effect_is_a_step_named_for_it() {
        let mut state = EditState::default();
        let blur = state
            .add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4))
            .unwrap();
        let first = state.active_layer().unwrap();
        let second = state.new_layer().unwrap();
        let remove = state
            .add_retouch(
                Kind::Remove {
                    seed: 1,
                    engine: FillEngine::BuiltIn,
                },
                square(0.5, 0.5, 0.6, 0.6),
            )
            .unwrap();
        let order = |state: &EditState| -> Vec<u64> {
            state.layers().iter().map(|layer| layer.id).collect()
        };

        // Named, it goes by its name; with none, by its number again.
        assert!(state.rename_layer(first, "  Face  "));
        assert_eq!(state.undo_label(), Some("Undo Rename Layer"));
        assert_eq!(state.layer(first).unwrap().label(), "Face");
        assert!(!state.rename_layer(first, "Face"), "named so already");
        assert!(state.rename_layer(first, " "));
        assert_eq!(state.layer(first).unwrap().label(), "Layer 1");
        state.undo();
        assert_eq!(state.layer(first).unwrap().label(), "Face");

        // Moved over the second, its retouches are made after the Remove.
        assert!(state.move_layer(first, 1));
        assert_eq!(state.undo_label(), Some("Undo Move Layer"));
        assert_eq!(order(&state), [second, first]);
        let made: Vec<u64> = state.retouches().iter().map(|retouch| retouch.id).collect();
        assert_eq!(made, [remove, blur]);
        assert!(!state.move_layer(first, 5), "the last already");

        // Duplicated, a copy just above it, active, named after it, with numbers of its own.
        let copy = state.duplicate_layer(first).unwrap();
        assert_eq!(state.undo_label(), Some("Undo Duplicate Layer"));
        assert_eq!(order(&state), [second, first, copy]);
        assert_eq!(state.active_layer(), Some(copy));
        let layers = state.layers();
        assert_eq!(layers[2].label(), "Face copy");
        let copied = layers[2].retouches[0].clone();
        assert!(copied.id != blur && copied.id != remove);
        assert_eq!(copied.area, layers[1].retouches[0].area);

        // A retouch given another effect keeps its area.
        let pixelate = Kind::Pixelate {
            size: PIXELATE_START,
        };
        assert!(state.change_kind(copied.id, pixelate.clone()));
        assert_eq!(state.undo_label(), Some("Undo Change to Pixelate"));
        assert_eq!(state.retouch(copied.id).unwrap().kind, pixelate);
        assert_eq!(state.retouch(copied.id).unwrap().area, copied.area);
        assert!(
            !state.change_kind(copied.id, Kind::Pixelate { size: 70.0 }),
            "a pixelate already"
        );
        // Duplicated alone, a retouch's copy is just after it, in its layer.
        let again = state.duplicate_retouch(blur).unwrap();
        assert_eq!(state.undo_label(), Some("Undo Duplicate Blur"));
        assert_eq!(state.layer(first).unwrap().number_of(again), Some(2));

        // While the crop is chosen, the layers wait.
        state.start_crop();
        assert!(!state.set_hidden(first, true));
        assert!(!state.rename_layer(first, "Other"));
        assert!(!state.move_layer(first, 0));
        assert_eq!(state.duplicate_layer(first), None);
        assert_eq!(state.new_layer(), None);
        assert!(!state.merge_down(copy));
        assert!(!state.remove_layer(first));
        assert!(!state.change_kind(
            blur,
            Kind::Remove {
                seed: 1,
                engine: FillEngine::BuiltIn,
            }
        ));
        state.cancel_crop();
    }

    #[test]
    fn retouches_go_into_the_active_layer_the_first_making_layer_1() {
        let mut state = EditState::default();
        assert_eq!(state.active_layer(), None);
        let blurred = state
            .add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4))
            .unwrap();
        let first = state.active_layer().expect("a layer made for it");
        assert_eq!(state.layer(first).unwrap().label(), "Layer 1");
        assert_eq!(state.undo_label(), Some("Undo Blur"));
        let remove = state
            .add_retouch(
                Kind::Remove {
                    seed: 1,
                    engine: FillEngine::BuiltIn,
                },
                square(0.5, 0.5, 0.6, 0.6),
            )
            .unwrap();
        assert_eq!(state.layers().len(), 1, "into the same layer");
        let layer = state.layer(first).unwrap();
        assert_eq!(layer.contents(), "1 blur · 1 remove");
        assert_eq!(layer.number_of(remove), Some(2));

        // A new layer, empty, on top, active: the next retouch goes into it.
        let second = state.new_layer().unwrap();
        assert_eq!(state.undo_label(), Some("Undo New Layer"));
        assert_eq!(state.active_layer(), Some(second));
        assert_eq!(state.layer(second).unwrap().label(), "Layer 2");
        assert_eq!(state.layer(second).unwrap().contents(), "Empty");
        let pixelate = state
            .add_retouch(Kind::Pixelate { size: 20.0 }, square(0.7, 0.7, 0.9, 0.9))
            .unwrap();
        assert_eq!(state.layer_of(pixelate).unwrap().id, second);
        // Made active again, the first takes the next, and the retouches are made layer by
        // layer.
        assert!(state.set_active_layer(first));
        assert!(!state.set_active_layer(first), "active already");
        let another = state
            .add_retouch(blur(), square(0.2, 0.6, 0.3, 0.7))
            .unwrap();
        assert_eq!(state.layer_of(another).unwrap().id, first);
        let made: Vec<u64> = state.retouches().iter().map(|retouch| retouch.id).collect();
        assert_eq!(made, [blurred, remove, another, pixelate]);

        // Undone away, the top layer is active; redone, it's active again.
        state.set_active_layer(second);
        state.undo();
        state.undo();
        state.undo();
        assert_eq!(state.layers().len(), 1);
        assert_eq!(state.active_layer(), Some(first));
        state.redo();
        assert_eq!(state.active_layer(), Some(second));
    }

    #[test]
    fn a_retouch_made_in_a_hidden_layer_shows_it_again_in_the_same_step() {
        let mut state = EditState::default();
        state.add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4));
        let layer = state.active_layer().unwrap();
        state.set_hidden(layer, true);

        state.add_retouch(Kind::Pixelate { size: 20.0 }, square(0.5, 0.5, 0.6, 0.6));

        assert!(!state.layers()[0].hidden);
        assert_eq!(state.retouches().len(), 2);
        assert_eq!(state.undo_label(), Some("Undo Pixelate"));
        state.undo();
        assert!(state.layers()[0].hidden, "hidden again, as it was");
    }

    #[test]
    fn an_empty_layer_changes_nothing_and_a_layer_keeps_until_deleted() {
        let photo = [PathBuf::from("a.png")];
        let mut state = EditState::default();
        state.new_layer();
        assert!(!state.changes_anything());
        assert!(!state.is_unsaved(&photo));
        assert_eq!(state.showing().retouches, None);
        // Saved with a retouch, then given an empty layer, it's saved still.
        let blur = state
            .add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4))
            .unwrap();
        state.mark_saved(&state.adjustments().clone(), &photo);
        state.new_layer();
        assert!(!state.is_unsaved(&photo));

        // Its last retouch deleted, a layer stays, empty.
        let layer = state.layer_of(blur).unwrap().id;
        assert!(state.remove_retouch(blur));
        assert_eq!(state.undo_label(), Some("Undo Delete Blur"));
        assert_eq!(state.layer(layer).unwrap().contents(), "Empty");
        // Deleted, a layer takes its retouches with it.
        state.undo();
        assert!(state.remove_layer(layer));
        assert_eq!(state.undo_label(), Some("Undo Delete Layer"));
        assert!(state.retouches().is_empty());
        assert!(state.layer(layer).is_none());
    }

    #[test]
    fn merge_down_keeps_the_retouches_in_turn_and_waits_for_hidden_layers() {
        let mut state = EditState::default();
        state.add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4));
        let first = state.active_layer().unwrap();
        let second = state.new_layer().unwrap();
        state.add_retouch(
            Kind::Remove {
                seed: 1,
                engine: FillEngine::BuiltIn,
            },
            square(0.5, 0.5, 0.6, 0.6),
        );
        let before = state.retouches();
        assert!(!state.can_merge_down(first), "none under it");
        state.set_hidden(first, true);
        assert!(!state.can_merge_down(second), "the one under it hidden");
        state.undo();

        assert!(state.merge_down(second));

        assert_eq!(state.undo_label(), Some("Undo Merge Down"));
        assert_eq!(state.layers().len(), 1);
        assert_eq!(
            state.retouches(),
            before,
            "made as before, so filled as before"
        );
        assert_eq!(state.active_layer(), Some(first));
        assert_eq!(state.layer(first).unwrap().contents(), "1 blur · 1 remove");
        state.undo();
        assert_eq!(state.layers().len(), 2);
    }

    #[test]
    fn a_layers_area_is_each_of_its_retouches_added_whole() {
        let mut state = EditState::default();
        state.add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4));
        let mut cut = square(0.6, 0.1, 0.9, 0.4);
        cut.shapes
            .push((Op::Subtract, square(0.7, 0.2, 0.8, 0.3).shapes[0].1.clone()));
        state.add_retouch(Kind::Pixelate { size: 20.0 }, cut);

        let area = state.layers()[0].area().unwrap();

        assert_eq!(area.shapes.len(), 2);
        assert!(matches!(area.shapes[0], (Op::Add, Shape::Lasso(_))));
        assert!(matches!(&area.shapes[1], (Op::Add, Shape::Group(group)) if group.len() == 2));
        assert_eq!(Layer::new(9).area(), None);
    }

    #[test]
    fn a_selection_added_to_a_layer_or_taken_from_it_goes_as_one_shape() {
        let mut state = EditState::default();
        let blur = state
            .add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4))
            .unwrap();

        // A lasso alone goes as it is.
        assert!(state.reshape_retouch(blur, Op::Add, &square(0.5, 0.5, 0.6, 0.6)));
        assert_eq!(state.undo_label(), Some("Undo Add to Blur"));
        // One with a part taken away of its own goes as a group, which keeps that part its own.
        let mut cut = square(0.6, 0.1, 0.9, 0.4);
        cut.shapes
            .push((Op::Subtract, square(0.7, 0.2, 0.8, 0.3).shapes[0].1.clone()));
        cut.feather = 0.005;
        assert!(state.reshape_retouch(blur, Op::Subtract, &cut));
        assert_eq!(state.undo_label(), Some("Undo Take from Blur"));

        let area = &state.retouch(blur).unwrap().area;
        assert_eq!(area.shapes.len(), 3);
        assert!(matches!(area.shapes[1], (Op::Add, Shape::Lasso(_))));
        assert!(matches!(&area.shapes[2], (Op::Subtract, Shape::Group(group)) if group.len() == 2));
        assert_eq!(
            area.feather, 0.0,
            "the retouch's feather, not the selection's"
        );
        assert!(
            !state.reshape_retouch(blur, Op::Add, &Area::default()),
            "nothing selected"
        );
        state.undo();
        let area = &state.retouch(blur).unwrap().area;
        assert_eq!(area.shapes.len(), 2);
    }

    #[test]
    fn reset_layers_deletes_them_all_as_one_step() {
        let mut state = EditState::default();
        state.add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4));
        state.add_retouch(
            Kind::Remove {
                seed: 1,
                engine: FillEngine::BuiltIn,
            },
            square(0.5, 0.5, 0.6, 0.6),
        );
        state.set(Control::Exposure, 0.5);
        state.commit();

        assert!(state.reset_layers());

        assert!(state.layers().is_empty());
        assert_eq!(state.value(Control::Exposure), 0.5, "the rest stays");
        assert_eq!(state.undo_label(), Some("Undo Reset Layers"));
        assert!(!state.reset_layers(), "none left");
        state.undo();
        assert_eq!(state.layers().len(), 1);
        assert_eq!(state.retouches().len(), 2);
    }

    #[test]
    fn the_photo_shows_its_retouches_by_their_version_the_crop_chosen_too() {
        let mut state = EditState::default();
        assert_eq!(state.showing().retouches, None);
        assert!(!state.showing().changes());

        state.add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4));
        let first = state.showing().retouches.expect("a version");
        assert!(state.showing().changes());
        assert!(!state.showing().graded, "graded by no colors");
        // A color changes nothing of them, nor does a look tried.
        state.set(Control::Exposure, 1.0);
        state.commit();
        assert_eq!(state.showing().retouches, Some(first));
        state.preview(Some(state.adjustments().with_look(built_in("Mono"))));
        assert_eq!(state.showing().retouches, Some(first));
        state.preview(None);
        // Another retouch shows another version, and they show while the crop is chosen.
        state.add_retouch(Kind::Pixelate { size: 10.0 }, square(0.5, 0.5, 0.9, 0.9));
        let second = state.showing().retouches.expect("a version");
        assert_ne!(second, first);
        state.start_crop();
        assert_eq!(state.showing().retouches, Some(second));
        assert_eq!(state.add_retouch(blur(), square(0.0, 0.0, 0.1, 0.1)), None);
        state.cancel_crop();
        state.undo();
        state.undo();
        assert_ne!(state.showing().retouches, Some(second));
    }

    #[test]
    fn a_retouch_tool_opens_in_place_of_the_crop_which_it_applies() {
        let mut state = EditState::default();
        assert!(state.start_tool(Tool::Lasso));
        assert_eq!(state.retouch_tool(), Some(Tool::Lasso));
        assert!(!state.is_cropping());
        assert!(!state.start_tool(Tool::Lasso), "open already");
        assert!(
            !state.start_tool(Tool::Crop),
            "the crop opens as it always has"
        );

        // The crop opened takes its place; the Lasso opened again applies the crop.
        assert!(state.start_crop());
        assert_eq!(state.retouch_tool(), None);
        state.rotate(true);
        assert!(state.start_tool(Tool::Lasso));
        assert!(!state.is_cropping());
        assert_eq!(state.undo_label(), Some("Undo Rotate"));
        assert!(!state.geometry().is_identity());

        // With it open, the colors change, and retouches are made, as without it.
        assert!(state.set(Control::Exposure, 1.0));
        assert!(
            state
                .add_retouch(blur(), square(0.1, 0.1, 0.3, 0.3))
                .is_some()
        );
        assert_eq!(state.undo_label(), Some("Undo Blur"));
        assert!(state.close_tool());
        assert!(!state.close_tool());
        assert_eq!(state.retouch_tool(), None);
    }

    #[test]
    fn the_brush_has_finer_steps_when_small_and_brackets_step_it() {
        assert_eq!(brush_radius(100.0), BRUSH_MOST);
        assert!((brush_radius(BRUSH_START) - 0.004).abs() < 1e-7);
        assert!(brush_radius(1.0) > 0.0);
        assert_eq!(brush_radius(0.0), brush_radius(1.0), "never less than 1");

        assert_eq!(brush_resized(20.0, true), 23.0);
        assert_eq!(brush_resized(23.0, false), 20.0);
        // At least one each way, within 1 to 100.
        assert_eq!(brush_resized(2.0, true), 3.0);
        assert_eq!(brush_resized(2.0, false), 1.0);
        assert_eq!(brush_resized(1.0, false), 1.0);
        assert_eq!(brush_resized(95.0, true), 100.0);
        assert!(Tool::Heal.retouches() && Tool::Heal.brushes());
        assert!(Tool::Lasso.retouches() && !Tool::Lasso.brushes());
        assert!(Tool::Wand.retouches() && !Tool::Wand.brushes());
        assert!(!Tool::Crop.retouches());
    }

    #[test]
    fn a_local_adjustment_moves_its_light_and_color_as_steps_named_for_them() {
        let mut state = EditState::default();
        let adjust = state
            .add_retouch(Kind::Adjust(Box::default()), square(0.1, 0.1, 0.4, 0.4))
            .unwrap();
        assert_eq!(state.undo_label(), Some("Undo Adjust"));
        assert_eq!(state.adjust_value(adjust, Control::Exposure), Some(0.0));

        assert!(state.set_adjust(adjust, Control::Exposure, 1.0));
        assert!(
            !state.set_adjust(adjust, Control::Amount, 50.0),
            "Light & Color alone"
        );
        assert!(state.commit());
        assert_eq!(state.undo_label(), Some("Undo Adjust Exposure"));
        assert!(state.set_adjust(adjust, Control::Saturation, -30.0));
        assert!(state.commit());
        assert_eq!(state.undo_label(), Some("Undo Adjust Saturation"));
        assert_eq!(state.adjust_value(adjust, Control::Exposure), Some(1.0));
        assert!(!state.changes_colors(), "the edit's own colors stay");
        assert!(state.changes_anything());

        state.undo();
        assert_eq!(state.adjust_value(adjust, Control::Saturation), Some(0.0));
        assert_eq!(state.redo_label(), Some("Redo Adjust Saturation"));
        assert!(state.remove_retouch(adjust));
        assert_eq!(state.undo_label(), Some("Undo Delete Adjust"));
    }

    #[test]
    fn a_retouch_is_listed_with_its_setting() {
        let mut state = EditState::default();
        state.add_retouch(
            Kind::Remove {
                seed: 1,
                engine: FillEngine::BuiltIn,
            },
            square(0.1, 0.1, 0.2, 0.2),
        );
        state.add_retouch(blur(), square(0.1, 0.1, 0.2, 0.2));
        state.add_retouch(Kind::Pixelate { size: 20.0 }, square(0.1, 0.1, 0.2, 0.2));
        state.add_retouch(Kind::Adjust(Box::default()), square(0.1, 0.1, 0.2, 0.2));

        let labels: Vec<String> = state.retouches().iter().map(retouch_label).collect();

        assert_eq!(labels, ["Remove", "Blur 40", "Pixelate 20", "Adjust"]);
        assert_eq!(feather_of(FEATHER_START), 0.001);
        assert_eq!(feather_of(200.0), FEATHER_MOST);
    }

    #[test]
    fn an_edit_of_retouches_alone_is_unsaved_until_saved_as_it_is() {
        let photo = [PathBuf::from("a.png")];
        let mut state = EditState::default();
        let blur = state
            .add_retouch(blur(), square(0.1, 0.1, 0.4, 0.4))
            .unwrap();
        assert!(state.is_unsaved(&photo));

        state.mark_saved(&state.adjustments().clone(), &photo);
        assert!(!state.is_unsaved(&photo));
        state.set_retouch(blur, RetouchControl::Amount, 80.0);
        state.commit();
        assert!(state.is_unsaved(&photo));
    }
}
