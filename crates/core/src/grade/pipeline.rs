//! An edit worked out: its grades as stages a color goes through in turn, its local adjustments,
//! each the edit's grades with its own after them, mixed in over its area, then its vignette and
//! grain.

use std::sync::LazyLock;

use super::color::decode;
use super::effects::{self, Effects, Shading, exact_level, exact_light};
use super::lut::{ChannelOrder, LUT_SIZE, Lut};
use super::stage::Stage;
use super::{Edit, Grade, in_parallel};
use crate::geometry::{Geometry, Mapping};
use crate::retouch::{Area, Coverage, Kind};
use crate::thumbnail::FullPixels;

/// The linear light of each level an 8-bit channel has: what the first stage starts from.
pub(super) static DECODED: LazyLock<[f64; 256]> =
    LazyLock::new(|| std::array::from_fn(|level| decode(level as f64 / 255.0)));

/// The linear light of each level a 16-bit channel has, half a megabyte, made the first time a
/// 16-bit picture is graded.
static DECODED_16: LazyLock<Vec<f64>> = LazyLock::new(|| {
    (0..=u16::MAX)
        .map(|level| decode(f64::from(level) / 65535.0))
        .collect()
});

/// What an edit does to a photo, worked out once for the colors of a picture or many.
pub struct Pipeline {
    /// The grades that change colors, in order.
    stages: Vec<Stage>,
    /// The local adjustments that change colors, in turn.
    locals: Vec<Local>,
    /// The vignette and grain, after the colors.
    effects: Effects,
}

/// A local adjustment worked out: its area, and the stages its colors go through, the edit's
/// grades with its own after them.
struct Local {
    area: Area,
    stages: Vec<Stage>,
}

impl Pipeline {
    /// What `edit` does: the look at its amount, then the panel's settings, and over each local
    /// adjustment's area, those with its own after them.
    pub fn new(edit: &Edit) -> Self {
        let grades = edit.grades();
        let mut pipeline = Self::of(&grades);
        pipeline.locals = edit
            .retouches
            .iter()
            .filter_map(|retouch| {
                let Kind::Adjust(grade) = &retouch.kind else {
                    return None;
                };
                let own = grade.light_and_color();
                if Stage::new(&own).is_identity() {
                    return None;
                }
                let mut all = grades.clone();
                all.push(own);
                Some(Local {
                    area: retouch.area.clone(),
                    stages: Self::of(&all).stages,
                })
            })
            .collect();
        pipeline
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
            locals: Vec::new(),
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

    /// Whether it has a vignette.
    pub fn adds_vignette(&self) -> bool {
        self.effects.vignette != 0.0
    }

    /// Whether it has grain.
    pub fn adds_grain(&self) -> bool {
        self.effects.grain != 0.0
    }

    /// What the display color `rgb`, each channel 0 to 1, becomes.
    pub fn color(&self, rgb: [f64; 3]) -> [f64; 3] {
        through(&self.stages, rgb)
    }

    /// What the display color `rgb` becomes, each channel 0 to 1, given its linear light, as
    /// [`Pipeline::color`] works it out.
    fn color_of(&self, rgb: [f64; 3], light: [f64; 3]) -> [f64; 3] {
        through_light(&self.stages, rgb, light)
    }

    /// Its colors as a lookup table, for grading a picture quickly. A table is a few
    /// milliseconds' work, on up to eight threads.
    pub fn lut(&self) -> Lut {
        table_of(&self.stages)
    }

    /// Whether it has local adjustments that change colors, which [`Pipeline::local_luts`] and
    /// [`Pipeline::local_masks`] give for the screen.
    pub fn has_locals(&self) -> bool {
        !self.locals.is_empty()
    }

    /// The colors of each local adjustment as a lookup table, in turn, as [`Pipeline::lut`] gives
    /// the edit's.
    pub fn local_luts(&self) -> Vec<Lut> {
        self.locals
            .iter()
            .map(|local| table_of(&local.stages))
            .collect()
    }

    /// How much of each pixel of the frame `mapping` makes of a picture `size` of the whole photo,
    /// upright, each local adjustment's area covers, in turn: a mask of the frame's size, row by
    /// row, or none for one that covers none of it. For [`Lut::apply_mixed`]. Uses up to a thread
    /// per core for a large frame.
    pub fn local_masks(&self, size: (u32, u32), mapping: &Mapping) -> Vec<Option<Vec<f32>>> {
        let (width, height) = mapping.size();
        let width = width as usize;
        self.locals
            .iter()
            .map(|local| {
                let coverage = local.area.mask(size.0, size.1)?;
                let mut mask = vec![0.0_f32; width * height as usize];
                if width == 0 {
                    return Some(mask);
                }
                in_parallel(&mut mask, width, |first_row, rows| {
                    for (y, row) in (first_row..).zip(rows.chunks_exact_mut(width)) {
                        let y = y as u32;
                        let covered = |at: usize| {
                            let across = size.0.max(1) as usize;
                            coverage.at((at % across) as u32, (at / across) as u32)
                        };
                        match mapping.run(y) {
                            Some(start) => {
                                for (x, covering) in row.iter_mut().enumerate() {
                                    *covering = covered(start + x);
                                }
                            }
                            None => {
                                for (covering, at) in row.iter_mut().zip(mapping.row(y)) {
                                    *covering = covered(at);
                                }
                            }
                        }
                    }
                });
                Some(mask)
            })
            .collect()
    }

    /// `picture`, a photo's full picture, as this grades it in the frame `geometry` makes of it,
    /// for a JPEG: the picture turned and cropped, each pixel's color worked out exactly, rather
    /// than through a table, from every bit it has, then the vignette and grain, also exactly and
    /// measured from the frame, then over white where it isn't opaque, as a JPEG has no
    /// transparency, rounded to 8 bits once, at the end. RGB, row by row, the frame's size,
    /// [`Geometry::frame`]. Uses up to a thread per core.
    pub fn render(&self, picture: &FullPixels, geometry: &Geometry) -> Vec<u8> {
        let mapping = geometry.mapping(picture.dimensions());
        let (width, height) = mapping.size();
        let (width, height) = (width as usize, height as usize);
        let mut rgb = vec![0; width * height * 3];
        if width == 0 || height == 0 {
            return rgb;
        }
        let shaded = self.effects.add_anything();
        // Each local adjustment's area on the whole picture, upright, read through the same
        // mapping as the pixels.
        let size = picture.dimensions();
        let locals: Vec<(&[Stage], Coverage)> = self
            .locals
            .iter()
            .filter_map(|local| Some((local.stages.as_slice(), local.area.mask(size.0, size.1)?)))
            .collect();
        let locals = Locals {
            locals: &locals,
            across: size.0,
        };
        in_parallel(&mut rgb, width * 3, |first_row, rows| {
            let mut shading = shaded.then(|| Shading::new(&self.effects, width, height, 1.0));
            for (y, line) in (first_row..).zip(rows.chunks_exact_mut(width * 3)) {
                let row = shading.as_mut().map(|shading| shading.row(y));
                let out = line.chunks_exact_mut(3);
                let y = y as u32;
                match picture {
                    FullPixels::Rgba8(image) => {
                        let pixel = |pixel: &[u8]| {
                            let levels = [pixel[0], pixel[1], pixel[2]];
                            let alpha = f64::from(pixel[3]) / 255.0;
                            (
                                levels.map(|level| f64::from(level) / 255.0),
                                levels.map(|level| DECODED[usize::from(level)]),
                                alpha,
                            )
                        };
                        let raw = image.as_raw();
                        match mapping.run(y) {
                            Some(start) => {
                                let run = raw[start * 4..][..width * 4].chunks_exact(4);
                                let each = (start..).zip(run.map(pixel));
                                self.render_row(out, each, row.as_ref(), &locals);
                            }
                            None => {
                                let each =
                                    mapping.row(y).map(|at| (at, pixel(&raw[at * 4..][..4])));
                                self.render_row(out, each, row.as_ref(), &locals);
                            }
                        }
                    }
                    FullPixels::Rgb16(image) => {
                        let pixel = |pixel: &[u16]| {
                            let levels = [pixel[0], pixel[1], pixel[2]];
                            (
                                levels.map(|level| f64::from(level) / 65535.0),
                                levels.map(|level| DECODED_16[usize::from(level)]),
                                1.0,
                            )
                        };
                        let raw = image.as_raw();
                        match mapping.run(y) {
                            Some(start) => {
                                let run = raw[start * 3..][..width * 3].chunks_exact(3);
                                let each = (start..).zip(run.map(pixel));
                                self.render_row(out, each, row.as_ref(), &locals);
                            }
                            None => {
                                let each =
                                    mapping.row(y).map(|at| (at, pixel(&raw[at * 3..][..3])));
                                self.render_row(out, each, row.as_ref(), &locals);
                            }
                        }
                    }
                    FullPixels::Rgba16(image) => {
                        let pixel = |pixel: &[u16]| {
                            let levels = [pixel[0], pixel[1], pixel[2]];
                            let alpha = f64::from(pixel[3]) / 65535.0;
                            (
                                levels.map(|level| f64::from(level) / 65535.0),
                                levels.map(|level| DECODED_16[usize::from(level)]),
                                alpha,
                            )
                        };
                        let raw = image.as_raw();
                        match mapping.run(y) {
                            Some(start) => {
                                let run = raw[start * 4..][..width * 4].chunks_exact(4);
                                let each = (start..).zip(run.map(pixel));
                                self.render_row(out, each, row.as_ref(), &locals);
                            }
                            None => {
                                let each =
                                    mapping.row(y).map(|at| (at, pixel(&raw[at * 4..][..4])));
                                self.render_row(out, each, row.as_ref(), &locals);
                            }
                        }
                    }
                }
            }
        });
        rgb
    }

    /// [`Pipeline::render`] for a row: `pixels` gives each pixel's place in the picture, its
    /// display color and linear light, each channel 0 to 1, and its alpha, and `out` takes it,
    /// graded, the colors of each of `locals` mixed in as far as its area covers it, worked out
    /// only where it does, shaded as `shading` says, over white and rounded.
    fn render_row<'a>(
        &self,
        out: impl Iterator<Item = &'a mut [u8]>,
        pixels: impl Iterator<Item = (usize, ([f64; 3], [f64; 3], f64))>,
        shading: Option<&effects::Row<'_>>,
        locals: &Locals<'_>,
    ) {
        for (x, (out, (at, (rgb, light, alpha)))) in out.zip(pixels).enumerate() {
            let mut color = self.color_of(rgb, light);
            if !locals.locals.is_empty() {
                let across = locals.across.max(1) as usize;
                let (x, y) = ((at % across) as u32, (at / across) as u32);
                for (stages, coverage) in locals.locals {
                    let covered = f64::from(coverage.at(x, y));
                    if covered > 0.0 {
                        let local = through_light(stages, rgb, light);
                        color = mix(color, local, covered);
                    }
                }
            }
            let mut levels = color.map(|channel| channel * 255.0);
            if let Some(shading) = shading {
                levels = shading.shade(x, levels, exact_light, exact_level);
            }
            for (out, level) in out.iter_mut().zip(levels) {
                let over_white = level * alpha + 255.0 * (1.0 - alpha);
                *out = (over_white.clamp(0.0, 255.0) + 0.5) as u8;
            }
        }
    }

    /// Adds the vignette and grain to `pixels`, `width` by `height` in `order`, a picture of the
    /// photo at `scale` of its full size: the vignette is measured from the frame, and the grain
    /// is the full size's, or as faint as it would look shrunk that much where it's finer than
    /// the picture's pixels. Uses up to a thread per core for a large picture.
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

    /// Adds the grain alone to `pixels`, as [`Pipeline::add_effects`] adds it, leaving out the
    /// vignette: for a picture of the whole photo while a crop is being chosen, which the vignette
    /// is measured from.
    pub fn add_grain(
        &self,
        pixels: &mut [u8],
        width: usize,
        height: usize,
        order: ChannelOrder,
        scale: f64,
    ) {
        let grain = Effects {
            vignette: 0.0,
            ..self.effects
        };
        effects::apply(pixels, width, height, order, &grain, scale);
    }
}

/// The local adjustments [`Pipeline::render`] mixes in: each its stages and its area on the
/// picture, which is `across` pixels wide.
struct Locals<'a> {
    locals: &'a [(&'a [Stage], Coverage)],
    across: u32,
}

/// What the display color `rgb`, each channel 0 to 1, becomes through `stages`, in turn.
fn through(stages: &[Stage], rgb: [f64; 3]) -> [f64; 3] {
    stages
        .iter()
        .fold(rgb, |rgb, stage| stage.grade(rgb.map(decode)))
}

/// What the display color `rgb` becomes through `stages`, given its linear light, as [`through`]
/// works it out.
fn through_light(stages: &[Stage], rgb: [f64; 3], light: [f64; 3]) -> [f64; 3] {
    let Some((first, rest)) = stages.split_first() else {
        return rgb;
    };
    rest.iter().fold(first.grade(light), |rgb, stage| {
        stage.grade(rgb.map(decode))
    })
}

/// `from`, moved toward `to` as far as `amount`, 0 to 1, says.
fn mix(from: [f64; 3], to: [f64; 3], amount: f64) -> [f64; 3] {
    std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * amount)
}

/// What `stages` do to the colors as a lookup table, a few milliseconds' work, on up to eight
/// threads.
fn table_of(stages: &[Stage]) -> Lut {
    let size = LUT_SIZE;
    let levels: Vec<f64> = (0..size).map(|i| i as f64 / (size - 1) as f64).collect();
    let mut data = vec![0.0_f32; size * size * size * 3];
    in_parallel(&mut data, size * size * 3, |first, run| {
        for (red, slice) in (first..).zip(run.chunks_exact_mut(size * size * 3)) {
            let mut at = 0;
            for &green in &levels {
                for &blue in &levels {
                    let graded = through(stages, [levels[red], green, blue]);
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

#[cfg(test)]
mod tests {
    use image::{Rgb, Rgba, RgbaImage};

    use super::*;
    use crate::geometry::{Crop, Turn};
    use crate::grade::{Grain, Histogram, Vignette, looks};
    use crate::retouch::Retouch;
    use crate::thumbnail::{Rgb16Image, Rgba16Image};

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

    /// `pixels`, RGBA, as a picture a pixel high, graded exactly, as [`Pipeline::render`] grades
    /// a photo for a JPEG.
    fn rendered(pipeline: &Pipeline, pixels: &[u8]) -> Vec<u8> {
        let width = (pixels.len() / 4) as u32;
        let picture = RgbaImage::from_raw(width, 1, pixels.to_vec()).unwrap();
        pipeline.render(&FullPixels::Rgba8(picture), &Geometry::default())
    }

    /// The red, green and blue of `pixels`, RGBA.
    fn rgb_of(pixels: &[u8]) -> Vec<u8> {
        pixels
            .chunks_exact(4)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect()
    }

    /// A grey picture `width` by `height`, 8 bits a channel.
    fn grey(width: u32, height: u32) -> FullPixels {
        FullPixels::Rgba8(RgbaImage::from_pixel(
            width,
            height,
            Rgba([128, 128, 128, 255]),
        ))
    }

    /// An edit of nothing but a local adjustment, one stop brighter, over `area`.
    fn brighter_over(area: Area) -> Edit {
        let brighter = Grade {
            exposure: 1.0,
            ..Grade::default()
        };
        Edit {
            retouches: vec![Retouch {
                id: 1,
                kind: Kind::Adjust(Box::new(brighter)),
                area,
            }],
            ..Edit::default()
        }
    }

    /// `pixels`, RGBA, graded on screen by `pipeline` in the frame `geometry` makes of a picture
    /// `size`: gathered, then through its tables, each local's mixed in by its mask. RGB.
    fn on_screen(
        pipeline: &Pipeline,
        pixels: &[u8],
        size: (u32, u32),
        geometry: &Geometry,
    ) -> Vec<u8> {
        let mapping = geometry.mapping(size);
        let mut framed = crate::geometry::gather(pixels, 4, &mapping);
        let table = pipeline.lut();
        let tables = pipeline.local_luts();
        let masks = pipeline.local_masks(size, &mapping);
        let locals: Vec<(&Lut, &[f32])> = tables
            .iter()
            .zip(&masks)
            .filter_map(|(table, mask)| Some((table, mask.as_deref()?)))
            .collect();
        table.apply_mixed(&mut framed, ChannelOrder::Rgba, &locals);
        rgb_of(&framed)
    }

    #[test]
    fn a_local_adjustment_grades_its_area_alone_its_feather_between() {
        let mut area = Area::lasso([[0.2, 0.2], [0.6, 0.2], [0.6, 0.6], [0.2, 0.6]]);
        area.feather = 0.02;
        let pipeline = Pipeline::new(&brighter_over(area));
        assert!(pipeline.has_locals());
        assert!(!pipeline.changes_colors(), "the edit's own colors stay");
        let picture = grey(100, 100);

        let rendered = pipeline.render(&picture, &Geometry::default());

        let at = |x: usize, y: usize| rendered[(y * 100 + x) * 3];
        let brighter = Pipeline::of(&[Grade {
            exposure: 1.0,
            ..Grade::default()
        }])
        .render(&picture, &Geometry::default());
        assert_eq!(at(40, 40), brighter[0], "inside, its colors");
        assert_eq!(at(80, 80), 128, "outside, the edit's");
        let edge = at(60, 40);
        assert!(
            edge > 128 && edge < at(40, 40),
            "the feather between: {edge}"
        );
        // The screen's tables come within a level of it.
        let FullPixels::Rgba8(image) = &picture else {
            unreachable!()
        };
        let screen = on_screen(&pipeline, image.as_raw(), (100, 100), &Geometry::default());
        for (shown, saved) in screen.iter().zip(&rendered) {
            assert!(shown.abs_diff(*saved) <= 1, "{shown} against {saved}");
        }
        // An adjustment that changes nothing is none.
        let nothing = Edit {
            retouches: vec![Retouch {
                id: 1,
                kind: Kind::Adjust(Box::default()),
                area: Area::lasso([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]),
            }],
            ..Edit::default()
        };
        assert!(!Pipeline::new(&nothing).has_locals());
    }

    #[test]
    fn a_local_adjustment_stays_on_its_part_of_the_photo_turned_and_cropped() {
        // Over the photo's left half, which a quarter turn clockwise makes the frame's top.
        let left = Area::lasso([[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]]);
        let pipeline = Pipeline::new(&brighter_over(left));
        let geometry = Geometry {
            turn: Turn::new(1, false),
            crop: Crop {
                left: 0.0,
                top: 0.0,
                right: 1.0,
                bottom: 0.75,
            },
        };
        let picture = grey(100, 60);

        let rendered = pipeline.render(&picture, &geometry);

        assert_eq!(geometry.frame((100, 60)), (60, 75));
        let at = |x: usize, y: usize| rendered[(y * 60 + x) * 3];
        assert!(
            at(30, 20) > 150,
            "the left half, turned to the top: {}",
            at(30, 20)
        );
        assert_eq!(at(30, 70), 128, "the right half, below it");
        let FullPixels::Rgba8(image) = &picture else {
            unreachable!()
        };
        let screen = on_screen(&pipeline, image.as_raw(), (100, 60), &geometry);
        for (shown, saved) in screen.iter().zip(&rendered) {
            assert!(shown.abs_diff(*saved) <= 1, "{shown} against {saved}");
        }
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
        assert_eq!(rendered(&pipeline, &original), rgb_of(&original));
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
            // Its colors alone: a table has no vignette or grain.
            let colors = Grade {
                vignette: Vignette::default(),
                grain: Grain::default(),
                ..look.grade.clone()
            };
            let pipeline = Pipeline::of(&[colors]);
            let mut through_table = original.clone();
            pipeline.lut().apply(&mut through_table, ChannelOrder::Rgba);
            let exact = rendered(&pipeline, &original);
            let errors: Vec<f64> = rgb_of(&through_table)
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
        let table = pipeline.lut();
        let mut as_rgba = rgba.clone();
        table.apply(&mut as_rgba, ChannelOrder::Rgba);
        let mut as_bgra = bgra.clone();
        table.apply(&mut as_bgra, ChannelOrder::Bgra);
        for (a, b) in as_rgba.chunks_exact(4).zip(as_bgra.chunks_exact(4)) {
            assert_eq!([a[0], a[1], a[2], a[3]], [b[2], b[1], b[0], b[3]]);
        }
    }

    #[test]
    fn a_16_bit_picture_keeps_every_level_a_push_spreads_out() {
        // The shadows of a smooth gradient, a quarter of the way up, pushed two stops brighter.
        let brighter = Pipeline::of(&[Grade {
            exposure: 2.0,
            ..Grade::default()
        }]);
        let levels: Vec<u16> = (0..4096).map(|i| i * 4).collect();
        let deep = Rgb16Image::from_fn(4096, 1, |x, _| Rgb([levels[x as usize]; 3]));
        // The same gradient as an 8-bit photo has it.
        let shallow = RgbaImage::from_fn(4096, 1, |x, _| {
            let level = ((u32::from(levels[x as usize]) * 255 + 32767) / 65535) as u8;
            Rgba([level, level, level, 255])
        });
        let skipped = |rgb: Vec<u8>| {
            let reds: Vec<u8> = rgb.chunks_exact(3).map(|pixel| pixel[0]).collect();
            assert!(
                reds.windows(2).all(|pair| pair[0] <= pair[1]),
                "it keeps rising"
            );
            let (first, last) = (reds[0], reds[reds.len() - 1]);
            (first..=last).filter(|level| !reds.contains(level)).count()
        };

        let from_deep = skipped(brighter.render(&FullPixels::Rgb16(deep), &Geometry::default()));
        let from_shallow =
            skipped(brighter.render(&FullPixels::Rgba8(shallow), &Geometry::default()));

        // Two stops spread each 8-bit level of the shadows over two or three: some are never
        // reached, as bands in a sky. Sixteen bits reach them all.
        assert_eq!(from_deep, 0);
        assert!(from_shallow > 20, "{from_shallow} levels skipped");
    }

    #[test]
    fn puts_what_is_not_opaque_over_white() {
        let none = Pipeline::new(&Edit::default());
        let shallow =
            RgbaImage::from_raw(3, 1, vec![10, 20, 30, 255, 255, 0, 0, 0, 0, 0, 0, 128]).unwrap();
        let deep = Rgba16Image::from_raw(2, 1, vec![0, 0, 0, 0, 0, 0, 0, 32768]).unwrap();

        assert_eq!(
            none.render(&FullPixels::Rgba8(shallow), &Geometry::default()),
            [10, 20, 30, 255, 255, 255, 127, 127, 127]
        );
        assert_eq!(
            none.render(&FullPixels::Rgba16(deep), &Geometry::default()),
            [255, 255, 255, 127, 127, 127]
        );
    }

    #[test]
    fn a_jpeg_gets_the_vignette_and_grain_the_screen_shows() {
        let pipeline = Pipeline::of(&[Grade {
            vignette: Vignette {
                amount: -60.0,
                ..Vignette::default()
            },
            grain: Grain {
                amount: 40.0,
                size: 70.0,
            },
            ..Grade::default()
        }]);
        let (width, height) = (120, 80);
        let picture = RgbaImage::from_pixel(width, height, Rgba([180, 120, 60, 255]));
        let mut on_screen = picture.as_raw().clone();
        pipeline.add_effects(
            &mut on_screen,
            width as usize,
            height as usize,
            ChannelOrder::Rgba,
            1.0,
        );

        let saved = pipeline.render(&FullPixels::Rgba8(picture), &Geometry::default());

        // The same math, through tables on screen and exactly for a JPEG.
        let worst = rgb_of(&on_screen)
            .iter()
            .zip(&saved)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 1, "{worst} levels apart");
        assert!(saved[..3] != [180, 120, 60], "a corner is shaded");
    }

    #[test]
    fn renders_the_frame_the_geometry_makes_with_the_vignette_measured_from_it() {
        use crate::geometry::{Crop, Turn};

        let pipeline = Pipeline::of(&[Grade {
            saturation: -40.0,
            vignette: Vignette {
                amount: -70.0,
                ..Vignette::default()
            },
            ..Grade::default()
        }]);
        // A gradient, so each pixel tells where it was.
        let picture = RgbaImage::from_fn(60, 40, |x, y| Rgba([x as u8 * 4, y as u8 * 6, 90, 255]));
        let geometry = Geometry {
            turn: Turn::new(1, true),
            crop: Crop::of_pixels([5, 10, 35, 50], (40, 60)),
        };
        // The part kept, turned, as a picture of its own.
        let mapping = geometry.mapping(picture.dimensions());
        let (width, height) = mapping.size();
        let turned = RgbaImage::from_fn(width, height, |x, y| {
            let (source_x, source_y) = mapping.source_of(x, y);
            *picture.get_pixel(source_x, source_y)
        });

        let framed = pipeline.render(&FullPixels::Rgba8(picture), &geometry);

        assert_eq!((width, height), (30, 40));
        assert_eq!(framed.len(), 30 * 40 * 3);
        assert_eq!(
            framed,
            pipeline.render(&FullPixels::Rgba8(turned), &Geometry::default()),
            "the frame graded as a picture of its own, its corners shaded"
        );
    }

    #[test]
    fn an_empty_picture_renders_empty_in_any_frame() {
        use crate::geometry::{Crop, Turn};

        let none = Pipeline::new(&Edit::default());
        let turned = Geometry {
            turn: Turn::new(1, false),
            crop: Crop::of_pixels([1, 1, 3, 3], (4, 4)),
        };
        for (width, height) in [(0, 0), (0, 7), (7, 0)] {
            let empty = FullPixels::Rgba8(RgbaImage::new(width, height));
            assert!(none.render(&empty, &turned).is_empty());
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
