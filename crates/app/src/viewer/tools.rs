//! Edit mode's tools: the rail of their buttons on the left of the photo, Crop, the Lasso, the
//! Brush, the Wand and Heal, and what they draw over the photo, with the pointer's shape over each
//! part of the crop.
//!
//! While the crop is chosen, the photo shows whole, turned as the edit says, inside a margin
//! ([`CROP_MARGIN`]) that leaves room for the handles. What's outside the crop is dimmed; the
//! crop has a border, a handle at each corner and in the middle of each side, and while it's
//! dragged, lines at its thirds. The crop tool's rules are in [`super::crop`].
//!
//! While a retouch tool is open, the photo shows as edited, with the selection over it: filled
//! with the accent, its lassos outlined, the one being drawn too, and the retouch picked in the
//! panel outlined in white. An area whose fill hasn't landed shimmers. What the wand picked has
//! no lines: of the retouch picked, and of an area waiting, it shows in white. The areas of the
//! layer or retouch the pointer is on, in the panel or on a pin, are tinted white, their edges
//! outlined, with or without a tool open.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, ClickEvent, ContentMask, Corners, CursorStyle, Hitbox, HitboxBehavior, Hsla,
    LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, RenderImage, StrokeOptions, Window,
    black, fill, point, px, size, white,
};

use super::crop::{Grip, Handle, Rect};
use super::edit::Tool;
use crate::commands;

/// How wide the rail of tools is, in logical pixels.
pub const RAIL_WIDTH: f32 = 40.;
/// The room the photo keeps around it in its cell while the crop is chosen, in logical pixels:
/// enough for a handle on its edge to be taken from outside it.
pub const CROP_MARGIN: f64 = 24.;
/// How far from a handle, in logical pixels, a press takes it.
pub const HANDLE_REACH: f64 = 10.;
/// The least a crop is drawn each way, in logical pixels, so its handles stay apart.
pub const LEAST_CROP: f64 = 24.;
/// How far the pointer goes, in logical pixels, before a press outside the crop draws a new one.
pub const DRAW_AFTER: f64 = 3.;
/// A handle's length along the crop's edge, and how thick it's drawn.
const HANDLE_LENGTH: f32 = 18.;
const HANDLE_THICKNESS: f32 = 3.;

/// The rail of tools: a button for each, the one `open` pressed. `on_tool` is told of the tool
/// whose button is pressed: it opens it, or closes or applies the one open.
pub fn rail(
    open: Option<Tool>,
    on_tool: impl Fn(&Tool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let on_tool = Rc::new(on_tool);
    let button = |id: &'static str, icon: Lucide, command: &'static str, tool: Tool| {
        let on_tool = on_tool.clone();
        Button::new(id)
            .icon(icon)
            .ghost()
            .small()
            .tooltip(commands::tooltip(command))
            .selected(open == Some(tool))
            .on_click(move |_: &ClickEvent, window, cx| on_tool(&tool, window, cx))
    };
    v_flex()
        .id("edit-tools")
        .flex_none()
        .w(px(RAIL_WIDTH))
        .h_full()
        .items_center()
        .gap_1()
        .py_2()
        .border_r_1()
        .border_color(theme.border)
        .bg(theme.background)
        .child(button("edit-tool-crop", Lucide::Crop, "Crop", Tool::Crop))
        .child(button(
            "edit-tool-lasso",
            Lucide::Lasso,
            "Lasso",
            Tool::Lasso,
        ))
        .child(button(
            "edit-tool-brush",
            Lucide::Brush,
            "Brush",
            Tool::Brush,
        ))
        .child(button(
            "edit-tool-wand",
            Lucide::WandSparkles,
            "Wand",
            Tool::Wand,
        ))
        .child(button(
            "edit-tool-heal",
            Lucide::Bandage,
            "Heal",
            Tool::Heal,
        ))
}

/// A shape of an area as it's drawn in the window.
pub enum Drawn {
    /// A lasso through its points.
    Lasso(Vec<Point<Pixels>>),
    /// A brush's stroke through its points, this wide across.
    Stroke(Vec<Point<Pixels>>, Pixels),
}

/// What the retouch tools draw over a photo shown, in the window.
#[derive(Default)]
pub struct RetouchOverlay {
    /// Where the photo's frame is drawn, within its cell: nothing is drawn outside it.
    pub clip: Bounds<Pixels>,
    /// Pictures of what the wand picked of the retouch marked and of the areas waiting for their
    /// fills, in white, which have no lines to draw, and where they're drawn.
    pub veils: Vec<(Arc<RenderImage>, Bounds<Pixels>)>,
    /// Pictures of the areas of the layer or retouch the pointer is on, tinted with their edges
    /// outlined, and where they're drawn.
    pub tints: Vec<(Arc<RenderImage>, Bounds<Pixels>)>,
    /// A picture of the selection, filled with the accent, and where it's drawn.
    pub fill: Option<(Arc<RenderImage>, Bounds<Pixels>)>,
    /// The shapes selected, and the one being drawn.
    pub outlines: Vec<Drawn>,
    pub drawing: Option<Drawn>,
    /// The shapes of the retouch picked in the panel.
    pub marked: Vec<Drawn>,
    /// The shapes added to the areas whose fills haven't landed, and how bright the shimmer
    /// over them is now.
    pub waiting: Vec<Drawn>,
    pub shimmer: f32,
    /// The brush where the pointer is, its middle and its radius, while it's over this photo.
    pub brush: Option<(Point<Pixels>, Pixels)>,
}

/// Draws each of `overlays` in its frame: what the wand picked of the retouch marked and of the
/// areas waiting, the areas waiting shimmering, the area tinted, the selection filled, the
/// retouch marked in white, the lassos selected outlined in `accent`, the lasso or stroke being
/// drawn, and the brush where the pointer is.
pub fn paint_retouch(overlays: Vec<RetouchOverlay>, accent: Hsla, window: &mut Window) {
    for overlay in overlays {
        let mask = ContentMask {
            bounds: overlay.clip,
        };
        window.with_content_mask(Some(mask), |window| {
            for (image, at) in overlay.veils {
                let _ = window.paint_image(at, at, Corners::default(), image, 0, false);
            }
            let shimmer = white().opacity(overlay.shimmer);
            for drawn in &overlay.waiting {
                match drawn {
                    Drawn::Lasso(points) => fill_polygon(points, shimmer, window),
                    Drawn::Stroke(points, width) => paint_stroke(points, *width, shimmer, window),
                }
            }
            for (image, at) in overlay.tints {
                let _ = window.paint_image(at, at, Corners::default(), image, 0, false);
            }
            if let Some((image, at)) = overlay.fill {
                let _ = window.paint_image(at, at, Corners::default(), image, 0, false);
            }
            for drawn in &overlay.marked {
                match drawn {
                    Drawn::Lasso(points) => outline(points, true, white(), window),
                    Drawn::Stroke(points, width) => {
                        paint_stroke(points, *width, white().opacity(0.35), window);
                    }
                }
            }
            // A stroke selected shows in the selection's fill.
            for drawn in &overlay.outlines {
                if let Drawn::Lasso(points) = drawn {
                    outline(points, true, accent, window);
                }
            }
            match &overlay.drawing {
                Some(Drawn::Lasso(points)) => outline(points, false, accent, window),
                Some(Drawn::Stroke(points, width)) => {
                    paint_stroke(points, *width, accent.opacity(0.4), window);
                }
                None => {}
            }
            if let Some((middle, radius)) = overlay.brush {
                outline(&circle_points(middle, radius), true, white(), window);
            }
        });
    }
}

/// Fills the polygon through `points` with `color`.
fn fill_polygon(points: &[Point<Pixels>], color: Hsla, window: &mut Window) {
    if points.len() < 3 {
        return;
    }
    let mut shape = PathBuilder::fill();
    shape.add_polygon(points, true);
    if let Ok(shape) = shape.build() {
        window.paint_path(shape, color);
    }
}

/// Paints what a round brush `width` across paints through `points` in `color`: its line, round
/// at its ends and corners, or a disc for a point alone.
fn paint_stroke(points: &[Point<Pixels>], width: Pixels, color: Hsla, window: &mut Window) {
    match points {
        [] => {}
        [middle] => fill_polygon(&circle_points(*middle, width / 2.), color, window),
        _ => {
            let style = PathStyle::Stroke(StrokeOptions {
                line_width: width.as_f32(),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..StrokeOptions::default()
            });
            let mut line = PathBuilder::fill().with_style(style);
            line.add_polygon(points, false);
            if let Ok(line) = line.build() {
                window.paint_path(line, color);
            }
        }
    }
}

/// Points round a circle about `middle`, `radius` from it.
fn circle_points(middle: Point<Pixels>, radius: Pixels) -> Vec<Point<Pixels>> {
    const SIDES: usize = 48;
    (0..SIDES)
        .map(|side| {
            let angle = std::f32::consts::TAU * side as f32 / SIDES as f32;
            point(
                middle.x + radius * angle.cos(),
                middle.y + radius * angle.sin(),
            )
        })
        .collect()
}

/// Draws a line through `points`, back to the first with `closed`, in `color` over a darker one,
/// so it shows on any photo.
fn outline(points: &[Point<Pixels>], closed: bool, color: Hsla, window: &mut Window) {
    if points.len() < 2 {
        return;
    }
    for (width, color) in [(px(3.), black().opacity(0.45)), (px(1.5), color)] {
        let mut line = PathBuilder::stroke(width);
        line.add_polygon(points, closed);
        if let Ok(line) = line.build() {
            window.paint_path(line, color);
        }
    }
}

/// The crop as it's drawn over a photo, in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropOverlay {
    /// The cell the photo is in, which nothing is drawn outside.
    pub cell: Bounds<Pixels>,
    /// The photo, whole and turned, as it's drawn.
    pub photo: Bounds<Pixels>,
    /// The crop over it.
    pub crop: Bounds<Pixels>,
    /// The lines at its thirds show, as while it's dragged.
    pub thirds: bool,
}

/// `bounds` as a [`Rect`], in logical pixels of the window.
pub fn rect_of(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        left: f64::from(bounds.left().as_f32()),
        top: f64::from(bounds.top().as_f32()),
        right: f64::from(bounds.right().as_f32()),
        bottom: f64::from(bounds.bottom().as_f32()),
    }
}

/// Draws each of `overlays`: the photo dimmed outside the crop, the crop's border and handles,
/// and while it's dragged, its thirds.
pub fn paint_crop(overlays: &[CropOverlay], window: &mut Window) {
    for overlay in overlays {
        let mask = ContentMask {
            bounds: overlay.cell,
        };
        window.with_content_mask(Some(mask), |window| paint_one(overlay, window));
    }
}

fn paint_one(overlay: &CropOverlay, window: &mut Window) {
    let (photo, crop) = (overlay.photo, overlay.crop);
    let dim = black().opacity(0.55);
    let band = |left: Pixels, top: Pixels, right: Pixels, bottom: Pixels| {
        (right > left && bottom > top)
            .then(|| Bounds::from_corners(point(left, top), point(right, bottom)))
    };
    let bands = [
        band(photo.left(), photo.top(), photo.right(), crop.top()),
        band(photo.left(), crop.bottom(), photo.right(), photo.bottom()),
        band(photo.left(), crop.top(), crop.left(), crop.bottom()),
        band(crop.right(), crop.top(), photo.right(), crop.bottom()),
    ];
    for band in bands.into_iter().flatten() {
        window.paint_quad(fill(band, dim));
    }
    if overlay.thirds {
        let line = white().opacity(0.45);
        for third in [1. / 3., 2. / 3.] {
            let x = crop.left() + crop.size.width * third;
            let y = crop.top() + crop.size.height * third;
            window.paint_quad(fill(
                Bounds::new(point(x, crop.top()), size(px(1.), crop.size.height)),
                line,
            ));
            window.paint_quad(fill(
                Bounds::new(point(crop.left(), y), size(crop.size.width, px(1.))),
                line,
            ));
        }
    }
    let border = white().opacity(0.9);
    let edges = [
        Bounds::new(crop.origin, size(crop.size.width, px(1.))),
        Bounds::new(
            point(crop.left(), crop.bottom() - px(1.)),
            size(crop.size.width, px(1.)),
        ),
        Bounds::new(crop.origin, size(px(1.), crop.size.height)),
        Bounds::new(
            point(crop.right() - px(1.), crop.top()),
            size(px(1.), crop.size.height),
        ),
    ];
    for edge in edges {
        window.paint_quad(fill(edge, border));
    }
    for handle in Handle::ALL {
        for part in handle_parts(handle, crop) {
            window.paint_quad(fill(part, white()));
        }
    }
}

/// The bars a handle is drawn as on a crop at `crop`: two along a corner's sides, as an L, or one
/// along a side, on the crop's edge and just outside it, shorter on a small crop.
fn handle_parts(handle: Handle, crop: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
    let thick = px(HANDLE_THICKNESS);
    let reach = |length: Pixels| px(HANDLE_LENGTH.min(length.as_f32() / 3.).max(4.));
    let (long_across, long_down) = (reach(crop.size.width), reach(crop.size.height));
    let (across, down) = handle.sides();
    // Where the bars start across and down: on the edge, a little outside it.
    let x = |side: i8, length: Pixels| match side {
        -1 => crop.left() - thick + px(1.),
        1 => crop.right() - px(1.),
        _ => crop.left() + (crop.size.width - length) / 2.,
    };
    let y = |side: i8, length: Pixels| match side {
        -1 => crop.top() - thick + px(1.),
        1 => crop.bottom() - px(1.),
        _ => crop.top() + (crop.size.height - length) / 2.,
    };
    let mut parts = Vec::new();
    if across != 0 && down != 0 {
        // Along the top or bottom, from the corner inward, and along the left or right.
        let along_x = if across < 0 {
            crop.left() - thick + px(1.)
        } else {
            crop.right() - long_across + thick - px(1.)
        };
        let along_y = if down < 0 {
            crop.top() - thick + px(1.)
        } else {
            crop.bottom() - long_down + thick - px(1.)
        };
        parts.push(Bounds::new(
            point(along_x, y(down, thick)),
            size(long_across, thick),
        ));
        parts.push(Bounds::new(
            point(x(across, thick), along_y),
            size(thick, long_down),
        ));
    } else if across != 0 {
        parts.push(Bounds::new(
            point(x(across, thick), y(0, long_down)),
            size(thick, long_down),
        ));
    } else {
        parts.push(Bounds::new(
            point(x(0, long_across), y(down, thick)),
            size(long_across, thick),
        ));
    }
    parts
}

/// The pointer's shape over what a press takes of the crop, or while it's dragged.
pub fn cursor_for(grip: Grip, dragging: bool) -> CursorStyle {
    match grip {
        Grip::Handle(handle) => match handle {
            Handle::TopLeft | Handle::BottomRight => CursorStyle::ResizeUpLeftDownRight,
            Handle::TopRight | Handle::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
            Handle::Left | Handle::Right => CursorStyle::ResizeLeftRight,
            Handle::Top | Handle::Bottom => CursorStyle::ResizeUpDown,
        },
        Grip::Inside if dragging => CursorStyle::ClosedHand,
        Grip::Inside => CursorStyle::OpenHand,
        Grip::Outside => CursorStyle::Crosshair,
    }
}

/// Hitboxes over each of `overlays`, for the pointer's shape: its cell, the crop, and each
/// handle, within [`HANDLE_REACH`] of it as a press takes it, the handles last, so they come
/// first. Insert them while the frame is laid out.
pub fn crop_hitboxes(overlays: &[CropOverlay], window: &mut Window) -> Vec<(Hitbox, CursorStyle)> {
    let mut hitboxes = Vec::new();
    for overlay in overlays {
        let mut add = |bounds: Bounds<Pixels>, grip: Grip, window: &mut Window| {
            let bounds = bounds.intersect(&overlay.cell);
            if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                hitboxes.push((hitbox, cursor_for(grip, false)));
            }
        };
        add(overlay.cell, Grip::Outside, window);
        add(overlay.crop, Grip::Inside, window);
        let crop = overlay.crop;
        let reach = px(HANDLE_REACH as f32);
        // Within the crop, a handle reaches no further than a quarter of it, as a press does.
        let inner_x = reach.min(crop.size.width / 4.);
        let inner_y = reach.min(crop.size.height / 4.);
        let span = |side: i8, start: Pixels, end: Pixels, inner: Pixels| match side {
            -1 => (start - reach, start + inner),
            1 => (end - inner, end + reach),
            _ => (start, end),
        };
        let sides = Handle::ALL.into_iter().filter(|handle| !handle.is_corner());
        let corners = Handle::ALL.into_iter().filter(|handle| handle.is_corner());
        for handle in sides.chain(corners) {
            let (across, down) = handle.sides();
            let (left, right) = span(across, crop.left(), crop.right(), inner_x);
            let (top, bottom) = span(down, crop.top(), crop.bottom(), inner_y);
            let bounds = Bounds::from_corners(point(left, top), point(right, bottom));
            add(bounds, Grip::Handle(handle), window);
        }
    }
    hitboxes
}
