//! The edit panel, to the right of the photo in edit mode. Looks come first: None, Previous, and
//! the built-in looks of the group picked, each a thumbnail of the photo with that look alone,
//! then the look's Amount. The Light and Color sliders follow, and Done, Copy and Save as JPEG…
//! stay at the bottom.
//!
//! The panel keeps the [`EditState`] and says whenever it changed ([`PanelEvent::Edited`]), for the
//! viewer to grade the photo again and the menus to follow. A slider changes the edit as it's
//! dragged, and the edit's history takes a step once it's let go. A double-click on a slider, or
//! on its name, puts it back where it changes nothing. The viewer's keys, Undo and Redo among
//! them, reach the panel through its methods.

use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::accordion::Accordion;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, EventEmitter, FontWeight, ImageId,
    MouseButton, MouseDownEvent, ObjectFit, RenderImage, SharedString, Subscription, Task,
    TestSupportExt as _, Window, div, img, px,
};
use imangoe_core::grade::{GROUPS, Pipeline, looks};

use super::edit::{Adjustments, Control, EditState};
use super::pictures::{self, Picture};
use crate::commands;

/// How wide the panel is, in logical pixels.
pub const PANEL_WIDTH: f32 = 300.;
/// The longer side of the picture the looks' thumbnails are made of, in pixels: a tile's width at
/// twice the scale, and some.
const THUMBNAIL_SIDE: u32 = 288;
/// A look's tile, in logical pixels: two to a row, 3:2 as the camera's photos.
const TILE_WIDTH: f32 = 128.;
const TILE_HEIGHT: f32 = 85.;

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
const SECTIONS: [&str; 3] = ["Looks", "Light", "Color"];

/// The thumbnails of the looks, made of a picture of the photo.
#[derive(Default)]
struct Thumbnails {
    /// The picture they're made of, by its image's id, and its longer side.
    source: Option<(ImageId, u32)>,
    /// The photo as it is, for None.
    none: Option<Arc<RenderImage>>,
    /// The photo with the last edit left, for Previous.
    previous: Option<Arc<RenderImage>>,
    /// Each built-in look's, in the order of `looks()`.
    looks: Vec<Option<Arc<RenderImage>>>,
    making: Option<Task<()>>,
    /// Thumbnails let go of, whose copies on the GPU go as the panel is next drawn.
    retired: Vec<Arc<RenderImage>>,
}

impl Thumbnails {
    /// Every thumbnail it has, which may have a copy on the GPU.
    fn all(&mut self) -> Vec<Arc<RenderImage>> {
        let looks = self.looks.drain(..).flatten();
        self.none
            .take()
            .into_iter()
            .chain(self.previous.take())
            .chain(looks)
            .collect()
    }
}

/// What a thumbnail-making task made.
struct Made {
    none: Picture,
    previous: Option<Picture>,
    looks: Vec<Option<Picture>>,
}

pub struct EditPanel {
    state: EditState,
    /// What it edits, as the viewer says.
    subject: Subject,
    sliders: Vec<(Control, Entity<SliderState>)>,
    /// The group of looks shown, by its place in `GROUPS`.
    group: usize,
    /// Which of the sections are open.
    open: [bool; 3],
    /// The slider a double-click put back, while the press that did can still move it.
    resetting: Option<Control>,
    /// The last edit left this session, for Previous.
    previous: Option<Adjustments>,
    thumbnails: Thumbnails,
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
        for control in Control::ALL {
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
        Self {
            state,
            subject: Subject::default(),
            sliders,
            group: 0,
            open: [true; 3],
            resetting: None,
            previous: previous.filter(Adjustments::changes_anything),
            thumbnails: Thumbnails::default(),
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

    /// Picks a built-in look, by its place among `looks()`, or none.
    fn pick_look(&mut self, look: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.state.pick_look(look);
        self.edited(window, cx);
    }

    /// Takes the last edit left, whole.
    fn apply_previous(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.previous.clone() {
            self.state.apply(&previous);
            self.edited(window, cx);
        }
    }

    /// The edit changed other than by a slider: the sliders show it, and the viewer follows.
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (control, slider) in &self.sliders {
            let value = self.state.value(*control);
            slider.update(cx, |slider, cx| {
                if slider.value().end() != value {
                    slider.set_value(value, window, cx);
                }
            });
        }
        cx.emit(PanelEvent::Edited);
        cx.notify();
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
    /// before the slider itself hears of the press.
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
        if event.click_count != 2 || !self.can_move(control) {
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

    /// Makes the looks' thumbnails of `source`, a picture of the photo, whose full size has
    /// `full_side` pixels on its longer side, unless they're made of a picture as good already.
    pub fn set_source(&mut self, source: &Picture, full_side: u32, cx: &mut Context<Self>) {
        if let Some((id, side)) = self.thumbnails.source
            && (id == source.image.id || side >= THUMBNAIL_SIDE || source.side <= side)
        {
            return;
        }
        self.thumbnails.source = Some((source.image.id, source.side));
        let source = source.clone();
        let previous = self.previous.as_ref().map(Adjustments::edit);
        let make = cx.background_spawn(async move {
            let small = pictures::shrink(&source, THUMBNAIL_SIDE)?;
            let scale = f64::from(small.side) / f64::from(full_side.max(1));
            let previous = previous.and_then(|edit| {
                let pipeline = Pipeline::new(&edit);
                pictures::graded(&small, &pipeline, &pipeline.lut(), scale)
            });
            let looks = pictures::look_grades()
                .iter()
                .map(|(pipeline, table)| pictures::graded(&small, pipeline, table, scale))
                .collect();
            Some(Made {
                none: small,
                previous,
                looks,
            })
        });
        self.thumbnails.making = Some(cx.spawn(async move |panel, cx| {
            let made = make.await;
            let _ = panel.update(cx, |panel, cx| {
                panel.thumbnails.making = None;
                if let Some(made) = made {
                    panel.take_thumbnails(made);
                    cx.notify();
                }
            });
        }));
    }

    fn take_thumbnails(&mut self, made: Made) {
        let old = self.thumbnails.all();
        self.thumbnails.retired.extend(old);
        self.thumbnails.none = Some(made.none.image);
        self.thumbnails.previous = made.previous.map(|picture| picture.image);
        self.thumbnails.looks = made
            .looks
            .into_iter()
            .map(|picture| picture.map(|picture| picture.image))
            .collect();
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
        let groups = h_flex()
            .flex_wrap()
            .gap_1()
            .children(GROUPS.iter().enumerate().map(|(at, group)| {
                Button::new(("edit-look-group", at))
                    .label(*group)
                    .ghost()
                    .xsmall()
                    .selected(at == self.group)
                    .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                        panel.group = at;
                        cx.notify();
                    }))
            }));
        let in_group = looks()
            .iter()
            .enumerate()
            .filter(|(_, each)| each.group == GROUPS[self.group])
            .map(|(at, each)| {
                let image = thumbnails.looks.get(at).cloned().flatten();
                self.render_tile(
                    ElementId::from(("edit-look", at)),
                    each.name.into(),
                    image,
                    look == Some(at),
                    true,
                    Some(each.does.into()),
                    cx.listener(move |panel, _: &ClickEvent, window, cx| {
                        panel.pick_look(Some(at), window, cx);
                    }),
                    cx,
                )
            });
        v_flex()
            .gap_3()
            .child(fixed)
            .child(groups)
            .child(h_flex().flex_wrap().gap_2().children(in_group))
            .child(self.render_slider(Control::Amount, cx))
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
        let Some(slider) = self.slider(control) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let value = SharedString::from(control.format(self.state.value(control)));
        let enabled = self.can_move(control);
        v_flex()
            .id(("edit-slider", control as usize))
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
                    .text_sm()
                    .child(control.label())
                    .child(div().text_color(theme.muted_foreground).child(value)),
            )
            .child(
                Slider::new(slider)
                    .disabled(!enabled)
                    .accessibility_label(control.label()),
            )
            .into_any_element()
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
}

impl Render for EditPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in self.thumbnails.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        let theme = cx.theme();
        let open = self.open;
        let sections = Accordion::new("edit-sections")
            .multiple(true)
            .bordered(false)
            .h_auto()
            .item(|item| {
                item.title(SECTIONS[0])
                    .open(open[0])
                    .child(self.render_looks(cx))
            })
            .item(|item| {
                item.title(SECTIONS[1]).open(open[1]).child(
                    v_flex()
                        .gap_3()
                        .children(Control::LIGHT.map(|control| self.render_slider(control, cx))),
                )
            })
            .item(|item| {
                item.title(SECTIONS[2]).open(open[2]).child(
                    v_flex()
                        .gap_3()
                        .children(Control::COLOR.map(|control| self.render_slider(control, cx))),
                )
            })
            .on_toggle_click(cx.listener(|panel, open: &[usize], _, cx| {
                panel.open = [0, 1, 2].map(|section| open.contains(&section));
                cx.notify();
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
                    .overflow_y_scrollbar()
                    .child(sections),
            )
            .child(self.render_footer(cx))
    }
}
