//! The built-in looks: grades to start from, in the groups the edit panel shows them in. Their
//! settings are those the prototype's looks were tuned to; `tests/fixtures/grade-reference.txt`
//! holds what each makes of a set of colors.

use std::sync::LazyLock;

use super::{Band, Curves, Grade, GradientMap, Grading, Grain, Mix, Palette, Stop, Tint, Vignette};

/// The groups of looks, in the order the panel shows them.
pub const GROUPS: [&str; 8] = [
    "Everyday",
    "Cinematic",
    "Moody",
    "Film",
    "Nature",
    "Black & white",
    "Palette",
    "Duotone",
];

/// A look: a grade with a name, the group it's in, and what it does, in a few words.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub group: &'static str,
    pub name: &'static str,
    pub does: &'static str,
    pub grade: Grade,
}

/// The built-in looks, group by group in [`GROUPS`]' order.
pub fn looks() -> &'static [Look] {
    static LOOKS: LazyLock<Vec<Look>> = LazyLock::new(built_in);
    &LOOKS
}

fn look(group: &'static str, name: &'static str, does: &'static str, grade: Grade) -> Look {
    Look {
        group,
        name,
        does,
        grade,
    }
}

fn tint(hue: f32, strength: f32) -> Tint {
    Tint { hue, strength }
}

/// A vignette of `amount`, of the size and feather a vignette starts with.
fn vignette(amount: f32) -> Vignette {
    Vignette {
        amount,
        ..Vignette::default()
    }
}

/// Grain of `amount`, of the size grain starts with.
fn grain(amount: f32) -> Grain {
    Grain {
        amount,
        ..Grain::default()
    }
}

/// A color mixer with these bands set: each band's hue, saturation and luminance.
fn mixer(bands: &[(Band, f32, f32, f32)]) -> [Mix; 8] {
    let mut mixer = [Mix::default(); 8];
    for &(band, hue, saturation, luminance) in bands {
        mixer[band as usize] = Mix {
            hue,
            saturation,
            luminance,
        };
    }
    mixer
}

fn palette(hues: &[f32], pull: f32, mute: f32) -> Palette {
    Palette {
        hues: hues.to_vec(),
        pull,
        mute,
    }
}

/// A gradient map of `stops`, each where it is from dark to light and its color as `0xrrggbb`.
fn gradient(stops: &[(f32, u32)], amount: f32, keep_light: bool) -> GradientMap {
    GradientMap {
        stops: stops
            .iter()
            .map(|&(at, rgb)| {
                let [_, r, g, b] = rgb.to_be_bytes();
                Stop {
                    at,
                    color: [r, g, b],
                }
            })
            .collect(),
        amount,
        keep_light,
    }
}

fn points(points: &[(f32, f32)]) -> Vec<[f32; 2]> {
    points.iter().map(|&(x, y)| [x, y]).collect()
}

fn built_in() -> Vec<Look> {
    let default = Grade::default;
    vec![
        look(
            "Everyday",
            "Clean",
            "A light lift for any photo",
            Grade {
                contrast: 10.0,
                shadows: 10.0,
                vibrance: 20.0,
                ..default()
            },
        ),
        look(
            "Everyday",
            "Vivid",
            "Punchy color and contrast",
            Grade {
                contrast: 25.0,
                highlights: -10.0,
                vibrance: 30.0,
                saturation: 10.0,
                ..default()
            },
        ),
        look(
            "Everyday",
            "Warm",
            "Sunnier, golden whites",
            Grade {
                temperature: 30.0,
                tint: 5.0,
                grading: Grading {
                    highlights: tint(35.0, 15.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Everyday",
            "Cool",
            "Crisp and bluer",
            Grade {
                temperature: -30.0,
                tint: 5.0,
                contrast: 5.0,
                grading: Grading {
                    shadows: tint(220.0, 15.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Everyday",
            "Golden hour",
            "Late-afternoon glow",
            Grade {
                temperature: 45.0,
                tint: 8.0,
                highlights: -15.0,
                grading: Grading {
                    highlights: tint(45.0, 30.0),
                    midtones: tint(30.0, 10.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Cinematic",
            "Teal & Orange",
            "Teal shadows, warm skin",
            Grade {
                contrast: 15.0,
                vibrance: 10.0,
                grading: Grading {
                    shadows: tint(200.0, 35.0),
                    highlights: tint(32.0, 25.0),
                    ..Grading::default()
                },
                mixer: mixer(&[
                    (Band::Green, 40.0, -20.0, 0.0),
                    (Band::Blue, -30.0, 0.0, 0.0),
                    (Band::Orange, 0.0, 15.0, 0.0),
                ]),
                ..default()
            },
        ),
        look(
            "Cinematic",
            "Cinematic",
            "Muted film still",
            Grade {
                contrast: 20.0,
                saturation: -20.0,
                fade: 8.0,
                vignette: vignette(-20.0),
                grading: Grading {
                    shadows: tint(190.0, 25.0),
                    highlights: tint(40.0, 15.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Cinematic",
            "Emerald",
            "Green-tinted, mysterious",
            Grade {
                tint: -20.0,
                contrast: 10.0,
                saturation: -10.0,
                grading: Grading {
                    shadows: tint(150.0, 30.0),
                    highlights: tint(75.0, 12.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Cinematic",
            "Neon",
            "Night-city magenta and cyan",
            Grade {
                temperature: -15.0,
                tint: 10.0,
                contrast: 20.0,
                vibrance: 25.0,
                grading: Grading {
                    shadows: tint(295.0, 45.0),
                    highlights: tint(185.0, 35.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Moody",
            "Moody",
            "Darker and quieter",
            Grade {
                exposure: -0.4,
                contrast: 15.0,
                highlights: -25.0,
                saturation: -25.0,
                fade: 8.0,
                vignette: vignette(-25.0),
                grading: Grading {
                    shadows: tint(185.0, 25.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Moody",
            "Dramatic",
            "Dark with hard contrast",
            Grade {
                exposure: -0.6,
                contrast: 35.0,
                highlights: -30.0,
                saturation: -15.0,
                vignette: vignette(-35.0),
                curves: Curves {
                    rgb: points(&[(0.0, 0.0), (64.0, 52.0), (192.0, 204.0), (255.0, 255.0)]),
                    ..Curves::default()
                },
                ..default()
            },
        ),
        look(
            "Moody",
            "Blue hour",
            "Dusk: dark and blue",
            Grade {
                exposure: -0.7,
                temperature: -40.0,
                tint: 5.0,
                saturation: -20.0,
                vignette: vignette(-20.0),
                grading: Grading {
                    shadows: tint(225.0, 35.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Moody",
            "Stormy",
            "Grey, heavy sky",
            Grade {
                exposure: -0.3,
                temperature: -15.0,
                contrast: 20.0,
                highlights: -20.0,
                saturation: -35.0,
                grading: Grading {
                    shadows: tint(210.0, 15.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Film",
            "Faded film",
            "Matte, washed-out print",
            Grade {
                fade: 20.0,
                contrast: -15.0,
                saturation: -15.0,
                temperature: 10.0,
                grain: grain(20.0),
                grading: Grading {
                    shadows: tint(190.0, 10.0),
                    highlights: tint(40.0, 15.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Film",
            "Warm film",
            "Soft, warm color negative",
            Grade {
                temperature: 15.0,
                tint: 5.0,
                contrast: -5.0,
                fade: 6.0,
                grain: grain(15.0),
                mixer: mixer(&[
                    (Band::Green, 0.0, -20.0, 0.0),
                    (Band::Blue, 0.0, -15.0, 0.0),
                    (Band::Orange, 0.0, 10.0, 5.0),
                ]),
                ..default()
            },
        ),
        look(
            "Film",
            "Vintage",
            "Cross-processed: yellow highlights, blue shadows",
            Grade {
                contrast: 10.0,
                saturation: 10.0,
                vignette: vignette(-15.0),
                curves: Curves {
                    red: points(&[(0.0, 0.0), (64.0, 50.0), (192.0, 210.0), (255.0, 255.0)]),
                    blue: points(&[(0.0, 28.0), (255.0, 222.0)]),
                    ..Curves::default()
                },
                ..default()
            },
        ),
        look(
            "Film",
            "Bleach bypass",
            "Silvery, desaturated, hard",
            Grade {
                saturation: -55.0,
                contrast: 35.0,
                highlights: -10.0,
                shadows: -10.0,
                ..default()
            },
        ),
        look(
            "Film",
            "Pastel",
            "Bright, airy, soft",
            Grade {
                exposure: 0.35,
                contrast: -25.0,
                highlights: -20.0,
                shadows: 30.0,
                saturation: -20.0,
                fade: 12.0,
                grading: Grading {
                    shadows: tint(205.0, 12.0),
                    highlights: tint(340.0, 14.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Nature",
            "Forest",
            "Deep, rich greens",
            Grade {
                exposure: -0.15,
                contrast: 10.0,
                mixer: mixer(&[
                    (Band::Green, 0.0, 20.0, -15.0),
                    (Band::Yellow, 15.0, 0.0, 0.0),
                ]),
                grading: Grading {
                    shadows: tint(180.0, 15.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Nature",
            "Autumn",
            "Greens turn gold",
            Grade {
                temperature: 20.0,
                contrast: 10.0,
                mixer: mixer(&[
                    (Band::Green, -40.0, 0.0, 0.0),
                    (Band::Yellow, -20.0, 0.0, 0.0),
                    (Band::Orange, 0.0, 25.0, 0.0),
                ]),
                grading: Grading {
                    highlights: tint(45.0, 15.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Black & white",
            "Mono",
            "Neutral black and white",
            Grade {
                saturation: -100.0,
                contrast: 10.0,
                ..default()
            },
        ),
        look(
            "Black & white",
            "Mono contrast",
            "Punchy, with dark skies",
            Grade {
                saturation: -100.0,
                contrast: 40.0,
                vignette: vignette(-20.0),
                grain: grain(15.0),
                mixer: mixer(&[
                    (Band::Blue, 0.0, 0.0, -40.0),
                    (Band::Aqua, 0.0, 0.0, -30.0),
                    (Band::Orange, 0.0, 0.0, 10.0),
                ]),
                ..default()
            },
        ),
        look(
            "Black & white",
            "Sepia",
            "Warm-toned old print",
            Grade {
                saturation: -100.0,
                fade: 6.0,
                grading: Grading {
                    shadows: tint(30.0, 30.0),
                    highlights: tint(45.0, 20.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Palette",
            "Blockbuster",
            "Every color pushed to orange or teal",
            Grade {
                contrast: 25.0,
                vibrance: 20.0,
                mixer: mixer(&[
                    (Band::Yellow, -30.0, 0.0, 0.0),
                    (Band::Green, 100.0, 0.0, 0.0),
                ]),
                palette: palette(&[30.0, 185.0], 85.0, 30.0),
                grading: Grading {
                    shadows: tint(200.0, 60.0),
                    highlights: tint(32.0, 45.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Palette",
            "Cyberpunk",
            "Magenta and cyan neon",
            Grade {
                temperature: -20.0,
                tint: 25.0,
                contrast: 25.0,
                vibrance: 30.0,
                palette: palette(&[300.0, 185.0], 85.0, 20.0),
                grading: Grading {
                    shadows: tint(280.0, 65.0),
                    highlights: tint(185.0, 50.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Palette",
            "Amber haze",
            "One amber color over everything",
            Grade {
                temperature: 55.0,
                tint: 8.0,
                contrast: 10.0,
                saturation: 10.0,
                fade: 10.0,
                palette: palette(&[35.0], 80.0, 70.0),
                grading: Grading {
                    shadows: tint(25.0, 45.0),
                    midtones: tint(32.0, 35.0),
                    highlights: tint(42.0, 40.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Palette",
            "Toxic",
            "Sickly greens and yellows",
            Grade {
                tint: -45.0,
                contrast: 25.0,
                saturation: -10.0,
                palette: palette(&[65.0, 160.0], 75.0, 40.0),
                grading: Grading {
                    shadows: tint(160.0, 55.0),
                    highlights: tint(62.0, 40.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Palette",
            "Arctic",
            "Icy blues, warm colors frozen out",
            Grade {
                exposure: 0.1,
                temperature: -65.0,
                contrast: 15.0,
                saturation: -10.0,
                palette: palette(&[190.0, 220.0], 80.0, 50.0),
                grading: Grading {
                    shadows: tint(225.0, 50.0),
                    highlights: tint(190.0, 30.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Palette",
            "Candy",
            "Pastel pink, mint and butter yellow",
            Grade {
                exposure: 0.45,
                contrast: -35.0,
                highlights: -25.0,
                shadows: 45.0,
                saturation: -35.0,
                fade: 35.0,
                mixer: mixer(&[(Band::Green, 100.0, 0.0, 0.0)]),
                palette: palette(&[340.0, 55.0, 165.0], 85.0, 25.0),
                grading: Grading {
                    shadows: tint(165.0, 45.0),
                    highlights: tint(340.0, 50.0),
                    ..Grading::default()
                },
                ..default()
            },
        ),
        look(
            "Palette",
            "Noir red",
            "Black and white, reds kept",
            Grade {
                contrast: 35.0,
                vignette: vignette(-30.0),
                mixer: mixer(&[
                    (Band::Red, 0.0, 20.0, 0.0),
                    (Band::Orange, 0.0, -60.0, 0.0),
                    (Band::Yellow, 0.0, -100.0, 0.0),
                    (Band::Green, 0.0, -100.0, 0.0),
                    (Band::Aqua, 0.0, -100.0, 0.0),
                    (Band::Blue, 0.0, -100.0, 0.0),
                    (Band::Purple, 0.0, -100.0, 0.0),
                    (Band::Magenta, 0.0, -100.0, 0.0),
                ]),
                ..default()
            },
        ),
        look(
            "Duotone",
            "Synthwave",
            "Purple shadows, hot pink, orange light",
            Grade {
                contrast: 15.0,
                gradient: gradient(
                    &[
                        (0.0, 0x1a0933),
                        (45.0, 0xb8247a),
                        (80.0, 0xff8c42),
                        (100.0, 0xffe9a8),
                    ],
                    80.0,
                    false,
                ),
                ..default()
            },
        ),
        look(
            "Duotone",
            "Duotone",
            "Two inks: indigo and coral",
            Grade {
                contrast: 10.0,
                gradient: gradient(&[(0.0, 0x16195e), (100.0, 0xffa07e)], 100.0, false),
                ..default()
            },
        ),
        look(
            "Duotone",
            "Sunset",
            "Purple to gold, keeping the light",
            Grade {
                contrast: 10.0,
                gradient: gradient(
                    &[(0.0, 0x2a0b3d), (50.0, 0xe0533c), (100.0, 0xffd47a)],
                    75.0,
                    true,
                ),
                ..default()
            },
        ),
        look(
            "Duotone",
            "Deep sea",
            "Teal and aqua",
            Grade {
                contrast: 15.0,
                gradient: gradient(
                    &[(0.0, 0x00121a), (50.0, 0x0a6e7c), (100.0, 0xbff6ee)],
                    85.0,
                    true,
                ),
                ..default()
            },
        ),
        look(
            "Duotone",
            "Rose gold",
            "Plum, rose and blush",
            Grade {
                fade: 6.0,
                gradient: gradient(
                    &[(0.0, 0x2b1220), (55.0, 0xc06c7a), (100.0, 0xffe6da)],
                    70.0,
                    true,
                ),
                ..default()
            },
        ),
        look(
            "Duotone",
            "Cyanotype",
            "Prussian-blue print",
            Grade {
                contrast: 10.0,
                gradient: gradient(
                    &[(0.0, 0x06193d), (55.0, 0x1d5fa8), (100.0, 0xeaf3ff)],
                    100.0,
                    false,
                ),
                ..default()
            },
        ),
        look(
            "Duotone",
            "Phosphor",
            "Green monochrome screen",
            Grade {
                contrast: 25.0,
                vignette: vignette(-25.0),
                grain: grain(10.0),
                gradient: gradient(
                    &[
                        (0.0, 0x010801),
                        (40.0, 0x0c4a1c),
                        (75.0, 0x3fcf62),
                        (100.0, 0xe0ffd8),
                    ],
                    100.0,
                    false,
                ),
                ..default()
            },
        ),
        look(
            "Duotone",
            "Thermal",
            "Heat-camera false color",
            Grade {
                gradient: gradient(
                    &[
                        (0.0, 0x000004),
                        (20.0, 0x1f1fa8),
                        (40.0, 0x9b1fb0),
                        (60.0, 0xff3d3d),
                        (80.0, 0xffb21f),
                        (100.0, 0xffffe0),
                    ],
                    100.0,
                    false,
                ),
                ..default()
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::grade::Pipeline;

    /// The fixture of what each look makes of [`reference_colors`], at full strength and at
    /// 150%: first from the JavaScript prototype, to check this port against it.
    fn reference() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grade-reference.txt")
    }

    /// The amounts each look is graded at in the reference.
    const AMOUNTS: [f32; 2] = [1.0, 1.5];

    /// The colors of the reference: a 5×5×5 grid, red slowest, then saturated colors, skin,
    /// sky, foliage, brick and greys.
    fn reference_colors() -> Vec<[u8; 3]> {
        let levels = [0, 64, 128, 191, 255];
        let mut colors = Vec::new();
        for r in levels {
            for g in levels {
                for b in levels {
                    colors.push([r, g, b]);
                }
            }
        }
        colors.extend([
            [255, 128, 0],
            [128, 255, 0],
            [0, 255, 128],
            [0, 128, 255],
            [128, 0, 255],
            [255, 0, 128],
            [241, 194, 167],
            [224, 172, 105],
            [198, 134, 66],
            [141, 85, 36],
            [255, 219, 172],
            [92, 58, 42],
            [100, 160, 230],
            [70, 120, 40],
            [110, 150, 60],
            [170, 74, 68],
            [18, 18, 18],
            [46, 46, 46],
            [118, 118, 118],
            [200, 200, 200],
            [240, 240, 240],
            [220, 210, 40],
            [40, 90, 220],
            [255, 255, 0],
            [0, 255, 255],
        ]);
        colors
    }

    /// What `look` at `amount` makes of each reference color, in levels, unrounded.
    fn graded(look: &Look, amount: f32) -> Vec<[f64; 3]> {
        let pipeline = Pipeline::of(&[look.grade.scaled(amount)]);
        reference_colors()
            .into_iter()
            .map(|rgb| {
                pipeline
                    .color(rgb.map(|level| f64::from(level) / 255.0))
                    .map(|channel| channel * 255.0)
            })
            .collect()
    }

    /// Writes the reference from this engine, after a change meant to change what the looks
    /// make, with `IMANGOE_WRITE_GRADE_REFERENCE=1 cargo test -p imangoe-core reference`.
    fn write_reference() {
        let mut text = String::from(
            "# What each built-in look makes of 150 colors, at full strength and at 150%: see\n\
             # README.md. A line is the look's name, its amount, and what it makes of each color,\n\
             # as rrggbb, in the order of reference_colors in crates/core/src/grade/looks.rs.\n",
        );
        for look in looks() {
            for amount in AMOUNTS {
                let _ = write!(text, "{}\t{amount}\t", look.name);
                for rgb in graded(look, amount) {
                    for channel in rgb {
                        let _ = write!(text, "{:02x}", (channel + 0.5) as u8);
                    }
                }
                text.push('\n');
            }
        }
        fs::write(reference(), text).unwrap();
    }

    #[test]
    fn every_look_makes_of_each_color_what_the_reference_says() {
        if std::env::var_os("IMANGOE_WRITE_GRADE_REFERENCE").is_some() {
            write_reference();
        }
        let text = fs::read_to_string(reference()).unwrap();
        let mut checked = 0;
        let mut worst = (0.0, String::new());
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.split('\t');
            let (Some(name), Some(amount), Some(hexes)) =
                (fields.next(), fields.next(), fields.next())
            else {
                panic!("a line of the reference is short: {line}");
            };
            let look = looks()
                .iter()
                .find(|look| look.name == name)
                .unwrap_or_else(|| panic!("no look is called {name}"));
            let amount: f32 = amount.parse().unwrap();
            let expected: Vec<u8> = (0..hexes.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&hexes[at..at + 2], 16).unwrap())
                .collect();
            let colors = reference_colors();
            assert_eq!(expected.len(), colors.len() * 3, "{name} at {amount}");
            for (index, rgb) in graded(look, amount).into_iter().enumerate() {
                for c in 0..3 {
                    let off = (rgb[c] - f64::from(expected[index * 3 + c])).abs();
                    if off > worst.0 {
                        worst = (off, format!("{name} at {amount} on {:?}", colors[index]));
                    }
                }
            }
            checked += 1;
        }
        assert_eq!(
            checked,
            looks().len() * AMOUNTS.len(),
            "every look at every amount"
        );
        // The reference rounds to whole levels, so an engine that makes the same colors is at
        // most half a level off.
        assert!(worst.0 <= 0.51, "{} levels off: {}", worst.0, worst.1);
    }

    #[test]
    fn looks_are_grouped_in_order_with_names_of_their_own() {
        assert_eq!(looks().len(), 38);
        let mut groups: Vec<&str> = looks().iter().map(|look| look.group).collect();
        groups.dedup();
        assert_eq!(groups, GROUPS, "each group together, in order");
        for (i, look) in looks().iter().enumerate() {
            assert!(
                looks()[..i].iter().all(|other| other.name != look.name),
                "{} twice",
                look.name
            );
            assert!(
                Pipeline::of(std::slice::from_ref(&look.grade)).changes_colors(),
                "{}",
                look.name
            );
        }
    }
}
