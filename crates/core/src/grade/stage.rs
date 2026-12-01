//! A grade worked out for grading colors: its settings as factors, its tone, curves and gradient
//! map as tables. [`Stage::grade`] takes a color through it, step by step as the prototype's
//! `gradeColor` does.

use std::sync::LazyLock;

use super::color::{
    Spline, contrast, decode, encode, fit, hsv, hue_of, linear_from_oklab, luminance, oklab, pivot,
    sample, smoothstep, wheel_hue, white_balance,
};
use super::{Band, Curves, Grade, GradientMap, Grading, Tint};

/// How many entries the tables of tone, curves and gradient maps have.
const TONE_SIZE: usize = 4096;
const CURVE_SIZE: usize = 1024;
const GRADIENT_SIZE: usize = 256;

/// How far Shadows and Highlights at 100 raise each point of the tone curve, by the curve's
/// points, [`tone_points`]: shadows most a fifth of the way up, highlights most near white.
const SHADOW_SHAPE: [f64; 10] = [0.0, 0.55, 1.0, 0.8, 0.3, 0.1, 0.02, 0.0, 0.0, 0.0];
const HIGHLIGHT_SHAPE: [f64; 10] = [0.0, 0.0, 0.0, 0.02, 0.12, 0.45, 0.8, 1.0, 0.85, 0.35];

/// The OKLab hues the color mixer's bands are centered on, those of their colors, in order.
static BAND_HUES: LazyLock<[f64; 8]> = LazyLock::new(|| {
    Band::ALL.map(|band| {
        let [_, a, b] = oklab(band.color().map(decode));
        hue_of(a, b)
    })
});

/// The display luminances the tone curve is drawn through: black, mid-grey, white and between.
fn tone_points() -> [f64; 10] {
    [0.0, 0.08, 0.18, 0.3, pivot(), 0.6, 0.72, 0.84, 0.93, 1.0]
}

/// How much each band takes of a color of OKLab hue `hue`: the two bands around it share it,
/// blending from one's center to the next with a raised cosine.
fn band_weights(hue: f64) -> [f64; 8] {
    let hues = &*BAND_HUES;
    let mut weights = [0.0; 8];
    for i in 0..hues.len() {
        let next = (i + 1) % hues.len();
        let span = (hues[next] - hues[i] + 360.0) % 360.0;
        let d = (hue - hues[i] + 360.0) % 360.0;
        if d <= span {
            let w = 0.5 - 0.5 * (std::f64::consts::PI * d / span).cos();
            weights[i] = 1.0 - w;
            weights[next] = w;
            break;
        }
    }
    weights
}

/// The color mixer's settings, each from −1 to 1, by band.
struct Mixer {
    hue: [f64; 8],
    saturation: [f64; 8],
    luminance: [f64; 8],
}

/// The palette pull: its colors' OKLab hues, how hard they pull and how much they mute, 0 to 1.
struct Pull {
    hues: Vec<f64>,
    strength: f64,
    mute: f64,
}

/// Color grading's tints as what each adds to a display color, and the power luma is raised to
/// for Balance.
struct Tints {
    shadows: Option<[f64; 3]>,
    midtones: Option<[f64; 3]>,
    highlights: Option<[f64; 3]>,
    power: f64,
}

/// A gradient map's colors from dark to light, as display colors and in OKLab.
struct Ramp {
    rgb: Vec<[f32; 3]>,
    lab: Vec<[f32; 3]>,
    keep_light: bool,
    /// 0 to 1.
    amount: f64,
}

/// Curves as tables over 0 to 1; `None` for a straight line.
struct Tables {
    rgb: Option<Vec<f32>>,
    red: Option<Vec<f32>>,
    green: Option<Vec<f32>>,
    blue: Option<Vec<f32>>,
}

/// A grade, worked out.
pub(super) struct Stage {
    white_balance: [f64; 3],
    tone: Option<Vec<f32>>,
    mixer: Option<Mixer>,
    palette: Option<Pull>,
    vibrance: f64,
    saturation: f64,
    grading: Option<Tints>,
    gradient: Option<Ramp>,
    curves: Option<Tables>,
    /// How far fade lifts black, 0 to 0.3.
    fade: f64,
}

impl Stage {
    pub(super) fn new(grade: &Grade) -> Self {
        let percent = |value: f32| f64::from(value) / 100.0;
        let white_balance = if grade.temperature == 0.0 && grade.tint == 0.0 {
            [1.0; 3]
        } else {
            white_balance(percent(grade.temperature), percent(grade.tint))
        };
        let tone = [
            grade.exposure,
            grade.contrast,
            grade.highlights,
            grade.shadows,
        ]
        .iter()
        .any(|&setting| setting != 0.0)
        .then(|| tone_table(grade));
        let mixer = grade
            .mixer
            .iter()
            .any(|mix| mix.hue != 0.0 || mix.saturation != 0.0 || mix.luminance != 0.0)
            .then(|| Mixer {
                hue: grade.mixer.map(|mix| percent(mix.hue)),
                saturation: grade.mixer.map(|mix| percent(mix.saturation)),
                luminance: grade.mixer.map(|mix| percent(mix.luminance)),
            });
        let palette = &grade.palette;
        let palette = (!palette.hues.is_empty() && (palette.pull != 0.0 || palette.mute != 0.0))
            .then(|| Pull {
                hues: palette
                    .hues
                    .iter()
                    .map(|&hue| wheel_hue(f64::from(hue)))
                    .collect(),
                strength: percent(palette.pull),
                mute: percent(palette.mute),
            });
        Self {
            white_balance,
            tone,
            mixer,
            palette,
            vibrance: percent(grade.vibrance),
            saturation: percent(grade.saturation),
            grading: tints(&grade.grading),
            gradient: ramp(&grade.gradient),
            curves: tables(&grade.curves),
            fade: 0.3 * percent(grade.fade),
        }
    }

    /// Whether it leaves every color as it is.
    pub(super) fn is_identity(&self) -> bool {
        self.white_balance == [1.0; 3]
            && self.tone.is_none()
            && self.mixer.is_none()
            && self.palette.is_none()
            && self.vibrance == 0.0
            && self.saturation == 0.0
            && self.grading.is_none()
            && self.gradient.is_none()
            && self.curves.is_none()
            && self.fade == 0.0
    }

    /// What the linear color `color` becomes, as displayed, each channel 0 to 1.
    pub(super) fn grade(&self, color: [f64; 3]) -> [f64; 3] {
        let [mut r, mut g, mut b] = [0, 1, 2].map(|c| color[c] * self.white_balance[c]);

        if let Some(tone) = &self.tone {
            let y = luminance([r, g, b]);
            if y > 1e-7 {
                let toned = decode(sample(tone, encode(y.min(1.0))));
                let ratio = toned / y;
                if ratio > 16.0 {
                    // Lifting near-black: the rest of the lift is grey, as black can't be
                    // multiplied.
                    let rest = toned - y * 16.0;
                    [r, g, b] = [r, g, b].map(|channel| channel * 16.0 + rest);
                } else {
                    [r, g, b] = [r, g, b].map(|channel| channel * ratio);
                }
            } else {
                let black = decode(f64::from(tone[0]));
                [r, g, b] = [black; 3];
            }
        }

        if self.mixer.is_some()
            || self.palette.is_some()
            || self.vibrance != 0.0
            || self.saturation != 0.0
        {
            [r, g, b] = self.colorize([r, g, b]);
        }

        // Out of gamut below zero: toward grey of the same luminance until it fits.
        let lo = r.min(g).min(b);
        if lo < 0.0 {
            let y = luminance([r, g, b]).max(0.0);
            if y <= 0.0 {
                [r, g, b] = [0.0; 3];
            } else {
                let t = y / (y - lo);
                [r, g, b] = [r, g, b].map(|channel| y + t * (channel - y));
            }
        }

        let [mut r, mut g, mut b] = [r, g, b].map(|channel| encode(channel.max(0.0)));

        if let Some(tints) = &self.grading {
            let t = luminance([r, g, b]).clamp(0.0, 1.0);
            let tb = t.powf(tints.power);
            // Shadows fade out by 0.65 and highlights in from 0.35, so the two meet only a
            // little in the middle, where complementary tints would cancel to a muddy green.
            let shadows = 1.0 - smoothstep(0.0, 0.65, tb);
            let highlights = smoothstep(0.35, 1.0, tb);
            let weights = [
                shadows * (0.4 + 0.6 * smoothstep(0.0, 0.25, t)),
                (1.0 - shadows - highlights).max(0.0),
                highlights,
            ];
            for (tint, weight) in [tints.shadows, tints.midtones, tints.highlights]
                .iter()
                .zip(weights)
            {
                if let Some(tint) = tint {
                    r += tint[0] * weight;
                    g += tint[1] * weight;
                    b += tint[2] * weight;
                }
            }
        }

        [r, g, b] = [r, g, b].map(|channel| channel.clamp(0.0, 1.0));

        if let Some(ramp) = &self.gradient {
            [r, g, b] = ramp.map([r, g, b]);
        }

        if let Some(curves) = &self.curves {
            if let Some(rgb) = &curves.rgb {
                [r, g, b] = [r, g, b].map(|channel| sample(rgb, channel));
            }
            for (channel, table) in
                [&mut r, &mut g, &mut b]
                    .into_iter()
                    .zip([&curves.red, &curves.green, &curves.blue])
            {
                if let Some(table) = table {
                    *channel = sample(table, *channel);
                }
            }
        }

        if self.fade != 0.0 {
            [r, g, b] = [r, g, b].map(|channel| channel + self.fade * (1.0 - channel).powi(3));
        }

        [r, g, b].map(|channel| channel.clamp(0.0, 1.0))
    }

    /// The steps in OKLab: the color mixer, the palette pull, vibrance and saturation, on a
    /// linear color.
    fn colorize(&self, color: [f64; 3]) -> [f64; 3] {
        let [mut lightness, a, b] = oklab(color);
        let mut chroma = a.hypot(b);
        if chroma <= 1e-6 {
            return color;
        }
        let mut hue = hue_of(a, b);
        let weights = band_weights(hue);
        if let Some(mixer) = &self.mixer {
            let blend = |settings: &[f64; 8]| -> f64 {
                weights
                    .iter()
                    .zip(settings)
                    .map(|(w, setting)| w * setting)
                    .sum()
            };
            let colorful = smoothstep(0.01, 0.08, chroma);
            hue += 30.0 * blend(&mixer.hue) * colorful;
            chroma *= (1.0 + blend(&mixer.saturation) * colorful).max(0.0);
            let luminance = blend(&mixer.luminance);
            if luminance != 0.0 {
                let f = 2_f64.powf(0.6 * luminance * colorful);
                lightness *= f;
                chroma *= f;
            }
        }
        if let Some(pull) = &self.palette {
            // Each hue moves toward the palette's colors, mostly the nearest, and colors far from
            // all of them lose saturation by `mute`. A color opposite a lone palette color isn't
            // pulled either way, so neighboring hues never part.
            let mut total = 0.0;
            let mut moved = 0.0;
            let mut near = 0.0_f64;
            for &target in &pull.hues {
                let d = (target - hue + 540.0).rem_euclid(360.0) - 180.0;
                let distance = d.abs();
                let w = (-distance / 12.0).exp();
                total += w;
                moved += w * d * (1.0 - smoothstep(120.0, 180.0, distance));
                near = near.max((-(distance / 45.0).powi(2)).exp());
            }
            hue += pull.strength * smoothstep(0.01, 0.06, chroma) * (moved / total);
            chroma *= 1.0 - pull.mute * (1.0 - near);
        }
        if self.vibrance != 0.0 {
            // Muted colors gain most, and skin, which the orange band holds, half as much.
            let skin = weights[Band::Orange as usize];
            let muted = 1.0 - (chroma / 0.2).clamp(0.0, 1.0);
            chroma *= (1.0 + self.vibrance * muted * (1.0 - 0.5 * skin)).max(0.0);
        }
        chroma *= (1.0 + self.saturation).max(0.0);
        let h = hue.to_radians();
        linear_from_oklab([lightness, chroma * h.cos(), chroma * h.sin()])
    }
}

/// What exposure, contrast, highlights and shadows make of each display luminance: exposure,
/// with a soft shoulder when it brightens, then the others as one monotone curve.
fn tone_table(grade: &Grade) -> Vec<f32> {
    let percent = |value: f32| f64::from(value) / 100.0;
    let xs = tone_points();
    let mut ys = [0.0; 10];
    for (i, &x) in xs.iter().enumerate() {
        ys[i] = contrast(percent(grade.contrast), x)
            + 0.12 * percent(grade.shadows) * SHADOW_SHAPE[i]
            + 0.12 * percent(grade.highlights) * HIGHLIGHT_SHAPE[i];
    }
    for i in 0..ys.len() {
        let floor = if i > 0 { ys[i - 1] } else { 0.0 };
        ys[i] = ys[i].max(floor).clamp(0.0, 1.0);
    }
    let points: Vec<(f64, f64)> = xs.into_iter().zip(ys).collect();
    let curve = Spline::new(&points);
    let exposure = f64::from(grade.exposure);
    let gain = 2_f64.powf(exposure);
    let knee = if exposure > 0.0 {
        1.0 - 0.3 * exposure.min(1.0)
    } else {
        1.0
    };
    (0..TONE_SIZE)
        .map(|i| {
            let mut y = encode(decode(i as f64 / (TONE_SIZE - 1) as f64) * gain);
            if knee < 1.0 && y > knee {
                y = knee + (1.0 - knee) * ((y - knee) / (1.0 - knee)).tanh();
            }
            curve.at(y.min(1.0)) as f32
        })
        .collect()
}

/// Color grading's tints, each as what it adds to a display color at full weight: a shift
/// toward its hue that keeps luma, its strongest channel moving by 0.2 at a strength of 100.
fn tints(grading: &Grading) -> Option<Tints> {
    let tint = |tint: Tint| -> Option<[f64; 3]> {
        if tint.strength == 0.0 {
            return None;
        }
        let color = hsv(f64::from(tint.hue));
        let luma = luminance(color);
        let shift = color.map(|channel| channel - luma);
        let most = shift
            .iter()
            .fold(0.0_f64, |most, channel| most.max(channel.abs()));
        let strength = f64::from(tint.strength);
        Some(shift.map(|channel| channel / most * strength * 0.2 / 100.0))
    };
    let tints = Tints {
        shadows: tint(grading.shadows),
        midtones: tint(grading.midtones),
        highlights: tint(grading.highlights),
        power: 2_f64.powf(-f64::from(grading.balance) / 100.0),
    };
    (tints.shadows.is_some() || tints.midtones.is_some() || tints.highlights.is_some())
        .then_some(tints)
}

/// A gradient map's table: its colors from dark to light, blended in OKLab.
fn ramp(gradient: &GradientMap) -> Option<Ramp> {
    if gradient.amount == 0.0 || gradient.stops.len() < 2 {
        return None;
    }
    let mut stops: Vec<(f64, [f64; 3])> = gradient
        .stops
        .iter()
        .map(|stop| {
            let linear = stop.color.map(|channel| decode(f64::from(channel) / 255.0));
            (f64::from(stop.at) / 100.0, oklab(linear))
        })
        .collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut rgb = Vec::with_capacity(GRADIENT_SIZE);
    let mut lab = Vec::with_capacity(GRADIENT_SIZE);
    for i in 0..GRADIENT_SIZE {
        let t = i as f64 / (GRADIENT_SIZE - 1) as f64;
        let mut k = 0;
        while k < stops.len() - 2 && t > stops[k + 1].0 {
            k += 1;
        }
        let (t0, c0) = stops[k];
        let (t1, c1) = stops[k + 1];
        let f = if t1 > t0 {
            ((t - t0) / (t1 - t0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let color = [0, 1, 2].map(|c| c0[c] + (c1[c] - c0[c]) * f);
        lab.push(color.map(|channel| channel as f32));
        rgb.push(fit(linear_from_oklab(color)).map(|channel| encode(channel.max(0.0)) as f32));
    }
    Some(Ramp {
        rgb,
        lab,
        keep_light: gradient.keep_light,
        amount: f64::from(gradient.amount) / 100.0,
    })
}

impl Ramp {
    /// What the display color `color` becomes: the ramp's color at its luma, taken whole or, to
    /// keep the light, only its hue and saturation, then blended with it by the amount.
    fn map(&self, color: [f64; 3]) -> [f64; 3] {
        let at = luminance(color).clamp(0.0, 1.0) * (GRADIENT_SIZE - 1) as f64;
        let i = (at.floor() as usize).min(GRADIENT_SIZE - 2);
        let f = at - i as f64;
        let pick = |table: &[[f32; 3]], c: usize| -> f64 {
            f64::from(table[i][c]) + (f64::from(table[i + 1][c]) - f64::from(table[i][c])) * f
        };
        let mapped = if self.keep_light {
            let [lightness, _, _] = oklab(color.map(decode));
            let linear = linear_from_oklab([lightness, pick(&self.lab, 1), pick(&self.lab, 2)]);
            fit(linear).map(|channel| encode(channel.max(0.0)))
        } else {
            [0, 1, 2].map(|c| pick(&self.rgb, c))
        };
        [0, 1, 2].map(|c| color[c] + (mapped[c] - color[c]) * self.amount)
    }
}

/// The curve through `points`, from 0 to 255 each way, as a spline over 0 to 1; `None` for a
/// straight line, by having fewer than two points.
pub(super) fn curve_spline(points: &[[f32; 2]]) -> Option<Spline> {
    if points.len() < 2 {
        return None;
    }
    let mut points: Vec<(f64, f64)> = points
        .iter()
        .map(|&[x, y]| (f64::from(x) / 255.0, f64::from(y) / 255.0))
        .collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Two points at the same x would make an infinite slope: the later one stays.
    points.dedup_by(|later, earlier| {
        let same = later.0 == earlier.0;
        if same {
            *earlier = *later;
        }
        same
    });
    Some(Spline::new(&points))
}

/// Curves as tables, `None` when every curve is a straight line by having fewer than two points.
fn tables(curves: &Curves) -> Option<Tables> {
    let table = |points: &[[f32; 2]]| -> Option<Vec<f32>> {
        let curve = curve_spline(points)?;
        Some(
            (0..CURVE_SIZE)
                .map(|i| curve.at(i as f64 / (CURVE_SIZE - 1) as f64).clamp(0.0, 1.0) as f32)
                .collect(),
        )
    };
    let tables = Tables {
        rgb: table(&curves.rgb),
        red: table(&curves.red),
        green: table(&curves.green),
        blue: table(&curves.blue),
    };
    (tables.rgb.is_some()
        || tables.red.is_some()
        || tables.green.is_some()
        || tables.blue.is_some())
    .then_some(tables)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grade::{Mix, Palette, Stop};

    /// What `grade` makes of the display color `rgb`, 0 to 255 each, in levels.
    fn graded(grade: &Grade, rgb: [u8; 3]) -> [f64; 3] {
        Stage::new(grade)
            .grade(rgb.map(|channel| decode(f64::from(channel) / 255.0)))
            .map(|channel| channel * 255.0)
    }

    fn close(a: [f64; 3], b: [f64; 3], levels: f64) -> bool {
        (0..3).all(|c| (a[c] - b[c]).abs() <= levels)
    }

    #[test]
    fn the_default_changes_nothing() {
        let stage = Stage::new(&Grade::default());
        assert!(stage.is_identity());
        for rgb in [[0, 0, 0], [255, 255, 255], [12, 200, 99], [255, 0, 128]] {
            assert!(close(
                graded(&Grade::default(), rgb),
                rgb.map(f64::from),
                1e-9
            ));
        }
    }

    #[test]
    fn each_control_moves_the_right_way() {
        let grey = [118, 118, 118];
        let with = |grade: Grade| graded(&grade, grey);

        let warm = with(Grade {
            temperature: 30.0,
            ..Grade::default()
        });
        assert!(warm[0] > 118.0 && warm[2] < 118.0, "warmer: {warm:?}");
        let cool = with(Grade {
            temperature: -30.0,
            ..Grade::default()
        });
        assert!(cool[0] < 118.0 && cool[2] > 118.0, "cooler: {cool:?}");
        let magenta = with(Grade {
            tint: 30.0,
            ..Grade::default()
        });
        assert!(
            magenta[1] < magenta[0] && magenta[1] < magenta[2],
            "{magenta:?}"
        );

        // +1 EV doubles mid-grey's light.
        let mid = (pivot() * 255.0).round() as u8;
        let brighter = graded(
            &Grade {
                exposure: 1.0,
                ..Grade::default()
            },
            [mid; 3],
        );
        let doubled = decode(brighter[0] / 255.0) / decode(f64::from(mid) / 255.0);
        assert!((doubled - 2.0).abs() < 0.01, "{doubled}");

        let mono = graded(
            &Grade {
                saturation: -100.0,
                ..Grade::default()
            },
            [200, 80, 40],
        );
        assert!((mono[0] - mono[1]).abs() < 0.01 && (mono[1] - mono[2]).abs() < 0.01);

        let contrasty = Grade {
            contrast: 50.0,
            ..Grade::default()
        };
        assert!(graded(&contrasty, [60; 3])[0] < 60.0, "a shadow darker");
        assert!(
            graded(&contrasty, [200; 3])[0] > 200.0,
            "a highlight brighter"
        );

        let teal = graded(
            &Grade {
                grading: Grading {
                    shadows: Tint {
                        hue: 190.0,
                        strength: 50.0,
                    },
                    ..Grading::default()
                },
                ..Grade::default()
            },
            [50; 3],
        );
        assert!(
            teal[2] > teal[0] && teal[1] > teal[0],
            "teal shadows: {teal:?}"
        );

        let faded = graded(
            &Grade {
                fade: 100.0,
                ..Grade::default()
            },
            [0; 3],
        );
        assert!(
            (faded[0] - 0.3 * 255.0).abs() < 1e-6,
            "black lifted: {faded:?}"
        );
    }

    #[test]
    fn darker_blues_make_darker_skies_in_black_and_white() {
        let mut mixer = [Mix::default(); 8];
        mixer[Band::Blue as usize].luminance = -50.0;
        let sky = [60, 120, 220];
        let darker = graded(
            &Grade {
                saturation: -100.0,
                mixer,
                ..Grade::default()
            },
            sky,
        );
        let plain = graded(
            &Grade {
                saturation: -100.0,
                ..Grade::default()
            },
            sky,
        );
        assert!(darker[0] < plain[0] - 5.0, "{darker:?} vs {plain:?}");
    }

    #[test]
    fn the_palette_pulls_toward_its_colors_and_mutes_the_rest() {
        let toward_orange = graded(
            &Grade {
                palette: Palette {
                    hues: vec![30.0],
                    pull: 100.0,
                    mute: 0.0,
                },
                ..Grade::default()
            },
            [220, 210, 40],
        );
        assert!(
            toward_orange[1] / toward_orange[0] < 0.8,
            "{toward_orange:?}"
        );

        let muted = graded(
            &Grade {
                palette: Palette {
                    hues: vec![35.0],
                    pull: 0.0,
                    mute: 100.0,
                },
                ..Grade::default()
            },
            [40, 90, 220],
        );
        let spread = muted.iter().fold(0.0_f64, |a, &b| a.max(b))
            - muted.iter().fold(255.0_f64, |a, &b| a.min(b));
        assert!(spread < 36.0, "a far blue goes grey: {muted:?}");

        let orange = [255, 128, 0];
        let kept = graded(
            &Grade {
                palette: Palette {
                    hues: vec![30.0],
                    pull: 100.0,
                    mute: 100.0,
                },
                ..Grade::default()
            },
            orange,
        );
        assert!(
            close(kept, orange.map(f64::from), 4.0),
            "orange stays: {kept:?}"
        );
    }

    #[test]
    fn the_gradient_map_takes_its_colors_or_only_their_hue() {
        let stops = vec![
            Stop {
                at: 0.0,
                color: [0, 0, 0],
            },
            Stop {
                at: 100.0,
                color: [255, 0, 0],
            },
        ];
        let map = |amount: f32, keep_light: bool| Grade {
            gradient: GradientMap {
                stops: stops.clone(),
                amount,
                keep_light,
            },
            ..Grade::default()
        };
        let white = graded(&map(100.0, false), [255; 3]);
        assert!(
            close(white, [255.0, 0.0, 0.0], 1e-3),
            "white becomes red: {white:?}"
        );
        let half = graded(&map(50.0, false), [255; 3]);
        assert!(close(half, [255.0, 127.5, 127.5], 1e-3), "{half:?}");

        let lightness = |rgb: [f64; 3]| oklab(rgb.map(|channel| decode(channel / 255.0)))[0];
        let kept = graded(&map(100.0, true), [128; 3]);
        assert!(
            kept[0] > kept[1] && kept[0] > kept[2],
            "grey turns red: {kept:?}"
        );
        assert!(
            (lightness(kept) - lightness([128.0; 3])).abs() < 0.01,
            "{kept:?}"
        );
    }

    #[test]
    fn curves_go_through_their_points() {
        let s_curve = Grade {
            curves: Curves {
                rgb: vec![[0.0, 0.0], [64.0, 52.0], [192.0, 204.0], [255.0, 255.0]],
                blue: vec![[0.0, 28.0], [255.0, 222.0]],
                ..Curves::default()
            },
            ..Grade::default()
        };
        let at = |level: u8| graded(&s_curve, [level; 3]);
        assert!((at(64)[0] - 52.0).abs() < 0.5);
        assert!((at(192)[1] - 204.0).abs() < 0.5);
        // Blue goes through the RGB curve, then its own.
        assert!((at(0)[2] - 28.0).abs() < 0.5);
        assert!((at(255)[2] - 222.0).abs() < 0.5);
        // Two points at one x don't break it.
        let doubled = Grade {
            curves: Curves {
                rgb: vec![[0.0, 0.0], [128.0, 100.0], [128.0, 140.0], [255.0, 255.0]],
                ..Curves::default()
            },
            ..Grade::default()
        };
        let middle = graded(&doubled, [128; 3]);
        assert!((middle[0] - 140.0).abs() < 0.5, "{middle:?}");
    }

    #[test]
    fn bands_share_a_color_between_their_centers() {
        let hues = *BAND_HUES;
        assert!(hues.windows(2).all(|pair| pair[0] < pair[1]), "{hues:?}");
        let at_center = band_weights(hues[Band::Green as usize]);
        assert!((at_center[Band::Green as usize] - 1.0).abs() < 1e-12);
        let between = band_weights((hues[Band::Blue as usize] + hues[Band::Purple as usize]) / 2.0);
        assert!((between[Band::Blue as usize] - 0.5).abs() < 1e-12);
        assert!((between[Band::Purple as usize] - 0.5).abs() < 1e-12);
        // Magenta to red goes round through 0.
        let wrapped = band_weights(355.0);
        assert!(
            (wrapped[Band::Magenta as usize] + wrapped[Band::Red as usize] - 1.0).abs() < 1e-12
        );
        for hue in 0..360 {
            let sum: f64 = band_weights(f64::from(hue)).iter().sum();
            assert!((sum - 1.0).abs() < 1e-12, "{hue}: {sum}");
        }
    }
}
