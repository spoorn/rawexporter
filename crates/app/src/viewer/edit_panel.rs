//! The edit panel, to the right of the photo in edit mode. At the top is the look picked, with
//! its thumbnail, its group and its Amount: the looks themselves are in the strip under the photo
//! ([`super::looks_strip`]), which Browse shows. Light and Color follow, then the color mixer, by
//! band, the palette, of up to three colors, color grading, a tint for each range of tones, the
//! gradient map, of two to four colors picked, curves, drawn over the photo's histogram, and
//! effects: the vignette and grain. Done, Copy and Save as JPEG… stay at the bottom.
//!
//! A section's header has a dot while its settings change the photo, and closed, says what they
//! change, as `Exposure +0.40 · Contrast +12`; its reset button puts them back, a step of the
//! edit's history of its own. Its right-click menu opens it alone or all of them, or closes them
//! all, and Alt with a click opens it alone. Which sections are open, the band and the curve's
//! channel stay as they were left this session.
//!
//! The panel's left edge has a grip: dragged, it makes the panel wider or narrower, and the photo
//! with it, and a double-click gives it its default width. The width is kept in the settings once
//! the drag ends. From [`ROWS_FROM`] wide, each slider is on one line with its name and value,
//! narrower under them; the curve editor is as wide as the panel lets it be, up to
//! [`MAX_CURVE_SIDE`].
//!
//! The panel keeps the [`EditState`] and says whenever it changed ([`PanelEvent::Edited`]), for the
//! viewer to grade the photo again and the menus to follow. A slider changes the edit as it's
//! dragged, and the edit's history takes a step once it's let go. A double-click on a slider, or
//! on its name, puts it back where it changes nothing, but for a hue. The viewer's keys, Undo and
//! Redo among them, reach the panel through its methods, and the looks strip's tiles through
//! [`EditPanel::choose`] and [`EditPanel::preview`].
//!
//! While a retouch tool is open, its settings show under the header, for the next layer it
//! makes. Under them, while there are any or a tool is open, the Layers section lists the edit's
//! layers, the newest on top, each with a grip, an eye that hides it, its number, as its pin on
//! the photo says, a picture of its area, its name and a menu: Rename…, Duplicate, Change to,
//! Select Area, Move Up, Move Down and Delete. A row dragged onto another takes its place. The
//! layer picked shows its settings under its row, and the pointer on a row tints its area on the
//! photo.
//!
//! While the crop tool is open, the crop's settings show under the header: the aspect ratio it
//! keeps, its orientation, the photo's turns and mirrors, its size in pixels, Full photo and
//! Reset, Cancel and Done. The rest of the panel is dimmed and takes no input until the tool
//! closes, so what's done in it stays one step of the history. The crop itself is dragged on the
//! photo, which the viewer does through [`EditPanel::set_geometry`].

use std::mem;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::{ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState};
use gpui_kit::component::accordion::Accordion;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, InteractiveElementExt as _,
    Selectable as _, Sizable as _, h_flex, resize_handle, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Axis, BorderStyle, Bounds, ClickEvent, Context, CursorStyle, DispatchPhase,
    Div, ElementId, Empty, Entity, EventEmitter, FocusHandle, FontWeight, Global, HitboxBehavior,
    Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, PathBuilder,
    Pixels, Point, RenderImage, Rgba, SharedString, Subscription, TestSupportExt as _, WeakEntity,
    Window, canvas, div, fill, hsla, img, linear_color_stop, linear_gradient, point, px, quad,
    relative, size,
};
use image::{Frame, ImageBuffer};
use imangoe_core::geometry::{Geometry, gather};
use imangoe_core::grade::{Band, Curve, Histogram};
use imangoe_core::retouch::{Area, FillEngine, Kind, Op, Retouch, Shape};

use super::crop::{self, Aspect};
use super::curves;
use super::edit::{
    Adjustments, AreaOf, BLUR_START, BRUSH_START, Channel, Control, EditState, FEATHER_START,
    Layer, MAX_GRADIENT_COLORS, MIN_GRADIENT_COLORS, MixSetting, PALETTE_COLORS, PIXELATE_START,
    PanelSection, RetouchControl, SummaryPart, Swatch, TOLERANCE_START, TintSetting, ToneRange,
    Tool, band_name, brush_radius, brush_resized, feather_of, retouch_label, summary_text,
};
use super::look_thumbnails::LookThumbnails;
use super::looks_strip::{self, LooksStrip, Tile};
use super::my_looks;
use super::selection::Making;
use super::tools::RAIL_WIDTH;
use crate::commands;
use crate::name_dialog::{self, Request, Rules};
use crate::settings::{AppSettings, DEFAULT_EDIT_PANEL_WIDTH, EDIT_PANEL_WIDTHS, FillWith};

/// From this width of the panel up, in logical pixels, a slider is on one line with its name and
/// value; narrower, they're above it.
pub const ROWS_FROM: f32 = 316.;
/// The least room the photo keeps beside the panel, in logical pixels: a narrower window draws
/// the panel narrower, down to its least width.
const MIN_PHOTO_WIDTH: f32 = 320.;
/// How much narrower than the panel its sections' content is: their padding, and the room kept
/// clear of the scrollbar.
const CONTENT_INSET: f32 = 36.;
/// A slider's name and its value on its line, in logical pixels.
const LABEL_WIDTH: f32 = 88.;
const VALUE_WIDTH: f32 = 44.;
/// The curve editor's side, in logical pixels: as wide as the sections' content, within these.
const MIN_CURVE_SIDE: f32 = 200.;
pub const MAX_CURVE_SIDE: f32 = 360.;
/// The look's thumbnail at the top, in logical pixels, 3:2 as the camera's photos.
const LOOK_WIDTH: f32 = 54.;
const LOOK_HEIGHT: f32 = 36.;
/// How far from a curve's point, in logical pixels, a press takes it.
const POINT_REACH: f32 = 9.;
/// How far outside the curve editor, in logical pixels, a point is dragged off it.
const DRAGGED_OFF: f32 = 24.;
/// How many colors a hue slider's strip is drawn with.
const HUE_STRIP: usize = 36;

/// What the panel tells the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelEvent {
    /// The edit changed, or its history did, or what the photo shows in its place: the photo
    /// and the menus follow.
    Edited,
    /// Done was pressed: edit mode ends, once an unsaved edit has been asked about.
    Done,
    /// Copy was pressed: a JPEG of the edit goes on the clipboard.
    Copy,
    /// Save as JPEG… was pressed.
    Save,
    /// The Whole shot button was pressed: the edit goes to every format of the photo's name, or
    /// back to the photo alone.
    WholeShot,
    /// The look's thumbnail or Browse was clicked: the looks strip opens on the look picked.
    Browse,
    /// The edit was saved as one of My looks, which the looks strip shows then.
    LookSaved,
    /// The pointer went onto a layer's row or a retouch's in the list, or off them all: the
    /// photo tints the area.
    Hover(Option<AreaOf>),
    /// Select Area was asked of a layer or a retouch: its area is the selection, a retouch tool
    /// open for it.
    SelectArea(AreaOf),
}

/// A layer's row being dragged to another place among them: the layer's number, its place among
/// the layers as the drag began, from 0, the first made, and what it's called, which follows the
/// pointer.
#[derive(Clone)]
struct DraggedLayer {
    id: u64,
    at: usize,
    label: SharedString,
}

impl Render for DraggedLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_2()
            .py_0p5()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow_md()
            .text_sm()
            .text_color(theme.foreground)
            .child(self.label.clone())
    }
}

/// A slider of the retouch tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetouchSlider {
    /// The tools' Feather, of the next selection retouched.
    Feather,
    /// The retouch picked's Amount, a Blur's, or Size, a Pixelate's.
    Setting,
    /// The retouch picked's Feather.
    PickedFeather,
    /// The brush's Size, of the Brush and Heal.
    Brush,
    /// The wand's Tolerance.
    Tolerance,
}

impl RetouchSlider {
    const ALL: [Self; 5] = [
        Self::Feather,
        Self::Setting,
        Self::PickedFeather,
        Self::Brush,
        Self::Tolerance,
    ];

    /// Its place among them, which its ids go by.
    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|slider| *slider == self)
            .unwrap_or_default()
    }
}

/// What the panel edits, as the viewer says: its header names it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subject {
    /// The photo's file name, as `DSC00001.HIF`, or for the whole shot, its name and formats, as
    /// `DSC00001 · ARW, HIF`.
    pub title: SharedString,
    /// Whether the whole shot is edited; `None` when the photo has no other format.
    pub whole_shot: Option<bool>,
}

/// How the panel was left this session, for the next time it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Which of the sections are open, in [`PanelSection::ALL`]'s order: Light and Color at
    /// first.
    pub open: [bool; 8],
    /// The color mixer's band shown.
    pub band: Band,
    /// The curve shown.
    pub channel: Channel,
    /// Whether the Layers section is open: at first, and whenever a retouch tool opens or a
    /// layer is made.
    pub layers: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            open: PanelSection::ALL
                .map(|section| matches!(section, PanelSection::Light | PanelSection::Color)),
            band: Band::Red,
            channel: Channel::Rgb,
            layers: true,
        }
    }
}

/// The box a layer's picture is fitted into in its row, in logical pixels: it's made at twice
/// that.
const THUMBNAIL_BOX: (f32, f32) = (42., 28.);

/// A picture of a layer's area, for its row: what its retouches cover in white, over the photo's
/// frame as the edit turns and crops it, for the area, the geometry and the photo it was made of,
/// by the layer's number.
struct LayerThumbnail {
    id: u64,
    shapes: Vec<(Op, Shape)>,
    geometry: Geometry,
    photo: (u32, u32),
    /// None when the area covers none of the frame.
    image: Option<Arc<RenderImage>>,
}

/// The effects a retouch can have, each as it starts, with its name, in the order the menus offer
/// them. A Remove given to a retouch fills as the retouch tool open says, or with LaMa.
fn effects() -> [(&'static str, Kind); 4] {
    [
        (
            "Remove",
            Kind::Remove {
                seed: 1,
                engine: FillEngine::Lama,
            },
        ),
        ("Blur", Kind::Blur { amount: BLUR_START }),
        (
            "Pixelate",
            Kind::Pixelate {
                size: PIXELATE_START,
            },
        ),
        ("Adjust", Kind::Adjust(Box::default())),
    ]
}

/// The name of the effect `kind` is, as the menus offer it.
fn effect_name(kind: &Kind) -> &'static str {
    effects()
        .into_iter()
        .find(|(_, effect)| mem::discriminant(effect) == mem::discriminant(kind))
        .map_or("Retouch", |(name, _)| name)
}

/// What the Layers section says of `count` layers, `hidden` of them hidden, as `3 layers · 1
/// hidden`.
fn layers_summary(count: usize, hidden: usize) -> String {
    let layers = match count {
        0 => "No layers".to_owned(),
        1 => "1 layer".to_owned(),
        _ => format!("{count} layers"),
    };
    if hidden == 0 {
        layers
    } else {
        format!("{layers} · {hidden} hidden")
    }
}

/// The panel's layout, kept for the session.
pub struct PanelLayout(pub Layout);

impl Global for PanelLayout {}

/// A point of a curve being dragged.
struct CurveDrag {
    channel: Channel,
    /// Where the editor was as the drag began, in the window.
    bounds: Bounds<Pixels>,
    /// The curve's points as the drag found them, the point dragged among them.
    from: Vec<[f32; 2]>,
    index: usize,
    /// The points as the drag has them now, which the editor draws, the point dragged off
    /// gone.
    now: Vec<[f32; 2]>,
}

/// What a drag of the panel's edge carries. It draws nothing: the edge is what moves.
#[derive(Clone)]
struct PanelResize;

impl Render for PanelResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The width the panel is drawn at, wanting `width`, in a window `window` wide: within its range,
/// and leaving the photo [`MIN_PHOTO_WIDTH`] beside the rail of tools, but never narrower than its
/// least.
pub fn drawn_width(width: f32, window: f32) -> f32 {
    let (least, most) = (
        *EDIT_PANEL_WIDTHS.start() as f32,
        *EDIT_PANEL_WIDTHS.end() as f32,
    );
    width
        .clamp(least, most)
        .min((window - MIN_PHOTO_WIDTH - RAIL_WIDTH).max(least))
        .round()
}

pub struct EditPanel {
    state: EditState,
    /// What it edits, as the viewer says.
    subject: Subject,
    sliders: Vec<(Control, Entity<SliderState>)>,
    /// A color picker for each of the gradient map's colors, from dark to light.
    pickers: Vec<Entity<ColorPickerState>>,
    /// The gradient map's color being picked, while its picker is open: the edit's history
    /// takes a step once it closes.
    picking: Option<usize>,
    layout: Layout,
    /// The slider a double-click put back, while the press that did can still move it.
    resetting: Option<Control>,
    /// The last edit left this session, for Previous.
    previous: Option<Adjustments>,
    /// The looks' thumbnails, for the look's at the top.
    thumbnails: Entity<LookThumbnails>,
    /// How many of the photo's pixels have each level, as edited: what Curves draws behind.
    histogram: Option<Histogram>,
    curve_drag: Option<CurveDrag>,
    /// A job is under way, so saving and copying wait.
    busy: bool,
    /// How wide the panel is to be, in logical pixels, as its edge was left.
    width: f32,
    /// How wide it was last drawn: narrower than `width` in a window too narrow for both.
    drawn: f32,
    /// Its edge is being dragged.
    resizing: bool,
    /// The upright size of the photo open, as the viewer says, which the crop is chosen in pixels
    /// of.
    photo_size: Option<(u32, u32)>,
    /// The retouch tools' Feather, from 0 to 100, of the next selection retouched.
    feather: f32,
    /// The brush's Size, from 1 to 100, of the Brush and Heal.
    brush: f32,
    /// The wand's Tolerance, from 0 to 100, and whether it takes only the pixels reached from the
    /// one clicked through others it takes.
    tolerance: f32,
    contiguous: bool,
    /// The retouch picked in the list, whose settings show, and the layer or retouch the pointer
    /// is on.
    picked: Option<u64>,
    hovered: Option<AreaOf>,
    retouch_sliders: Vec<(RetouchSlider, Entity<SliderState>)>,
    /// The sliders of the local adjustment picked: Light & Color's.
    adjust_sliders: Vec<(Control, Entity<SliderState>)>,
    /// The pictures of the layers' areas in their rows.
    layer_thumbnails: Vec<LayerThumbnail>,
    /// What takes the photo's keys, as Ctrl+Z: the viewer's.
    photo_keys: FocusHandle,
    /// The retouch whose pin on the photo the pointer is on, whose row shows it.
    pin_hovered: Option<u64>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for EditPanel {}

impl EditPanel {
    /// A panel for an edit that changes nothing yet, offering `previous`, the last edit left, for
    /// Previous, with the look's thumbnail from `thumbnails`. With `busy`, a job holds back
    /// saving and copying. `photo_keys` is what takes the photo's keys, which the layers' buttons
    /// give the keyboard back to.
    pub fn new(
        previous: Option<Adjustments>,
        thumbnails: Entity<LookThumbnails>,
        busy: bool,
        photo_keys: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = EditState::default();
        let mut sliders = Vec::new();
        let mut subscriptions = vec![
            cx.observe(&thumbnails, |_, _, cx| cx.notify()),
            // The strip folded or opened, which Browse follows, and My looks renamed.
            cx.observe_global::<AppSettings>(|_, cx| cx.notify()),
        ];
        for control in Control::all() {
            let (min, max) = control.range();
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(min)
                    .max(max)
                    .step(control.step())
                    .default_value(state.value(control))
            });
            subscriptions.push(cx.subscribe_in(
                &slider,
                window,
                move |panel: &mut Self, _, event: &SliderEvent, window, cx| {
                    panel.slid(control, event, window, cx);
                },
            ));
            sliders.push((control, slider));
        }
        let colors = state.adjustments().gradient_colors();
        let mut pickers = Vec::new();
        for at in 0..MAX_GRADIENT_COLORS {
            let color = colors.get(at).copied().unwrap_or([128; 3]);
            let picker =
                cx.new(|cx| ColorPickerState::new(window, cx).default_value(hsla_of(color)));
            subscriptions.push(cx.subscribe_in(
                &picker,
                window,
                move |panel: &mut Self, picker, event: &ColorPickerEvent, window, cx| {
                    let ColorPickerEvent::Change(Some(color)) = event else {
                        return;
                    };
                    let open = picker.read(cx).is_open();
                    panel.picked(at, *color, open, window, cx);
                },
            ));
            // Once the picker closes, the color picked in it is a step of the history.
            subscriptions.push(cx.observe(&picker, move |panel: &mut Self, picker, cx| {
                if panel.picking == Some(at) && !picker.read(cx).is_open() {
                    panel.picking = None;
                    panel.state.commit();
                    cx.emit(PanelEvent::Edited);
                    cx.notify();
                }
            }));
            pickers.push(picker);
        }
        let mut retouch_sliders = Vec::new();
        for which in RetouchSlider::ALL {
            let (least, start) = match which {
                RetouchSlider::Brush => (1., BRUSH_START),
                RetouchSlider::Tolerance => (0., TOLERANCE_START),
                _ => (0., FEATHER_START),
            };
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(least)
                    .max(100.)
                    .step(1.)
                    .default_value(start)
            });
            subscriptions.push(cx.subscribe_in(
                &slider,
                window,
                move |panel: &mut Self, _, event: &SliderEvent, _, cx| {
                    panel.retouch_slid(which, event, cx);
                },
            ));
            retouch_sliders.push((which, slider));
        }
        let mut adjust_sliders = Vec::new();
        for control in Control::LIGHT.into_iter().chain(Control::COLOR) {
            let (min, max) = control.range();
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(min)
                    .max(max)
                    .step(control.step())
                    .default_value(control.default_value())
            });
            subscriptions.push(cx.subscribe_in(
                &slider,
                window,
                move |panel: &mut Self, _, event: &SliderEvent, _, cx| {
                    panel.adjust_slid(control, event, cx);
                },
            ));
            adjust_sliders.push((control, slider));
        }
        let layout = cx
            .try_global::<PanelLayout>()
            .map(|layout| layout.0)
            .unwrap_or_default();
        let width = AppSettings::get(cx).edit_panel_width as f32;
        Self {
            state,
            subject: Subject::default(),
            sliders,
            pickers,
            picking: None,
            layout,
            resetting: None,
            previous: previous.filter(Adjustments::changes_anything),
            thumbnails,
            histogram: None,
            curve_drag: None,
            busy,
            width,
            drawn: width,
            resizing: false,
            photo_size: None,
            feather: FEATHER_START,
            brush: BRUSH_START,
            tolerance: TOLERANCE_START,
            contiguous: true,
            picked: None,
            hovered: None,
            retouch_sliders,
            adjust_sliders,
            layer_thumbnails: Vec::new(),
            photo_keys,
            pin_hovered: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn state(&self) -> &EditState {
        &self.state
    }

    /// Takes the upright size of the photo open, once it's read, for the crop's pixels.
    pub fn set_photo_size(&mut self, size: Option<(u32, u32)>, cx: &mut Context<Self>) {
        if self.photo_size != size {
            self.photo_size = size;
            // The crop tool opened before the photo's size was read starts now.
            self.start_at_aspect(cx);
            cx.notify();
        }
    }

    /// Opens the crop tool, as Crop does: the photo shows whole, turned as the edit says, with the
    /// crop over it, and the crop's settings show here. A photo not cropped yet starts cropped to
    /// the aspect ratio kept. Says whether it opened.
    pub fn start_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // A curve being dragged is let go: what it changed is a step before the tool's.
        self.curve_drag = None;
        if !self.state.start_crop() {
            return false;
        }
        self.start_at_aspect(cx);
        self.edited(window, cx);
        true
    }

    /// While the crop tool is open on a photo not cropped yet, crops it to the aspect ratio kept,
    /// unless that's the photo's own: as large as it can be, in the middle, as a pick of it does.
    /// Part of the tool's step, which Cancel takes back.
    fn start_at_aspect(&mut self, cx: &mut Context<Self>) {
        if !self.state.is_cropping() || !self.state.geometry().crop.is_whole() {
            return;
        }
        let aspect = AppSettings::get(cx).crop_aspect;
        if let Some(geometry) = self.shaped_to(aspect) {
            self.set_geometry(geometry, cx);
        }
    }

    /// The edit's geometry with its crop given `aspect`, as large, around the same middle, on
    /// whole pixels: none for Free, or before the photo's size is read.
    fn shaped_to(&self, aspect: Aspect) -> Option<Geometry> {
        let framed = self.crop_rect()?;
        let portrait = framed.rect.is_portrait();
        let ratio = aspect.ratio(framed.frame, portrait)?;
        let made = crop::with_ratio(&framed.rect, ratio, framed.frame_size());
        let pixels = crop::snapped(&made, aspect.whole(framed.frame, portrait), framed.frame);
        Some(crop::cropped_to(
            &self.state.geometry(),
            pixels,
            framed.size,
        ))
    }

    /// Closes the crop tool, keeping what was done in it as a step of the edit's history. Says
    /// whether it was open.
    pub fn apply_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.state.apply_crop() {
            return false;
        }
        self.edited(window, cx);
        true
    }

    /// Closes the crop tool, taking back what was done in it.
    pub fn cancel_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.cancel_crop() {
            self.edited(window, cx);
        }
    }

    /// Opens `tool`, a retouch tool, applying a crop being chosen first, and shows its settings
    /// and the retouches here. Says whether it opened.
    pub fn start_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.curve_drag = None;
        if !self.state.start_tool(tool) {
            return false;
        }
        self.open_layers(cx);
        self.edited(window, cx);
        true
    }

    /// Closes the retouch tool open. Says whether one was.
    pub fn close_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.state.close_tool() {
            return false;
        }
        self.picked = None;
        self.hover(None, cx);
        self.edited(window, cx);
        true
    }

    /// The retouch tools' Feather, of the next selection retouched: a σ as a part of the photo's
    /// long side.
    pub fn tool_feather(&self) -> f32 {
        feather_of(self.feather)
    }

    /// The brush's radius, as a part of the photo's long side.
    pub fn brush_radius(&self) -> f32 {
        brush_radius(self.brush)
    }

    /// The wand's Tolerance, from 0 to 100, and whether it takes only the pixels reached from the
    /// one clicked.
    pub fn wand(&self) -> (f32, bool) {
        (self.tolerance, self.contiguous)
    }

    /// Makes the brush a step larger, with `larger`, or smaller, as `]` and `[` do.
    pub fn resize_brush(&mut self, larger: bool, window: &mut Window, cx: &mut Context<Self>) {
        let size = brush_resized(self.brush, larger);
        if size != self.brush {
            self.brush = size;
            self.sync_retouch_sliders(window, cx);
            cx.emit(PanelEvent::Edited);
            cx.notify();
        }
    }

    /// The retouch picked in the list, while the edit has it, in a layer hidden or not.
    pub fn picked_retouch(&self) -> Option<u64> {
        self.picked.filter(|&id| self.state.retouch(id).is_some())
    }

    /// Adds a retouch of `kind` over `area` to the active layer, or the first layer, made for it,
    /// a step of the edit's own, and picks it, so its settings show. Gives its number.
    pub fn add_retouch(
        &mut self,
        kind: Kind,
        area: Area,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let id = self.state.add_retouch(kind, area)?;
        self.picked = Some(id);
        self.open_layers(cx);
        self.edited(window, cx);
        Some(id)
    }

    /// Deletes the retouch numbered `id`, its layer staying, a step of the edit's own.
    fn remove_retouch(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if self.state.remove_retouch(id) {
            if self.hovered == Some(AreaOf::Retouch(id)) {
                self.hover(None, cx);
            }
            self.edited(window, cx);
        }
    }

    /// Deletes the layer numbered `id`, with its retouches, a step of the edit's own.
    fn remove_layer(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if self.state.remove_layer(id) {
            if self.hovered == Some(AreaOf::Layer(id)) {
                self.hover(None, cx);
            }
            self.edited(window, cx);
        }
    }

    /// Makes an empty layer on top, active, for the retouches made next: a step of the edit's
    /// own.
    fn new_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if self.state.new_layer().is_some() {
            self.picked = None;
            self.open_layers(cx);
            self.edited(window, cx);
        }
    }

    /// Makes the layer numbered `id` the one retouches go into, its retouches listed under it;
    /// the retouch picked is let go of unless it's in it.
    fn activate(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if !self.state.set_active_layer(id) {
            return;
        }
        let picked = self.picked_retouch();
        if picked.is_some_and(|picked| {
            self.state
                .layer_of(picked)
                .is_none_or(|layer| layer.id != id)
        }) {
            self.picked = None;
        }
        self.edited(window, cx);
    }

    /// Gives the keyboard back to the photo, as a layer's button is pressed or its menu used:
    /// the button may be gone once it's done, and the keyboard with it, so the photo's keys, as
    /// Ctrl+Z, wouldn't work.
    fn keys_to_photo(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.photo_keys, cx);
    }

    /// Makes Removes made with `tool` fill with `engine` from now on, as the settings keep it.
    fn pick_tool_fill(
        &mut self,
        tool: Tool,
        engine: FillEngine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        AppSettings::update(cx, |settings| settings.fill_with.set(tool, engine));
        self.keys_to_photo(window, cx);
        cx.notify();
    }

    /// Makes the Remove numbered `id` fill with `engine`, which fills it again: a step of the
    /// edit's own.
    fn set_fill_engine(
        &mut self,
        id: u64,
        engine: FillEngine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keys_to_photo(window, cx);
        if self.state.set_fill_engine(id, engine) {
            self.edited(window, cx);
        }
    }

    /// Fills the Remove numbered `id` again, from another seed, a step of the edit's own.
    fn refill(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if self.state.refill(id) {
            self.edited(window, cx);
        }
    }

    /// Picks the retouch numbered `id` in the list, its layer active, or with it picked, lets it
    /// go: while it's picked, its settings show under its row, and while a retouch tool is open,
    /// the photo outlines its area and has its pin in the accent.
    fn pick(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if let Some(layer) = self.state.layer_of(id).map(|layer| layer.id) {
            self.state.set_active_layer(layer);
        }
        self.picked = (self.picked_retouch() != Some(id)).then_some(id);
        self.edited(window, cx);
    }

    /// Picks the retouch numbered `id`, its layer active, as a press on its pin does, the Layers
    /// section opened to show its settings.
    pub fn select_retouch(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layer) = self.state.layer_of(id).map(|layer| layer.id) else {
            return;
        };
        self.state.set_active_layer(layer);
        self.picked = Some(id);
        self.open_layers(cx);
        self.edited(window, cx);
    }

    /// The retouch picked, by its number, and its place in its layer, counted from 1, the first
    /// made, as its pin says.
    pub fn picked_number(&self) -> Option<(u64, usize)> {
        let id = self.picked_retouch()?;
        let number = self.state.layer_of(id)?.number_of(id)?;
        Some((id, number))
    }

    /// The pointer went onto the pin of the retouch numbered so, or off them all: its row shows
    /// it.
    pub fn set_pin_hovered(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        if self.pin_hovered != id {
            self.pin_hovered = id;
            cx.notify();
        }
    }

    /// Adds what `selection` covers to the area of the retouch numbered `id`, with `Op::Add`, or
    /// takes it away, as one shape: a step of the edit's own, as `Undo Add to Blur`. Says whether
    /// it changed.
    pub fn reshape_retouch(
        &mut self,
        id: u64,
        op: Op,
        selection: &Area,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.state.reshape_retouch(id, op, selection) {
            return false;
        }
        self.edited(window, cx);
        true
    }

    /// Moves the layer numbered `id` a place up the list, with `up`, made after the one over it,
    /// or down: a step of the edit's own, `Undo Move Layer`.
    fn move_layer_by(&mut self, id: u64, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        let Some(at) = self.state.layers().iter().position(|layer| layer.id == id) else {
            return;
        };
        let to = if up { at + 1 } else { at.saturating_sub(1) };
        if self.state.move_layer(id, to) {
            self.edited(window, cx);
        }
    }

    /// Moves the layer numbered `id` to the place of the one numbered `onto`, as its row dropped
    /// on that one's does, the others making way: a step of the edit's own.
    fn move_layer_onto(&mut self, id: u64, onto: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        let Some(to) = self
            .state
            .layers()
            .iter()
            .position(|layer| layer.id == onto)
        else {
            return;
        };
        if self.state.move_layer(id, to) {
            self.edited(window, cx);
        }
    }

    /// Puts the retouches of the layer numbered `id` into the one under it: a step of the edit's
    /// own, `Undo Merge Down`.
    fn merge_down(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if self.state.merge_down(id) {
            self.edited(window, cx);
        }
    }

    /// Makes the area of `of`, a layer or a retouch, the selection, as Select Area does: the
    /// viewer opens a retouch tool for it.
    fn select_area(&mut self, of: AreaOf, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        cx.emit(PanelEvent::SelectArea(of));
    }

    /// Opens the Layers section, as a retouch tool opening or a layer made does.
    fn open_layers(&mut self, cx: &mut Context<Self>) {
        if !self.layout.layers {
            self.layout.layers = true;
            self.keep_layout(cx);
        }
    }

    /// Hides the layer numbered `id`, or shows it again: a step of the edit's own.
    fn toggle_hidden(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        let Some(hidden) = self.state.layer(id).map(|layer| layer.hidden) else {
            return;
        };
        if self.state.set_hidden(id, !hidden) {
            self.edited(window, cx);
        }
    }

    /// Asks for a name for the layer numbered `id`, which it then goes by: any, another layer's
    /// too. Its own, as `Layer 2`, lets it go by its number again.
    fn ask_layer_name(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layer) = self.state.layer(id) else {
            return;
        };
        let own = Layer::new(id).label();
        let request = Request {
            title: "Rename Layer",
            name: layer.label(),
            extension: None,
            others: Vec::new(),
            taken: Vec::new(),
            confirm: "Rename",
            rules: Rules::Layer,
        };
        let panel = cx.weak_entity();
        let photo_keys = self.photo_keys.clone();
        // Once the menu it's asked from has closed, with the keyboard at the photo, which the
        // dialog gives it back to as it closes: asked while the menu has it, the dialog would
        // give it back to the menu gone.
        window.defer(cx, move |window, cx| {
            window.focus(&photo_keys, cx);
            name_dialog::open_dialog(
                request,
                move |named, window, cx| {
                    let name = if named.name == own {
                        ""
                    } else {
                        named.name.as_str()
                    };
                    let _ = panel.update(cx, |panel, cx| {
                        if panel.state.rename_layer(id, name) {
                            panel.edited(window, cx);
                        }
                    });
                },
                window,
                cx,
            );
        });
    }

    /// Makes the layer numbered `id` again, just above it, active: a step of the edit's own.
    fn duplicate_layer(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if self.state.duplicate_layer(id).is_some() {
            self.picked = None;
            self.edited(window, cx);
        }
    }

    /// Makes the retouch numbered `id` again, just after it in its layer, a step of the edit's
    /// own, and picks the copy.
    fn duplicate_retouch(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if let Some(copy) = self.state.duplicate_retouch(id) {
            self.picked = Some(copy);
            self.edited(window, cx);
        }
    }

    /// Gives the retouch numbered `id` the effect `kind`, keeping its area: a step of the edit's
    /// own. A Remove fills as the retouch tool open says, or with LaMa.
    fn change_kind(&mut self, id: u64, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        let kind = match kind {
            Kind::Remove { seed, .. } => Kind::Remove {
                seed,
                engine: AppSettings::get(cx).fill_with.of(self.state.retouch_tool()),
            },
            kind => kind,
        };
        if self.state.change_kind(id, kind) {
            self.edited(window, cx);
        }
    }

    /// Deletes every layer, a step of the edit's own.
    fn reset_layers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_to_photo(window, cx);
        if self.state.reset_layers() {
            self.picked = None;
            self.hover(None, cx);
            self.edited(window, cx);
        }
    }

    /// Makes the pictures of the layers' areas that aren't made for them as they are, and lets
    /// go of those of areas, frames or photos gone.
    fn update_layer_thumbnails(&mut self, window: &mut Window) {
        let geometry = self.state.geometry();
        let layers = self.state.layers();
        let photo = self.photo_size;
        let shapes_of = |layer: &Layer| layer.area().map_or_else(Vec::new, |area| area.shapes);
        let (kept, gone): (Vec<LayerThumbnail>, Vec<LayerThumbnail>) =
            mem::take(&mut self.layer_thumbnails)
                .into_iter()
                .partition(|thumbnail| {
                    Some(thumbnail.photo) == photo
                        && thumbnail.geometry == geometry
                        && layers.iter().any(|layer| {
                            layer.id == thumbnail.id && shapes_of(layer) == thumbnail.shapes
                        })
                });
        for image in gone.into_iter().filter_map(|thumbnail| thumbnail.image) {
            let _ = window.drop_image(image);
        }
        self.layer_thumbnails = kept;
        let Some(photo) = photo else {
            return;
        };
        for layer in layers {
            if self.layer_thumbnails.iter().any(|made| made.id == layer.id) {
                continue;
            }
            let shapes = shapes_of(layer);
            let image = if shapes.is_empty() {
                None
            } else {
                layer_thumbnail(&shapes, photo, &geometry)
            };
            self.layer_thumbnails.push(LayerThumbnail {
                id: layer.id,
                image,
                shapes,
                geometry,
                photo,
            });
        }
    }

    /// The pointer went onto the row of `of`, a layer or a retouch, or off it, the other with
    /// `None`: the viewer tints its area while it's on it. Going from one to the next, the two
    /// come in either order.
    fn hover(&mut self, of: Option<AreaOf>, cx: &mut Context<Self>) {
        if self.hovered != of {
            self.hovered = of;
            cx.emit(PanelEvent::Hover(of));
        }
    }

    /// What the retouch slider `which` moves of the retouch picked: its number, and the setting.
    fn picked_control(&self, which: RetouchSlider) -> Option<(u64, RetouchControl)> {
        let id = self.picked_retouch()?;
        let retouch = self.state.retouch(id)?;
        let control = match (which, &retouch.kind) {
            (RetouchSlider::Setting, Kind::Blur { .. }) => RetouchControl::Amount,
            (RetouchSlider::Setting, Kind::Pixelate { .. }) => RetouchControl::Size,
            (RetouchSlider::PickedFeather, _) => RetouchControl::Feather,
            _ => return None,
        };
        Some((id, control))
    }

    /// Where the retouch slider `which` is, as the edit or the tools' Feather says.
    fn retouch_value(&self, which: RetouchSlider) -> f32 {
        match which {
            RetouchSlider::Feather => self.feather,
            RetouchSlider::Brush => self.brush,
            RetouchSlider::Tolerance => self.tolerance,
            _ => self
                .picked_control(which)
                .and_then(|(id, control)| self.state.retouch_value(id, control))
                .unwrap_or_default(),
        }
    }

    /// Puts each retouch slider where the edit, or the tools' Feather, says, and those of the local
    /// adjustment picked.
    fn sync_retouch_sliders(&self, window: &mut Window, cx: &mut App) {
        for (which, slider) in &self.retouch_sliders {
            let value = self.retouch_value(*which);
            slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
        for (control, slider) in &self.adjust_sliders {
            let value = self.adjust_value(*control);
            slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
    }

    /// A retouch slider moved, or was let go: the tools' Feather, or a setting of the retouch
    /// picked, which changes the edit at once and takes a step once let go.
    fn retouch_slid(&mut self, which: RetouchSlider, event: &SliderEvent, cx: &mut Context<Self>) {
        let (value, released) = match event {
            SliderEvent::Change(value) => (value.end(), false),
            SliderEvent::Release(value) => (value.end(), true),
        };
        match which {
            RetouchSlider::Feather => self.feather = value.clamp(0., 100.).round(),
            RetouchSlider::Brush => self.brush = value.clamp(1., 100.).round(),
            RetouchSlider::Tolerance => self.tolerance = value.clamp(0., 100.).round(),
            _ => {}
        }
        let tools = matches!(
            which,
            RetouchSlider::Feather | RetouchSlider::Brush | RetouchSlider::Tolerance
        );
        if tools {
            cx.emit(PanelEvent::Edited);
            cx.notify();
            return;
        }
        let Some((id, control)) = self.picked_control(which) else {
            return;
        };
        let changed = self.state.set_retouch(id, control, value);
        if released {
            self.state.commit();
        }
        if changed || released {
            cx.emit(PanelEvent::Edited);
            cx.notify();
        }
    }

    /// Turns, mirrors and crops the photo as `geometry` says, as a drag of the crop does.
    pub fn set_geometry(&mut self, geometry: Geometry, cx: &mut Context<Self>) {
        if self.state.set_geometry(geometry) {
            cx.emit(PanelEvent::Edited);
            cx.notify();
        }
    }

    /// Turns what the photo shows a quarter clockwise, with `clockwise`, or anticlockwise.
    pub fn rotate(&mut self, clockwise: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.rotate(clockwise) {
            self.edited(window, cx);
        }
    }

    /// Mirrors what the photo shows, left to right with `horizontally`, or top to bottom.
    pub fn flip(&mut self, horizontally: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.flip(horizontally) {
            self.edited(window, cx);
        }
    }

    /// Turns the photo upright and uncrops it, as Reset Crop does.
    pub fn reset_geometry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.reset_geometry() {
            self.edited(window, cx);
        }
    }

    /// Uncrops the photo, keeping how it's turned and mirrored, as Full Photo does. An aspect
    /// ratio kept that the whole photo isn't of gives way to Original, kept from now on, as a pick
    /// of it would be, so the crop tool keeps the whole photo as it opens or is dragged.
    pub fn uncrop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let geometry = self.state.geometry();
        if geometry.crop.is_whole() {
            return;
        }
        if let Some(size) = self.photo_size {
            let frame = geometry.turn.size(size);
            if !AppSettings::get(cx).crop_aspect.fits_whole(frame) {
                AppSettings::update(cx, |settings| settings.crop_aspect = Aspect::Original);
            }
        }
        if self.state.uncrop() {
            self.edited(window, cx);
        }
    }

    /// The crop in pixels of the frame it's chosen in, once the photo's size is known.
    fn crop_rect(&self) -> Option<crop::Framed> {
        let size = self.photo_size?;
        Some(crop::Framed::of(&self.state.geometry(), size))
    }

    /// Keeps the crop to `aspect` from now on, in this window and the next time, and gives it that
    /// shape at once, as large, around the same middle.
    pub fn pick_aspect(&mut self, aspect: Aspect, cx: &mut Context<Self>) {
        AppSettings::update(cx, |settings| settings.crop_aspect = aspect);
        cx.notify();
        if let Some(geometry) = self.shaped_to(aspect) {
            self.set_geometry(geometry, cx);
        }
    }

    /// Makes the crop taller than wide if it's wider, or the other way round, as Swap Crop
    /// Orientation does: as large, around the same middle, the aspect kept turned with it.
    pub fn swap_orientation(&mut self, cx: &mut Context<Self>) {
        let Some(framed) = self.crop_rect() else {
            return;
        };
        let aspect = AppSettings::get(cx).crop_aspect;
        let portrait = !framed.rect.is_portrait();
        let mut made = crop::swapped(&framed.rect, framed.frame_size());
        if let Some(ratio) = aspect.ratio(framed.frame, portrait) {
            made = crop::with_ratio(&made.rect, ratio, framed.frame_size());
        }
        let pixels = crop::snapped(&made, aspect.whole(framed.frame, portrait), framed.frame);
        let geometry = crop::cropped_to(&self.state.geometry(), pixels, framed.size);
        self.set_geometry(geometry, cx);
    }

    /// Names what the panel edits in its header.
    pub fn set_subject(&mut self, subject: Subject, cx: &mut Context<Self>) {
        if self.subject != subject {
            self.subject = subject;
            cx.notify();
        }
    }

    /// A job started or ended: saving and copying wait for it.
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if self.busy != busy {
            self.busy = busy;
            cx.notify();
        }
    }

    /// Takes how many of the photo's pixels have each level, as edited, for Curves.
    pub fn set_histogram(&mut self, histogram: Histogram, cx: &mut Context<Self>) {
        self.histogram = Some(histogram);
        cx.notify();
    }

    /// `adjustments`, the edit as it was, was saved for each of `photos`, as
    /// [`EditState::mark_saved`] says.
    pub fn mark_saved(
        &mut self,
        adjustments: &Adjustments,
        photos: &[PathBuf],
        cx: &mut Context<Self>,
    ) {
        self.state.mark_saved(adjustments, photos);
        cx.emit(PanelEvent::Edited);
    }

    /// Changes the edit as `change` does, which says whether it did, as the retouch tools will,
    /// and tells the viewer, for a test.
    #[cfg(test)]
    pub fn change(
        &mut self,
        change: impl FnOnce(&mut EditState) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change(&mut self.state) {
            self.edited(window, cx);
        }
    }

    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.undo() {
            self.edited(window, cx);
        }
    }

    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.redo() {
            self.edited(window, cx);
        }
    }

    /// Back to the photo as it is, as a step of the edit's history.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.reset();
        self.edited(window, cx);
    }

    /// Puts the settings of `section` back where they start, as a step of the edit's history.
    fn reset_section(
        &mut self,
        section: PanelSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.reset_section(section) {
            self.edited(window, cx);
        }
    }

    /// Shows the original in place of the edit, or the edit again.
    pub fn toggle_original(&mut self, cx: &mut Context<Self>) {
        self.state.toggle_original();
        cx.emit(PanelEvent::Edited);
        cx.notify();
    }

    /// Takes what a tile of the looks strip gives: no look, the last edit left, whole, or a look,
    /// at 100% with the sliders kept.
    pub fn choose(&mut self, tile: &Tile, window: &mut Window, cx: &mut Context<Self>) {
        match tile {
            Tile::NoLook => self.state.pick_look(None),
            Tile::Look(look) => self.state.pick_look(Some(look.clone())),
            Tile::Previous => match &self.previous {
                Some(previous) => self.state.apply(previous),
                None => return,
            },
        }
        self.edited(window, cx);
    }

    /// Shows the photo with what `tile` would give the edit, while the pointer is on it in the
    /// looks strip, or the edit again with `None`. The edit stays as it is.
    pub fn preview(&mut self, tile: Option<&Tile>, cx: &mut Context<Self>) {
        let now = self.state.adjustments();
        let preview = match tile {
            None => None,
            Some(Tile::NoLook) => Some(now.with_look(None)),
            Some(Tile::Look(look)) => Some(now.with_look(Some(look.clone()))),
            // Its colors, the photo staying as it lies, retouched as it is.
            Some(Tile::Previous) => self
                .previous
                .as_ref()
                .map(|previous| now.with_colors_of(previous)),
        };
        if self.state.preview(preview) {
            cx.emit(PanelEvent::Edited);
        }
    }

    /// Asks for a name, then saves the edit as one of My looks, as a look of its own: what it
    /// does at 100% is what the edit does. The looks strip shows My looks then.
    pub fn save_as_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A look is of colors alone: a crop or a turn stays with the photo.
        if !self.state.changes_colors() {
            return;
        }
        let grades = self.state.edit().as_look();
        let taken = my_looks::names_taken(my_looks::mine(cx), None);
        let request = Request {
            title: "Save as Look",
            name: my_looks::offered_name(&taken),
            extension: None,
            others: Vec::new(),
            taken,
            confirm: "Save",
            rules: Rules::Look,
        };
        let panel = cx.weak_entity();
        name_dialog::open_dialog(
            request,
            move |named, window, cx| {
                let name = named.name.clone();
                match my_looks::save(named.name, grades.clone(), cx) {
                    Ok(_) => {
                        let _ = panel.update(cx, |_, cx| cx.emit(PanelEvent::LookSaved));
                    }
                    Err(error) => my_looks::tell_unsaved(&name, &error, window, cx),
                }
            },
            window,
            cx,
        );
    }

    /// The edit changed other than by a slider: the sliders and the color pickers show it, and
    /// the viewer follows.
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_sliders(window, cx);
        self.sync_pickers(None, window, cx);
        self.sync_retouch_sliders(window, cx);
        cx.emit(PanelEvent::Edited);
        cx.notify();
    }

    /// Puts every slider where the edit says.
    fn sync_sliders(&self, window: &mut Window, cx: &mut App) {
        for (control, slider) in &self.sliders {
            let value = self.state.value(*control);
            slider.update(cx, |slider, cx| {
                if slider.value().end() != value {
                    slider.set_value(value, window, cx);
                }
            });
        }
    }

    /// Puts every color picker but the one at `except` at the color the edit says.
    fn sync_pickers(&self, except: Option<usize>, window: &mut Window, cx: &mut App) {
        let colors = self.state.adjustments().gradient_colors();
        for (at, picker) in self.pickers.iter().enumerate() {
            let Some(&color) = colors.get(at).filter(|_| Some(at) != except) else {
                continue;
            };
            picker.update(cx, |picker, cx| {
                if picker.value().map(rgb_of) != Some(color) {
                    picker.set_value(hsla_of(color), window, cx);
                }
            });
        }
    }

    fn slider(&self, control: Control) -> Option<&Entity<SliderState>> {
        self.sliders
            .iter()
            .find(|(each, _)| *each == control)
            .map(|(_, slider)| slider)
    }

    /// Puts the slider of `control` where the edit says.
    fn sync_slider(&self, control: Control, window: &mut Window, cx: &mut App) {
        let value = self.state.value(control);
        if let Some(slider) = self.slider(control) {
            slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
    }

    /// A slider moved, or was let go.
    fn slid(
        &mut self,
        control: Control,
        event: &SliderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The press that put it back by a double-click moved it again, as on its track: back it
        // goes.
        if self.resetting == Some(control) {
            if matches!(event, SliderEvent::Release(_)) {
                self.resetting = None;
            }
            self.sync_slider(control, window, cx);
            return;
        }
        match event {
            SliderEvent::Change(value) => {
                if self.state.set(control, value.end()) {
                    // Amount raised from 0 gives the gradient map its first colors.
                    self.sync_pickers(None, window, cx);
                    cx.emit(PanelEvent::Edited);
                    cx.notify();
                }
            }
            SliderEvent::Release(value) => {
                self.state.set(control, value.end());
                self.state.commit();
                cx.emit(PanelEvent::Edited);
                cx.notify();
            }
        }
    }

    /// A press on a slider or its name: a double-click puts it back where it changes nothing,
    /// before the slider itself hears of the press. A hue has no such place, and stays.
    fn pressed(
        &mut self,
        control: Control,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        if event.click_count != 2 || !self.can_move(control) || control.is_hue() {
            self.resetting = None;
            return;
        }
        self.resetting = Some(control);
        let changed = self.state.set(control, control.default_value());
        self.state.commit();
        self.sync_slider(control, window, cx);
        if changed {
            cx.emit(PanelEvent::Edited);
        }
        cx.notify();
    }

    /// Whether the slider of `control` can be moved: Amount only with a look.
    fn can_move(&self, control: Control) -> bool {
        control != Control::Amount || self.state.look().is_some()
    }

    /// A color was picked for the gradient map's color at `at`: the edit changes at once, and
    /// takes a step once the picker, `open` or not, closes.
    fn picked(
        &mut self,
        at: usize,
        color: Hsla,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.set_gradient_color(at, rgb_of(color)) {
            return;
        }
        if open {
            self.picking = Some(at);
        } else {
            self.picking = None;
            self.state.commit();
        }
        // Its own picker has the color already, as the one dragging it does.
        self.sync_sliders(window, cx);
        self.sync_pickers(Some(at), window, cx);
        cx.emit(PanelEvent::Edited);
        cx.notify();
    }

    /// Keeps the layout for the session.
    fn keep_layout(&self, cx: &mut Context<Self>) {
        cx.set_global(PanelLayout(self.layout));
        cx.notify();
    }

    /// The sections were opened or closed by their headers, `open` being those open now: with
    /// Alt held, the section clicked is the only one open.
    fn toggled(&mut self, open: &[usize], window: &Window, cx: &mut Context<Self>) {
        let before = self.layout.open;
        let mut now = [false; PanelSection::ALL.len()];
        for &at in open {
            if let Some(section) = now.get_mut(at) {
                *section = true;
            }
        }
        if window.modifiers().alt
            && let Some(clicked) = (0..now.len()).find(|&at| before[at] != now[at])
        {
            now = [false; PanelSection::ALL.len()];
            now[clicked] = true;
        }
        if now != before {
            self.layout.open = now;
            self.keep_layout(cx);
        }
    }

    /// Opens the section at `at` alone, as its header's right-click menu does.
    fn open_alone(&mut self, at: usize, cx: &mut Context<Self>) {
        self.layout.open = std::array::from_fn(|each| each == at);
        self.keep_layout(cx);
    }

    /// Opens every section, or closes them all.
    fn open_all(&mut self, open: bool, cx: &mut Context<Self>) {
        self.layout.open = [open; PanelSection::ALL.len()];
        self.keep_layout(cx);
    }

    /// A drag of the panel's edge began.
    fn start_resize(&mut self, cx: &mut Context<Self>) {
        self.resizing = true;
        cx.notify();
    }

    /// The pointer moved while the panel's edge is dragged: the panel is `width` wide, from the
    /// edge to the window's right, within what it may be.
    fn resize_to(
        &mut self,
        width: Pixels,
        pressed: Option<MouseButton>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // Let go of outside the window, the button can come up without an event to say so.
        if pressed != Some(MouseButton::Left) {
            self.end_resize(cx);
            return;
        }
        let width = drawn_width(width.as_f32(), window.viewport_size().width.as_f32());
        if width != self.width {
            self.width = width;
            cx.notify();
        }
    }

    /// The panel's edge was let go: its width is kept in the settings.
    fn end_resize(&mut self, cx: &mut Context<Self>) {
        if !self.resizing {
            return;
        }
        self.resizing = false;
        self.keep_width(cx);
        cx.notify();
    }

    /// Gives the panel its default width, as a double-click on its edge does.
    fn reset_width(&mut self, cx: &mut Context<Self>) {
        self.width = DEFAULT_EDIT_PANEL_WIDTH as f32;
        self.keep_width(cx);
        cx.notify();
    }

    /// Keeps the panel's width in the settings, for the next time edit mode opens.
    fn keep_width(&self, cx: &mut Context<Self>) {
        let width = self.width.round() as u32;
        AppSettings::update(cx, |settings| settings.edit_panel_width = width);
    }

    /// How wide the panel was last drawn, for a test.
    #[cfg(test)]
    pub fn drawn_width(&self) -> f32 {
        self.drawn
    }

    /// Whether a slider is on one line with its name and value at the width drawn.
    fn rows(&self) -> bool {
        self.drawn >= ROWS_FROM
    }

    /// The room between sliders one under another: a little where each is on one line, or else
    /// `stacked`, as their names above them take room of their own.
    fn between(&self, stacked: Pixels) -> Pixels {
        if self.rows() { px(4.) } else { stacked }
    }

    /// The curve editor's side at the width drawn.
    fn curve_side(&self) -> f32 {
        (self.drawn - CONTENT_INSET).clamp(MIN_CURVE_SIDE, MAX_CURVE_SIDE)
    }

    /// A press in the curve editor, which is at `bounds` in the window: a double-click on a
    /// point takes it away; a press on one drags it, and anywhere else adds one there to drag.
    fn curve_pressed(
        &mut self,
        channel: Channel,
        bounds: Bounds<Pixels>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = levels_at(bounds, event.position);
        let reach = POINT_REACH / bounds.size.width.as_f32().max(1.) * 255.;
        let points = curves::editable(self.state.adjustments().curve(channel));
        if event.click_count >= 2 {
            self.curve_drag = None;
            if let Some(index) = curves::point_at(&points, at, reach)
                && !curves::is_end(&points, index)
            {
                self.state
                    .set_curve(channel, curves::removed(&points, index));
                self.state.commit();
                self.edited(window, cx);
            }
            return;
        }
        let (points, index) = match curves::point_at(&points, at, reach) {
            Some(index) => (points, index),
            None => match curves::added(&points, at) {
                Some(added) => added,
                None => return,
            },
        };
        self.state.set_curve(channel, points.clone());
        self.curve_drag = Some(CurveDrag {
            channel,
            bounds,
            from: points.clone(),
            index,
            now: points,
        });
        cx.emit(PanelEvent::Edited);
        cx.notify();
    }

    /// The pointer moved while a curve's point is dragged: the point follows it, or goes while
    /// it's dragged off the editor.
    fn curve_dragged(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.curve_drag.is_none() {
            return;
        }
        // Let go of outside the window, the button can come up without an event to say so.
        if event.pressed_button != Some(MouseButton::Left) {
            self.curve_released(window, cx);
            return;
        }
        let Some(drag) = &mut self.curve_drag else {
            return;
        };
        let outside = drag.bounds.dilate(px(DRAGGED_OFF));
        let off = !curves::is_end(&drag.from, drag.index) && !outside.contains(&event.position);
        drag.now = if off {
            curves::removed(&drag.from, drag.index)
        } else {
            curves::moved(
                &drag.from,
                drag.index,
                levels_at(drag.bounds, event.position),
            )
        };
        if self.state.set_curve(drag.channel, drag.now.clone()) {
            cx.emit(PanelEvent::Edited);
        }
        cx.notify();
    }

    /// The button was let go: the curve dragged is a step of the history.
    fn curve_released(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.curve_drag.take().is_some() {
            self.state.commit();
            cx.emit(PanelEvent::Edited);
            cx.notify();
        }
    }

    /// The color picker of the gradient map's color at `at`, for a test to pick with.
    #[cfg(test)]
    pub fn gradient_picker(&self, at: usize) -> Entity<ColorPickerState> {
        self.pickers[at].clone()
    }

    /// Whether the panel has the photo's histogram, for a test.
    #[cfg(test)]
    pub fn has_histogram(&self) -> bool {
        self.histogram.is_some()
    }

    fn render_header(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let title = self.subject.title.clone();
        let whole_shot = self.subject.whole_shot.map(|on| {
            Button::new("edit-whole-shot")
                .icon(Lucide::Columns2)
                .ghost()
                .small()
                .tooltip(commands::tooltip("Edit Whole Shot"))
                .selected(on)
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::WholeShot)))
        });
        h_flex()
            .flex_none()
            .justify_between()
            .gap_1()
            .px_3()
            .py_1p5()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .text_sm()
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Edit"),
                    )
                    .child(
                        div()
                            .id("edit-subject")
                            .test_support()
                            .aria_label(title.clone())
                            .min_w_0()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(title),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .children(whole_shot)
                    // Both wait while the crop is chosen, which needs the photo as edited.
                    .child(
                        Button::new("edit-original")
                            .icon(Lucide::Eye)
                            .ghost()
                            .small()
                            .tooltip(commands::tooltip("Show Original"))
                            .selected(self.state.shows_original())
                            .disabled(self.state.is_cropping())
                            .on_click(cx.listener(|panel, _: &ClickEvent, _, cx| {
                                panel.toggle_original(cx);
                            })),
                    )
                    .child(
                        Button::new("edit-reset")
                            .icon(Lucide::RotateCcw)
                            .ghost()
                            .small()
                            .tooltip(commands::tooltip("Reset Edit"))
                            .disabled(
                                *self.state.adjustments() == Adjustments::default()
                                    || self.state.is_cropping(),
                            )
                            .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                                panel.reset(window, cx);
                            })),
                    ),
            )
    }

    /// The crop's settings, while the crop tool is open: its aspect ratio, its orientation, the
    /// photo's turns and mirrors, its size, Full photo and Reset, and Cancel and Done.
    fn render_crop(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let aspect = AppSettings::get(cx).crop_aspect;
        let geometry = self.state.geometry();
        let portrait = self
            .crop_rect()
            .is_some_and(|framed| framed.rect.is_portrait());
        let size = self.photo_size.map(|size| {
            let (width, height) = geometry.frame(size);
            SharedString::from(format!("{width} × {height} px"))
        });
        let aspects =
            h_flex()
                .flex_wrap()
                .gap_1()
                .children(Aspect::ALL.into_iter().enumerate().map(|(at, each)| {
                    Button::new(("crop-aspect", at))
                        .label(each.label(portrait))
                        .outline()
                        .xsmall()
                        .selected(each == aspect)
                        .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                            panel.pick_aspect(each, cx);
                        }))
                }));
        let orientation = |id: &'static str, icon: Lucide, tooltip: &'static str, on: bool| {
            Button::new(id)
                .icon(icon)
                .ghost()
                .small()
                .tooltip(tooltip)
                .selected(on)
                .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                    if !on {
                        panel.swap_orientation(cx);
                    }
                }))
        };
        let turn = |id: &'static str, icon: Lucide, command: &'static str| {
            Button::new(id)
                .icon(icon)
                .ghost()
                .small()
                .tooltip(commands::tooltip(command))
        };
        let turns = h_flex()
            .gap_0p5()
            .child(
                turn("crop-rotate-left", Lucide::RotateCcwSquare, "Rotate Left").on_click(
                    cx.listener(|panel, _: &ClickEvent, window, cx| {
                        panel.rotate(false, window, cx)
                    }),
                ),
            )
            .child(
                turn("crop-rotate-right", Lucide::RotateCwSquare, "Rotate Right").on_click(
                    cx.listener(|panel, _: &ClickEvent, window, cx| panel.rotate(true, window, cx)),
                ),
            )
            .child(
                turn(
                    "crop-flip-horizontal",
                    Lucide::FlipHorizontal2,
                    "Flip Horizontal",
                )
                .on_click(
                    cx.listener(|panel, _: &ClickEvent, window, cx| panel.flip(true, window, cx)),
                ),
            )
            .child(
                turn("crop-flip-vertical", Lucide::FlipVertical2, "Flip Vertical").on_click(
                    cx.listener(|panel, _: &ClickEvent, window, cx| panel.flip(false, window, cx)),
                ),
            );
        let size = size.unwrap_or_default();
        v_flex()
            .id("edit-crop")
            .test_support()
            .flex_none()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Crop"),
            )
            .child(aspects)
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_0p5()
                                    .child(orientation(
                                        "crop-landscape",
                                        Lucide::RectangleHorizontal,
                                        "Wider than tall (X)",
                                        !portrait,
                                    ))
                                    .child(orientation(
                                        "crop-portrait",
                                        Lucide::RectangleVertical,
                                        "Taller than wide (X)",
                                        portrait,
                                    )),
                            )
                            .child(turns),
                    )
                    .child(
                        div()
                            .id("crop-size")
                            .test_support()
                            .aria_label(size.clone())
                            .text_xs()
                            .whitespace_nowrap()
                            .text_color(theme.muted_foreground)
                            .child(size),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_between()
                    .gap_2()
                    // Back to the whole photo, turned as it is, or upright and unmirrored too.
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("crop-full")
                                    .icon(Lucide::Maximize)
                                    .label("Full photo")
                                    .outline()
                                    .small()
                                    .tooltip("The whole photo, turned as it is")
                                    .disabled(geometry.crop.is_whole())
                                    .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                                        panel.uncrop(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("crop-reset")
                                    .icon(Lucide::RotateCcw)
                                    .label("Reset")
                                    .outline()
                                    .small()
                                    .tooltip("The whole photo, upright and unmirrored")
                                    .disabled(geometry.is_identity())
                                    .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                                        panel.reset_geometry(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("crop-cancel")
                                    .label("Cancel")
                                    .ghost()
                                    .small()
                                    .tooltip(commands::tooltip("Cancel Crop"))
                                    .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                                        panel.cancel_crop(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("crop-done")
                                    .label("Done")
                                    .primary()
                                    .small()
                                    .tooltip(commands::tooltip("Apply Crop"))
                                    .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                                        panel.apply_crop(window, cx);
                                    })),
                            ),
                    ),
            )
    }

    /// The retouch tool's settings, while one is open, at the top of what scrolls: its name and
    /// what it does, for the Lasso and the Wand what they do to the selection with no key held,
    /// the brush's Size or the Wand's Tolerance and Contiguous, what its Remove fills with, as the
    /// settings keep it, and the Feather of the next retouch it makes.
    fn render_retouch(&self, tool: Tool, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let hint = match tool {
            Tool::Brush => "Paint over what to retouch. Alt takes away.",
            Tool::Heal => "Click a spot, or paint over what to take out.",
            Tool::Wand => "Click a color to select it. Shift adds to it, Alt takes away.",
            _ => "Draw round what to retouch. Shift adds to it, Alt takes away.",
        };
        let wand = (tool == Tool::Wand).then(|| {
            v_flex()
                .gap_1()
                .child(self.render_retouch_slider(RetouchSlider::Tolerance, cx))
                .child(
                    Checkbox::new("wand-contiguous")
                        .label("Contiguous")
                        .checked(self.contiguous)
                        .tooltip("Only colors reached from the one clicked")
                        .on_click(cx.listener(|panel, checked: &bool, _, cx| {
                            panel.contiguous = *checked;
                            cx.notify();
                        })),
                )
        });
        v_flex()
            .id("edit-retouch")
            .test_support()
            .flex_none()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tool.name()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(hint),
            )
            .when(matches!(tool, Tool::Lasso | Tool::Wand), |block| {
                block.child(self.render_selecting(tool, cx))
            })
            .when(tool.brushes(), |block| {
                block.child(self.render_retouch_slider(RetouchSlider::Brush, cx))
            })
            .children(wand)
            .child(self.render_tool_fill(tool, cx))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("For the next retouch"),
            )
            .child(self.render_retouch_slider(RetouchSlider::Feather, cx))
    }

    /// What `tool`, the Lasso or the Wand, does to the selection with no key held, as the settings
    /// keep it: a button for each way, the one it does pressed.
    fn render_selecting(&self, tool: Tool, cx: &Context<Self>) -> impl IntoElement {
        let mode = AppSettings::get(cx).selecting.of(tool);
        let button = |id: &'static str, icon: Lucide, tooltip: &'static str, making: Making| {
            Button::new(id)
                .icon(icon)
                .ghost()
                .small()
                .tooltip(tooltip)
                .selected(mode == making)
                .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                    panel.pick_selecting(tool, making, window, cx);
                }))
        };
        let says = match mode {
            Making::New => "Selection: New",
            Making::Add => "Selection: Add",
            Making::Subtract => "Selection: Subtract",
        };
        h_flex()
            .id("retouch-selecting")
            .test_support()
            .aria_label(says)
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Selection"),
            )
            .child(
                h_flex()
                    .gap_0p5()
                    .child(button(
                        "select-new",
                        Lucide::SquareDashed,
                        "New selection (Shift and Alt)",
                        Making::New,
                    ))
                    .child(button(
                        "select-add",
                        Lucide::SquaresUnite,
                        "Add to the selection (Shift)",
                        Making::Add,
                    ))
                    .child(button(
                        "select-subtract",
                        Lucide::SquaresSubtract,
                        "Take away from the selection (Alt)",
                        Making::Subtract,
                    )),
            )
    }

    /// Makes `tool` do `making` to the selection with no key held from now on, as the settings
    /// keep it.
    fn pick_selecting(
        &mut self,
        tool: Tool,
        making: Making,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        AppSettings::update(cx, |settings| settings.selecting.set(tool, making));
        self.keys_to_photo(window, cx);
        cx.notify();
    }

    /// What `tool`'s Remove fills with, as the settings keep it, which its menu changes.
    fn render_tool_fill(&self, tool: Tool, cx: &Context<Self>) -> impl IntoElement {
        let engine = AppSettings::get(cx).fill_with.of(Some(tool));
        let panel = cx.weak_entity();
        let pick: Pick = Rc::new(move |engine, window, cx| {
            let _ = panel.update(cx, |panel, cx| {
                panel.pick_tool_fill(tool, engine, window, cx);
            });
        });
        let tooltip = if tool == Tool::Heal {
            "What a spot healed is filled with"
        } else {
            "What Remove fills the selection with"
        };
        fill_row(
            "retouch-fill",
            "retouch-fill-with",
            engine,
            tooltip,
            pick,
            cx,
        )
    }

    /// The Layers section, while the edit has layers or a retouch tool is open: its header, which
    /// opens and closes it, says how many layers there are, makes a new one and resets them; and
    /// under it, each layer, the top one first, the active one's retouches listed under its row,
    /// the newest first, the one picked with its settings under its row.
    fn render_layers(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let layers = self.state.layers();
        if layers.is_empty() && self.state.retouch_tool().is_none() {
            return None;
        }
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let open = self.layout.layers;
        let hidden = layers.iter().filter(|layer| layer.hidden).count();
        let summary = SharedString::from(layers_summary(layers.len(), hidden));
        let new = Button::new("edit-layers-new")
            .icon(Lucide::LayersPlus)
            .ghost()
            .xsmall()
            .tooltip("New Layer")
            .disabled(self.state.is_cropping())
            .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                // The click is the button's, not the header's: the section stays as it is.
                cx.stop_propagation();
                panel.new_layer(window, cx);
            }));
        let reset = (!layers.is_empty()).then(|| {
            Button::new("edit-layers-reset")
                .icon(Lucide::RotateCcw)
                .ghost()
                .xsmall()
                .tooltip("Reset Layers")
                .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    panel.reset_layers(window, cx);
                }))
        });
        let title = v_flex()
            .flex_1()
            .min_w_0()
            .child("Layers")
            .when(!open, |title| {
                title.child(
                    div()
                        .id("edit-layers-summary")
                        .test_support()
                        .aria_label(summary.clone())
                        .text_xs()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(muted)
                        .child(summary.clone()),
                )
            });
        let header = h_flex()
            .id("edit-layers-header")
            .test_support()
            .aria_label(SharedString::from(format!("Layers, {summary}")))
            .justify_between()
            .gap_3()
            .py_2()
            .px_3()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .on_click(cx.listener(|panel, _: &ClickEvent, _, cx| {
                panel.layout.layers = !panel.layout.layers;
                panel.keep_layout(cx);
            }))
            .child(title)
            .child(new)
            .children(reset)
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .xsmall()
                .flex_none()
                .text_color(muted),
            );
        let active = self.state.active_layer();
        let picked = self.picked_retouch();
        let count = layers.len();
        let rows = layers.iter().enumerate().rev().flat_map(|(at, layer)| {
            let place = Place {
                at,
                count,
                can_merge: self.state.can_merge_down(layer.id),
                empty: layer.retouches.is_empty(),
            };
            let is_active = active == Some(layer.id);
            let row = self.render_layer_row(layer, place, is_active, cx);
            let retouches: Vec<AnyElement> = if is_active {
                (layer.retouches.iter().enumerate().rev())
                    .flat_map(|(place, retouch)| {
                        let number = place + 1;
                        let is_picked = picked == Some(retouch.id);
                        let row = self.render_retouch_row(retouch, number, is_picked, layer, cx);
                        let card = is_picked.then(|| self.render_retouch_card(retouch, number, cx));
                        std::iter::once(row).chain(card)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            std::iter::once(row).chain(retouches)
        });
        let note = |text: &'static str| div().px_1().text_xs().text_color(muted).child(text);
        let list = v_flex()
            .id("edit-layers-list")
            .px_2()
            .pb_2()
            .gap_0p5()
            .when(layers.is_empty(), |list| {
                list.child(note(
                    "Retouches go into the active layer, marked here; the first makes Layer 1.",
                ))
            })
            .children(rows)
            .when(layers.len() > 1, |list| {
                list.child(note(
                    "The top layer is made last, over those under it. Drag one to move it.",
                ))
            });
        Some(
            v_flex()
                .id("edit-layers")
                .test_support()
                .flex_none()
                .border_b_1()
                .border_color(theme.border)
                .child(header)
                .when(open, |section| section.child(list))
                .into_any_element(),
        )
    }

    /// A layer's row: a grip, its eye, a picture of its area, its name, muted while it's hidden,
    /// and what it holds, and its menu, which a right-click opens too. Marked while it's active,
    /// which a click makes it, its retouches listed under it; the photo tints its area while the
    /// pointer is on it. Dragged onto another layer's row, it takes that one's place, the others
    /// making way.
    fn render_layer_row(
        &self,
        layer: &Layer,
        place: Place,
        active: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let id = layer.id;
        let label = SharedString::from(layer.label());
        let contents = SharedString::from(layer.contents());
        let mut aria = format!("{label} · {contents}");
        if layer.hidden {
            aria.push_str(" (hidden)");
        }
        let eye = Button::new(("layer-eye", id))
            .icon(if layer.hidden {
                Lucide::EyeOff
            } else {
                Lucide::Eye
            })
            .ghost()
            .xsmall()
            .tooltip(if layer.hidden {
                "Show Layer"
            } else {
                "Hide Layer"
            })
            .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                // The row's click would make it active.
                cx.stop_propagation();
                panel.toggle_hidden(id, window, cx);
            }));
        let panel = cx.weak_entity();
        let more = Button::new(("layer-more", id))
            .icon(Lucide::Ellipsis)
            .ghost()
            .xsmall()
            .tooltip("More")
            .dropdown_menu({
                let panel = panel.clone();
                move |menu, _, _| layer_menu(menu, &panel, id, place)
            });
        let dragged = DraggedLayer {
            id,
            at: place.at,
            label: label.clone(),
        };
        let at = place.at;
        h_flex()
            .id(("layer-row", id))
            .test_support()
            .aria_label(SharedString::from(aria))
            .gap_1()
            .px_1()
            .py_0p5()
            .rounded(theme.radius)
            .cursor_pointer()
            .text_sm()
            .when(active, |row| row.bg(theme.list_active))
            .when(!active, |row| row.hover(|row| row.bg(theme.list_hover)))
            .on_hover(cx.listener(move |panel, hovered: &bool, _, cx| {
                if *hovered {
                    panel.hover(Some(AreaOf::Layer(id)), cx);
                } else if panel.hovered == Some(AreaOf::Layer(id)) {
                    panel.hover(None, cx);
                }
            }))
            .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                panel.activate(id, window, cx);
            }))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            // Where it would go: under this row, dragged down onto it, or over it, dragged up.
            .drag_over::<DraggedLayer>(move |style, dragged, _, cx| {
                let accent = cx.theme().primary;
                if dragged.at > at {
                    style.border_b_2().pb_0().border_color(accent)
                } else if dragged.at < at {
                    style.border_t_2().pt_0().border_color(accent)
                } else {
                    style
                }
            })
            .on_drop(
                cx.listener(move |panel, dragged: &DraggedLayer, window, cx| {
                    panel.move_layer_onto(dragged.id, id, window, cx);
                }),
            )
            .context_menu(move |menu, _, _| layer_menu(menu, &panel, id, place))
            .child(
                Icon::new(Lucide::GripVertical)
                    .xsmall()
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(eye)
            .child(self.render_layer_thumbnail(id))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .when(layer.hidden, |name| name.text_color(theme.muted_foreground))
                            .child(label),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(contents),
                    ),
            )
            .child(
                // The menu's button opens it, and makes the layer active no more than it is.
                div()
                    .id(("layer-more-button", id))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(more),
            )
            .into_any_element()
    }

    /// A retouch's row, under its layer's, `layer`, while that's active: its number in the layer,
    /// `number`, from 1, the first made, as its pin says, in the accent while it's picked, and
    /// what it does, muted while the layer is hidden. A click picks it, or lets it go, and the
    /// photo tints its area while the pointer is on it; the row is marked while the pointer is on
    /// its pin.
    fn render_retouch_row(
        &self,
        retouch: &Retouch,
        number: usize,
        picked: bool,
        layer: &Layer,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let id = retouch.id;
        let label = SharedString::from(retouch_label(retouch));
        let badge = div()
            .id(("retouch-number", id))
            .test_support()
            .aria_label(SharedString::from(number.to_string()))
            .flex_none()
            .size(px(18.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .text_xs()
            .map(|badge| {
                if picked {
                    badge
                        .border_color(theme.primary)
                        .bg(theme.primary)
                        .text_color(theme.primary_foreground)
                } else {
                    badge
                        .border_color(theme.muted_foreground)
                        .text_color(theme.muted_foreground)
                }
            })
            .child(number.to_string());
        h_flex()
            .id(("retouch-row", id))
            .test_support()
            .aria_label(label.clone())
            .gap_2()
            .ml_6()
            .px_1()
            .py_0p5()
            .rounded(theme.radius)
            .cursor_pointer()
            .text_sm()
            .when(picked, |row| row.bg(theme.list_active))
            .when(!picked && self.pin_hovered == Some(id), |row| {
                row.bg(theme.list_hover)
            })
            .when(!picked, |row| row.hover(|row| row.bg(theme.list_hover)))
            .on_hover(cx.listener(move |panel, hovered: &bool, _, cx| {
                if *hovered {
                    panel.hover(Some(AreaOf::Retouch(id)), cx);
                } else if panel.hovered == Some(AreaOf::Retouch(id)) {
                    panel.hover(None, cx);
                }
            }))
            .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                panel.pick(id, window, cx);
            }))
            .child(badge)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(layer.hidden, |name| name.text_color(theme.muted_foreground))
                    .child(label),
            )
            .into_any_element()
    }

    /// The picture of the area of the layer numbered `id`, in a dark box of the thumbnail's size:
    /// empty until it's made, or where the area covers none of the frame.
    fn render_layer_thumbnail(&self, id: u64) -> AnyElement {
        let image = self
            .layer_thumbnails
            .iter()
            .find(|thumbnail| thumbnail.id == id)
            .and_then(|thumbnail| thumbnail.image.clone());
        div()
            .flex_none()
            .w(px(THUMBNAIL_BOX.0))
            .h(px(THUMBNAIL_BOX.1))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .overflow_hidden()
            .bg(hsla(0., 0., 0.08, 1.))
            .children(image.map(|image| {
                let (width, height) = (image.size(0).width.0, image.size(0).height.0);
                img(image)
                    .w(px(width as f32 / 2.))
                    .h(px(height as f32 / 2.))
                    .object_fit(ObjectFit::Fill)
            }))
            .into_any_element()
    }

    /// The settings of the retouch picked, under its row: its number in its layer, `number`, and
    /// its effect, which Change to gives another, the effect's own settings, its Feather, and
    /// Select Area, Duplicate and Delete.
    fn render_retouch_card(
        &self,
        retouch: &Retouch,
        number: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let id = retouch.id;
        let panel = cx.weak_entity();
        let kind = retouch.kind.clone();
        let heading = SharedString::from(format!("{number} · {}", effect_name(&retouch.kind)));
        let change = Button::new(("card-change", id))
            .label("Change to ▾")
            .outline()
            .xsmall()
            .tooltip("Give it another effect, keeping its area")
            .dropdown_menu(move |menu, _, _| effects_menu(menu, &panel, id, &kind));
        let setting = match retouch.kind {
            Kind::Blur { .. } => self.render_retouch_slider(RetouchSlider::Setting, cx),
            Kind::Pixelate { .. } => self.render_retouch_slider(RetouchSlider::Setting, cx),
            // Light & Color of its own, as the panel's sections have them.
            Kind::Adjust(_) => v_flex()
                .id("adjust-settings")
                .test_support()
                .gap_1()
                .children(
                    Control::LIGHT
                        .into_iter()
                        .chain(Control::COLOR)
                        .map(|control| self.render_adjust_slider(control, cx)),
                )
                .into_any_element(),
            Kind::Remove { engine, .. } => {
                let panel = cx.weak_entity();
                let pick: Pick = Rc::new(move |engine, window, cx| {
                    let _ = panel.update(cx, |panel, cx| {
                        panel.set_fill_engine(id, engine, window, cx);
                    });
                });
                let tooltip = "What it's filled with: another fills it again";
                // Fill again goes under it where the card has no room beside it, as for LaMa
                // not installed in a narrow panel.
                h_flex()
                    .flex_wrap()
                    .justify_between()
                    .gap_1()
                    .child(fill_row(
                        ("card-fill", id),
                        ("card-fill-with", id),
                        engine,
                        tooltip,
                        pick,
                        cx,
                    ))
                    .child(
                        Button::new("retouch-refill")
                            .label("Fill again")
                            .outline()
                            .xsmall()
                            .tooltip("Fill it from around it another way")
                            .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                                panel.refill(id, window, cx);
                            })),
                    )
                    .into_any_element()
            }
        };
        let select = Button::new(("card-select", id))
            .label("Select Area")
            .outline()
            .xsmall()
            .tooltip("Make its area the selection")
            .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                panel.select_area(AreaOf::Retouch(id), window, cx);
            }));
        let duplicate = Button::new(("card-duplicate", id))
            .label("Duplicate")
            .outline()
            .xsmall()
            .tooltip("Make it again, just after it")
            .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                panel.duplicate_retouch(id, window, cx);
            }));
        let delete = Button::new(("card-delete", id))
            .icon(Lucide::Trash)
            .label("Delete")
            .ghost()
            .xsmall()
            .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                panel.remove_retouch(id, window, cx);
            }));
        v_flex()
            .id("retouch-card")
            .test_support()
            .aria_label(heading.clone())
            .gap_1()
            .ml_10()
            .mb_1()
            .p_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(heading),
                    )
                    .child(change),
            )
            .child(setting)
            .child(self.render_retouch_slider(RetouchSlider::PickedFeather, cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(select)
                    .child(duplicate)
                    .child(delete),
            )
            .into_any_element()
    }

    /// A slider of the local adjustment picked, `control`, one of Light & Color's, with its name
    /// and value, as the edit's are drawn.
    fn render_adjust_slider(&self, control: Control, cx: &Context<Self>) -> AnyElement {
        let Some((_, slider)) = self
            .adjust_sliders
            .iter()
            .find(|(each, _)| *each == control)
        else {
            return div().into_any_element();
        };
        let value = self.adjust_value(control);
        let text = SharedString::from(control.format(value));
        let bar = div()
            .id(("adjust-slider-bar", control.index()))
            .test_support()
            .child(Slider::new(slider).accessibility_label(control.label()));
        self.slider_row(
            control.label(),
            text,
            value != control.default_value(),
            bar,
            cx,
        )
        .id(("adjust-slider", control.index()))
        .test_support()
        .aria_label(SharedString::from(format!(
            "{} {}",
            control.label(),
            control.format(value)
        )))
        .into_any_element()
    }

    /// A slider's row, its name `label`, its `bar`, and its value as `text`, brighter while
    /// `moved`: on one line from [`ROWS_FROM`] wide, its name and value above it narrower.
    fn slider_row(
        &self,
        label: &'static str,
        text: SharedString,
        moved: bool,
        bar: impl IntoElement + Styled,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        let value = div()
            .text_color(if moved {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .child(text);
        if self.rows() {
            h_flex()
                .gap_2()
                .min_h(px(30.))
                .text_sm()
                .child(div().flex_none().w(px(LABEL_WIDTH)).child(label))
                .child(bar.flex_1().min_w_0())
                .child(value.flex_none().w(px(VALUE_WIDTH)).text_right())
        } else {
            v_flex()
                .gap_0p5()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .text_sm()
                        .child(label)
                        .child(value),
                )
                .child(bar)
        }
    }

    /// Where the slider of `control` of the local adjustment picked is: where it starts with none.
    fn adjust_value(&self, control: Control) -> f32 {
        self.picked_retouch()
            .and_then(|id| self.state.adjust_value(id, control))
            .unwrap_or_else(|| control.default_value())
    }

    /// A slider of the local adjustment picked moved, or was let go: the edit changes at once,
    /// and takes a step once it's let go, as `Undo Adjust Exposure`.
    fn adjust_slid(&mut self, control: Control, event: &SliderEvent, cx: &mut Context<Self>) {
        let Some(id) = self.picked_retouch() else {
            return;
        };
        let (value, released) = match event {
            SliderEvent::Change(value) => (value.end(), false),
            SliderEvent::Release(value) => (value.end(), true),
        };
        let changed = self.state.set_adjust(id, control, value);
        if released {
            self.state.commit();
        }
        if changed || released {
            cx.emit(PanelEvent::Edited);
            cx.notify();
        }
    }

    /// A retouch slider, with its name and value, as the edit's sliders are drawn.
    fn render_retouch_slider(&self, which: RetouchSlider, cx: &Context<Self>) -> AnyElement {
        let Some((_, slider)) = self.retouch_sliders.iter().find(|(each, _)| *each == which) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let label = match (which, self.picked_control(which)) {
            (RetouchSlider::Setting, Some((_, control))) => control.label(),
            (RetouchSlider::Brush, _) => "Size",
            (RetouchSlider::Tolerance, _) => "Tolerance",
            _ => "Feather",
        };
        let text = SharedString::from(format!("{:.0}", self.retouch_value(which)));
        let bar = div()
            .id(("retouch-slider-bar", which.index()))
            .test_support()
            .child(Slider::new(slider).accessibility_label(label));
        let value = div().text_color(theme.muted_foreground).child(text.clone());
        let row = if self.rows() {
            h_flex()
                .gap_2()
                .min_h(px(30.))
                .text_sm()
                .child(div().flex_none().w(px(LABEL_WIDTH)).child(label))
                .child(bar.flex_1().min_w_0())
                .child(value.flex_none().w(px(VALUE_WIDTH)).text_right())
        } else {
            v_flex()
                .gap_0p5()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .text_sm()
                        .child(label)
                        .child(value),
                )
                .child(bar)
        };
        row.id(("retouch-slider", which.index()))
            .test_support()
            .aria_label(SharedString::from(format!("{label} {text}")))
            .into_any_element()
    }

    /// The look picked, at the top: its thumbnail, its name and group, Browse while the looks
    /// strip is folded, and its Amount. The thumbnail shows the look in the strip too.
    fn render_look(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let look = self.state.look();
        let name = looks_strip::look_name(look, cx);
        let group = match look.and_then(looks_strip::group_of) {
            Some(group) => format!("Look · {}", looks_strip::group_name(group)),
            None => "No look".to_owned(),
        };
        let image = self.thumbnails.read(cx).of(look);
        let thumbnail = div()
            .id("edit-look-thumbnail")
            .flex_none()
            .w(px(LOOK_WIDTH))
            .h(px(LOOK_HEIGHT))
            .rounded(theme.radius)
            .bg(theme.muted)
            .overflow_hidden()
            .cursor_pointer()
            .tooltip(|window, cx| Tooltip::new("Show it among the looks").build(window, cx))
            .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::Browse)))
            .children(image.map(|image| img(image).size_full().object_fit(ObjectFit::Contain)));
        let browse = (!LooksStrip::is_open(cx)).then(|| {
            Button::new("edit-browse-looks")
                .label("Browse")
                .outline()
                .xsmall()
                .tooltip(commands::tooltip("Show Looks"))
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::Browse)))
        });
        v_flex()
            .flex_none()
            .gap_1()
            .px_3()
            .pt_2p5()
            .pb_1p5()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_2p5()
                    .child(thumbnail)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .id("edit-look-name")
                                    .test_support()
                                    .aria_label(name.clone())
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(group),
                            ),
                    )
                    .children(browse),
            )
            .child(self.render_slider(Control::Amount, cx))
    }

    /// A slider with its name and value. A double-click on either puts it back.
    fn render_slider(&self, control: Control, cx: &Context<Self>) -> AnyElement {
        self.render_slider_with(control, None, None, cx)
    }

    /// A slider as [`EditPanel::render_slider`] draws it, with `leading` before its name and
    /// `trailing` after its value, and for a hue, over the colors of the wheel: on one line from
    /// [`ROWS_FROM`] wide, its name and value above it in a narrower panel.
    fn render_slider_with(
        &self,
        control: Control,
        leading: Option<AnyElement>,
        trailing: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(slider) = self.slider(control) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let value = self.state.value(control);
        let text = SharedString::from(control.format(value));
        // A value moved from where it starts stands out.
        let moved = !control.is_hue() && value != control.default_value();
        let movable = self.can_move(control);
        // While the crop is chosen, the sliders wait, out of Tab's way too.
        let enabled = movable && !self.state.is_cropping();
        let mut bar = Slider::new(slider)
            .disabled(!enabled)
            .accessibility_label(control.label());
        if control.is_hue() {
            bar = bar.bg(theme.transparent);
        }
        let bar = div()
            .id(("edit-slider-bar", control.index()))
            .test_support()
            .relative()
            .when(control.is_hue(), |bar| {
                bar.child(
                    hue_strip()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(9.))
                        .h(px(6.)),
                )
            })
            .child(bar);
        let value = div()
            .text_color(if moved {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .child(text.clone());
        let name = h_flex()
            .gap_2()
            .min_w_0()
            .children(leading)
            .child(div().truncate().child(control.label()));
        let row = if self.rows() {
            h_flex()
                .gap_2()
                .min_h(px(30.))
                .text_sm()
                .child(name.flex_none().w(px(LABEL_WIDTH)))
                .child(bar.flex_1().min_w_0())
                .child(value.flex_none().w(px(VALUE_WIDTH)).text_right())
                .children(trailing)
        } else {
            v_flex()
                .gap_0p5()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .text_sm()
                        .child(name)
                        .child(h_flex().gap_1().child(value).children(trailing)),
                )
                .child(bar)
        };
        row.id(("edit-slider", control.index()))
            .test_support()
            .aria_label(SharedString::from(format!("{} {text}", control.label())))
            .when(!movable, |row| row.opacity(0.5))
            .capture_any_mouse_down(cx.listener(
                move |panel, event: &MouseDownEvent, window, cx| {
                    panel.pressed(control, event, window, cx);
                },
            ))
            .into_any_element()
    }

    /// The color mixer: a swatch for each band, the one picked outlined, and its Hue,
    /// Saturation and Luminance.
    fn render_mixer(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let picked = self.layout.band;
        let adjustments = self.state.adjustments();
        let bands =
            h_flex()
                .gap_1p5()
                .children(Band::ALL.into_iter().enumerate().map(|(at, band)| {
                    let moved = adjustments.band_moved(band);
                    let name = band_name(band);
                    let label = match (band == picked, moved) {
                        (true, _) => format!("{name} (picked)"),
                        (false, true) => format!("{name} (changed)"),
                        (false, false) => name.to_owned(),
                    };
                    div()
                        .id(("edit-band", at))
                        .test_support()
                        .aria_label(SharedString::from(label))
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_2()
                        .border_color(if band == picked {
                            theme.foreground
                        } else {
                            theme.transparent
                        })
                        .cursor_pointer()
                        .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                        .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                            panel.layout.band = band;
                            panel.keep_layout(cx);
                        }))
                        .child(
                            div()
                                .size(px(16.))
                                .rounded_full()
                                .bg(band_color(band))
                                // A band moved shows a dot in its middle.
                                .when(moved, |swatch| {
                                    swatch.flex().items_center().justify_center().child(
                                        div().size(px(5.)).rounded_full().bg(theme.background),
                                    )
                                }),
                        )
                }));
        v_flex()
            .gap_3()
            .child(bands)
            .child(
                v_flex().gap(self.between(px(12.))).children(
                    MixSetting::ALL
                        .map(|setting| self.render_slider(Control::Mix(picked, setting), cx)),
                ),
            )
    }

    /// The palette: each of its colors, as a hue with a swatch and a button to take it away,
    /// Add color, and Pull and Mute.
    fn render_palette(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let hues = &self.state.adjustments().grade.palette.hues;
        let colors = hues.iter().enumerate().map(|(at, &hue)| {
            let remove = Button::new(("edit-palette-remove", at))
                .icon(IconName::Close)
                .ghost()
                .xsmall()
                .tooltip("Take this color away")
                .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                    if panel.state.remove_palette_color(at) {
                        panel.edited(window, cx);
                    }
                }));
            self.render_slider_with(
                Control::PaletteHue(at),
                Some(swatch(hue_color(hue)).into_any_element()),
                Some(remove.into_any_element()),
                cx,
            )
        });
        let note = hues.is_empty().then(|| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Each color pulls the photo's colors toward the nearest of them.")
        });
        let add = Button::new("edit-palette-add")
            .icon(IconName::Plus)
            .label("Add color")
            .ghost()
            .xsmall()
            .disabled(hues.len() >= PALETTE_COLORS)
            .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                if panel.state.add_palette_color() {
                    panel.edited(window, cx);
                }
            }));
        v_flex()
            .gap(self.between(px(12.)))
            .children(note)
            .children(colors)
            .child(h_flex().child(add))
            .child(self.render_slider(Control::PalettePull, cx))
            .child(self.render_slider(Control::PaletteMute, cx))
    }

    /// Color grading: for shadows, midtones and highlights, a hue and a strength under a swatch
    /// of the tint, then Balance.
    fn render_grading(&self, cx: &Context<Self>) -> impl IntoElement {
        let ranges = ToneRange::ALL.map(|range| {
            let tint = self.state.adjustments().tint(range);
            let color = hsla(
                tint.hue / 360.,
                0.8,
                0.5,
                0.25 + 0.75 * tint.strength / 100.,
            );
            v_flex()
                .gap(self.between(px(8.)))
                .child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(swatch(color))
                        .child(range.label()),
                )
                .child(self.render_slider(Control::Grading(range, TintSetting::Hue), cx))
                .child(self.render_slider(Control::Grading(range, TintSetting::Strength), cx))
        });
        v_flex()
            .gap_4()
            .children(ranges)
            .child(self.render_slider(Control::Balance, cx))
    }

    /// The gradient map: its colors from dark to light as a strip, a picker for each with a
    /// button to take it away, Add color, Amount, and Keep the photo's light.
    fn render_gradient(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let adjustments = self.state.adjustments();
        let colors = adjustments.gradient_colors();
        let strip = gradient_strip(&colors)
            .id("edit-gradient-strip")
            .h(px(14.))
            .rounded(theme.radius);
        let removable = colors.len() > MIN_GRADIENT_COLORS;
        let stops = colors.iter().enumerate().map(|(at, _)| {
            let remove = removable.then(|| {
                Button::new(("edit-gradient-remove", at))
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .tooltip("Take this color away")
                    .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                        if panel.state.remove_gradient_color(at) {
                            panel.edited(window, cx);
                        }
                    }))
            });
            v_flex()
                .items_center()
                .gap_1()
                .child(
                    ColorPicker::new(&self.pickers[at])
                        .small()
                        .anchor(gpui_kit::Anchor::TopRight)
                        .accessibility_label(format!("Gradient color {}", at + 1)),
                )
                .children(remove)
        });
        let add = Button::new("edit-gradient-add")
            .icon(IconName::Plus)
            .ghost()
            .xsmall()
            .tooltip("Add a color")
            .disabled(colors.len() >= MAX_GRADIENT_COLORS)
            .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                if panel.state.add_gradient_color() {
                    panel.edited(window, cx);
                }
            }));
        let keep_light = adjustments.grade.gradient.keep_light;
        v_flex()
            .gap_3()
            .child(strip)
            .child(h_flex().items_start().gap_2().children(stops).child(add))
            .child(self.render_slider(Control::GradientAmount, cx))
            .child(
                Checkbox::new("edit-keep-light")
                    .label("Keep the photo's light")
                    .checked(keep_light)
                    .on_click(cx.listener(|panel, checked: &bool, window, cx| {
                        panel.state.set_keep_light(*checked);
                        panel.edited(window, cx);
                    })),
            )
    }

    /// Curves: the channel, a reset, and the editor.
    fn render_curves(&self, cx: &Context<Self>) -> impl IntoElement {
        let channel = self.layout.channel;
        let channels = h_flex()
            .gap_1()
            .children(Channel::ALL.into_iter().enumerate().map(|(at, each)| {
                Button::new(("edit-curve-channel", at))
                    .label(each.label())
                    .ghost()
                    .xsmall()
                    .selected(each == channel)
                    .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                        panel.layout.channel = each;
                        panel.keep_layout(cx);
                    }))
            }));
        let straight = self.state.adjustments().curve(channel).is_empty();
        let reset = Button::new("edit-curve-reset")
            .label("Reset")
            .ghost()
            .xsmall()
            .tooltip("Make this curve a straight line")
            .disabled(straight)
            .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                panel.state.set_curve(channel, Vec::new());
                panel.state.commit();
                panel.edited(window, cx);
            }));
        // Apart by more than a point's reach, which the editor takes presses within.
        v_flex()
            .gap_3()
            .child(h_flex().justify_between().child(channels).child(reset))
            .child(self.render_curve_editor(cx))
    }

    /// The curve of the channel shown, over the histogram, with its points to drag.
    fn render_curve_editor(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let channel = self.layout.channel;
        let points = match &self.curve_drag {
            Some(drag) if drag.channel == channel => drag.now.clone(),
            _ => curves::editable(self.state.adjustments().curve(channel)),
        };
        let counts = self.histogram.as_ref().map(|histogram| match channel {
            Channel::Rgb => histogram.luma,
            Channel::Red => histogram.red,
            Channel::Green => histogram.green,
            Channel::Blue => histogram.blue,
        });
        let line = match channel {
            Channel::Rgb => theme.foreground,
            Channel::Red => hsla(0., 0.75, 0.55, 1.),
            Channel::Green => hsla(120. / 360., 0.6, 0.45, 1.),
            Channel::Blue => hsla(220. / 360., 0.75, 0.6, 1.),
        };
        let colors = Palette {
            background: theme.muted.opacity(0.5),
            border: theme.border,
            histogram: line.opacity(0.18),
            diagonal: theme.muted_foreground.opacity(0.4),
            line,
            point: theme.background,
        };
        let label = SharedString::from(describe_curve(channel, &points));
        let panel = cx.entity();
        let editor = canvas(
            // As far out as a point's reach, so a point at the edge is taken whole.
            |bounds, window, _| {
                window.insert_hitbox(bounds.dilate(px(POINT_REACH)), HitboxBehavior::Normal)
            },
            move |bounds, hitbox, window, _| {
                paint_curve(bounds, &points, counts.as_ref(), &colors, window);
                let pressed = panel.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        pressed.update(cx, |panel, cx| {
                            panel.curve_pressed(channel, bounds, event, window, cx);
                        });
                    }
                });
                let dragged = panel.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        dragged.update(cx, |panel, cx| panel.curve_dragged(event, window, cx));
                    }
                });
                let released = panel.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                        released.update(cx, |panel, cx| panel.curve_released(window, cx));
                    }
                });
            },
        )
        .size_full();
        div()
            .id("edit-curves")
            .test_support()
            .aria_label(label)
            .size(px(self.curve_side()))
            .cursor_crosshair()
            .child(editor)
    }

    /// Effects: the vignette's Amount, Size and Feather, then the grain's Amount and Size, each
    /// under its name.
    fn render_effects(&self, cx: &Context<Self>) -> impl IntoElement {
        let part = |title: &'static str, controls: &[Control]| {
            v_flex()
                .gap(self.between(px(8.)))
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title))
                .children(
                    controls
                        .iter()
                        .map(|&control| self.render_slider(control, cx)),
                )
        };
        v_flex()
            .gap_4()
            .child(part("Vignette", &Control::VIGNETTE))
            .child(part("Grain", &Control::GRAIN))
    }

    fn render_footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let can_save = self.state.changes_anything() && !self.busy;
        h_flex()
            .flex_none()
            .justify_between()
            .gap_2()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme.border)
            .child(
                Button::new("edit-done")
                    .label("Done")
                    .ghost()
                    .small()
                    .tooltip(commands::tooltip("Done Editing"))
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::Done))),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("edit-copy")
                            .label("Copy")
                            .outline()
                            .small()
                            .tooltip("Copy the edit as a JPEG (Ctrl+C)")
                            .disabled(!can_save)
                            .on_click(
                                cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::Copy)),
                            ),
                    )
                    .child(
                        Button::new("edit-save")
                            .label("Save as JPEG…")
                            .primary()
                            .small()
                            .tooltip(commands::tooltip("Save as JPEG…"))
                            .disabled(!can_save)
                            .on_click(
                                cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PanelEvent::Save)),
                            ),
                    ),
            )
    }

    /// A section's header: its title, with a dot while its settings change the photo, what they
    /// change while it's closed, and a button to reset them while they're not where they start.
    /// Its right-click menu opens it alone or all of them, closes them all, or resets it.
    fn render_section_title(&self, section: PanelSection, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let at = section.index();
        let title = section.title();
        let adjustments = self.state.adjustments();
        let changes = adjustments.section_changes(section);
        let resettable = !adjustments.section_is_default(section);
        let summary = if self.layout.open[at] {
            Vec::new()
        } else {
            adjustments.section_summary(section)
        };
        let name = h_flex().gap_1p5().child(title).when(changes, |name| {
            name.child(
                div()
                    .flex_none()
                    .size(px(6.))
                    .rounded_full()
                    .bg(theme.foreground),
            )
        });
        let summary = (!summary.is_empty()).then(|| render_summary(at, &summary, cx));
        let reset_label = format!("Reset {}", section.menu_title());
        let reset = resettable.then(|| {
            Button::new(("edit-section-reset", at))
                .icon(Lucide::RotateCcw)
                .ghost()
                .xsmall()
                .tooltip(reset_label.clone())
                .on_click(cx.listener(move |panel, _: &ClickEvent, window, cx| {
                    // The click is the button's, not the header's: the section stays as it is.
                    cx.stop_propagation();
                    panel.reset_section(section, window, cx);
                }))
        });
        let label = if changes {
            format!("{title} (changed)")
        } else {
            title.to_owned()
        };
        let panel = cx.weak_entity();
        h_flex()
            .id(("edit-section", at))
            .test_support()
            .aria_label(SharedString::from(label))
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(v_flex().flex_1().min_w_0().child(name).children(summary))
            .children(reset)
            .context_menu(move |menu, _, _| {
                let (alone, collapse, expand, reset) =
                    (panel.clone(), panel.clone(), panel.clone(), panel.clone());
                menu.item(
                    PopupMenuItem::new("Open Only This").on_click(move |_, _, cx| {
                        let _ = alone.update(cx, |panel, cx| panel.open_alone(at, cx));
                    }),
                )
                .item(
                    PopupMenuItem::new("Collapse All").on_click(move |_, _, cx| {
                        let _ = collapse.update(cx, |panel, cx| panel.open_all(false, cx));
                    }),
                )
                .item(PopupMenuItem::new("Expand All").on_click(move |_, _, cx| {
                    let _ = expand.update(cx, |panel, cx| panel.open_all(true, cx));
                }))
                .separator()
                .item(
                    PopupMenuItem::new(reset_label.clone())
                        .disabled(!resettable)
                        .on_click(move |_, window, cx| {
                            let _ = reset.update(cx, |panel, cx| {
                                panel.reset_section(section, window, cx);
                            });
                        }),
                )
            })
            .into_any_element()
    }

    /// What a section shows while it's open.
    fn render_section(&self, section: PanelSection, cx: &Context<Self>) -> AnyElement {
        let sliders = |controls: &[Control]| {
            v_flex()
                .gap(self.between(px(12.)))
                .children(
                    controls
                        .iter()
                        .map(|&control| self.render_slider(control, cx)),
                )
                .into_any_element()
        };
        match section {
            PanelSection::Light => sliders(&Control::LIGHT),
            PanelSection::Color => sliders(&Control::COLOR),
            PanelSection::ColorMixer => self.render_mixer(cx).into_any_element(),
            PanelSection::Palette => self.render_palette(cx).into_any_element(),
            PanelSection::ColorGrading => self.render_grading(cx).into_any_element(),
            PanelSection::GradientMap => self.render_gradient(cx).into_any_element(),
            PanelSection::Curves => self.render_curves(cx).into_any_element(),
            PanelSection::Effects => self.render_effects(cx).into_any_element(),
        }
    }

    /// The grip on the panel's left edge: dragged, it makes the panel wider or narrower; a
    /// double-click gives it its default width.
    fn render_grip(&self, cx: &Context<Self>) -> impl IntoElement {
        let panel = cx.weak_entity();
        resize_handle("edit-panel-grip", Axis::Horizontal)
            .with_appearance(grip_appearance())
            .tooltip(|window, cx| {
                Tooltip::new("Drag to resize, double-click for the default width").build(window, cx)
            })
            .on_drag(PanelResize, move |drag, _, _, cx| {
                cx.stop_propagation();
                let _ = panel.update(cx, |panel, cx| panel.start_resize(cx));
                cx.new(|_| drag.clone())
            })
            .on_double_click(cx.listener(|panel, _: &ClickEvent, _, cx| panel.reset_width(cx)))
    }

    /// Follows the pointer while the panel's edge is dragged, wherever it goes, until the button
    /// is let go, keeping the pointer's shape meanwhile.
    fn render_resizing(&self, cx: &Context<Self>) -> impl IntoElement {
        let panel = cx.entity();
        let resizing = self.resizing;
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                if resizing {
                    window.set_window_cursor_style(CursorStyle::ResizeColumn);
                }
                let moved = panel.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && moved.read(cx).resizing {
                        moved.update(cx, |panel, cx| {
                            let width = bounds.right() - event.position.x;
                            panel.resize_to(width, event.pressed_button, window, cx);
                        });
                    }
                });
                let released = panel.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && released.read(cx).resizing
                    {
                        released.update(cx, |panel, cx| panel.end_resize(cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

impl Render for EditPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn = drawn_width(self.width, window.viewport_size().width.as_f32());
        self.update_layer_thumbnails(window);
        let theme = cx.theme();
        let open = self.layout.open;
        let sections = PanelSection::ALL
            .into_iter()
            .zip(open)
            .fold(
                Accordion::new("edit-sections")
                    .multiple(true)
                    .bordered(false)
                    .h_auto(),
                |accordion, (section, open)| {
                    accordion.item(|item| {
                        item.title(self.render_section_title(section, cx))
                            .open(open)
                            .when(open, |item| item.child(self.render_section(section, cx)))
                    })
                },
            )
            .on_toggle_click(cx.listener(|panel, open: &[usize], window, cx| {
                panel.toggled(open, window, cx);
            }));
        // The width the edge is dragged to, beside it, while it's dragged.
        let width = self.resizing.then(|| {
            let text = SharedString::from(format!("{} px", self.drawn));
            div()
                .id("edit-panel-width")
                .test_support()
                .aria_label(text.clone())
                .absolute()
                .left(px(10.))
                .top(relative(0.5))
                .px_1p5()
                .py_0p5()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_xs()
                .text_color(theme.foreground)
                .child(text)
        });
        let cropping = self.state.is_cropping();
        // A retouch tool's settings and the retouches lead what scrolls, as the list grows.
        let retouch = self
            .state
            .retouch_tool()
            .map(|tool| self.render_retouch(tool, cx));
        let body = div()
            .id("edit-panel-body")
            .flex_1()
            .min_h_0()
            // Clear of the scrollbar, 16 pixels over the content's right, as the sections pad
            // it by 12: a slider's end stays within reach.
            .pr_3()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .children(retouch)
                    .children(self.render_layers(cx))
                    .child(self.render_look(cx))
                    .child(sections),
            );
        v_flex()
            .id("edit-panel")
            .test_support()
            .relative()
            .flex_none()
            .w(px(self.drawn))
            .h_full()
            .bg(theme.background)
            .child(self.render_header(cx))
            .when(cropping, |panel| panel.child(self.render_crop(cx)))
            // While the crop is chosen, the rest waits, dimmed, taking no presses or wheel.
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .when(cropping, |rest| {
                        rest.opacity(0.4).child(
                            div()
                                .id("edit-panel-waits")
                                .test_support()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .occlude(),
                        )
                    }),
            )
            .child(self.render_footer(cx))
            .child(self.render_grip(cx))
            .children(width)
            .child(self.render_resizing(cx))
    }
}

/// Where a layer is among them: `at` from 0, the first made, of `count`; whether it can be merged
/// into the one under it, and whether it has no retouches.
#[derive(Clone, Copy)]
struct Place {
    at: usize,
    count: usize,
    can_merge: bool,
    empty: bool,
}

/// The menu of the layer numbered `id`, at `place` among them: Rename…, Duplicate, Merge Down,
/// Select Area, Move Up and Move Down, each greyed out where it can't be done, and Delete.
fn layer_menu(menu: PopupMenu, panel: &WeakEntity<EditPanel>, id: u64, place: Place) -> PopupMenu {
    let (rename, duplicate, merge) = (panel.clone(), panel.clone(), panel.clone());
    let (select, up, down, delete) = (panel.clone(), panel.clone(), panel.clone(), panel.clone());
    menu.item(
        PopupMenuItem::new("Rename…").on_click(move |_, window, cx| {
            let _ = rename.update(cx, |panel, cx| panel.ask_layer_name(id, window, cx));
        }),
    )
    .item(
        PopupMenuItem::new("Duplicate").on_click(move |_, window, cx| {
            let _ = duplicate.update(cx, |panel, cx| panel.duplicate_layer(id, window, cx));
        }),
    )
    .item(
        PopupMenuItem::new("Merge Down")
            .disabled(!place.can_merge)
            .on_click(move |_, window, cx| {
                let _ = merge.update(cx, |panel, cx| panel.merge_down(id, window, cx));
            }),
    )
    .item(
        PopupMenuItem::new("Select Area")
            .disabled(place.empty)
            .on_click(move |_, window, cx| {
                let _ = select.update(cx, |panel, cx| {
                    panel.select_area(AreaOf::Layer(id), window, cx);
                });
            }),
    )
    .separator()
    .item(
        PopupMenuItem::new("Move Up")
            .disabled(place.at + 1 >= place.count)
            .on_click(move |_, window, cx| {
                let _ = up.update(cx, |panel, cx| panel.move_layer_by(id, true, window, cx));
            }),
    )
    .item(
        PopupMenuItem::new("Move Down")
            .disabled(place.at == 0)
            .on_click(move |_, window, cx| {
                let _ = down.update(cx, |panel, cx| panel.move_layer_by(id, false, window, cx));
            }),
    )
    .separator()
    .item(PopupMenuItem::new("Delete").on_click(move |_, window, cx| {
        let _ = delete.update(cx, |panel, cx| panel.remove_layer(id, window, cx));
    }))
}

/// What's done with a fill picked from a Fill with menu.
type Pick = Rc<dyn Fn(FillEngine, &mut Window, &mut App)>;

/// What Remove fills with, as a row: "Fill with", then a button naming the fill `engine`, LaMa
/// saying so where its model isn't installed, whose menu offers each fill, `engine` checked, and
/// gives the one picked to `pick`. `id` is the row's, which says what it fills with, and `button`
/// the button's.
fn fill_row(
    id: impl Into<ElementId>,
    button: impl Into<ElementId>,
    engine: FillEngine,
    tooltip: &'static str,
    pick: Pick,
    cx: &App,
) -> impl IntoElement {
    let has_lama = super::has_lama(cx);
    let label = FillWith::label(engine, has_lama);
    h_flex()
        .id(id)
        .test_support()
        .aria_label(SharedString::from(format!("Fill with {label}")))
        .gap_2()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Fill with"),
        )
        .child(
            Button::new(button)
                .label(format!("{label} ▾"))
                .outline()
                .xsmall()
                .tooltip(tooltip)
                .dropdown_menu(move |menu, _, _| {
                    FillWith::OPTIONS
                        .into_iter()
                        .fold(menu, |menu, (each, _, _)| {
                            let pick = pick.clone();
                            menu.item(
                                PopupMenuItem::new(FillWith::label(each, has_lama))
                                    .checked(each == engine)
                                    .on_click(move |_, window, cx| pick(each, window, cx)),
                            )
                        })
                }),
        )
}

/// The effects a retouch can be given, the one it has, `kind`, checked: one picked gives it to
/// the retouch numbered `id`, as it starts, keeping its area.
fn effects_menu(menu: PopupMenu, panel: &WeakEntity<EditPanel>, id: u64, kind: &Kind) -> PopupMenu {
    let current = mem::discriminant(kind);
    effects().into_iter().fold(menu, |menu, (name, effect)| {
        let same = mem::discriminant(&effect) == current;
        let panel = panel.clone();
        menu.item(
            PopupMenuItem::new(name)
                .checked(same)
                .disabled(same)
                .on_click(move |_, window, cx| {
                    let _ = panel.update(cx, |panel, cx| {
                        panel.change_kind(id, effect.clone(), window, cx);
                    });
                }),
        )
    })
}

/// A picture of the area of `shapes` over a photo `photo`, upright, in its frame as `geometry`
/// turns and crops it, fitted into twice [`THUMBNAIL_BOX`]: white as far as the area covers each
/// pixel, clear elsewhere, its edge not feathered. None when it covers none of the frame.
fn layer_thumbnail(
    shapes: &[(Op, Shape)],
    photo: (u32, u32),
    geometry: &Geometry,
) -> Option<Arc<RenderImage>> {
    let frame = geometry.frame(photo);
    let fit = (f64::from(THUMBNAIL_BOX.0) * 2. / f64::from(frame.0.max(1)))
        .min(f64::from(THUMBNAIL_BOX.1) * 2. / f64::from(frame.1.max(1)));
    // The whole photo at that scale, no larger than a picture of the selection: a small crop
    // would make it large.
    let scale = fit.min(1024. / f64::from(photo.0.max(photo.1).max(1)));
    let length = |pixels: u32| ((f64::from(pixels) * scale).round() as u32).max(1);
    let upright = (length(photo.0), length(photo.1));
    let area = Area {
        shapes: shapes.to_vec(),
        feather: 0.,
    };
    let coverage = area.mask(upright.0, upright.1)?;
    let mut covered = vec![0_u8; upright.0 as usize * upright.1 as usize];
    let bounds = coverage.bounds;
    for y in bounds.top..bounds.bottom() {
        let row = y as usize * upright.0 as usize;
        for x in bounds.left..bounds.right() {
            covered[row + x as usize] = (coverage.at(x, y) * 255.).round() as u8;
        }
    }
    let mapping = geometry.mapping(upright);
    let (width, height) = mapping.size();
    let framed = gather(&covered, 1, &mapping);
    if framed.iter().all(|&level| level == 0) {
        return None;
    }
    let pixels = framed
        .into_iter()
        .flat_map(|level| [255, 255, 255, level])
        .collect();
    let image = ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(width, height, pixels)?;
    Some(Arc::new(RenderImage::new([Frame::new(image)])))
}

/// What a closed section's header says it changes: each part's swatches, then its words, with
/// ` · ` between the parts.
fn render_summary(at: usize, parts: &[SummaryPart], cx: &Context<EditPanel>) -> AnyElement {
    let theme = cx.theme();
    let text = SharedString::from(summary_text(parts));
    h_flex()
        .id(("edit-section-summary", at))
        .test_support()
        .aria_label(text)
        .min_w_0()
        .gap_1()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_xs()
        .font_weight(FontWeight::NORMAL)
        .text_color(theme.muted_foreground)
        .children(parts.iter().enumerate().map(|(at, part)| {
            h_flex()
                .flex_none()
                .gap_1()
                .when(at > 0, |row| row.child("·"))
                .children(part.swatches.iter().map(|swatch| {
                    match swatch {
                        Swatch::Band(band) => dot(band_color(*band)).into_any_element(),
                        Swatch::Hue(hue) => dot(hue_color(*hue)).into_any_element(),
                        Swatch::Gradient(colors) => gradient_strip(colors)
                            .flex_none()
                            .w(px(28.))
                            .h(px(7.))
                            .rounded_sm()
                            .into_any_element(),
                    }
                }))
                .when(!part.text.is_empty(), |row| row.child(part.text.clone()))
        }))
        .into_any_element()
}

/// The grip on the panel's edge: a line, as the border it is, with a pill on it that always
/// shows, growing as the pointer comes to it, presses it and drags it.
fn grip_appearance() -> ResizeHandleRenderer {
    Rc::new(
        |handle: &ResizeHandleContext, _: &mut Window, cx: &mut App| {
            let theme = cx.theme();
            let (length, color) = match handle.state() {
                ResizeHandleState::Idle => (px(24.), theme.muted_foreground.opacity(0.4)),
                ResizeHandleState::Hovered => (px(36.), theme.muted_foreground),
                ResizeHandleState::Pressed => (px(44.), theme.foreground.opacity(0.8)),
                ResizeHandleState::Dragging => (px(52.), theme.foreground),
            };
            Some(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .w(px(1.))
                    .h_full()
                    .bg(theme.border)
                    .child(
                        div()
                            .flex_none()
                            .w(px(4.))
                            .h(length)
                            .ml(px(-1.5))
                            .rounded_full()
                            .bg(color),
                    )
                    .into_any_element(),
            )
        },
    )
}

/// The colors the curve editor is drawn with.
struct Palette {
    background: Hsla,
    border: Hsla,
    histogram: Hsla,
    diagonal: Hsla,
    line: Hsla,
    point: Hsla,
}

/// Draws the curve through `points` in `bounds`, over a grid, the straight line and `counts`, the
/// histogram of its channel, with its points as rings.
fn paint_curve(
    bounds: Bounds<Pixels>,
    points: &[[f32; 2]],
    counts: Option<&[u32; 256]>,
    colors: &Palette,
    window: &mut Window,
) {
    let side = px(bounds.size.width.as_f32().min(bounds.size.height.as_f32()));
    let at = |[x, y]: [f32; 2]| {
        point(
            bounds.left() + side * (x / 255.),
            bounds.top() + side * (1. - y / 255.),
        )
    };
    window.paint_quad(quad(
        Bounds::new(bounds.origin, size(side, side)),
        px(4.),
        colors.background,
        px(1.),
        colors.border,
        BorderStyle::Solid,
    ));
    for quarter in 1..4 {
        let along = side * (quarter as f32 / 4.);
        window.paint_quad(fill(
            Bounds::new(
                point(bounds.left() + along, bounds.top()),
                size(px(1.), side),
            ),
            colors.border,
        ));
        window.paint_quad(fill(
            Bounds::new(
                point(bounds.left(), bounds.top() + along),
                size(side, px(1.)),
            ),
            colors.border,
        ));
    }
    // The histogram, scaled by its highest count short of the ends, which clipped pixels pile up
    // at.
    if let Some(counts) = counts {
        let peak = counts[1..255].iter().copied().max().unwrap_or(0).max(1) as f32;
        let mut outline = vec![at([0., 0.])];
        outline.extend(counts.iter().enumerate().map(|(level, &count)| {
            let height = (count as f32 / peak).min(1.) * 0.9 * 255.;
            at([level as f32, height])
        }));
        outline.push(at([255., 0.]));
        let mut shape = PathBuilder::fill();
        shape.add_polygon(&outline, true);
        if let Ok(shape) = shape.build() {
            window.paint_path(shape, colors.histogram);
        }
    }
    let mut diagonal = PathBuilder::stroke(px(1.));
    diagonal.move_to(at([0., 0.]));
    diagonal.line_to(at([255., 255.]));
    if let Ok(diagonal) = diagonal.build() {
        window.paint_path(diagonal, colors.diagonal);
    }
    let curve = Curve::new(points);
    let mut line = PathBuilder::stroke(px(2.));
    let steps = 128;
    for step in 0..=steps {
        let x = 255. * step as f32 / steps as f32;
        let to = at([x, curve.at(x)]);
        if step == 0 {
            line.move_to(to);
        } else {
            line.line_to(to);
        }
    }
    if let Ok(line) = line.build() {
        window.paint_path(line, colors.line);
    }
    let radius = px(4.5);
    for &spot in points {
        let center = at(spot);
        window.paint_quad(quad(
            Bounds::new(
                point(center.x - radius, center.y - radius),
                size(radius * 2., radius * 2.),
            ),
            radius,
            colors.point,
            px(2.),
            colors.line,
            BorderStyle::Solid,
        ));
    }
}

/// Where a point of the window is in a curve editor at `bounds`, as levels across and up.
fn levels_at(bounds: Bounds<Pixels>, position: Point<Pixels>) -> [f32; 2] {
    let side = bounds.size.width.as_f32().max(1.);
    [
        (position.x - bounds.left()).as_f32() / side * 255.,
        (bounds.top() + px(side) - position.y).as_f32() / side * 255.,
    ]
}

/// What the curve editor says to assistive technology: its channel and points.
fn describe_curve(channel: Channel, points: &[[f32; 2]]) -> String {
    let points: Vec<String> = points
        .iter()
        .map(|[x, y]| format!("{x:.0}→{y:.0}"))
        .collect();
    format!("{} curve: {}", channel.label(), points.join(", "))
}

/// The color of a band's swatch.
fn band_color(band: Band) -> Hsla {
    let hue: f32 = match band {
        Band::Red => 0.,
        Band::Orange => 30.,
        Band::Yellow => 55.,
        Band::Green => 120.,
        Band::Aqua => 180.,
        Band::Blue => 230.,
        Band::Purple => 270.,
        Band::Magenta => 310.,
    };
    hsla(hue / 360., 0.75, 0.5, 1.)
}

/// A hue of the color wheel, in degrees, at the swatches' strength.
fn hue_color(hue: f32) -> Hsla {
    hsla(hue.rem_euclid(360.) / 360., 0.8, 0.5, 1.)
}

/// A small round swatch of `color`.
fn swatch(color: Hsla) -> impl IntoElement {
    div().flex_none().size(px(12.)).rounded_full().bg(color)
}

/// A dot of `color`, as a summary shows a band or a hue.
fn dot(color: Hsla) -> impl IntoElement {
    div().flex_none().size(px(8.)).rounded_full().bg(color)
}

/// `colors` from dark to light, blended from each to the next, as a strip.
fn gradient_strip(colors: &[[u8; 3]]) -> gpui_kit::Div {
    h_flex()
        .overflow_hidden()
        .children(colors.windows(2).map(|pair| {
            div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(hsla_of(pair[0]), 0.),
                linear_color_stop(hsla_of(pair[1]), 1.),
            ))
        }))
}

/// The colors of the wheel, red round to red, as a strip to draw a hue slider over.
fn hue_strip() -> gpui_kit::Div {
    h_flex()
        .rounded_full()
        .overflow_hidden()
        .children((0..HUE_STRIP).map(|at| {
            div()
                .flex_1()
                .h_full()
                .bg(hsla(at as f32 / HUE_STRIP as f32, 0.8, 0.5, 1.))
        }))
}

/// A color as GPUI draws it, from its red, green and blue.
fn hsla_of([r, g, b]: [u8; 3]) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.,
        g: f32::from(g) / 255.,
        b: f32::from(b) / 255.,
        a: 1.,
    }
    .into()
}

/// A color's red, green and blue, 0 to 255.
fn rgb_of(color: Hsla) -> [u8; 3] {
    let rgba = color.to_rgb();
    [rgba.r, rgba.g, rgba.b].map(|channel| (channel.clamp(0., 1.) * 255.).round() as u8)
}

/// Opens only `sections` of the panel, by their titles, for the next time it opens, for a test.
#[cfg(test)]
pub fn open_sections(sections: &[&str], cx: &mut App) {
    let layout = Layout {
        open: PanelSection::ALL.map(|section| sections.contains(&section.title())),
        ..Layout::default()
    };
    cx.set_global(PanelLayout(layout));
}

#[cfg(test)]
mod tests {
    use imangoe_core::geometry::{Crop, Turn};

    use super::*;

    #[test]
    fn a_color_goes_to_gpui_and_back_as_it_was() {
        for color in [
            [0, 0, 0],
            [255, 255, 255],
            [0x1b, 0x1b, 0x3a],
            [255, 160, 126],
        ] {
            assert_eq!(rgb_of(hsla_of(color)), color);
        }
    }

    #[test]
    fn a_point_of_the_editor_is_a_level_across_and_up() {
        let bounds = Bounds::new(point(px(100.), px(50.)), size(px(255.), px(255.)));
        assert_eq!(levels_at(bounds, point(px(100.), px(305.))), [0., 0.]);
        assert_eq!(levels_at(bounds, point(px(355.), px(50.))), [255., 255.]);
        assert_eq!(levels_at(bounds, point(px(164.), px(255.))), [64., 50.]);
    }

    #[test]
    fn the_panel_keeps_to_its_widths_and_leaves_the_photo_room() {
        // Within its range in a wide window.
        assert_eq!(drawn_width(420., 2560.), 420.);
        assert_eq!(drawn_width(100., 2560.), 300.);
        assert_eq!(drawn_width(900., 2560.), 640.);
        assert_eq!(drawn_width(355.4, 2560.), 355.);
        // A narrow window keeps the photo 320 wide beside the rail of tools, 40 wide, down to
        // the panel's least.
        assert_eq!(drawn_width(640., 1000.), 640.);
        assert_eq!(drawn_width(640., 800.), 440.);
        assert_eq!(drawn_width(640., 500.), 300.);
    }

    /// A lasso round a square from `(left, top)` to `(right, bottom)`, parts of the photo.
    fn square(left: f32, top: f32, right: f32, bottom: f32) -> Vec<(Op, Shape)> {
        Area::lasso([[left, top], [right, top], [right, bottom], [left, bottom]]).shapes
    }

    /// How opaque the pixel `(x, y)` of a picture is.
    fn alpha(image: &RenderImage, x: i32, y: i32) -> u8 {
        let width = image.size(0).width.0;
        image.as_bytes(0).unwrap()[((y * width + x) * 4 + 3) as usize]
    }

    fn size_of(image: &RenderImage) -> (i32, i32) {
        let size = image.size(0);
        (size.width.0, size.height.0)
    }

    #[test]
    fn a_layers_picture_shows_its_area_in_the_frame_as_the_photo_shows() {
        // The left half of a 3:2 photo, as it lies: twice the box, white where it covers.
        let left = square(0., 0., 0.5, 1.);
        let image = layer_thumbnail(&left, (6000, 4000), &Geometry::default()).unwrap();
        assert_eq!(size_of(&image), (84, 56));
        assert_eq!(alpha(&image, 10, 28), 255);
        assert_eq!(alpha(&image, 70, 28), 0);
        // Turned a quarter clockwise, the photo's left is the frame's top, taller than wide.
        let turned = Geometry {
            turn: Turn::new(1, false),
            ..Geometry::default()
        };
        let image = layer_thumbnail(&left, (6000, 4000), &turned).unwrap();
        assert_eq!(size_of(&image), (37, 56));
        assert_eq!(alpha(&image, 18, 5), 255);
        assert_eq!(alpha(&image, 18, 50), 0);
        // Cropped to the photo's right half, it covers none of the frame.
        let right = Geometry {
            crop: Crop {
                left: 0.5,
                ..Crop::WHOLE
            },
            ..Geometry::default()
        };
        assert!(layer_thumbnail(&left, (6000, 4000), &right).is_none());
    }

    #[test]
    fn the_layers_header_says_how_many_and_how_many_are_hidden() {
        assert_eq!(layers_summary(0, 0), "No layers");
        assert_eq!(layers_summary(1, 0), "1 layer");
        assert_eq!(layers_summary(3, 1), "3 layers · 1 hidden");
    }

    #[test]
    fn each_effect_is_named_and_starts_where_a_new_layer_does() {
        assert_eq!(effect_name(&Kind::Blur { amount: 75. }), "Blur");
        assert_eq!(effect_name(&Kind::Adjust(Box::default())), "Adjust");
        let names: Vec<&str> = effects().iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["Remove", "Blur", "Pixelate", "Adjust"]);
        assert_eq!(effects()[1].1, Kind::Blur { amount: BLUR_START });
    }
}
