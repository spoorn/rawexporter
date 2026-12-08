//! The retouch tools' selection, UI-free: the lassos drawn over the photo, each closed as the
//! button is let go, taking the place of the selection or, with Shift or Alt held as it began,
//! added to it or taken away from it. Their points are kept in the upright photo's coordinates,
//! as parts of its width and height, as a retouch's area is, so the selection is the same part
//! of every picture of the photo, and of every format of a shot, however the edit turns and crops
//! it. A point of the window goes there from the frame drawn on screen, through the crop and the
//! turn back ([`upright_at`]), and back the other way to be drawn ([`drawn_at`]).

use std::sync::Arc;

use imangoe_core::geometry::Geometry;
use imangoe_core::retouch::{Area, Op, Shape};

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

/// What a lasso does to the selection, by the keys held as it began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Making {
    /// It's the selection, in place of what was selected.
    New,
    /// It's added to the selection, with Shift.
    Add,
    /// It's taken away from the selection, with Alt.
    Subtract,
}

impl Making {
    /// What a lasso begun with `shift` or `alt` held does: Shift adds, Alt takes away, and
    /// neither, or both, makes a new selection.
    pub fn of(shift: bool, alt: bool) -> Self {
        match (shift, alt) {
            (true, false) => Self::Add,
            (false, true) => Self::Subtract,
            _ => Self::New,
        }
    }
}

/// A lasso being drawn.
#[derive(Debug, Clone, PartialEq)]
struct Lasso {
    making: Making,
    /// Its points in the upright photo.
    points: Vec<[f32; 2]>,
    /// Where the last point was in the window, and how far its points reach there each way.
    last: (f64, f64),
    least: (f64, f64),
    most: (f64, f64),
}

/// The selection of the retouch tools: the lassos closed, in turn, and the one being drawn.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selection {
    shapes: Vec<(Op, Shape)>,
    drawing: Option<Lasso>,
    /// Goes up whenever the lassos closed change.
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

    /// The lassos closed, each added or taken away, in turn.
    pub fn shapes(&self) -> &[(Op, Shape)] {
        &self.shapes
    }

    /// The points of the lasso being drawn, in the upright photo, and what it does.
    pub fn drawing(&self) -> Option<(&[[f32; 2]], Making)> {
        self.drawing
            .as_ref()
            .map(|lasso| (lasso.points.as_slice(), lasso.making))
    }

    /// Begins a lasso at `point` of the upright photo, which is `screen` in the window, doing what
    /// `making` says once it's closed. Taking away from nothing selected, it makes nothing.
    pub fn begin(&mut self, point: [f32; 2], screen: (f64, f64), making: Making) {
        self.drawing = Some(Lasso {
            making,
            points: vec![point],
            last: screen,
            least: screen,
            most: screen,
        });
    }

    /// The pointer went on to `point` of the upright photo, `screen` in the window, while a lasso
    /// is drawn: a point of it, unless it's within [`LEAST_STEP`] of the last. Says whether it
    /// took the point.
    pub fn extend(&mut self, point: [f32; 2], screen: (f64, f64)) -> bool {
        let Some(lasso) = &mut self.drawing else {
            return false;
        };
        let (dx, dy) = (screen.0 - lasso.last.0, screen.1 - lasso.last.1);
        if dx.hypot(dy) < LEAST_STEP {
            return false;
        }
        lasso.points.push(point);
        lasso.last = screen;
        lasso.least = (lasso.least.0.min(screen.0), lasso.least.1.min(screen.1));
        lasso.most = (lasso.most.0.max(screen.0), lasso.most.1.max(screen.1));
        true
    }

    /// Closes the lasso being drawn, as the button is let go: it's the selection, or added to it,
    /// or taken away from it, as it began. One that reaches less than [`LEAST_LASSO`] either way,
    /// as a click, or that has fewer than three points, is let go of. Says whether the selection
    /// changed.
    pub fn close(&mut self) -> bool {
        let Some(lasso) = self.drawing.take() else {
            return false;
        };
        let (width, height) = (lasso.most.0 - lasso.least.0, lasso.most.1 - lasso.least.1);
        if lasso.points.len() < 3 || width.max(height) < LEAST_LASSO {
            return false;
        }
        let shape = Shape::Lasso(Arc::from(lasso.points));
        match lasso.making {
            Making::New => self.shapes = vec![(Op::Add, shape)],
            Making::Add => self.shapes.push((Op::Add, shape)),
            Making::Subtract if self.shapes.is_empty() => return false,
            Making::Subtract => self.shapes.push((Op::Subtract, shape)),
        }
        self.version += 1;
        true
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
        let Shape::Lasso(points) = &area.shapes[0].1;
        assert_eq!(points.len(), 4);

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
        assert_eq!(selection.drawing().map(|(points, _)| points.len()), Some(2));
    }

    #[test]
    fn shift_adds_alt_takes_away_and_neither_starts_over() {
        assert_eq!(Making::of(true, false), Making::Add);
        assert_eq!(Making::of(false, true), Making::Subtract);
        assert_eq!(Making::of(false, false), Making::New);
        assert_eq!(Making::of(true, true), Making::New);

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
}
