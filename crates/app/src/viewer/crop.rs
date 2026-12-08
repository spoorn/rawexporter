//! The crop tool's rules, UI-free: the aspect ratios it keeps, what a press on the crop takes,
//! and what a drag, an aspect picked or the orientation swapped makes of the crop.
//!
//! The crop is worked out in pixels of the frame it's chosen in, the photo's full size turned as
//! the edit says ([`Rect`]), and comes out on whole pixels, so a ratio kept is kept exactly where
//! whole pixels allow it ([`snapped`]). The edit keeps it as parts of the frame
//! ([`Geometry::crop`]), which the same pixels give back.

use imangoe_core::geometry::{Crop, Geometry};
use serde::{Deserialize, Serialize};

/// The aspect ratios the crop can keep, as the crop tool offers them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aspect {
    /// Any shape.
    #[default]
    Free,
    /// The photo's own.
    Original,
    Square,
    FiveByFour,
    SevenByFive,
    ThreeByTwo,
    FourByThree,
    SixteenByNine,
}

impl Aspect {
    /// Every one, in the order the crop tool offers them.
    pub const ALL: [Self; 8] = [
        Self::Free,
        Self::Original,
        Self::Square,
        Self::FiveByFour,
        Self::SevenByFive,
        Self::ThreeByTwo,
        Self::FourByThree,
        Self::SixteenByNine,
    ];

    /// Its longer and shorter sides, for one of whole numbers.
    fn sides(self) -> Option<(u32, u32)> {
        match self {
            Self::Free | Self::Original => None,
            Self::Square => Some((1, 1)),
            Self::FiveByFour => Some((5, 4)),
            Self::SevenByFive => Some((7, 5)),
            Self::ThreeByTwo => Some((3, 2)),
            Self::FourByThree => Some((4, 3)),
            Self::SixteenByNine => Some((16, 9)),
        }
    }

    /// What the crop tool calls it: `3:2`, or for a crop taller than wide, `2:3`.
    pub fn label(self, portrait: bool) -> &'static str {
        match (self, portrait) {
            (Self::Free, _) => "Free",
            (Self::Original, _) => "Original",
            (Self::Square, _) => "1:1",
            (Self::FiveByFour, false) => "5:4",
            (Self::FiveByFour, true) => "4:5",
            (Self::SevenByFive, false) => "7:5",
            (Self::SevenByFive, true) => "5:7",
            (Self::ThreeByTwo, false) => "3:2",
            (Self::ThreeByTwo, true) => "2:3",
            (Self::FourByThree, false) => "4:3",
            (Self::FourByThree, true) => "3:4",
            (Self::SixteenByNine, false) => "16:9",
            (Self::SixteenByNine, true) => "9:16",
        }
    }

    /// Its width and height in the least whole numbers, for a crop `portrait` or not of a frame
    /// `frame` pixels in size: none for Free, nor for an Original whose numbers are too large for
    /// whole pixels to keep it exactly.
    pub fn whole(self, frame: (u32, u32), portrait: bool) -> Option<(u32, u32)> {
        let (long, short) = match self {
            Self::Original => {
                let (width, height) = frame;
                let divisor = gcd(width, height).max(1);
                let (long, short) = (width.max(height) / divisor, width.min(height) / divisor);
                // Kept exactly, a crop of the photo's shape would only be the photo itself.
                if long > MOST_WHOLE {
                    return None;
                }
                (long, short)
            }
            other => other.sides()?,
        };
        Some(if portrait {
            (short, long)
        } else {
            (long, short)
        })
    }

    /// Its width over its height, for a crop `portrait` or not of a frame `frame` pixels in size;
    /// none for Free.
    pub fn ratio(self, frame: (u32, u32), portrait: bool) -> Option<f64> {
        let (long, short) = match self {
            Self::Free => return None,
            Self::Original => {
                let (width, height) = (f64::from(frame.0), f64::from(frame.1));
                (width.max(height), width.min(height).max(1.0))
            }
            other => {
                let (long, short) = other.sides()?;
                (f64::from(long), f64::from(short))
            }
        };
        Some(if portrait { short / long } else { long / short })
    }

    /// Whether the whole of a frame `frame` keeps it: Free and Original always do, and another
    /// where the frame is of its shape, to within a pixel.
    pub fn fits_whole(self, frame: (u32, u32)) -> bool {
        let portrait = frame.1 > frame.0;
        self.ratio(frame, portrait)
            .is_none_or(|ratio| (ratio * f64::from(frame.1) - f64::from(frame.0)).abs() < 1.0)
    }
}

/// The largest number an exact ratio of whole pixels is kept with: a crop keeps one of 16:9 a
/// size of 16 pixels at a time, but not one of 3096:2063.
const MOST_WHOLE: u32 = 64;

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// A crop in pixels of its frame, which needn't be whole: its edges from the frame's top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Rect {
    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn height(&self) -> f64 {
        self.bottom - self.top
    }

    /// Whether it's taller than wide.
    pub fn is_portrait(&self) -> bool {
        self.height() > self.width()
    }

    fn center(&self) -> (f64, f64) {
        (
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }

    /// The rect `width` by `height` whose point `anchor`, as parts of its width and height from
    /// its top left, is at `at`.
    fn placed(at: (f64, f64), anchor: (f64, f64), (width, height): (f64, f64)) -> Self {
        let left = at.0 - anchor.0 * width;
        let top = at.1 - anchor.1 * height;
        Self {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    /// The rect moved as little as it takes to be inside a frame `frame` in size, as it fits.
    fn inside(self, frame: (f64, f64)) -> Self {
        let shift = |start: f64, end: f64, length: f64| {
            if start < 0.0 {
                -start
            } else if end > length {
                (length - end).max(-start)
            } else {
                0.0
            }
        };
        let (dx, dy) = (
            shift(self.left, self.right, frame.0),
            shift(self.top, self.bottom, frame.1),
        );
        Self {
            left: self.left + dx,
            top: self.top + dy,
            right: self.right + dx,
            bottom: self.bottom + dy,
        }
    }

    /// Whether `point` is inside it.
    fn contains(&self, (x, y): (f64, f64)) -> bool {
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }
}

/// A crop in pixels of the frame it's chosen in, with that frame's size in pixels and the photo's
/// upright size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framed {
    pub rect: Rect,
    pub frame: (u32, u32),
    pub size: (u32, u32),
}

impl Framed {
    /// The crop of `geometry` on a photo `size` upright.
    pub fn of(geometry: &Geometry, size: (u32, u32)) -> Self {
        Self {
            rect: rect_of(geometry, size),
            frame: geometry.turn.size(size),
            size,
        }
    }

    /// The frame's size, as the crop's rules take it.
    pub fn frame_size(&self) -> (f64, f64) {
        (f64::from(self.frame.0), f64::from(self.frame.1))
    }
}

/// The crop of `geometry` in pixels of the frame it's chosen in: the photo, `size` upright,
/// turned as `geometry` says.
pub fn rect_of(geometry: &Geometry, size: (u32, u32)) -> Rect {
    let (width, height) = geometry.turn.size(size);
    let (width, height) = (f64::from(width), f64::from(height));
    let crop = geometry.crop;
    Rect {
        left: crop.left * width,
        top: crop.top * height,
        right: crop.right * width,
        bottom: crop.bottom * height,
    }
}

/// `geometry` cropped to `pixels`, whole pixels of the frame of a photo `size` upright.
pub fn cropped_to(geometry: &Geometry, pixels: [u32; 4], size: (u32, u32)) -> Geometry {
    Geometry {
        turn: geometry.turn,
        crop: Crop::of_pixels(pixels, geometry.turn.size(size)),
    }
}

/// A handle on the crop's edge: a corner, or the middle of a side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Handle {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];

    /// The sides it moves, across and down: −1 the left or top, 1 the right or bottom, and 0
    /// neither.
    pub fn sides(self) -> (i8, i8) {
        match self {
            Self::TopLeft => (-1, -1),
            Self::Top => (0, -1),
            Self::TopRight => (1, -1),
            Self::Right => (1, 0),
            Self::BottomRight => (1, 1),
            Self::Bottom => (0, 1),
            Self::BottomLeft => (-1, 1),
            Self::Left => (-1, 0),
        }
    }

    /// Whether it's a corner.
    pub fn is_corner(self) -> bool {
        let (across, down) = self.sides();
        across != 0 && down != 0
    }

    /// Its place on a crop at `rect`.
    #[cfg(test)]
    pub fn point(self, rect: &Rect) -> (f64, f64) {
        let along = |side: i8, start: f64, end: f64| match side {
            -1 => start,
            1 => end,
            _ => (start + end) / 2.0,
        };
        let (across, down) = self.sides();
        (
            along(across, rect.left, rect.right),
            along(down, rect.top, rect.bottom),
        )
    }
}

/// What a press on the crop takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    /// A handle: a drag moves its sides.
    Handle(Handle),
    /// The crop: a drag moves it.
    Inside,
    /// Outside it: a drag draws a new one.
    Outside,
}

/// What a press at `point` takes of a crop drawn at `rect`, both in the same units, as logical
/// pixels on screen: a handle within `reach` of it, the corners first, inside a small crop no
/// further than a quarter of its width or height, so the middle still moves it.
pub fn grip_at(rect: &Rect, point: (f64, f64), reach: f64) -> Grip {
    let (x, y) = point;
    let near = |at: f64, start: f64, end: f64, length: f64, side: i8| {
        let within = reach.min(length / 4.0);
        match side {
            -1 => between(at, start - reach, start + within),
            1 => between(at, end - within, end + reach),
            _ => between(at, start, end),
        }
    };
    let on = |handle: Handle| {
        let (across, down) = handle.sides();
        near(x, rect.left, rect.right, rect.width(), across)
            && near(y, rect.top, rect.bottom, rect.height(), down)
    };
    let corners = Handle::ALL.into_iter().filter(|handle| handle.is_corner());
    let sides = Handle::ALL.into_iter().filter(|handle| !handle.is_corner());
    if let Some(handle) = corners.chain(sides).find(|&handle| on(handle)) {
        return Grip::Handle(handle);
    }
    if rect.contains(point) {
        Grip::Inside
    } else {
        Grip::Outside
    }
}

fn between(at: f64, start: f64, end: f64) -> bool {
    (start..=end).contains(&at)
}

/// What limits a crop as it's dragged: the frame's size in pixels, the least it may be each way,
/// and the ratio of its width to its height it keeps, if one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub frame: (f64, f64),
    pub least: f64,
    pub ratio: Option<f64>,
}

/// A crop as a drag makes it, and the point of it that stays put, as parts of its width and
/// height from its top left, for putting it on whole pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dragged {
    pub rect: Rect,
    pub anchor: (f64, f64),
}

/// The crop a drag of `grip` makes of `start`, the crop as the press found it, the pointer having
/// gone from `from` to `to`, all in the frame's pixels. A handle moves its sides, the opposite
/// ones staying, or with `from_middle`, the middle; `keep_shape` keeps the crop's own ratio
/// where `limits` keeps none. Inside, it moves the crop; outside, it draws a new one from `from`.
pub fn dragged(
    grip: Grip,
    start: &Rect,
    from: (f64, f64),
    to: (f64, f64),
    limits: &Limits,
    keep_shape: bool,
    from_middle: bool,
) -> Dragged {
    let ratio = limits
        .ratio
        .or_else(|| (keep_shape && start.height() > 0.0).then(|| start.width() / start.height()));
    match grip {
        Grip::Handle(handle) => resized(handle, start, from, to, limits, ratio, from_middle),
        Grip::Inside => Dragged {
            rect: Rect::placed(
                (start.left + to.0 - from.0, start.top + to.1 - from.1),
                (0.0, 0.0),
                (start.width(), start.height()),
            )
            .inside(limits.frame),
            anchor: (0.0, 0.0),
        },
        Grip::Outside => drawn(from, to, limits, ratio),
    }
}

/// A handle's drag, as [`dragged`] says.
fn resized(
    handle: Handle,
    start: &Rect,
    from: (f64, f64),
    to: (f64, f64),
    limits: &Limits,
    ratio: Option<f64>,
    from_middle: bool,
) -> Dragged {
    let (across, down) = handle.sides();
    let (frame_width, frame_height) = limits.frame;
    let (center_x, center_y) = start.center();
    let moved = (to.0 - from.0, to.1 - from.1);
    // Along one axis: how long the crop wants to be, the most it may be, and where it's anchored.
    let axis = |side: i8, start_from: f64, start_to: f64, center: f64, length: f64, by: f64| {
        let size = start_to - start_from;
        match (side, from_middle) {
            (0, _) => (size, 2.0 * center.min(length - center), 0.5),
            (side, true) => (
                size + 2.0 * f64::from(side) * by,
                2.0 * center.min(length - center),
                0.5,
            ),
            (1, false) => (size + by, length - start_from, 0.0),
            (_, false) => (size - by, start_to, 1.0),
        }
    };
    let (want_width, most_width, anchor_x) = axis(
        across,
        start.left,
        start.right,
        center_x,
        frame_width,
        moved.0,
    );
    let (want_height, most_height, anchor_y) = axis(
        down,
        start.top,
        start.bottom,
        center_y,
        frame_height,
        moved.1,
    );
    let (width, height) = match ratio {
        None => {
            let width = if across == 0 {
                start.width()
            } else {
                want_width
            };
            let height = if down == 0 {
                start.height()
            } else {
                want_height
            };
            (
                width.clamp(limits.least.min(most_width), most_width),
                height.clamp(limits.least.min(most_height), most_height),
            )
        }
        Some(ratio) => {
            // A corner follows the side the pointer moved further, as the ratio weighs them,
            // either way: in as well as out. A side's handle follows that side.
            let width = match (across, down) {
                (0, _) => want_height * ratio,
                (_, 0) => want_width,
                _ => {
                    let by_width = want_width - start.width();
                    let by_height = (want_height - start.height()) * ratio;
                    if by_width.abs() >= by_height.abs() {
                        want_width
                    } else {
                        want_height * ratio
                    }
                }
            };
            let most = most_width.min(most_height * ratio);
            let least = limits.least.max(limits.least * ratio).min(most);
            let width = width.clamp(least, most);
            (width, width / ratio)
        }
    };
    let at = |side: i8, start_from: f64, start_to: f64, center: f64| match (side, from_middle) {
        (0, _) | (_, true) => center,
        (1, false) => start_from,
        (_, false) => start_to,
    };
    let anchor_point = (
        at(across, start.left, start.right, center_x),
        at(down, start.top, start.bottom, center_y),
    );
    let anchor = (anchor_x, anchor_y);
    Dragged {
        rect: Rect::placed(anchor_point, anchor, (width, height)).inside(limits.frame),
        anchor,
    }
}

/// A new crop drawn from `from` to `to`, as [`dragged`] says outside the crop: from the point
/// pressed, kept inside the frame, as far as the pointer went. Along an axis with no room the way
/// the pointer went for the least crop, as from the frame's edge, it goes the other way, so a
/// drag in the margin beside the photo still draws a crop of the least size.
fn drawn(from: (f64, f64), to: (f64, f64), limits: &Limits, ratio: Option<f64>) -> Dragged {
    let (frame_width, frame_height) = limits.frame;
    let from = (
        from.0.clamp(0.0, frame_width),
        from.1.clamp(0.0, frame_height),
    );
    let to = (to.0.clamp(0.0, frame_width), to.1.clamp(0.0, frame_height));
    let way = |from: f64, to: f64, length: f64| {
        let forward = to >= from;
        let room = if forward { length - from } else { from };
        if room < limits.least.min(length) {
            !forward
        } else {
            forward
        }
    };
    let (rightward, downward) = (
        way(from.0, to.0, frame_width),
        way(from.1, to.1, frame_height),
    );
    let most_width = if rightward {
        frame_width - from.0
    } else {
        from.0
    };
    let most_height = if downward {
        frame_height - from.1
    } else {
        from.1
    };
    let (want_width, want_height) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
    let (width, height) = match ratio {
        None => (
            want_width.clamp(limits.least.min(most_width), most_width),
            want_height.clamp(limits.least.min(most_height), most_height),
        ),
        Some(ratio) => {
            let most = most_width.min(most_height * ratio);
            let least = limits.least.max(limits.least * ratio).min(most);
            let width = want_width.max(want_height * ratio).clamp(least, most);
            (width, width / ratio)
        }
    };
    let anchor = (
        if rightward { 0.0 } else { 1.0 },
        if downward { 0.0 } else { 1.0 },
    );
    Dragged {
        rect: Rect::placed(from, anchor, (width, height)).inside(limits.frame),
        anchor,
    }
}

/// `rect` with the ratio `ratio` of its width to its height, as an aspect picked makes it: as
/// large, around the same middle, made smaller to fit the frame `frame` and moved inside it.
pub fn with_ratio(rect: &Rect, ratio: f64, frame: (f64, f64)) -> Dragged {
    let area = (rect.width() * rect.height()).max(1.0);
    let (mut width, mut height) = ((area * ratio).sqrt(), (area / ratio).sqrt());
    let shrink = (frame.0 / width).min(frame.1 / height).min(1.0);
    width *= shrink;
    height *= shrink;
    Dragged {
        rect: Rect::placed(rect.center(), (0.5, 0.5), (width, height)).inside(frame),
        anchor: (0.5, 0.5),
    }
}

/// `rect` taller than wide if it's wider than tall, or the other way round, as the crop tool's
/// orientation does: its width and height swapped, around the same middle, made smaller to fit
/// the frame `frame` and moved inside it.
pub fn swapped(rect: &Rect, frame: (f64, f64)) -> Dragged {
    let (width, height) = (rect.height(), rect.width());
    let shrink = (frame.0 / width).min(frame.1 / height).min(1.0);
    Dragged {
        rect: Rect::placed(rect.center(), (0.5, 0.5), (width * shrink, height * shrink))
            .inside(frame),
        anchor: (0.5, 0.5),
    }
}

/// The crop `dragged` makes on whole pixels of a frame `frame` pixels in size, its anchor staying
/// as near as it can: `whole`, a ratio of whole numbers, kept exactly where the frame has room
/// for it, its sides whole multiples of the ratio's; otherwise each side its nearest whole pixel.
/// At least a pixel each way, and inside the frame. Left, top, right and bottom.
pub fn snapped(dragged: &Dragged, whole: Option<(u32, u32)>, frame: (u32, u32)) -> [u32; 4] {
    let Dragged { rect, anchor } = dragged;
    let (frame_width, frame_height) = frame;
    let round = |length: f64, most: u32| (length.round().max(1.0) as u32).min(most.max(1));
    let exact = whole.and_then(|(across, down)| {
        let most = (frame_width / across.max(1)).min(frame_height / down.max(1));
        let times = (rect.width() / f64::from(across.max(1))).round().max(1.0) as u32;
        (most > 0).then(|| (across * times.min(most), down * times.min(most)))
    });
    let (width, height) = exact.unwrap_or_else(|| {
        (
            round(rect.width(), frame_width),
            round(rect.height(), frame_height),
        )
    });
    let place = |start: f64, length: f64, anchor: f64, size: u32, most: u32| {
        let at = start + anchor * length - anchor * f64::from(size);
        let room = most.saturating_sub(size);
        (at.round().max(0.0) as u32).min(room)
    };
    let left = place(rect.left, rect.width(), anchor.0, width, frame_width);
    let top = place(rect.top, rect.height(), anchor.1, height, frame_height);
    [left, top, left + width, top + height]
}

#[cfg(test)]
mod tests {
    use imangoe_core::geometry::Turn;

    use super::*;

    const FRAME: (f64, f64) = (6000.0, 4000.0);

    fn rect(left: f64, top: f64, right: f64, bottom: f64) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn free() -> Limits {
        Limits {
            frame: FRAME,
            least: 100.0,
            ratio: None,
        }
    }

    fn keeping(ratio: f64) -> Limits {
        Limits {
            ratio: Some(ratio),
            ..free()
        }
    }

    fn drag(grip: Grip, start: &Rect, by: (f64, f64), limits: &Limits) -> Rect {
        let from = match grip {
            Grip::Handle(handle) => handle.point(start),
            _ => (start.left + 10.0, start.top + 10.0),
        };
        dragged(
            grip,
            start,
            from,
            (from.0 + by.0, from.1 + by.1),
            limits,
            false,
            false,
        )
        .rect
    }

    #[test]
    fn names_its_ratios_by_the_crops_orientation() {
        assert_eq!(Aspect::ThreeByTwo.label(false), "3:2");
        assert_eq!(Aspect::ThreeByTwo.label(true), "2:3");
        assert_eq!(Aspect::Square.label(true), "1:1");
        assert_eq!(Aspect::Original.label(true), "Original");
        assert_eq!(Aspect::SixteenByNine.whole((10, 10), true), Some((9, 16)));
        // The photo's own: 6192 by 4128 is 3:2 exactly; one of large numbers is kept only near.
        assert_eq!(Aspect::Original.whole((4128, 6192), false), Some((3, 2)));
        assert_eq!(Aspect::Original.whole((6191, 4127), false), None);
        assert_eq!(
            Aspect::Original.ratio((6191, 4127), true),
            Some(4127.0 / 6191.0)
        );
        assert_eq!(Aspect::Free.ratio((300, 200), false), None);
        assert_eq!(Aspect::FourByThree.ratio((300, 200), true), Some(0.75));
    }

    #[test]
    fn says_whether_the_whole_photo_is_of_its_shape() {
        // An a6700's photo is 3:2, either way up; Free and Original fit any.
        for frame in [(6192, 4128), (4128, 6192)] {
            assert!(Aspect::ThreeByTwo.fits_whole(frame));
            assert!(Aspect::Free.fits_whole(frame));
            assert!(Aspect::Original.fits_whole(frame));
            assert!(!Aspect::SixteenByNine.fits_whole(frame));
            assert!(!Aspect::Square.fits_whole(frame));
        }
        // To within a pixel: 7:5 of 501 high is 701.4 wide, which whole pixels can't be.
        assert!(Aspect::SixteenByNine.fits_whole((1920, 1080)));
        assert!(!Aspect::SixteenByNine.fits_whole((1919, 1080)));
        assert!(Aspect::SevenByFive.fits_whole((701, 501)));
        assert!(!Aspect::SevenByFive.fits_whole((703, 501)));
        assert!(Aspect::Square.fits_whole((500, 500)));
    }

    #[test]
    fn a_press_takes_a_handle_near_its_place_the_corners_first() {
        let crop = rect(100.0, 100.0, 400.0, 300.0);
        assert_eq!(
            grip_at(&crop, (95.0, 104.0), 10.0),
            Grip::Handle(Handle::TopLeft)
        );
        assert_eq!(
            grip_at(&crop, (250.0, 308.0), 10.0),
            Grip::Handle(Handle::Bottom)
        );
        assert_eq!(
            grip_at(&crop, (409.0, 200.0), 10.0),
            Grip::Handle(Handle::Right)
        );
        assert_eq!(grip_at(&crop, (250.0, 200.0), 10.0), Grip::Inside);
        assert_eq!(grip_at(&crop, (50.0, 200.0), 10.0), Grip::Outside);
        // Inside a small crop, the handles leave its middle to move it by.
        let small = rect(100.0, 100.0, 120.0, 116.0);
        assert_eq!(grip_at(&small, (110.0, 108.0), 10.0), Grip::Inside);
        assert_eq!(
            grip_at(&small, (98.0, 98.0), 10.0),
            Grip::Handle(Handle::TopLeft)
        );
    }

    #[test]
    fn a_corner_moves_its_sides_and_the_opposite_corner_stays() {
        let start = rect(1000.0, 1000.0, 4000.0, 3000.0);

        let made = drag(
            Grip::Handle(Handle::BottomRight),
            &start,
            (500.0, -200.0),
            &free(),
        );

        assert_eq!(made, rect(1000.0, 1000.0, 4500.0, 2800.0));
        // No further than the frame, and no smaller than the least.
        let made = drag(
            Grip::Handle(Handle::TopLeft),
            &start,
            (-2000.0, 1990.0),
            &free(),
        );
        assert_eq!(made, rect(0.0, 2900.0, 4000.0, 3000.0));
    }

    #[test]
    fn a_side_moves_alone_or_with_a_ratio_grows_the_other_way_around_the_middle() {
        let start = rect(1000.0, 1000.0, 4000.0, 3000.0);
        assert_eq!(
            drag(Grip::Handle(Handle::Left), &start, (-600.0, 300.0), &free()),
            rect(400.0, 1000.0, 4000.0, 3000.0)
        );

        let made = drag(
            Grip::Handle(Handle::Right),
            &start,
            (600.0, 0.0),
            &keeping(1.5),
        );

        assert_eq!(made, rect(1000.0, 800.0, 4600.0, 3200.0));
    }

    #[test]
    fn a_corner_keeps_the_ratio_following_the_side_dragged_further() {
        let start = rect(1000.0, 1000.0, 2500.0, 2000.0);
        let made = drag(
            Grip::Handle(Handle::BottomRight),
            &start,
            (100.0, 900.0),
            &keeping(1.5),
        );
        // 900 more down is 1350 more across.
        assert_eq!(made, rect(1000.0, 1000.0, 3850.0, 2900.0));
        // As far as the frame lets it, keeping the ratio.
        let made = drag(
            Grip::Handle(Handle::BottomRight),
            &start,
            (9000.0, 0.0),
            &keeping(1.5),
        );
        assert_eq!(made, rect(1000.0, 1000.0, 5500.0, 4000.0));
        // In as well as out, along one side alone.
        let made = drag(
            Grip::Handle(Handle::BottomRight),
            &start,
            (-300.0, 0.0),
            &keeping(1.5),
        );
        assert_eq!(made, rect(1000.0, 1000.0, 2200.0, 1800.0));
        let made = drag(
            Grip::Handle(Handle::TopLeft),
            &start,
            (0.0, 200.0),
            &keeping(1.5),
        );
        assert_eq!(made, rect(1300.0, 1200.0, 2500.0, 2000.0));
    }

    #[test]
    fn keep_shape_and_from_the_middle_change_a_corners_drag() {
        let start = rect(1000.0, 1000.0, 3000.0, 2000.0);
        let corner = Handle::BottomRight.point(&start);
        let shaped = dragged(
            Grip::Handle(Handle::BottomRight),
            &start,
            corner,
            (corner.0 + 1000.0, corner.1),
            &free(),
            true,
            false,
        );
        assert_eq!(shaped.rect, rect(1000.0, 1000.0, 4000.0, 2500.0));

        let middle = dragged(
            Grip::Handle(Handle::BottomRight),
            &start,
            corner,
            (corner.0 + 200.0, corner.1 + 100.0),
            &free(),
            false,
            true,
        );
        assert_eq!(middle.rect, rect(800.0, 900.0, 3200.0, 2100.0));
        assert_eq!(middle.anchor, (0.5, 0.5));
    }

    #[test]
    fn moving_keeps_the_crop_inside_the_frame() {
        let start = rect(1000.0, 1000.0, 3000.0, 2000.0);
        assert_eq!(
            drag(Grip::Inside, &start, (500.0, -300.0), &free()),
            rect(1500.0, 700.0, 3500.0, 1700.0)
        );
        assert_eq!(
            drag(Grip::Inside, &start, (9000.0, 9000.0), &free()),
            rect(4000.0, 3000.0, 6000.0, 4000.0)
        );
    }

    #[test]
    fn a_drag_outside_draws_a_new_crop_from_the_press() {
        let start = rect(1000.0, 1000.0, 3000.0, 2000.0);
        let made = dragged(
            Grip::Outside,
            &start,
            (5000.0, 3500.0),
            (4000.0, 2000.0),
            &free(),
            false,
            false,
        );
        assert_eq!(made.rect, rect(4000.0, 2000.0, 5000.0, 3500.0));
        assert_eq!(made.anchor, (1.0, 1.0));
        // With a ratio, and no further than the frame from the press.
        let made = dragged(
            Grip::Outside,
            &start,
            (5000.0, 3000.0),
            (9000.0, 3200.0),
            &keeping(1.0),
            false,
            false,
        );
        assert_eq!(made.rect, rect(5000.0, 3000.0, 6000.0, 4000.0));
        // Down the margin beside the photo, from its edge, the least crop wide.
        let made = dragged(
            Grip::Outside,
            &start,
            (6100.0, 1000.0),
            (6100.0, 3000.0),
            &free(),
            false,
            false,
        );
        assert_eq!(made.rect, rect(5900.0, 1000.0, 6000.0, 3000.0));
        assert_eq!(made.anchor, (1.0, 0.0));
        let made = dragged(
            Grip::Outside,
            &start,
            (6100.0, 1000.0),
            (6100.0, 1500.0),
            &keeping(1.0),
            false,
            false,
        );
        assert_eq!(made.rect, rect(5500.0, 1000.0, 6000.0, 1500.0));
    }

    /// Whether two rects are the same but for how floating point rounds.
    fn close(a: &Rect, b: &Rect) -> bool {
        [
            (a.left, b.left),
            (a.top, b.top),
            (a.right, b.right),
            (a.bottom, b.bottom),
        ]
        .iter()
        .all(|(a, b)| (a - b).abs() < 1e-6)
    }

    #[test]
    fn an_aspect_keeps_the_crops_size_and_middle_inside_the_frame() {
        let crop = rect(0.0, 0.0, 6000.0, 4000.0);
        let square = with_ratio(&crop, 1.0, FRAME).rect;
        assert!(
            close(&square, &rect(1000.0, 0.0, 5000.0, 4000.0)),
            "{square:?}"
        );
        let small = rect(0.0, 0.0, 600.0, 400.0);
        let made = with_ratio(&small, 0.75, FRAME).rect;
        assert!((made.width() * made.height() - 240_000.0).abs() < 1.0);
        assert!((made.width() / made.height() - 0.75).abs() < 1e-9);
        // Around the same middle, moved down to be inside the frame.
        assert!((made.left - (300.0 - made.width() / 2.0)).abs() < 1e-9);
        assert_eq!(made.top, 0.0);

        let turned = swapped(&rect(1000.0, 500.0, 4000.0, 2500.0), FRAME).rect;
        assert_eq!(turned, rect(1500.0, 0.0, 3500.0, 3000.0));
    }

    #[test]
    fn a_crop_comes_out_on_whole_pixels_keeping_a_ratio_exactly() {
        let made = Dragged {
            rect: rect(10.4, 20.6, 1610.2, 920.7),
            anchor: (0.0, 0.0),
        };
        assert_eq!(snapped(&made, None, (6000, 4000)), [10, 21, 1610, 921]);
        // 16:9 in steps of 16 by 9: 1599.8 across is a hundred of them.
        assert_eq!(
            snapped(&made, Some((16, 9)), (6000, 4000)),
            [10, 21, 1610, 921]
        );
        // The right edge anchored stays.
        let left = Dragged {
            rect: rect(1000.3, 0.0, 3000.0, 1333.0),
            anchor: (1.0, 0.0),
        };
        // 1999.7 across is 667 steps of 3, to 2001 by 1334.
        assert_eq!(
            snapped(&left, Some((3, 2)), (6000, 4000)),
            [999, 0, 3000, 1334]
        );
        // A frame too small for the ratio's numbers keeps it near.
        let tiny = Dragged {
            rect: rect(0.0, 0.0, 9.0, 5.06),
            anchor: (0.0, 0.0),
        };
        assert_eq!(snapped(&tiny, Some((16, 9)), (10, 8)), [0, 0, 9, 5]);
    }

    #[test]
    fn a_crop_goes_to_pixels_of_its_frame_and_back() {
        let geometry = Geometry {
            turn: Turn::new(1, false),
            crop: Crop::WHOLE,
        };
        // Upright 6000 by 4000, turned: 4000 by 6000.
        let cropped = cropped_to(&geometry, [100, 200, 3100, 5000], (6000, 4000));
        assert!(close(
            &rect_of(&cropped, (6000, 4000)),
            &rect(100.0, 200.0, 3100.0, 5000.0)
        ));
        assert_eq!(cropped.frame((6000, 4000)), (3000, 4800));
    }
}
