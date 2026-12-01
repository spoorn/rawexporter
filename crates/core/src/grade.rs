//! Color grading, for the viewer's edit mode: the settings of its panel, the looks made of them,
//! what they make of a photo's colors, and the JPEGs of a graded photo.
//!
//! A [`Grade`] holds every setting of the panel; the default changes nothing. An [`Edit`] is a
//! look, a grade of its own, at an amount, with the panel's settings on top. A [`Pipeline`] works
//! out what each color becomes under an edit: through a [`Lut`] for the picture on screen, which
//! is quick, or pixel by pixel for a JPEG, which is exact. Vignette and grain, which depend on
//! where a pixel is, come after either.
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

pub use looks::{GROUPS, Look, looks};
pub use lut::{ChannelOrder, Histogram, Lut};
pub use pipeline::Pipeline;
pub use save::{SAVE_QUALITY, edit_name, edit_name_in, edited_jpeg, save_jpeg};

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
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Mix {
    pub hue: f32,
    pub saturation: f32,
    pub luminance: f32,
}

/// A tint of color grading: a hue on a color wheel, 0 red, 120 green, 240 blue, and its
/// strength, 0 to 100.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tint {
    pub hue: f32,
    pub strength: f32,
}

/// Color grading: a tint each for the shadows, the midtones and the highlights, and `balance`,
/// −100 to 100, which moves the split between them toward the highlights for positive.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Grading {
    pub shadows: Tint,
    pub midtones: Tint,
    pub highlights: Tint,
    pub balance: f32,
}

/// The palette pull: every color's hue moves toward the nearest of `hues`, colors on a color
/// wheel, by `pull`, 0 to 100, and colors far from all of them lose saturation by `mute`, 0 to
/// 100. Without hues it does nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Palette {
    pub hues: Vec<f32>,
    pub pull: f32,
    pub mute: f32,
}

/// A color of a gradient map, where it is from dark, 0, to light, 100.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub at: f32,
    /// As displayed, red, green and blue.
    pub color: [u8; 3],
}

/// The gradient map: each pixel takes the color of the `stops` its lightness falls on, blended
/// with its own by `amount`, 0 to 100. With `keep_light`, it takes only their hue and saturation,
/// keeping its own lightness, so the photo's contrast stays. With fewer than two stops it does
/// nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GradientMap {
    pub stops: Vec<Stop>,
    pub amount: f32,
    pub keep_light: bool,
}

/// Curves, as points from 0 to 255 each way: `rgb` for the three channels, then each alone. A
/// curve of fewer than two points is the straight line.
#[derive(Debug, Clone, Default, PartialEq)]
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
/// changes nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Grade {
    /// In stops, −3 to 3.
    pub exposure: f32,
    /// −100 to 100, as the sliders here are where nothing else is said.
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    /// Lifts the blacks, 0 to 100.
    pub fade: f32,
    /// Warmer for positive and bluer for negative, white moving along the black-body line.
    pub temperature: f32,
    /// Toward magenta for positive, green for negative.
    pub tint: f32,
    pub vibrance: f32,
    pub saturation: f32,
    /// A band for each [`Band`], in its order.
    pub mixer: [Mix; 8],
    pub palette: Palette,
    pub grading: Grading,
    pub gradient: GradientMap,
    pub curves: Curves,
    /// Darker corners for negative, lighter for positive.
    pub vignette: f32,
    /// 0 to 100.
    pub grain: f32,
}

impl Grade {
    /// The grade at `amount`, 1 being as it is: each setting moved that far from where it changes
    /// nothing, as far as its slider goes. Curves move toward the straight line, the palette's
    /// pull and mute and the gradient map's amount scale too, and hues and colors stay.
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
            vignette: both(self.vignette),
            grain: one(self.grain),
        }
    }
}

/// What the edit panel says: a look at an amount, and the panel's own settings on top of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Edit {
    /// The look picked, as it's made, if one is.
    pub look: Option<Grade>,
    /// How strong the look is: 1 as it's made, from 0 to 1.5.
    pub amount: f32,
    /// The panel's own settings.
    pub settings: Grade,
}

impl Edit {
    /// `look` as it's made, and nothing else.
    pub fn look(look: Grade) -> Self {
        Self {
            look: Some(look),
            amount: 1.0,
            settings: Grade::default(),
        }
    }

    /// The grades it applies to each color, in order: the look at its amount, then the panel's
    /// settings.
    pub fn grades(&self) -> Vec<Grade> {
        let mut grades = Vec::with_capacity(2);
        if let Some(look) = &self.look {
            grades.push(look.scaled(self.amount));
        }
        grades.push(self.settings.clone());
        grades
    }
}

/// How many threads grading `items` takes: one, unless there's enough to share, then one for each
/// core, up to eight.
fn threads_for(items: usize) -> usize {
    if items < 1 << 16 {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |cores| cores.get().min(8))
}

/// Runs `work` on `items`, split into about equal runs of whole `unit`s, on threads of their own
/// when there are enough of them, as [`threads_for`] says. `work` gets the run and the number, in
/// units, of its first; what it returns comes back in order.
fn in_parallel<T: Send, R: Send>(
    items: &mut [T],
    unit: usize,
    work: impl Fn(usize, &mut [T]) -> R + Sync,
) -> Vec<R> {
    let units = items.len() / unit.max(1);
    let threads = threads_for(items.len()).min(units.max(1));
    if threads <= 1 {
        return vec![work(0, items)];
    }
    let per_thread = units.div_ceil(threads);
    std::thread::scope(|scope| {
        let work = &work;
        let handles: Vec<_> = items
            .chunks_mut(per_thread * unit)
            .enumerate()
            .map(|(index, run)| scope.spawn(move || work(index * per_thread, run)))
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    })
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
            ..Grade::default()
        };

        let half = grade.scaled(0.5);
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

        assert_eq!(
            grade.scaled(0.0),
            Grade {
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
