//! The retouch tools' selection, UI-free: the lassos drawn over the photo, each closed as the
//! button is let go, taking the place of the selection or, with Shift or Alt held as it began,
//! added to it or taken away from it, the brush's strokes, added to it or with Alt taken away
//! from it, or taken whole for Heal, and what the wand picks, put in it as a lasso is
//! ([`Selection::put`]). Their points are kept in the upright photo's coordinates,
//! as parts of its width and height, as a retouch's area is, so the selection is the same part
//! of every picture of the photo, and of every format of a shot, however the edit turns and crops
//! it. A point of the window goes there from the frame drawn on screen, through the crop and the
//! turn back ([`upright_at`]), and back the other way to be drawn ([`drawn_at`]).

use std::sync::Arc;

use imangoe_core::geometry::Geometry;
use imangoe_core::retouch::{Area, Op, Shape};
use serde::{Deserialize, Serialize};

/// How far apart, in logical pixels, a lasso's points are at least: the pointer moving less adds
/// none.
const LEAST_STEP: f64 = 1.0;
/// How large, in logical pixels, a lasso has to be each way, at least one of them, not to be taken
/// for a click.
const LEAST_LASSO: f64 = 4.0;

/// Where a frame is drawn in the window: its left, top, width and height, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drawn {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// Where the point `(x, y)` of the window is in the upright photo, as parts of its width and
/// height, with the photo's frame, as `geometry` turns and crops it, drawn at `drawn`: outside 0
/// to 1 off the photo.
pub fn upright_at(drawn: Drawn, geometry: &Geometry, (x, y): (f64, f64)) -> [f32; 2] {
    let across = (x - drawn.left) / drawn.width.max(1e-9);
    let down = (y - drawn.top) / drawn.height.max(1e-9);
    let (x, y) = geometry.upright_point((across, down));
    [x as f32, y as f32]
}

/// Where the point `point` of the upright photo, as parts of its width and height, is drawn in
/// the window, with the photo's frame, as `geometry` turns and crops it, drawn at `drawn`.
pub fn drawn_at(drawn: Drawn, geometry: &Geometry, [x, y]: [f32; 2]) -> (f64, f64) {
    let (across, down) = geometry.frame_point((f64::from(x), f64::from(y)));
    (
        drawn.left + across * drawn.width,
        drawn.top + down * drawn.height,
    )
}

/// What a lasso, a brush's stroke or a click of the wand does to the selection: by the keys held
/// as it began, or else the tool's mode, which the settings keep.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Making {
    /// It's the selection, in place of what was selected.
    #[default]
    New,
    /// It's added to the selection, as with Shift.
    Add,
    /// It's taken away from the selection, as with Alt.
    Subtract,
}

impl Making {
    /// What a lasso or a click of the wand begun with `shift` or `alt` held does, its tool's mode
    /// being `mode`: Shift adds, Alt takes away, both make a new selection, and neither does as
    /// the mode says.
    pub fn of(shift: bool, alt: bool, mode: Self) -> Self {
        match (shift, alt) {
            (true, false) => Self::Add,
            (false, true) => Self::Subtract,
            (true, true) => Self::New,
            (false, false) => mode,
        }
    }

    /// What a brush's stroke begun with `alt` held does: Alt takes away; otherwise, Shift held
    /// or not, it adds, as a brush paints on.
    pub fn painting(alt: bool) -> Self {
        if alt { Self::Subtract } else { Self::Add }
    }
}

/// What draws over the photo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pen {
    /// A lasso, closed from its last point back to its first.
    Lasso,
    /// A round brush `radius` across, a part of the photo's long side.
    Brush { radius: f32 },
}

/// A lasso or a stroke being drawn.
#[derive(Debug, Clone, PartialEq)]
struct Drawing {
    pen: Pen,
    making: Making,
    /// Its points in the upright photo.
    points: Vec<[f32; 2]>,
    /// How far apart its points are at least, in logical pixels.
    step: f64,
    /// Where the last point was in the window, and how far its points reach there each way.
    last: (f64, f64),
    least: (f64, f64),
    most: (f64, f64),
}

/// The selection of the retouch tools: the lassos and strokes closed, in turn, and the one being
/// drawn.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selection {
    shapes: Vec<(Op, Shape)>,
    drawing: Option<Drawing>,
    /// Goes up whenever the shapes closed change.
    version: u64,
}

impl Selection {
    /// Whether nothing is selected, a lasso being drawn or not.
    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    /// Whether a lasso is being drawn.
    pub fn is_drawing(&self) -> bool {
        self.drawing.is_some()
    }

    /// Goes up whenever the lassos closed change, for what's drawn of them.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The lassos and strokes closed, each added or taken away, in turn.
    pub fn shapes(&self) -> &[(Op, Shape)] {
        &self.shapes
    }

    /// The points of the lasso or stroke being drawn, in the upright photo, what draws it, and
    /// what it does.
    pub fn drawing(&self) -> Option<(&[[f32; 2]], Pen, Making)> {
        self.drawing
            .as_ref()
            .map(|drawing| (drawing.points.as_slice(), drawing.pen, drawing.making))
    }

    /// Begins a lasso at `point` of the upright photo, which is `screen` in the window, doing what
    /// `making` says once it's closed. Taking away from nothing selected, it makes nothing.
    pub fn begin(&mut self, point: [f32; 2], screen: (f64, f64), making: Making) {
        self.begin_with(Pen::Lasso, point, screen, making, LEAST_STEP);
    }

    /// Begins a stroke of a round brush `radius` across, a part of the photo's long side, at
    /// `point` of the upright photo, which is `screen` in the window, its points at least `step`
    /// logical pixels apart, doing what `making` says once it's closed.
    pub fn begin_stroke(
        &mut self,
        radius: f32,
        point: [f32; 2],
        screen: (f64, f64),
        making: Making,
        step: f64,
    ) {
        let pen = Pen::Brush { radius };
        self.begin_with(pen, point, screen, making, step.max(LEAST_STEP));
    }

    fn begin_with(
        &mut self,
        pen: Pen,
        point: [f32; 2],
        screen: (f64, f64),
        making: Making,
        step: f64,
    ) {
        self.drawing = Some(Drawing {
            pen,
            making,
            points: vec![point],
            step,
            last: screen,
            least: screen,
            most: screen,
        });
    }

    /// The pointer went on to `point` of the upright photo, `screen` in the window, while a lasso
    /// or stroke is drawn: a point of it, unless it's closer to the last than its points' step,
    /// [`LEAST_STEP`] for a lasso. Says whether it took the point.
    pub fn extend(&mut self, point: [f32; 2], screen: (f64, f64)) -> bool {
        let Some(drawing) = &mut self.drawing else {
            return false;
        };
        let (dx, dy) = (screen.0 - drawing.last.0, screen.1 - drawing.last.1);
        if dx.hypot(dy) < drawing.step {
            return false;
        }
        drawing.points.push(point);
        drawing.last = screen;
        drawing.least = (drawing.least.0.min(screen.0), drawing.least.1.min(screen.1));
        drawing.most = (drawing.most.0.max(screen.0), drawing.most.1.max(screen.1));
        true
    }

    /// Closes the lasso or stroke being drawn, as the button is let go: it's the selection, or
    /// added to it, or taken away from it, as it began. A lasso that reaches less than
    /// [`LEAST_LASSO`] either way, as a click, or that has fewer than three points, is let go
    /// of; a stroke of a point alone is a dot. Says whether the selection changed.
    pub fn close(&mut self) -> bool {
        let Some(drawing) = self.drawing.take() else {
            return false;
        };
        let making = drawing.making;
        drawing.shape().is_some_and(|shape| self.put(shape, making))
    }

    /// Puts `shape`, as the wand picks one, in the selection, as `making` says: it's the
    /// selection, or it's added to it, or taken away from it. Taking away from nothing selected,
    /// it does nothing. Says whether the selection changed.
    pub fn put(&mut self, shape: Shape, making: Making) -> bool {
        match making {
            Making::New => self.shapes = vec![(Op::Add, shape)],
            Making::Add => self.shapes.push((Op::Add, shape)),
            Making::Subtract if self.shapes.is_empty() => return false,
            Making::Subtract => self.shapes.push((Op::Subtract, shape)),
        }
        self.version += 1;
        true
    }

    /// Makes `shapes`, each added or taken away in turn, as a layer's area has them, the selection,
    /// in place of what was selected, and lets go of a lasso being drawn. Says whether anything is
    /// selected then.
    pub fn set(&mut self, shapes: Vec<(Op, Shape)>) -> bool {
        self.drawing = None;
        if self.shapes != shapes {
            self.shapes = shapes;
            self.version += 1;
        }
        !self.shapes.is_empty()
    }

    /// Takes the stroke or lasso being drawn whole, as Heal does, the selection staying as it
    /// is: its shape, unless it's a lasso let go of, as [`Selection::close`] would.
    pub fn take(&mut self) -> Option<Shape> {
        self.drawing.take()?.shape()
    }

    /// Lets go of the lasso being drawn, keeping what was selected. Says whether one was drawn.
    pub fn cancel_drawing(&mut self) -> bool {
        self.drawing.take().is_some()
    }

    /// Drops what's selected, and the lasso being drawn. Says whether anything was.
    pub fn clear(&mut self) -> bool {
        let had = !self.shapes.is_empty() || self.drawing.is_some();
        self.drawing = None;
        if !self.shapes.is_empty() {
            self.shapes.clear();
            self.version += 1;
        }
        had
    }

    /// The area selected, its edge feathered by `feather`, a σ as a part of the photo's long
    /// side, as a retouch takes it; none while nothing is.
    pub fn area(&self, feather: f32) -> Option<Area> {
        (!self.shapes.is_empty()).then(|| Area {
            shapes: self.shapes.clone(),
            feather,
        })
    }
}

impl Drawing {
    /// What it makes once it's done: a lasso, unless it's taken for a click, or a stroke.
    fn shape(self) -> Option<Shape> {
        match self.pen {
            Pen::Lasso => {
                let (width, height) = (self.most.0 - self.least.0, self.most.1 - self.least.1);
                let lasso = self.points.len() >= 3 && width.max(height) >= LEAST_LASSO;
                lasso.then(|| Shape::Lasso(Arc::from(self.points)))
            }
            Pen::Brush { radius } => Some(Shape::Stroke {
                points: Arc::from(self.points),
                radius,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use imangoe_core::geometry::{Crop, Turn};

    use super::*;

    /// A frame drawn 200 by 100 from (50, 20).
    const DRAWN: Drawn = Drawn {
        left: 50.0,
        top: 20.0,
        width: 200.0,
        height: 100.0,
    };

    fn near([x, y]: [f32; 2], [a, b]: [f32; 2]) -> bool {
        (x - a).abs() < 1e-5 && (y - b).abs() < 1e-5
    }

    #[test]
    fn a_point_of_the_window_is_on_the_part_of_the_photo_drawn_under_it() {
        // As it lies, the frame is the photo: its middle is the photo's.
        let whole = Geometry::default();
        assert!(near(upright_at(DRAWN, &whole, (150.0, 70.0)), [0.5, 0.5]));
        assert!(near(upright_at(DRAWN, &whole, (50.0, 20.0)), [0.0, 0.0]));
        // Turned a quarter clockwise, the frame's top left is the photo's bottom left.
        let turned = Geometry {
            turn: Turn::new(1, false),
            ..Geometry::default()
        };
        assert!(near(upright_at(DRAWN, &turned, (50.0, 20.0)), [0.0, 1.0]));
        // Cropped to the right half of the photo, the frame's left edge is its middle.
        let cropped = Geometry {
            crop: Crop {
                left: 0.5,
                top: 0.0,
                right: 1.0,
                bottom: 1.0,
            },
            ..Geometry::default()
        };
        assert!(near(upright_at(DRAWN, &cropped, (50.0, 70.0)), [0.5, 0.5]));
        // Off the frame, off the crop.
        assert!(upright_at(DRAWN, &cropped, (40.0, 70.0))[0] < 0.5);
        // And back to the window, each way.
        for geometry in [whole, turned, cropped] {
            for point in [(60.0, 30.0), (200.0, 110.0), (123.0, 45.0)] {
                let (x, y) = drawn_at(DRAWN, &geometry, upright_at(DRAWN, &geometry, point));
                assert!((x - point.0).abs() < 1e-3 && (y - point.1).abs() < 1e-3);
            }
        }
    }

    /// A lasso drawn round a square from `(left, top)` to `(right, bottom)` of the window, the
    /// photo filling a frame from 0 to 100 each way, beginning with what `making` says.
    fn lasso(
        selection: &mut Selection,
        making: Making,
        (left, top, right, bottom): (f64, f64, f64, f64),
    ) {
        let at = |x: f64, y: f64| [(x / 100.0) as f32, (y / 100.0) as f32];
        selection.begin(at(left, top), (left, top), making);
        for (x, y) in [(right, top), (right, bottom), (left, bottom)] {
            selection.extend(at(x, y), (x, y));
        }
    }

    #[test]
    fn a_lasso_closed_is_the_selection_and_a_click_is_none() {
        let mut selection = Selection::default();
        lasso(&mut selection, Making::New, (10.0, 10.0, 50.0, 50.0));
        assert!(selection.is_drawing());
        assert!(selection.is_empty());
        assert!(selection.close());
        assert!(!selection.is_drawing());
        let area = selection.area(0.001).expect("an area");
        assert_eq!(area.shapes.len(), 1);
        assert_eq!(area.feather, 0.001);
        assert!(matches!(area.shapes[0].1, Shape::Lasso(_)));
        assert_eq!(area.shapes[0].1.points().len(), 4);

        // A click, or a lasso of a few pixels, keeps what's selected.
        let version = selection.version();
        selection.begin([0.2, 0.2], (20.0, 20.0), Making::New);
        assert!(!selection.close());
        lasso(&mut selection, Making::New, (10.0, 10.0, 12.0, 12.0));
        assert!(!selection.close());
        assert_eq!(selection.version(), version);
        assert!(!selection.is_empty());
    }

    #[test]
    fn points_closer_than_a_pixel_are_left_out() {
        let mut selection = Selection::default();
        selection.begin([0.0, 0.0], (0.0, 0.0), Making::New);
        assert!(!selection.extend([0.001, 0.0], (0.5, 0.0)));
        assert!(selection.extend([0.002, 0.0], (1.0, 0.0)));
        assert!(!selection.extend([0.0025, 0.002], (1.3, 0.6)));
        assert_eq!(
            selection.drawing().map(|(points, ..)| points.len()),
            Some(2)
        );
    }

    #[test]
    fn shift_adds_alt_takes_away_and_neither_starts_over() {
        assert_eq!(Making::of(true, false, Making::New), Making::Add);
        assert_eq!(Making::of(false, true, Making::New), Making::Subtract);
        assert_eq!(Making::of(false, false, Making::New), Making::New);
        assert_eq!(Making::of(true, true, Making::New), Making::New);
        // With no key held, the tool's mode; the keys go over it.
        assert_eq!(Making::of(false, false, Making::Add), Making::Add);
        assert_eq!(Making::of(false, false, Making::Subtract), Making::Subtract);
        assert_eq!(Making::of(true, false, Making::Subtract), Making::Add);
        assert_eq!(Making::of(false, true, Making::Add), Making::Subtract);
        assert_eq!(Making::of(true, true, Making::Add), Making::New);

        let mut selection = Selection::default();
        // Taking away from nothing selected selects nothing.
        lasso(&mut selection, Making::Subtract, (10.0, 10.0, 50.0, 50.0));
        assert!(!selection.close());
        assert!(selection.is_empty());

        lasso(&mut selection, Making::New, (10.0, 10.0, 50.0, 50.0));
        selection.close();
        lasso(&mut selection, Making::Add, (60.0, 60.0, 90.0, 90.0));
        selection.close();
        lasso(&mut selection, Making::Subtract, (20.0, 20.0, 30.0, 30.0));
        selection.close();
        let ops: Vec<Op> = selection.shapes().iter().map(|(op, _)| *op).collect();
        assert_eq!(ops, [Op::Add, Op::Add, Op::Subtract]);

        lasso(&mut selection, Making::New, (0.0, 0.0, 20.0, 20.0));
        selection.close();
        assert_eq!(selection.shapes().len(), 1);

        assert!(selection.clear());
        assert!(selection.is_empty());
        assert!(!selection.clear());
    }

    #[test]
    fn a_lasso_let_go_of_keeps_what_was_selected() {
        let mut selection = Selection::default();
        lasso(&mut selection, Making::New, (10.0, 10.0, 50.0, 50.0));
        selection.close();
        let version = selection.version();
        lasso(&mut selection, Making::New, (60.0, 60.0, 90.0, 90.0));
        assert!(selection.cancel_drawing());
        assert_eq!(selection.version(), version);
        assert_eq!(selection.shapes().len(), 1);
    }

    #[test]
    fn a_brush_paints_on_and_alt_takes_away_a_click_making_a_dot() {
        assert_eq!(Making::painting(false), Making::Add);
        assert_eq!(Making::painting(true), Making::Subtract);
        let mut selection = Selection::default();
        // A click paints a dot.
        selection.begin_stroke(0.01, [0.5, 0.5], (50.0, 50.0), Making::Add, 2.0);
        assert!(selection.close());
        assert_eq!(selection.shapes()[0].1.points().len(), 1);

        // Its points are as far apart as its step says.
        selection.begin_stroke(0.02, [0.1, 0.1], (10.0, 10.0), Making::Subtract, 3.0);
        assert!(!selection.extend([0.12, 0.1], (12.0, 10.0)));
        assert!(selection.extend([0.13, 0.1], (13.0, 10.0)));
        assert!(matches!(
            selection.drawing(),
            Some((_, Pen::Brush { radius: 0.02 }, Making::Subtract))
        ));
        assert!(selection.close());
        let shapes = selection.shapes();
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[1].0, Op::Subtract);
        assert!(matches!(
            &shapes[1].1,
            Shape::Stroke { points, radius } if points.len() == 2 && *radius == 0.02
        ));
    }

    #[test]
    fn what_the_wand_picks_goes_in_as_a_lasso_does() {
        let picked = |row: u32| Shape::Bitmap {
            width: 10,
            height: 10,
            runs: vec![[row, 2, 6]].into(),
        };
        let mut selection = Selection::default();
        // Taken away from nothing, nothing.
        assert!(!selection.put(picked(1), Making::Subtract));
        assert!(selection.is_empty());

        assert!(selection.put(picked(1), Making::New));
        assert!(selection.put(picked(2), Making::Add));
        assert!(selection.put(picked(3), Making::Subtract));
        let ops: Vec<Op> = selection.shapes().iter().map(|(op, _)| *op).collect();
        assert_eq!(ops, [Op::Add, Op::Add, Op::Subtract]);
        let version = selection.version();
        assert!(selection.put(picked(4), Making::New));
        assert_eq!(selection.shapes(), [(Op::Add, picked(4))]);
        assert!(selection.version() > version);
    }

    #[test]
    fn a_stroke_taken_whole_leaves_the_selection_as_it_was() {
        let mut selection = Selection::default();
        lasso(&mut selection, Making::New, (10.0, 10.0, 50.0, 50.0));
        selection.close();
        let version = selection.version();

        selection.begin_stroke(0.01, [0.7, 0.7], (70.0, 70.0), Making::Add, 1.0);
        let taken = selection.take();

        assert!(matches!(taken, Some(Shape::Stroke { .. })));
        assert!(!selection.is_drawing());
        assert_eq!(selection.version(), version);
        assert_eq!(selection.shapes().len(), 1);
        // A click with the lasso takes nothing.
        selection.begin([0.2, 0.2], (20.0, 20.0), Making::New);
        assert_eq!(selection.take(), None);
    }
}
