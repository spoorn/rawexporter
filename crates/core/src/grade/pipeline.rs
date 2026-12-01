//! An edit worked out: its grades as stages a color goes through in turn, then its vignette and
//! grain.

use std::sync::LazyLock;

use super::color::decode;
use super::effects::{self, Effects};
use super::lut::{ChannelOrder, LUT_SIZE, Lut};
use super::stage::Stage;
use super::{Edit, Grade, in_parallel};

/// The linear light of each level a channel has: what the first stage starts from.
static DECODED: LazyLock<[f64; 256]> =
    LazyLock::new(|| std::array::from_fn(|level| decode(level as f64 / 255.0)));

/// What an edit does to a photo, worked out once for the colors of a picture or many.
pub struct Pipeline {
    /// The grades that change colors, in order.
    stages: Vec<Stage>,
    /// The vignette and grain, after the colors.
    effects: Effects,
}

impl Pipeline {
    /// What `edit` does: the look at its amount, then the panel's settings.
    pub fn new(edit: &Edit) -> Self {
        Self::of(&edit.grades())
    }

    /// What `grades` do one after the other. Their vignettes and grains add up, as far as the
    /// sliders go, as one vignette and one grain. Each takes its shape from the last of them
    /// that gives it one, a size or a feather not where it starts: the panel's shapes a look's
    /// vignette too.
    pub fn of(grades: &[Grade]) -> Self {
        let stages = grades
            .iter()
            .map(Stage::new)
            .filter(|stage| !stage.is_identity())
            .collect();
        let starts = Grade::default();
        let shape = |get: fn(&Grade) -> f32| {
            let start = get(&starts);
            let shape = grades.iter().rev().map(get).find(|&value| value != start);
            f64::from(shape.unwrap_or(start).clamp(0.0, 100.0)) / 100.0
        };
        let vignette: f32 = grades.iter().map(|grade| grade.vignette.amount).sum();
        let grain: f32 = grades.iter().map(|grade| grade.grain.amount).sum();
        Self {
            stages,
            effects: Effects {
                vignette: f64::from(vignette.clamp(-100.0, 100.0)) / 100.0,
                size: shape(|grade| grade.vignette.size),
                feather: shape(|grade| grade.vignette.feather),
                grain: f64::from(grain.clamp(0.0, 100.0)) / 100.0,
                grain_size: shape(|grade| grade.grain.size),
            },
        }
    }

    /// Whether it changes any color.
    pub fn changes_colors(&self) -> bool {
        !self.stages.is_empty()
    }

    /// Whether it changes anything, colors, vignette or grain.
    pub fn changes_anything(&self) -> bool {
        self.changes_colors() || self.effects.add_anything()
    }

    /// What the display color `rgb`, each channel 0 to 1, becomes.
    pub fn color(&self, rgb: [f64; 3]) -> [f64; 3] {
        self.stages
            .iter()
            .fold(rgb, |rgb, stage| stage.grade(rgb.map(decode)))
    }

    /// What the color with the levels `rgb` becomes, each channel 0 to 1.
    fn color_of_levels(&self, rgb: [u8; 3]) -> [f64; 3] {
        let Some((first, rest)) = self.stages.split_first() else {
            return rgb.map(|level| f64::from(level) / 255.0);
        };
        let start = first.grade(rgb.map(|level| DECODED[usize::from(level)]));
        rest.iter()
            .fold(start, |rgb, stage| stage.grade(rgb.map(decode)))
    }

    /// Its colors as a lookup table, for grading a picture quickly. A table is a few
    /// milliseconds' work, on up to eight threads.
    pub fn lut(&self) -> Lut {
        let size = LUT_SIZE;
        let levels: Vec<f64> = (0..size).map(|i| i as f64 / (size - 1) as f64).collect();
        let mut data = vec![0.0_f32; size * size * size * 3];
        in_parallel(&mut data, size * size * 3, |first, run| {
            for (red, slice) in (first..).zip(run.chunks_exact_mut(size * size * 3)) {
                let mut at = 0;
                for &green in &levels {
                    for &blue in &levels {
                        let graded = self.color([levels[red], green, blue]);
                        for channel in graded {
                            slice[at] = (channel * 255.0) as f32;
                            at += 1;
                        }
                    }
                }
            }
        });
        Lut { size, data }
    }

    /// Grades `pixels`, in `order`, in place, working out each pixel's color exactly rather than
    /// through a table: slower, for a JPEG. Alpha stays. Uses up to eight threads for a large
    /// picture.
    pub fn grade_pixels(&self, pixels: &mut [u8], order: ChannelOrder) {
        if !self.changes_colors() {
            return;
        }
        let offsets = order.offsets();
        in_parallel(pixels, 4, |_, run| {
            for pixel in run.chunks_exact_mut(4) {
                let graded = self.color_of_levels(offsets.map(|offset| pixel[offset]));
                for (offset, channel) in offsets.into_iter().zip(graded) {
                    pixel[offset] = (channel * 255.0 + 0.5) as u8;
                }
            }
        });
    }

    /// Adds the vignette and grain to `pixels`, `width` by `height` in `order`, a picture of the
    /// photo at `scale` of its full size: the vignette is measured from the frame, and the grain
    /// is the full size's, or as faint as it would look shrunk that much where it's finer than
    /// the picture's pixels. Uses up to eight threads for a large picture.
    pub fn add_effects(
        &self,
        pixels: &mut [u8],
        width: usize,
        height: usize,
        order: ChannelOrder,
        scale: f64,
    ) {
        effects::apply(pixels, width, height, order, &self.effects, scale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grade::{Grain, Histogram, Vignette, looks};

    /// A few thousand colors, the same every time.
    fn colors(count: usize) -> Vec<u8> {
        let mut seed = 1_u32;
        (0..count * 4)
            .map(|i| {
                if i % 4 == 3 {
                    return 255;
                }
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (seed >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn the_default_edit_changes_nothing() {
        let pipeline = Pipeline::new(&Edit::default());
        assert!(!pipeline.changes_anything());
        let lut = pipeline.lut();
        let original = colors(4000);
        let mut through_table = original.clone();
        let histogram = lut.apply(&mut through_table, ChannelOrder::Rgba);
        assert_eq!(through_table, original);
        assert_eq!(histogram.red.iter().sum::<u32>(), 4000);
        // Counted as it is, the picture has the levels the table counts it with.
        assert_eq!(Histogram::of(&original, ChannelOrder::Rgba), histogram);
        let bgra: Vec<u8> = original
            .chunks_exact(4)
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
            .collect();
        assert_eq!(Histogram::of(&bgra, ChannelOrder::Bgra), histogram);
        let mut graded = original.clone();
        pipeline.grade_pixels(&mut graded, ChannelOrder::Rgba);
        assert_eq!(graded, original);
        // Every level of every channel survives the table.
        for level in 0..=255 {
            assert_eq!(
                lut.color_of([level, 255 - level, level / 2]),
                [level, 255 - level, level / 2]
            );
        }
    }

    #[test]
    fn the_table_is_close_to_grading_each_color() {
        let original = colors(3000);
        for look in looks() {
            let pipeline = Pipeline::of(std::slice::from_ref(&look.grade));
            let mut through_table = original.clone();
            pipeline.lut().apply(&mut through_table, ChannelOrder::Rgba);
            let mut exact = original.clone();
            pipeline.grade_pixels(&mut exact, ChannelOrder::Rgba);
            let errors: Vec<f64> = through_table
                .iter()
                .zip(&exact)
                .map(|(&a, &b)| f64::from(a.abs_diff(b)))
                .collect();
            let mean = errors.iter().sum::<f64>() / (3000.0 * 3.0);
            let worst = errors
                .iter()
                .fold(0.0, |worst: f64, &error| worst.max(error));
            // Random colors are far more saturated than a photo's. A palette pull bends hues
            // sharply where it splits between two colors, which the table blends across: a few
            // colors there come out up to 40 levels off, at any size of table worth making.
            // Thermal's six colors turn faster than the table's steps, a third of a level on
            // average.
            assert!(mean < 0.5, "{}: mean {mean}", look.name);
            assert!(worst <= 40.0, "{}: worst {worst}", look.name);
        }
    }

    #[test]
    fn channel_order_only_says_where_each_channel_is() {
        let pipeline = Pipeline::of(&[looks()[5].grade.clone()]);
        let rgba = colors(500);
        let bgra: Vec<u8> = rgba
            .chunks_exact(4)
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
            .collect();
        let ways: [fn(&Pipeline, &mut Vec<u8>, ChannelOrder); 2] = [
            |pipeline, pixels, order| {
                pipeline.lut().apply(pixels, order);
            },
            |pipeline, pixels, order| pipeline.grade_pixels(pixels, order),
        ];
        for apply in ways {
            let mut as_rgba = rgba.clone();
            apply(&pipeline, &mut as_rgba, ChannelOrder::Rgba);
            let mut as_bgra = bgra.clone();
            apply(&pipeline, &mut as_bgra, ChannelOrder::Bgra);
            for (a, b) in as_rgba.chunks_exact(4).zip(as_bgra.chunks_exact(4)) {
                assert_eq!([a[0], a[1], a[2], a[3]], [b[2], b[1], b[0], b[3]]);
            }
        }
    }

    #[test]
    fn a_look_then_the_panel_go_one_after_the_other() {
        let look = &looks()[0].grade;
        let warmer = Grade {
            temperature: 40.0,
            ..Grade::default()
        };
        let mut edit = Edit::look(look.clone());
        edit.settings = warmer.clone();
        let both = Pipeline::new(&edit);
        let first = Pipeline::of(std::slice::from_ref(look));
        let then = Pipeline::of(&[warmer]);
        let color = [0.3, 0.5, 0.7];
        let in_turn = then.color(first.color(color));
        let together = both.color(color);
        assert!((0..3).all(|c| (in_turn[c] - together[c]).abs() < 1e-12));

        // A look at 0% is no look.
        edit.amount = 0.0;
        let warmer_alone = Pipeline::new(&edit).color(color);
        assert!((0..3).all(|c| (warmer_alone[c] - then.color(color)[c]).abs() < 1e-12));
    }

    #[test]
    fn vignettes_and_grains_add_up_as_far_as_the_sliders_go() {
        let darker = Grade {
            vignette: Vignette {
                amount: -80.0,
                ..Vignette::default()
            },
            grain: Grain {
                amount: 70.0,
                ..Grain::default()
            },
            ..Grade::default()
        };
        let pipeline = Pipeline::of(&[darker.clone(), darker]);
        let effects = pipeline.effects;
        assert_eq!((effects.vignette, effects.grain), (-1.0, 1.0));
        assert_eq!(
            (effects.size, effects.feather, effects.grain_size),
            (0.5, 0.5, 0.0)
        );
        assert!(!pipeline.changes_colors());
        assert!(pipeline.changes_anything());
    }

    #[test]
    fn the_last_grade_to_shape_the_vignette_or_grain_shapes_them() {
        let look = Grade {
            vignette: Vignette {
                amount: -30.0,
                size: 20.0,
                feather: 50.0,
            },
            grain: Grain {
                amount: 15.0,
                size: 40.0,
            },
            ..Grade::default()
        };
        let mut panel = Grade::default();

        // The panel shaping nothing, the look's shapes go.
        let effects = Pipeline::of(&[look.clone(), panel.clone()]).effects;
        assert_eq!((effects.size, effects.grain_size), (0.2, 0.4));
        // A shape of the panel's goes for the look's vignette too, with no vignette of its own.
        panel.vignette.feather = 90.0;
        panel.grain.size = 100.0;
        let effects = Pipeline::of(&[look, panel.clone()]).effects;
        assert_eq!(
            (
                effects.vignette,
                effects.size,
                effects.feather,
                effects.grain_size
            ),
            (-0.3, 0.2, 0.9, 1.0)
        );
        // Shapes alone add nothing.
        assert!(!Pipeline::of(&[panel]).changes_anything());
    }
}
