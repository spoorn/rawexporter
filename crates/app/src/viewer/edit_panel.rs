//! The edit panel, to the right of the photo in edit mode. Looks come first: None, Previous, and
//! the looks of the group picked, each a thumbnail of the photo with that look alone, then the
//! look's Amount. The last group is My looks, the looks the user saved with Save as Look…, each
//! with Rename… and Delete… in its right-click menu. Light and Color follow, then the color mixer,
//! by band, the palette, of up to three colors, color grading, a tint for each range of tones,
//! the gradient map, of two to four colors picked, curves, drawn over the photo's histogram, and
//! effects: the vignette and grain. Done, Copy and Save as JPEG… stay at the bottom. Which
//! sections are open, the look group, the band and the curve's channel stay as they were left
//! this session.
//!
//! The panel keeps the [`EditState`] and says whenever it changed ([`PanelEvent::Edited`]), for the
//! viewer to grade the photo again and the menus to follow. A slider changes the edit as it's
//! dragged, and the edit's history takes a step once it's let go. A double-click on a slider, or
//! on its name, puts it back where it changes nothing, but for a hue. The viewer's keys, Undo and
//! Redo among them, reach the panel through its methods.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::accordion::Accordion;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, AnyElement, App, BorderStyle, Bounds, ClickEvent, Context, DispatchPhase, ElementId,
    Entity, EventEmitter, FontWeight, Global, HitboxBehavior, Hsla, ImageId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, PathBuilder, Pixels, Point,
    RenderImage, Rgba, SharedString, Subscription, Task, TestSupportExt as _, Window, canvas, div,
    fill, hsla, img, linear_color_stop, linear_gradient, point, px, quad, size,
};
use imangoe_core::grade::{Band, Curve, GROUPS, Grade, Histogram, Pipeline, looks};

use super::edit::{
    Adjustments, Channel, Control, EditState, MAX_GRADIENT_COLORS, MIN_GRADIENT_COLORS, MixSetting,
    PALETTE_COLORS, Picked, TintSetting, ToneRange,
};
use super::pictures::{self, Picture};
use super::{curves, my_looks};
use crate::commands;
use crate::name_dialog::{self, Request, Rules};

/// How wide the panel is, in logical pixels.
pub const PANEL_WIDTH: f32 = 300.;
/// The longer side of the picture the looks' thumbnails are made of, in pixels: a tile's width at
/// twice the scale, and some.
const THUMBNAIL_SIDE: u32 = 288;
/// A look's tile, in logical pixels: two to a row, 3:2 as the camera's photos.
const TILE_WIDTH: f32 = 124.;
const TILE_HEIGHT: f32 = 83.;
/// The curve editor's side, in logical pixels.
const CURVE_SIDE: f32 = 240.;
/// How far from a curve's point, in logical pixels, a press takes it.
const POINT_REACH: f32 = 9.;
/// How far outside the curve editor, in logical pixels, a point is dragged off it.
const DRAGGED_OFF: f32 = 24.;
/// How many colors a hue slider's strip is drawn with.
const HUE_STRIP: usize = 36;
/// The name of the last group of looks: the user's own.
const MY_LOOKS: &str = "My looks";
/// The place of My looks among the groups, after the built-in ones.
const MY_LOOKS_GROUP: usize = GROUPS.len();

/// What the panel tells the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelEvent {
    /// The edit changed, or its history did: the photo and the menus follow.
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

/// The sections of the panel, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelSection {
    Looks,
    Light,
    Color,
    ColorMixer,
    Palette,
    ColorGrading,
    GradientMap,
    Curves,
    Effects,
}

impl PanelSection {
    pub const ALL: [Self; 9] = [
        Self::Looks,
        Self::Light,
        Self::Color,
        Self::ColorMixer,
        Self::Palette,
        Self::ColorGrading,
        Self::GradientMap,
        Self::Curves,
        Self::Effects,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Looks => "Looks",
            Self::Light => "Light",
            Self::Color => "Color",
            Self::ColorMixer => "Color mixer",
            Self::Palette => "Palette",
            Self::ColorGrading => "Color grading",
            Self::GradientMap => "Gradient map",
            Self::Curves => "Curves",
            Self::Effects => "Effects",
        }
    }
}

/// How the panel was left this session, for the next time it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Which of the sections are open, in [`PanelSection::ALL`]'s order: the first three at
    /// first.
    pub open: [bool; 9],
    /// The group of looks shown, by its place in `GROUPS`, or after them, My looks.
    pub group: usize,
    /// The color mixer's band shown.
    pub band: Band,
    /// The curve shown.
    pub channel: Channel,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            open: PanelSection::ALL.map(|section| {
                matches!(
                    section,
                    PanelSection::Looks | PanelSection::Light | PanelSection::Color
                )
            }),
            group: 0,
            band: Band::Red,
            channel: Channel::Rgb,
        }
    }
}

/// The panel's layout, kept for the session.
pub struct PanelLayout(pub Layout);

impl Global for PanelLayout {}

/// The thumbnails of the looks, made of a picture of the photo.
#[derive(Default)]
struct Thumbnails {
    /// The photo they're made of, and the picture of it, by its image's id, and its longer side.
    source: Option<(PathBuf, ImageId, u32)>,
    /// That picture shrunk, which the thumbnails are made of, and its scale of the photo's full
    /// size: kept for the looks saved later.
    small: Option<(Picture, f64)>,
    /// The photo as it is, for None.
    none: Option<Arc<RenderImage>>,
    /// The photo with the last edit left, for Previous.
    previous: Option<Arc<RenderImage>>,
    /// Each built-in look's, in the order of `looks()`.
    looks: Vec<Option<Arc<RenderImage>>>,
    /// My looks', by their ids, `None` for one that couldn't be made.
    mine: Vec<(u64, Option<Arc<RenderImage>>)>,
    making: Option<Task<()>>,
    /// Making the thumbnails of My looks that have none.
    making_mine: Option<Task<()>>,
    /// Thumbnails let go of, whose copies on the GPU go as the panel is next drawn.
    retired: Vec<Arc<RenderImage>>,
}

impl Thumbnails {
    /// Every thumbnail it has, which may have a copy on the GPU.
    fn all(&mut self) -> Vec<Arc<RenderImage>> {
        let looks = self.looks.drain(..).flatten();
        let mine = self.mine.drain(..).filter_map(|(_, image)| image);
        self.none
            .take()
            .into_iter()
            .chain(self.previous.take())
            .chain(looks)
            .chain(mine)
            .collect()
    }

    /// The thumbnail of the look of My looks with the id `id`, if it's made.
    fn of_mine(&self, id: u64) -> Option<Arc<RenderImage>> {
        self.mine
            .iter()
            .find(|(made, _)| *made == id)
            .and_then(|(_, image)| image.clone())
    }
}

/// What a thumbnail-making task made.
struct Made {
    /// The picture the thumbnails are made of, which None shows, and its scale of the photo's
    /// full size.
    none: Picture,
    scale: f64,
    previous: Option<Picture>,
    looks: Vec<Option<Picture>>,
    mine: Vec<(u64, Option<Picture>)>,
}

/// The thumbnails of `looks`, each the grades of one of My looks by its id, made of `small`, a
/// picture at `scale` of the photo's full size.
fn thumbnails_of_mine(
    small: &Picture,
    scale: f64,
    looks: &[(u64, Vec<Grade>)],
) -> Vec<(u64, Option<Picture>)> {
    looks
        .iter()
        .map(|(id, grades)| {
            let pipeline = Pipeline::of(grades);
            let picture = pictures::graded(small, &pipeline, &pipeline.lut(), scale);
            (*id, picture.map(|(picture, _)| picture))
        })
        .collect()
}

/// The grades of each of My looks, by its id.
fn grades_of_mine(cx: &App) -> Vec<(u64, Vec<Grade>)> {
    my_looks::mine(cx)
        .iter()
        .map(|look| (look.id, look.grades.clone()))
        .collect()
}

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
    thumbnails: Thumbnails,
    /// How many of the photo's pixels have each level, as edited: what Curves draws behind.
    histogram: Option<Histogram>,
    curve_drag: Option<CurveDrag>,
    /// A job is under way, so saving and copying wait.
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for EditPanel {}

impl EditPanel {
    /// A panel for an edit that changes nothing yet, offering `previous`, the last edit left, for
    /// Previous. With `busy`, a job holds back saving and copying.
    pub fn new(
        previous: Option<Adjustments>,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = EditState::default();
        let mut sliders = Vec::new();
        let mut subscriptions = Vec::new();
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
        let layout = cx
            .try_global::<PanelLayout>()
            .map(|layout| layout.0)
            .unwrap_or_default();
        Self {
            state,
            subject: Subject::default(),
            sliders,
            pickers,
            picking: None,
            layout,
            resetting: None,
            previous: previous.filter(Adjustments::changes_anything),
            thumbnails: Thumbnails::default(),
            histogram: None,
            curve_drag: None,
            busy,
            _subscriptions: subscriptions,
        }
    }

    pub fn state(&self) -> &EditState {
        &self.state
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

    /// `adjustments`, the edit as it was, is being saved as a JPEG.
    pub fn mark_saved(&mut self, adjustments: &Adjustments, cx: &mut Context<Self>) {
        self.state.mark_saved(adjustments);
        cx.emit(PanelEvent::Edited);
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

    /// Shows the original in place of the edit, or the edit again.
    pub fn toggle_original(&mut self, cx: &mut Context<Self>) {
        self.state.toggle_original();
        cx.emit(PanelEvent::Edited);
        cx.notify();
    }

    /// Picks a look, or none.
    fn pick_look(&mut self, look: Option<Picked>, window: &mut Window, cx: &mut Context<Self>) {
        self.state.pick_look(look);
        self.edited(window, cx);
    }

    /// Asks for a name, then saves the edit as one of My looks, as a look of its own: what it
    /// does at 100% is what the edit does. The My looks group shows it then.
    pub fn save_as_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.changes_anything() {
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
            move |named, _, cx| {
                my_looks::save(named.name, grades.clone(), cx);
                let _ = panel.update(cx, |panel, cx| panel.saved_look(cx));
            },
            window,
            cx,
        );
    }

    /// A look of My looks was saved: the Looks section shows My looks, the newest first, with
    /// its thumbnail once it's made.
    fn saved_look(&mut self, cx: &mut Context<Self>) {
        self.layout.group = MY_LOOKS_GROUP;
        self.layout.open[PanelSection::Looks as usize] = true;
        self.keep_layout(cx);
        self.make_thumbnails_of_mine(cx);
    }

    /// Asks for a new name for the look of My looks with the id `id`.
    fn rename_look(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let mine = my_looks::mine(cx);
        let Some(look) = mine.iter().find(|look| look.id == id) else {
            return;
        };
        let request = Request {
            title: "Rename Look",
            name: look.name.clone(),
            extension: None,
            others: Vec::new(),
            taken: my_looks::names_taken(mine, Some(id)),
            confirm: "Rename",
            rules: Rules::Look,
        };
        let panel = cx.weak_entity();
        name_dialog::open_dialog(
            request,
            move |named, _, cx| {
                my_looks::rename(id, named.name, cx);
                let _ = panel.update(cx, |_, cx| cx.notify());
            },
            window,
            cx,
        );
    }

    /// Asks before deleting the look of My looks with the id `id`.
    fn delete_look(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = my_looks::mine(cx)
            .iter()
            .find(|look| look.id == id)
            .map(|look| look.name.clone())
        else {
            return;
        };
        let panel = cx.weak_entity();
        my_looks::ask_to_delete(
            &name,
            move |_, cx| {
                my_looks::delete(id, cx);
                let _ = panel.update(cx, |panel, cx| panel.deleted_look(id, cx));
            },
            window,
            cx,
        );
    }

    /// The look of My looks with the id `id` was deleted: its thumbnail goes. An edit made with
    /// it stays as it is.
    fn deleted_look(&mut self, id: u64, cx: &mut Context<Self>) {
        let thumbnails = &mut self.thumbnails;
        if let Some(at) = thumbnails.mine.iter().position(|(made, _)| *made == id) {
            let (_, image) = thumbnails.mine.remove(at);
            thumbnails.retired.extend(image);
        }
        cx.notify();
    }

    /// Takes the last edit left, whole.
    fn apply_previous(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.previous.clone() {
            self.state.apply(&previous);
            self.edited(window, cx);
        }
    }

    /// The edit changed other than by a slider: the sliders and the color pickers show it, and
    /// the viewer follows.
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_sliders(window, cx);
        self.sync_pickers(None, window, cx);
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

    /// Makes the looks' thumbnails of `source`, a picture of the photo at `photo`, whose full size
    /// has `full_side` pixels on its longer side, unless they're made of a picture of it as good
    /// already. Another photo, as another format of the shot, gets thumbnails of its own.
    pub fn set_source(
        &mut self,
        photo: &Path,
        source: &Picture,
        full_side: u32,
        cx: &mut Context<Self>,
    ) {
        if let Some((made_of, id, side)) = &self.thumbnails.source
            && made_of == photo
            && (*id == source.image.id || *side >= THUMBNAIL_SIDE || source.side <= *side)
        {
            return;
        }
        self.thumbnails.source = Some((photo.to_path_buf(), source.image.id, source.side));
        let source = source.clone();
        let previous = self.previous.as_ref().map(Adjustments::edit);
        let mine = grades_of_mine(cx);
        let make = cx.background_spawn(async move {
            let small = pictures::shrink(&source, THUMBNAIL_SIDE)?;
            let scale = f64::from(small.side) / f64::from(full_side.max(1));
            let previous = previous.and_then(|edit| {
                let pipeline = Pipeline::new(&edit);
                pictures::graded(&small, &pipeline, &pipeline.lut(), scale)
                    .map(|(picture, _)| picture)
            });
            let looks = pictures::look_grades()
                .iter()
                .map(|(pipeline, table)| {
                    pictures::graded(&small, pipeline, table, scale).map(|(picture, _)| picture)
                })
                .collect();
            let mine = thumbnails_of_mine(&small, scale, &mine);
            Some(Made {
                none: small,
                scale,
                previous,
                looks,
                mine,
            })
        });
        // What was being made of the picture before goes with it.
        self.thumbnails.making_mine = None;
        self.thumbnails.making = Some(cx.spawn(async move |panel, cx| {
            let made = make.await;
            let _ = panel.update(cx, |panel, cx| {
                panel.thumbnails.making = None;
                if let Some(made) = made {
                    panel.take_thumbnails(made);
                    // Looks saved meanwhile.
                    panel.make_thumbnails_of_mine(cx);
                    cx.notify();
                }
            });
        }));
    }

    fn take_thumbnails(&mut self, made: Made) {
        let old = self.thumbnails.all();
        self.thumbnails.retired.extend(old);
        self.thumbnails.small = Some((made.none.clone(), made.scale));
        self.thumbnails.none = Some(made.none.image);
        self.thumbnails.previous = made.previous.map(|picture| picture.image);
        self.thumbnails.looks = made
            .looks
            .into_iter()
            .map(|picture| picture.map(|picture| picture.image))
            .collect();
        self.thumbnails.mine = made
            .mine
            .into_iter()
            .map(|(id, picture)| (id, picture.map(|picture| picture.image)))
            .collect();
    }

    /// Makes the thumbnails of My looks that have none, of the picture the others were made of,
    /// unless they're being made already.
    fn make_thumbnails_of_mine(&mut self, cx: &mut Context<Self>) {
        let thumbnails = &self.thumbnails;
        if thumbnails.making.is_some() || thumbnails.making_mine.is_some() {
            return;
        }
        let Some((small, scale)) = thumbnails.small.clone() else {
            return;
        };
        let wanted: Vec<(u64, Vec<Grade>)> = grades_of_mine(cx)
            .into_iter()
            .filter(|(id, _)| !thumbnails.mine.iter().any(|(made, _)| made == id))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let make = cx.background_spawn(async move { thumbnails_of_mine(&small, scale, &wanted) });
        self.thumbnails.making_mine = Some(cx.spawn(async move |panel, cx| {
            let made = make.await;
            let _ = panel.update(cx, |panel, cx| {
                panel.thumbnails.making_mine = None;
                let kept: Vec<u64> = my_looks::mine(cx).iter().map(|look| look.id).collect();
                for (id, picture) in made {
                    let image = picture.map(|picture| picture.image);
                    if kept.contains(&id) {
                        panel.thumbnails.mine.push((id, image));
                    } else {
                        // Deleted while it was made.
                        panel.thumbnails.retired.extend(image);
                    }
                }
                // Looks saved meanwhile.
                panel.make_thumbnails_of_mine(cx);
                cx.notify();
            });
        }));
    }

    /// Lets go of every thumbnail, as edit mode ends, and hands them over: their copies on the
    /// GPU are for the caller to free.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.thumbnails.making = None;
        let mut images = std::mem::take(&mut self.thumbnails.retired);
        images.extend(self.thumbnails.all());
        images
    }

    /// Whether the thumbnails of None and every look are made, for a test.
    #[cfg(test)]
    pub fn has_thumbnails(&self) -> bool {
        self.thumbnails.none.is_some()
            && !self.thumbnails.looks.is_empty()
            && self.thumbnails.looks.iter().all(Option::is_some)
    }

    /// Whether the thumbnail of the look of My looks with the id `id` is made, for a test.
    #[cfg(test)]
    pub fn has_thumbnail_of_mine(&self, id: u64) -> bool {
        self.thumbnails.of_mine(id).is_some()
    }

    /// The photo the looks' thumbnails are made of, for a test.
    #[cfg(test)]
    pub fn thumbnails_of(&self) -> Option<&Path> {
        self.thumbnails
            .source
            .as_ref()
            .map(|(photo, ..)| photo.as_path())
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
                    .child(
                        Button::new("edit-original")
                            .icon(Lucide::Eye)
                            .ghost()
                            .small()
                            .tooltip(commands::tooltip("Show Original"))
                            .selected(self.state.shows_original())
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
                            .disabled(*self.state.adjustments() == Adjustments::default())
                            .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                                panel.reset(window, cx);
                            })),
                    ),
            )
    }

    fn render_looks(&self, cx: &Context<Self>) -> impl IntoElement {
        let look = self.state.look();
        let thumbnails = &self.thumbnails;
        let fixed = h_flex()
            .gap_2()
            .child(self.render_tile(
                "edit-look-none",
                "None".into(),
                thumbnails.none.clone(),
                look.is_none(),
                true,
                Some("The photo as it is, with the sliders".into()),
                cx.listener(|panel, _: &ClickEvent, window, cx| panel.pick_look(None, window, cx)),
                cx,
            ))
            .child(self.render_tile(
                "edit-look-previous",
                "Previous".into(),
                thumbnails.previous.clone(),
                false,
                self.previous.is_some(),
                Some("The last edit, whole".into()),
                cx.listener(|panel, _: &ClickEvent, window, cx| panel.apply_previous(window, cx)),
                cx,
            ));
        let names = GROUPS.iter().copied().chain([MY_LOOKS]);
        let groups = h_flex()
            .flex_wrap()
            .gap_1()
            .children(names.enumerate().map(|(at, group)| {
                Button::new(("edit-look-group", at))
                    .label(group)
                    .ghost()
                    .xsmall()
                    .selected(at == self.layout.group)
                    .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                        panel.layout.group = at;
                        panel.keep_layout(cx);
                    }))
            }));
        let tiles = if self.layout.group == MY_LOOKS_GROUP {
            self.render_my_looks(cx).into_any_element()
        } else {
            let group = GROUPS.get(self.layout.group).copied().unwrap_or(GROUPS[0]);
            let in_group = looks()
                .iter()
                .enumerate()
                .filter(|(_, each)| each.group == group)
                .map(|(at, each)| {
                    let image = thumbnails.looks.get(at).cloned().flatten();
                    self.render_tile(
                        ElementId::from(("edit-look", at)),
                        each.name.into(),
                        image,
                        look == Some(&Picked::BuiltIn(at)),
                        true,
                        Some(each.does.into()),
                        cx.listener(move |panel, _: &ClickEvent, window, cx| {
                            panel.pick_look(Some(Picked::BuiltIn(at)), window, cx);
                        }),
                        cx,
                    )
                });
            h_flex()
                .flex_wrap()
                .gap_2()
                .children(in_group)
                .into_any_element()
        };
        v_flex()
            .gap_3()
            .child(fixed)
            .child(groups)
            .child(tiles)
            .child(self.render_slider(Control::Amount, cx))
    }

    /// My looks, the newest first, each with Rename… and Delete… in its right-click menu, or
    /// while there are none, what they're for; then Save as Look….
    fn render_my_looks(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let picked = match self.state.look() {
            Some(Picked::Mine { id, .. }) => Some(*id),
            _ => None,
        };
        let panel = cx.weak_entity();
        let mine = my_looks::mine(cx);
        let tiles = mine.iter().rev().map(|look| {
            let id = look.id;
            let grades: Arc<[Grade]> = look.grades.clone().into();
            let name = SharedString::from(look.name.clone());
            let tile = self.render_tile(
                ("edit-my-look", id as usize),
                name.clone(),
                self.thumbnails.of_mine(id),
                picked == Some(id),
                true,
                Some(name),
                cx.listener(move |panel, _: &ClickEvent, window, cx| {
                    let look = Picked::Mine {
                        id,
                        grades: grades.clone(),
                    };
                    panel.pick_look(Some(look), window, cx);
                }),
                cx,
            );
            let panel = panel.clone();
            div()
                .id(("edit-my-look-menu", id as usize))
                .child(tile)
                .context_menu(move |menu, _, _| {
                    let (rename, delete) = (panel.clone(), panel.clone());
                    menu.item(
                        PopupMenuItem::new("Rename…").on_click(move |_, window, cx| {
                            let _ =
                                rename.update(cx, |panel, cx| panel.rename_look(id, window, cx));
                        }),
                    )
                    .item(
                        PopupMenuItem::new("Delete…").on_click(move |_, window, cx| {
                            let _ =
                                delete.update(cx, |panel, cx| panel.delete_look(id, window, cx));
                        }),
                    )
                })
        });
        let tiles = if mine.is_empty() {
            div()
                .id("edit-my-looks-none")
                .test_support()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Save an edit as a look to use it on other photos.")
                .into_any_element()
        } else {
            h_flex()
                .flex_wrap()
                .gap_2()
                .children(tiles)
                .into_any_element()
        };
        let save = Button::new("edit-save-look")
            .label("Save as Look…")
            .outline()
            .xsmall()
            .tooltip(commands::tooltip("Save as Look…"))
            .disabled(!self.state.changes_anything())
            .on_click(cx.listener(|panel, _: &ClickEvent, window, cx| {
                panel.save_as_look(window, cx);
            }));
        v_flex().gap_3().child(tiles).child(h_flex().child(save))
    }

    /// A tile to pick a look by: its thumbnail, if it's made, and its name under it, outlined
    /// while it's picked.
    #[allow(clippy::too_many_arguments)]
    fn render_tile(
        &self,
        id: impl Into<ElementId>,
        name: SharedString,
        image: Option<Arc<RenderImage>>,
        picked: bool,
        enabled: bool,
        tooltip: Option<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let border = if picked {
            theme.primary
        } else {
            theme.transparent
        };
        let label = name.clone();
        v_flex()
            .id(id)
            .test_support()
            .aria_label(if picked {
                SharedString::from(format!("{name} (picked)"))
            } else {
                name.clone()
            })
            .w(px(TILE_WIDTH))
            .gap_1()
            .when(!enabled, |tile| tile.opacity(0.5))
            .when(enabled, |tile| {
                tile.cursor_pointer()
                    .on_click(on_click)
                    .hover(|tile| tile.text_color(theme.foreground))
            })
            .when_some(tooltip.filter(|_| enabled), |tile, tooltip| {
                tile.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .child(
                div()
                    .w(px(TILE_WIDTH))
                    .h(px(TILE_HEIGHT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius)
                    .border_2()
                    .border_color(border)
                    .bg(theme.muted)
                    .overflow_hidden()
                    .children(
                        image.map(|image| img(image).size_full().object_fit(ObjectFit::Contain)),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_center()
                    .truncate()
                    .text_color(if picked {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .child(label),
            )
            .into_any_element()
    }

    /// A slider with its name and value above it. A double-click on either puts it back.
    fn render_slider(&self, control: Control, cx: &Context<Self>) -> AnyElement {
        self.render_slider_with(control, None, None, cx)
    }

    /// A slider as [`EditPanel::render_slider`] draws it, with `leading` before its name and
    /// `trailing` after its value, and for a hue, over the colors of the wheel.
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
        let value = SharedString::from(control.format(self.state.value(control)));
        let enabled = self.can_move(control);
        let mut bar = Slider::new(slider)
            .disabled(!enabled)
            .accessibility_label(control.label());
        if control.is_hue() {
            bar = bar.bg(theme.transparent);
        }
        let bar = if control.is_hue() {
            div()
                .relative()
                .child(
                    hue_strip()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(9.))
                        .h(px(6.)),
                )
                .child(bar)
                .into_any_element()
        } else {
            bar.into_any_element()
        };
        v_flex()
            .id(("edit-slider", control.index()))
            .test_support()
            .aria_label(SharedString::from(format!("{} {value}", control.label())))
            .gap_0p5()
            .when(!enabled, |row| row.opacity(0.5))
            .capture_any_mouse_down(cx.listener(
                move |panel, event: &MouseDownEvent, window, cx| {
                    panel.pressed(control, event, window, cx);
                },
            ))
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .text_sm()
                    .child(h_flex().gap_2().children(leading).child(control.label()))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(div().text_color(theme.muted_foreground).child(value))
                            .children(trailing),
                    ),
            )
            .child(bar)
            .into_any_element()
    }

    /// The color mixer: a swatch for each band, the one picked outlined, and its Hue,
    /// Saturation and Luminance.
    fn render_mixer(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let picked = self.layout.band;
        let bands =
            h_flex()
                .gap_1p5()
                .children(Band::ALL.into_iter().enumerate().map(|(at, band)| {
                    let moved = MixSetting::ALL
                        .iter()
                        .any(|&setting| self.state.value(Control::Mix(band, setting)) != 0.0);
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
        v_flex().gap_3().child(bands).children(
            MixSetting::ALL.map(|setting| self.render_slider(Control::Mix(picked, setting), cx)),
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
                Some(swatch(hsla(hue / 360., 0.8, 0.5, 1.)).into_any_element()),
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
            .gap_3()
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
                .gap_2()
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
        let strip = h_flex()
            .id("edit-gradient-strip")
            .h(px(14.))
            .rounded(theme.radius)
            .overflow_hidden()
            .children(colors.windows(2).map(|pair| {
                div().flex_1().h_full().bg(linear_gradient(
                    90.,
                    linear_color_stop(hsla_of(pair[0]), 0.),
                    linear_color_stop(hsla_of(pair[1]), 1.),
                ))
            }));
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
                        .anchor(Anchor::TopRight)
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
            .size(px(CURVE_SIDE))
            .cursor_crosshair()
            .child(editor)
    }

    /// Effects: the vignette's Amount, Size and Feather, then the grain's Amount and Size, each
    /// under its name.
    fn render_effects(&self, cx: &Context<Self>) -> impl IntoElement {
        let part = |title: &'static str, controls: &[Control]| {
            v_flex()
                .gap_2()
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

    /// What a section shows while it's open.
    fn render_section(&self, section: PanelSection, cx: &Context<Self>) -> AnyElement {
        let sliders = |controls: &[Control]| {
            v_flex()
                .gap_3()
                .children(
                    controls
                        .iter()
                        .map(|&control| self.render_slider(control, cx)),
                )
                .into_any_element()
        };
        match section {
            PanelSection::Looks => self.render_looks(cx).into_any_element(),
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
}

impl Render for EditPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in self.thumbnails.retired.drain(..) {
            let _ = window.drop_image(image);
        }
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
                        item.title(section.title())
                            .open(open)
                            .when(open, |item| item.child(self.render_section(section, cx)))
                    })
                },
            )
            .on_toggle_click(cx.listener(|panel, open: &[usize], _, cx| {
                for (at, section) in panel.layout.open.iter_mut().enumerate() {
                    *section = open.contains(&at);
                }
                panel.keep_layout(cx);
            }));
        v_flex()
            .id("edit-panel")
            .test_support()
            .flex_none()
            .w(px(PANEL_WIDTH))
            .h_full()
            .border_l_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(self.render_header(cx))
            .child(
                div()
                    .id("edit-panel-body")
                    .flex_1()
                    .min_h_0()
                    // Clear of the scrollbar, 16 pixels over the content's right, as the
                    // sections pad it by 12: a slider's end stays within reach.
                    .pr_3()
                    .overflow_y_scrollbar()
                    .child(sections),
            )
            .child(self.render_footer(cx))
    }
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

/// A band's name, as its tooltip says it.
fn band_name(band: Band) -> &'static str {
    match band {
        Band::Red => "Red",
        Band::Orange => "Orange",
        Band::Yellow => "Yellow",
        Band::Green => "Green",
        Band::Aqua => "Aqua",
        Band::Blue => "Blue",
        Band::Purple => "Purple",
        Band::Magenta => "Magenta",
    }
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

/// A small round swatch of `color`.
fn swatch(color: Hsla) -> impl IntoElement {
    div().flex_none().size(px(12.)).rounded_full().bg(color)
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
}
