//! Color grading, for the viewer's edit mode: the settings of its panel, the looks made of them,
//! what they make of a photo's colors, and the JPEGs of a graded photo.
//!
//! A [`Grade`] holds every setting of the panel; the default changes nothing. An [`Edit`] is a
//! look at an amount, with the panel's settings on top: a built-in look is a grade of its own,
//! and a look the user saved the grades of the edit it was saved from, applied in turn. It has
//! the photo's [`Geometry`] too: how it's turned, mirrored and cropped, which a look never
//! carries. A [`Pipeline`] works out what each color becomes under an edit: through a [`Lut`]
//! for the picture on screen, which is quick, or pixel by pixel for a JPEG, which is exact.
//! Vignette and grain, which depend on where a pixel is in the frame, the photo turned and
//! cropped, come after either. A grade goes to and from JSON with `serde`, as the app keeps the
//! looks the user saves.
//!
//! Each color goes through these in order: white balance, in linear light; exposure, contrast,
//! highlights and shadows, on its luminance, keeping its hue and saturation; the color mixer, the
//! palette pull, vibrance and saturation, in OKLab; then color grading, the gradient map, curves
//! and fade, on display values. It's a port of the JavaScript prototype the looks were tuned
//! with, and `tests/fixtures/grade-reference.txt` holds what that made of each look.

mod color;
mod effects;
mod looks;
mod lut;
mod pipeline;
mod save;
mod stage;

use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;
use crate::parallel;
use crate::retouch::Retouch;

pub use looks::{GROUPS, Look, looks};
pub use lut::{ChannelOrder, Histogram, Lut};
pub use pipeline::Pipeline;
pub use save::{edit_name, edit_name_in, edited_jpeg, save_jpeg};

/// The OKLab color of the display color `rgb`, 8 bits a channel, as the grades work colors out:
/// its lightness, from 0 for black to 1 for white, then its green to red and blue to yellow
/// components.
pub(crate) fn oklab_of(rgb: [u8; 3]) -> [f64; 3] {
    color::oklab(rgb.map(|level| pipeline::DECODED[usize::from(level)]))
}

/// A color of the color mixer, in the order they go round the color wheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Band {
    Red,
    Orange,
    Yellow,
    Green,
    Aqua,
    Blue,
    Purple,
    Magenta,
}

impl Band {
    pub const ALL: [Self; 8] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Aqua,
        Self::Blue,
        Self::Purple,
        Self::Magenta,
    ];

    /// The band's color at full saturation, as displayed: the band is centered on its hue.
    fn color(self) -> [f64; 3] {
        match self {
            Self::Red => [1.0, 0.0, 0.0],
            Self::Orange => [1.0, 0.5, 0.0],
            Self::Yellow => [1.0, 1.0, 0.0],
            Self::Green => [0.0, 1.0, 0.0],
            Self::Aqua => [0.0, 1.0, 1.0],
            Self::Blue => [0.0, 0.0, 1.0],
            Self::Purple => [0.5, 0.0, 1.0],
            Self::Magenta => [1.0, 0.0, 1.0],
        }
    }
}

/// One band of the color mixer, each setting from −100 to 100: `hue` turns the band's colors up
/// to 30° toward the next band, or the one before for negative, `saturation` makes them richer or
/// greyer, and `luminance` lighter or darker.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mix {
    pub hue: f32,
    pub saturation: f32,
    pub luminance: f32,
}

/// A tint of color grading: a hue on a color wheel, 0 red, 120 green, 240 blue, and its
/// strength, 0 to 100.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tint {
    pub hue: f32,
    pub strength: f32,
}

/// Color grading: a tint each for the shadows, the midtones and the highlights, and `balance`,
/// −100 to 100, which moves the split between them toward the highlights for positive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grading {
    pub shadows: Tint,
    pub midtones: Tint,
    pub highlights: Tint,
    pub balance: f32,
}

/// The palette pull: every color's hue moves toward the nearest of `hues`, colors on a color
/// wheel, by `pull`, 0 to 100, and colors far from all of them lose saturation by `mute`, 0 to
/// 100. Without hues it does nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Palette {
    pub hues: Vec<f32>,
    pub pull: f32,
    pub mute: f32,
}

/// A color of a gradient map, where it is from dark, 0, to light, 100.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub at: f32,
    /// As displayed, red, green and blue.
    pub color: [u8; 3],
}

/// The gradient map: each pixel takes the color of the `stops` its lightness falls on, blended
/// with its own by `amount`, 0 to 100. With `keep_light`, it takes only their hue and saturation,
/// keeping its own lightness, so the photo's contrast stays. With fewer than two stops it does
/// nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GradientMap {
    pub stops: Vec<Stop>,
    pub amount: f32,
    pub keep_light: bool,
}

/// The vignette: the corners darker, for a negative `amount`, or lighter, from −100 to 100.
/// `size`, 0 to 100, is how far in from the corners it reaches, and `feather`, 0 to 100, how
/// gently it comes in; at 50 each, as the built-in looks have them, it starts a third of the way
/// out to the corners.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vignette {
    pub amount: f32,
    pub size: f32,
    pub feather: f32,
}

impl Default for Vignette {
    fn default() -> Self {
        Self {
            amount: 0.0,
            size: 50.0,
            feather: 50.0,
        }
    }
}

/// Film grain: `amount`, 0 to 100, and `size`, 0 to 100, from grain of about a pixel of the
/// photo's full size, as the built-in looks have it, to grain eight times as large.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grain {
    pub amount: f32,
    pub size: f32,
}

/// Curves, as points from 0 to 255 each way: `rgb` for the three channels, then each alone. A
/// curve of fewer than two points is the straight line.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curves {
    pub rgb: Vec<[f32; 2]>,
    pub red: Vec<[f32; 2]>,
    pub green: Vec<[f32; 2]>,
    pub blue: Vec<[f32; 2]>,
}

/// A curve of [`Curves`] worked out as grading works it out, for drawing: a monotone cubic
/// through its points, flat past the first and last.
pub struct Curve(Option<color::Spline>);

impl Curve {
    /// The curve through `points`, from 0 to 255 each way, in any order; the straight line for
    /// fewer than two.
    pub fn new(points: &[[f32; 2]]) -> Self {
        Self(stage::curve_spline(points))
    }

    /// What the curve makes of the level `x`, both from 0 to 255.
    pub fn at(&self, x: f32) -> f32 {
        match &self.0 {
            Some(spline) => (spline.at(f64::from(x) / 255.0).clamp(0.0, 1.0) * 255.0) as f32,
            None => x.clamp(0.0, 255.0),
        }
    }
}

/// Every setting of the edit panel. The default changes nothing; each slider's 0 is where it
/// changes nothing, but for the vignette's size and feather, which shape a vignette there is.
///
/// As JSON, a setting where it starts is left out, and one missing is taken to be there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grade {
    /// In stops, −3 to 3.
    #[serde(skip_serializing_if = "is_default")]
    pub exposure: f32,
    /// −100 to 100, as the sliders here are where nothing else is said.
    #[serde(skip_serializing_if = "is_default")]
    pub contrast: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub highlights: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub shadows: f32,
    /// Lifts the blacks, 0 to 100.
    #[serde(skip_serializing_if = "is_default")]
    pub fade: f32,
    /// Warmer for positive and bluer for negative, white moving along the black-body line.
    #[serde(skip_serializing_if = "is_default")]
    pub temperature: f32,
    /// Toward magenta for positive, green for negative.
    #[serde(skip_serializing_if = "is_default")]
    pub tint: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub vibrance: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub saturation: f32,
    /// A band for each [`Band`], in its order.
    #[serde(skip_serializing_if = "is_default")]
    pub mixer: [Mix; 8],
    #[serde(skip_serializing_if = "is_default")]
    pub palette: Palette,
    #[serde(skip_serializing_if = "is_default")]
    pub grading: Grading,
    #[serde(skip_serializing_if = "is_default")]
    pub gradient: GradientMap,
    #[serde(skip_serializing_if = "is_default")]
    pub curves: Curves,
    #[serde(skip_serializing_if = "is_default")]
    pub vignette: Vignette,
    #[serde(skip_serializing_if = "is_default")]
    pub grain: Grain,
}

/// Whether `value` is where its kind starts, so its JSON can leave it out.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Grade {
    /// Its Light & Color alone, as a local adjustment takes: Exposure, Contrast, Highlights,
    /// Shadows, Fade, Temperature, Tint, Vibrance and Saturation, every other setting where it
    /// starts.
    pub fn light_and_color(&self) -> Self {
        Self {
            exposure: self.exposure,
            contrast: self.contrast,
            highlights: self.highlights,
            shadows: self.shadows,
            fade: self.fade,
            temperature: self.temperature,
            tint: self.tint,
            vibrance: self.vibrance,
            saturation: self.saturation,
            ..Self::default()
        }
    }

    /// The grade at `amount`, 1 being as it is: each setting moved that far from where it changes
    /// nothing, as far as its slider goes. Curves move toward the straight line, the palette's
    /// pull and mute, the gradient map's amount, and the vignette's and the grain's scale too;
    /// hues, colors and the vignette's and the grain's shape stay.
    pub fn scaled(&self, amount: f32) -> Self {
        let both = |value: f32| (value * amount).clamp(-100.0, 100.0);
        let one = |value: f32| (value * amount).clamp(0.0, 100.0);
        let tint = |tint: Tint| Tint {
            hue: tint.hue,
            strength: one(tint.strength),
        };
        let curve = |points: &[[f32; 2]]| -> Vec<[f32; 2]> {
            points
                .iter()
                .map(|&[x, y]| [x, (x + (y - x) * amount).clamp(0.0, 255.0)])
                .collect()
        };
        Self {
            exposure: (self.exposure * amount).clamp(-3.0, 3.0),
            contrast: both(self.contrast),
            highlights: both(self.highlights),
            shadows: both(self.shadows),
            fade: one(self.fade),
            temperature: both(self.temperature),
            tint: both(self.tint),
            vibrance: both(self.vibrance),
            saturation: both(self.saturation),
            mixer: self.mixer.map(|mix| Mix {
                hue: both(mix.hue),
                saturation: both(mix.saturation),
                luminance: both(mix.luminance),
            }),
            palette: Palette {
                hues: self.palette.hues.clone(),
                pull: one(self.palette.pull),
                mute: one(self.palette.mute),
            },
            grading: Grading {
                shadows: tint(self.grading.shadows),
                midtones: tint(self.grading.midtones),
                highlights: tint(self.grading.highlights),
                balance: both(self.grading.balance),
            },
            gradient: GradientMap {
                stops: self.gradient.stops.clone(),
                amount: one(self.gradient.amount),
                keep_light: self.gradient.keep_light,
            },
            curves: Curves {
                rgb: curve(&self.curves.rgb),
                red: curve(&self.curves.red),
                green: curve(&self.curves.green),
                blue: curve(&self.curves.blue),
            },
            vignette: Vignette {
                amount: both(self.vignette.amount),
                ..self.vignette
            },
            grain: Grain {
                amount: one(self.grain.amount),
                ..self.grain
            },
        }
    }

    /// The grade with each setting within its slider's range, and each hue on the color wheel,
    /// as a grade read from a file may not be.
    pub fn clamped(&self) -> Self {
        let within = |value: f32, min: f32, max: f32| {
            if value.is_nan() {
                0.0
            } else {
                value.clamp(min, max)
            }
        };
        let both = |value: f32| within(value, -100.0, 100.0);
        let one = |value: f32| within(value, 0.0, 100.0);
        let hue = |value: f32| {
            if value.is_finite() {
                value.rem_euclid(360.0)
            } else {
                0.0
            }
        };
        let tint = |tint: Tint| Tint {
            hue: hue(tint.hue),
            strength: one(tint.strength),
        };
        let curve = |points: &[[f32; 2]]| -> Vec<[f32; 2]> {
            points
                .iter()
                .map(|point| point.map(|level| within(level, 0.0, 255.0)))
                .collect()
        };
        Self {
            exposure: within(self.exposure, -3.0, 3.0),
            contrast: both(self.contrast),
            highlights: both(self.highlights),
            shadows: both(self.shadows),
            fade: one(self.fade),
            temperature: both(self.temperature),
            tint: both(self.tint),
            vibrance: both(self.vibrance),
            saturation: both(self.saturation),
            mixer: self.mixer.map(|mix| Mix {
                hue: both(mix.hue),
                saturation: both(mix.saturation),
                luminance: both(mix.luminance),
            }),
            palette: Palette {
                hues: self.palette.hues.iter().map(|&each| hue(each)).collect(),
                pull: one(self.palette.pull),
                mute: one(self.palette.mute),
            },
            grading: Grading {
                shadows: tint(self.grading.shadows),
                midtones: tint(self.grading.midtones),
                highlights: tint(self.grading.highlights),
                balance: both(self.grading.balance),
            },
            gradient: GradientMap {
                stops: self
                    .gradient
                    .stops
                    .iter()
                    .map(|stop| Stop {
                        at: one(stop.at),
                        color: stop.color,
                    })
                    .collect(),
                amount: one(self.gradient.amount),
                keep_light: self.gradient.keep_light,
            },
            curves: Curves {
                rgb: curve(&self.curves.rgb),
                red: curve(&self.curves.red),
                green: curve(&self.curves.green),
                blue: curve(&self.curves.blue),
            },
            vignette: Vignette {
                amount: both(self.vignette.amount),
                size: one(self.vignette.size),
                feather: one(self.vignette.feather),
            },
            grain: Grain {
                amount: one(self.grain.amount),
                size: one(self.grain.size),
            },
        }
    }
}

/// What the edit panel says: a look at an amount, the panel's own settings on top of it, how the
/// photo is turned, mirrored and cropped, and the retouches made of it before all that.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Edit {
    /// The look picked, as it's made: the grades it applies in turn, none without a look. A
    /// built-in look is one grade; a look the user saved has those of the edit it was saved from.
    pub look: Vec<Grade>,
    /// How strong the look is: 1 as it's made, from 0 to 1.5.
    pub amount: f32,
    /// The panel's own settings.
    pub settings: Grade,
    /// How the photo is turned, mirrored and cropped: the frame the colors are worked out in.
    pub geometry: Geometry,
    /// What's made of parts of the photo, upright, in turn, before it's turned and graded, which
    /// grading ignores.
    pub retouches: Vec<Retouch>,
}

impl Edit {
    /// `look` as it's made, and nothing else.
    pub fn look(look: Grade) -> Self {
        Self {
            look: vec![look],
            amount: 1.0,
            settings: Grade::default(),
            geometry: Geometry::default(),
            retouches: Vec::new(),
        }
    }

    /// The grades it applies to each color, in order: the look's at its amount, unless that's 0,
    /// then the panel's settings. A look at 0% does nothing, the shape of its vignette and grain
    /// included, as in [`Edit::as_look`].
    pub fn grades(&self) -> Vec<Grade> {
        let look = self.look.iter().filter(|_| self.amount != 0.0);
        look.map(|grade| grade.scaled(self.amount))
            .chain(std::iter::once(self.settings.clone()))
            .collect()
    }

    /// Its grades as a look of their own, which at 100% does what it does to the colors: the
    /// look's at its amount, unless that's 0, and the panel's settings, unless they change
    /// nothing. The geometry stays with the photo.
    pub fn as_look(&self) -> Vec<Grade> {
        let look = self.look.iter().filter(|_| self.amount != 0.0);
        let settings = (self.settings != Grade::default()).then_some(&self.settings);
        look.map(|grade| grade.scaled(self.amount))
            .chain(settings.cloned())
            .collect()
    }
}

/// How many items of a picture or table are worth a thread of their own.
const ITEMS_PER_THREAD: usize = 1 << 16;

/// How many threads grading `items` takes: one, unless there's enough to share; then eight, or one
/// for each [`ITEMS_PER_THREAD`] if that's more, as many as there are cores at most. Starting a
/// thread takes tens of microseconds on Windows: on 28 cores, a look's thumbnail of 288 by 192
/// pixels took three to four times as long on all of them as on eight, and a picture fitted to a
/// 1440p screen 60% as long.
fn threads_for(items: usize) -> usize {
    if items < ITEMS_PER_THREAD {
        return 1;
    }
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    (items / ITEMS_PER_THREAD).max(8).min(cores)
}

/// Runs `work` on `items`, split into about equal runs of whole `unit`s, on threads of their own
/// when there are enough of them, as [`threads_for`] says. `work` gets the run and the number, in
/// units, of its first; what it returns comes back in order.
fn in_parallel<T: Send, R: Send>(
    items: &mut [T],
    unit: usize,
    work: impl Fn(usize, &mut [T]) -> R + Sync,
) -> Vec<R> {
    parallel::in_parallel(items, unit, threads_for(items.len()), work)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_moves_each_setting_from_neutral_as_far_as_its_slider_goes() {
        let grade = Grade {
            exposure: -0.4,
            contrast: 80.0,
            fade: 10.0,
            saturation: -100.0,
            mixer: {
                let mut mixer = [Mix::default(); 8];
                mixer[Band::Green as usize].hue = 100.0;
                mixer
            },
            palette: Palette {
                hues: vec![30.0, 185.0],
                pull: 85.0,
                mute: 30.0,
            },
            grading: Grading {
                shadows: Tint {
                    hue: 200.0,
                    strength: 80.0,
                },
                ..Grading::default()
            },
            gradient: GradientMap {
                stops: vec![
                    Stop {
                        at: 0.0,
                        color: [0, 0, 0],
                    },
                    Stop {
                        at: 100.0,
                        color: [255, 0, 0],
                    },
                ],
                amount: 80.0,
                keep_light: true,
            },
            curves: Curves {
                blue: vec![[0.0, 28.0], [255.0, 222.0]],
                ..Curves::default()
            },
            vignette: Vignette {
                amount: -80.0,
                size: 70.0,
                feather: 20.0,
            },
            grain: Grain {
                amount: 40.0,
                size: 60.0,
            },
            ..Grade::default()
        };

        let half = grade.scaled(0.5);
        assert_eq!(
            (half.vignette, half.grain),
            (
                Vignette {
                    amount: -40.0,
                    ..grade.vignette
                },
                Grain {
                    amount: 20.0,
                    size: 60.0
                }
            ),
            "the amounts scale and the shapes stay"
        );
        assert!((half.exposure + 0.2).abs() < 1e-6);
        assert_eq!(half.contrast, 40.0);
        assert_eq!(half.mixer[Band::Green as usize].hue, 50.0);
        assert_eq!((half.palette.pull, half.palette.mute), (42.5, 15.0));
        assert_eq!(half.palette.hues, [30.0, 185.0], "hues stay");
        assert_eq!(
            half.grading.shadows,
            Tint {
                hue: 200.0,
                strength: 40.0
            }
        );
        assert_eq!(half.gradient.amount, 40.0);
        assert_eq!(half.gradient.stops, grade.gradient.stops, "colors stay");
        assert_eq!(half.curves.blue, [[0.0, 14.0], [255.0, 238.5]]);

        let more = grade.scaled(1.5);
        assert_eq!(more.contrast, 100.0, "as far as the slider goes");
        assert_eq!(more.saturation, -100.0);
        assert_eq!(more.mixer[Band::Green as usize].hue, 100.0);
        assert_eq!(more.grading.shadows.strength, 100.0);
        assert_eq!(more.gradient.amount, 100.0);
        assert_eq!(more.curves.blue, [[0.0, 42.0], [255.0, 205.5]]);
        assert_eq!((more.vignette.amount, more.grain.amount), (-100.0, 60.0));

        assert_eq!(
            grade.scaled(0.0),
            Grade {
                vignette: Vignette {
                    amount: 0.0,
                    ..grade.vignette
                },
                grain: Grain {
                    amount: 0.0,
                    size: 60.0,
                },
                palette: Palette {
                    hues: vec![30.0, 185.0],
                    ..Palette::default()
                },
                grading: Grading {
                    shadows: Tint {
                        hue: 200.0,
                        strength: 0.0,
                    },
                    ..Grading::default()
                },
                gradient: GradientMap {
                    stops: grade.gradient.stops.clone(),
                    amount: 0.0,
                    keep_light: true,
                },
                curves: Curves {
                    blue: vec![[0.0, 0.0], [255.0, 255.0]],
                    ..Curves::default()
                },
                ..Grade::default()
            }
        );
        assert_eq!(grade.scaled(1.0), grade);
    }

    #[test]
    fn an_edit_applies_the_look_at_its_amount_then_the_panel() {
        let look = Grade {
            contrast: 20.0,
            ..Grade::default()
        };
        let mut edit = Edit::look(look.clone());
        edit.amount = 0.5;
        edit.settings.exposure = 1.0;

        let grades = edit.grades();

        assert_eq!(grades.len(), 2);
        assert_eq!(grades[0].contrast, 10.0);
        assert_eq!(grades[1].exposure, 1.0);
        assert_eq!(Edit::default().grades(), [Grade::default()]);

        // A look of several grades, as a look the user saved, applies each at the amount.
        let saved = Grade {
            saturation: -40.0,
            ..Grade::default()
        };
        edit.look.push(saved);
        let grades = edit.grades();
        assert_eq!(grades.len(), 3);
        assert_eq!((grades[0].contrast, grades[1].saturation), (10.0, -20.0));
    }

    #[test]
    fn an_edit_as_a_look_does_what_it_does_at_100_percent() {
        let look = Grade {
            contrast: 20.0,
            ..Grade::default()
        };
        let mut edit = Edit::look(look);
        edit.amount = 0.5;
        edit.settings.exposure = 1.0;

        let saved = edit.as_look();

        assert_eq!(saved.len(), 2);
        assert_eq!((saved[0].contrast, saved[1].exposure), (10.0, 1.0));
        let again = Edit {
            look: saved,
            amount: 1.0,
            ..Edit::default()
        };
        assert_eq!(
            Pipeline::new(&again).color([0.3, 0.5, 0.7]),
            Pipeline::new(&edit).color([0.3, 0.5, 0.7])
        );

        // A look at 0%, and settings that change nothing, aren't kept.
        edit.amount = 0.0;
        assert_eq!(edit.as_look().len(), 1);
        edit.settings = Grade::default();
        assert!(edit.as_look().is_empty());
    }

    #[test]
    fn a_grade_as_json_has_only_what_it_changes() {
        let grade = Grade {
            contrast: 25.0,
            palette: Palette {
                hues: vec![30.0],
                pull: 80.0,
                mute: 0.0,
            },
            vignette: Vignette {
                amount: -20.0,
                ..Vignette::default()
            },
            ..Grade::default()
        };

        let json = serde_json::to_string(&grade).unwrap();

        assert_eq!(
            json,
            r#"{"contrast":25.0,"palette":{"hues":[30.0],"pull":80.0,"mute":0.0},"vignette":{"amount":-20.0,"size":50.0,"feather":50.0}}"#
        );
        assert_eq!(serde_json::from_str::<Grade>(&json).unwrap(), grade);
        assert_eq!(serde_json::to_string(&Grade::default()).unwrap(), "{}");
        // What's missing is where it starts, and what isn't known is passed over.
        let read: Grade =
            serde_json::from_str(r#"{"vignette":{"amount":-30},"from_a_newer_version":1}"#)
                .unwrap();
        assert_eq!(
            read.vignette,
            Vignette {
                amount: -30.0,
                size: 50.0,
                feather: 50.0
            }
        );
        assert_eq!(read.contrast, 0.0);
    }

    #[test]
    fn a_grade_clamped_is_within_its_sliders() {
        let wild = Grade {
            exposure: 9.0,
            contrast: -400.0,
            fade: -5.0,
            palette: Palette {
                hues: vec![-30.0, 725.0, f32::INFINITY],
                pull: 300.0,
                mute: 0.0,
            },
            gradient: GradientMap {
                stops: vec![Stop {
                    at: 140.0,
                    color: [1, 2, 3],
                }],
                amount: 50.0,
                keep_light: true,
            },
            curves: Curves {
                rgb: vec![[-4.0, 300.0]],
                ..Curves::default()
            },
            vignette: Vignette {
                amount: -120.0,
                size: 101.0,
                feather: f32::NAN,
            },
            grain: Grain {
                amount: 1e9,
                size: -1.0,
            },
            ..Grade::default()
        };

        let clamped = wild.clamped();

        assert_eq!(
            (clamped.exposure, clamped.contrast, clamped.fade),
            (3.0, -100.0, 0.0)
        );
        assert_eq!(clamped.palette.hues, [330.0, 5.0, 0.0]);
        assert_eq!(clamped.palette.pull, 100.0);
        assert_eq!(clamped.gradient.stops[0].at, 100.0);
        assert_eq!(clamped.curves.rgb, [[0.0, 255.0]]);
        assert_eq!(
            clamped.vignette,
            Vignette {
                amount: -100.0,
                size: 100.0,
                feather: 0.0
            }
        );
        assert_eq!(
            clamped.grain,
            Grain {
                amount: 100.0,
                size: 0.0
            }
        );
        for look in looks() {
            assert_eq!(
                look.grade.clamped(),
                look.grade,
                "{} stays as it is",
                look.name
            );
        }
    }

    #[test]
    fn a_look_at_nothing_shapes_nothing() {
        // A look of coarse grain and a tight vignette, at 0%, under the panel's grain and
        // vignette, which keep the shapes they start with.
        let look = Grade {
            vignette: Vignette {
                amount: -60.0,
                size: 90.0,
                feather: 10.0,
            },
            grain: Grain {
                amount: 40.0,
                size: 100.0,
            },
            ..Grade::default()
        };
        let settings = Grade {
            vignette: Vignette {
                amount: -40.0,
                ..Vignette::default()
            },
            grain: Grain {
                amount: 30.0,
                ..Grain::default()
            },
            ..Grade::default()
        };
        let edit = Edit {
            look: vec![look],
            amount: 0.0,
            settings: settings.clone(),
            ..Edit::default()
        };
        let shaded = |pipeline: &Pipeline| {
            let mut pixels = vec![128_u8; 64 * 48 * 4];
            pipeline.add_effects(&mut pixels, 64, 48, ChannelOrder::Rgba, 1.0);
            pixels
        };

        let alone = shaded(&Pipeline::of(std::slice::from_ref(&settings)));

        assert_eq!(shaded(&Pipeline::new(&edit)), alone);
        // Kept as a look, it does what the edit did.
        assert_eq!(shaded(&Pipeline::of(&edit.as_look())), alone);
    }

    #[test]
    fn a_curve_draws_as_it_grades() {
        let points = [[255.0, 255.0], [64.0, 52.0], [0.0, 0.0], [192.0, 204.0]];
        let curve = Curve::new(&points);
        assert!((curve.at(64.0) - 52.0).abs() < 1e-3);
        assert!((curve.at(192.0) - 204.0).abs() < 1e-3);
        // Rising points make a curve that never falls.
        let levels: Vec<f32> = (0..=255).map(|x| curve.at(x as f32)).collect();
        assert!(levels.windows(2).all(|pair| pair[1] >= pair[0]));
        // Past its ends it's flat; with fewer than two points it's the straight line.
        let lifted = Curve::new(&[[20.0, 40.0], [255.0, 255.0]]);
        assert_eq!(lifted.at(0.0), 40.0);
        assert_eq!(Curve::new(&[]).at(100.0), 100.0);
        assert_eq!(Curve::new(&[[0.0, 30.0]]).at(100.0), 100.0);
    }

    #[test]
    fn runs_work_in_order_on_whole_units() {
        let mut items: Vec<usize> = (0..300_000).collect();
        let firsts = in_parallel(&mut items, 3, |first, run| {
            assert_eq!(run.len() % 3, 0, "whole units");
            assert_eq!(run[0], first * 3);
            for item in run.iter_mut() {
                *item += 1;
            }
            first
        });
        assert!(firsts.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(firsts[0], 0);
        assert!(items.iter().enumerate().all(|(i, &item)| item == i + 1));
        let mut few = [1, 2, 3];
        assert_eq!(
            in_parallel(&mut few, 1, |first, run| (first, run.len())),
            [(0, 3)]
        );
    }
}
